//! Günlük kur tablosu (PLAN.md 6.4).
//!
//! Kurlar her iş günü TCMB'nin bülteninden çekilir (`dirhem-server fetch-rates`, systemd
//! timer'ı çağırır). Kaynak cevap vermezse tablo son kurla kalır, deneme `job_runs`'a
//! başarısız olarak yazılır ve ekranda uyarı görünür. Elle girilen kur TCMB kuruna üstün
//! gelir: sonraki çekme onu ezmez. Kesilmiş belgeler kendi kurunu taşıdığı için kur
//! düzeltmesi onları değiştirmez.

use std::process::Command;
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, ExchangeRateRow, ManualRate, Permission, RateForDate, RateKind, RateSource,
    RatesStatus,
};
use dirhem_domain::rates::{is_stale, latest_rate_date};
use dirhem_domain::{Currency, DocumentRates, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgPool;
use time::{Date, Month};

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, settings};

/// `job_runs` tablosundaki iş adı.
pub const JOB: &str = "rates.fetch";

/// Programın tuttuğu dövizler.
const CURRENCIES: [Currency; 2] = [Currency::Eur, Currency::Usd];

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/rates", get(list))
        .route("/api/v1/rates/status", get(status))
        .route("/api/v1/rates/for", get(for_date))
        .route("/api/v1/rates/{date}/{currency}/{kind}", put(save_manual))
}

// ---------------------------------------------------------------------------
// Bülten
// ---------------------------------------------------------------------------

/// TCMB bülteninden alınan kurlar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bulletin {
    pub date: Date,
    pub rates: Vec<(Currency, RateKind, Decimal)>,
}

#[derive(Debug, thiserror::Error)]
pub enum BulletinError {
    #[error("kur dosyası okunamadı: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("kur dosyasında bülten tarihi yok ya da geçersiz")]
    Date,
    #[error("kur dosyasında {0} kuru yok ya da geçersiz")]
    Missing(Currency),
}

/// TCMB'nin günlük XML bültenini okur (`today.xml` ya da `YYYYMM/GGAAYYYY.xml`).
/// Kur = döviz alış/satış ÷ birim, altı basamağa yuvarlanmış.
pub fn parse_bulletin(xml: &str) -> Result<Bulletin, BulletinError> {
    let document = roxmltree::Document::parse(xml)?;
    let root = document.root_element();
    let date = root
        .attribute("Tarih")
        .and_then(parse_turkish_date)
        .ok_or(BulletinError::Date)?;

    let mut rates = Vec::new();
    for currency in CURRENCIES {
        let node = root
            .children()
            .find(|n| {
                n.has_tag_name("Currency") && n.attribute("CurrencyCode") == Some(currency.code())
            })
            .ok_or(BulletinError::Missing(currency))?;
        let number = |tag: &str| {
            node.children()
                .find(|n| n.has_tag_name(tag))
                .and_then(|n| n.text())
                .and_then(|text| Decimal::from_str(text.trim()).ok())
        };
        let unit = number("Unit")
            .filter(|unit| *unit > Decimal::ZERO)
            .ok_or(BulletinError::Missing(currency))?;
        for (kind, tag) in [
            (RateKind::Buying, "ForexBuying"),
            (RateKind::Selling, "ForexSelling"),
        ] {
            let value = number(tag)
                .filter(|value| *value > Decimal::ZERO)
                .ok_or(BulletinError::Missing(currency))?;
            let rate = (value / unit)
                .round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero)
                .normalize();
            rates.push((currency, kind, rate));
        }
    }
    Ok(Bulletin { date, rates })
}

/// `24.11.2026` → tarih.
fn parse_turkish_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '.');
    let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Bülteni kaydeder. Aynı günün TCMB kuru yenilenir; elle girilmiş kur olduğu gibi kalır.
pub async fn store(db: &PgPool, bulletin: &Bulletin) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    for (currency, kind, rate) in &bulletin.rates {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ($1, $2, $3, $4, 'tcmb')
             ON CONFLICT (rate_date, currency, rate_kind) DO UPDATE
                SET rate = EXCLUDED.rate, updated_at = now()
              WHERE exchange_rates.source = 'tcmb'",
        )
        .bind(bulletin.date)
        .bind(currency.code())
        .bind(kind.as_str())
        .bind(rate)
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await
}

/// Kur dosyasını getiren işlem; testlerde yerine sahte bir kaynak konur.
pub trait Source {
    fn fetch(&self, date: Option<Date>) -> Result<String, String>;
}

/// TCMB'den `curl` ile. Pi'de `curl` kuruludur; sunucuya TLS kütüphanesi eklemek gerekmez.
pub struct Tcmb;

impl Source for Tcmb {
    fn fetch(&self, date: Option<Date>) -> Result<String, String> {
        let url = match date {
            None => "https://www.tcmb.gov.tr/kurlar/today.xml".to_owned(),
            Some(date) => format!(
                "https://www.tcmb.gov.tr/kurlar/{y:04}{m:02}/{d:02}{m:02}{y:04}.xml",
                y = date.year(),
                m = u8::from(date.month()),
                d = date.day()
            ),
        };
        let output = Command::new("curl")
            .args([
                "--fail",
                "--silent",
                "--show-error",
                "--max-time",
                "30",
                &url,
            ])
            .output()
            .map_err(|error| format!("curl çalıştırılamadı: {error}"))?;
        if !output.status.success() {
            let message = String::from_utf8_lossy(&output.stderr).trim().to_owned();
            return Err(format!("TCMB'ye ulaşılamadı: {message}"));
        }
        String::from_utf8(output.stdout).map_err(|_| "kur dosyası UTF-8 değil".to_owned())
    }
}

/// Kurları çeker, kaydeder ve sonucu `job_runs`'a yazar. Başarısızlıkta tablo son kurla kalır.
pub async fn fetch_and_store(
    db: &PgPool,
    source: &impl Source,
    date: Option<Date>,
) -> Result<String, String> {
    let result = match source.fetch(date) {
        Err(error) => Err(error),
        Ok(xml) => match parse_bulletin(&xml) {
            Err(error) => Err(error.to_string()),
            Ok(bulletin) => match store(db, &bulletin).await {
                Err(error) => Err(format!("kurlar kaydedilemedi: {error}")),
                Ok(()) => Ok(format!(
                    "EUR ve USD kurları kaydedildi ({} bülteni).",
                    format::date(bulletin.date)
                )),
            },
        },
    };
    let (ok, message) = match &result {
        Ok(message) => (true, message.clone()),
        Err(message) => (false, message.clone()),
    };
    sqlx::query("INSERT INTO job_runs (job, ok, message) VALUES ($1, $2, $3)")
        .bind(JOB)
        .bind(ok)
        .bind(&message)
        .execute(db)
        .await
        .map_err(|error| format!("{message} (iş kaydı yazılamadı: {error})"))?;
    result
}

// ---------------------------------------------------------------------------
// Uçlar
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ListQuery {
    from: Option<String>,
    to: Option<String>,
}

/// Kur tablosu, yeniden eskiye. Aralık verilmezse son 30 gün.
async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<ExchangeRateRow>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let rows: Vec<(Date, String, String, Decimal, String, Option<String>)> = sqlx::query_as(
        "SELECT r.rate_date, r.currency, r.rate_kind, r.rate, r.source, u.display_name
           FROM exchange_rates r
           LEFT JOIN users u ON u.id = r.entered_by
          WHERE r.rate_date >= coalesce($1, current_date - 30)
            AND ($2::date IS NULL OR r.rate_date <= $2)
          ORDER BY r.rate_date DESC, r.currency, r.rate_kind",
    )
    .bind(from)
    .bind(to)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|(date, currency, kind, rate, source, entered_by)| {
            let corrupt = || ApiError::internal(format!("kur {date} {currency}: geçersiz kayıt"));
            Ok(ExchangeRateRow {
                date,
                currency: currency.parse().map_err(|_| corrupt())?,
                kind: RateKind::from_db(&kind).ok_or_else(corrupt)?,
                rate: rate.normalize(),
                source: match source.as_str() {
                    "tcmb" => RateSource::Tcmb,
                    "manual" => RateSource::Manual,
                    _ => return Err(corrupt()),
                },
                entered_by,
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

fn date_param(errors: &mut input::Errors, field: &str, text: Option<&str>) -> Option<Date> {
    let text = text?.trim();
    if text.is_empty() {
        return None;
    }
    let date = input::parse_iso_date(text);
    if date.is_none() {
        errors.add(field, "Tarih YYYY-AA-GG biçiminde olmalı.");
    }
    date
}

async fn status(State(state): State<AppState>) -> Result<Json<RatesStatus>, ApiError> {
    let (latest_date, today): (Option<Date>, Date) = sqlx::query_as(
        "SELECT (SELECT max(rate_date) FROM exchange_rates),
                (now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date",
    )
    .fetch_one(&state.db)
    .await?;
    let last_run: Option<(String, bool, String)> = sqlx::query_as(
        "SELECT to_char(ran_at AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI'),
                ok, message
           FROM job_runs WHERE job = $1 ORDER BY id DESC LIMIT 1",
    )
    .bind(JOB)
    .fetch_optional(&state.db)
    .await?;

    let warning = match (&last_run, latest_date) {
        (Some((at, false, message)), latest) => Some(format!(
            "Kurlar TCMB'den alınamadı ({at}): {message}. {}",
            match latest {
                Some(date) => format!("Son kur ({}) kullanılıyor.", format::date(date)),
                None => "Kur elle girilebilir.".to_owned(),
            }
        )),
        (_, None) => Some(
            "Henüz kur yok. Kurlar her iş günü öğleden sonra TCMB'den alınır; elle de girilebilir."
                .to_owned(),
        ),
        (_, Some(date)) if is_stale(date, today) => Some(format!(
            "En son kur {} tarihli; kurlar güncellenmiyor olabilir.",
            format::date(date)
        )),
        _ => None,
    };
    let (last_run_at, last_run_ok, last_run_message) = match last_run {
        Some((at, ok, message)) => (Some(at), Some(ok), Some(message)),
        None => (None, None, None),
    };
    Ok(Json(RatesStatus {
        latest_date,
        last_run_at,
        last_run_ok,
        last_run_message,
        warning,
    }))
}

#[derive(Deserialize)]
struct ForQuery {
    date: String,
    currency: String,
}

/// Belge tarihine uygulanacak kur; kur türü ve gün kuralı firma ayarlarından.
async fn for_date(
    State(state): State<AppState>,
    Query(query): Query<ForQuery>,
) -> Result<Json<RateForDate>, ApiError> {
    let mut errors = input::Errors::default();
    let date = date_param(&mut errors, "date", Some(&query.date));
    let currency = Currency::from_str(&query.currency).ok();
    if currency.is_none() {
        errors.add("currency", "Para birimi TRY, EUR ya da USD olmalı.");
    }
    errors.finish()?;
    let (Some(date), Some(currency)) = (date, currency) else {
        return Err(ApiError::field("date", "Tarih zorunlu."));
    };
    rate_for(&state.db, date, currency).await.map(Json)
}

/// Belge tarihine uygulanacak kur. Faz 2'de belge kaydı da bunu kullanır.
pub async fn rate_for(
    db: &PgPool,
    date: Date,
    currency: Currency,
) -> Result<RateForDate, ApiError> {
    rate_for_in(&mut *db.acquire().await?, date, currency).await
}

/// `rate_for`, verilen bağlantıda: işlem açıkken havuzdan ikinci bir bağlantı istemez.
pub async fn rate_for_in(
    connection: &mut sqlx::PgConnection,
    date: Date,
    currency: Currency,
) -> Result<RateForDate, ApiError> {
    let settings = settings::load_in(connection).await?.fields;
    let kind = settings.rate_kind;
    if currency == Currency::Try {
        return Ok(RateForDate {
            currency,
            kind,
            rate: Decimal::ONE,
            rate_date: date,
            stale: false,
        });
    }
    let latest_allowed = latest_rate_date(date, settings.rate_date_rule);
    let found: Option<(Date, Decimal)> = sqlx::query_as(
        "SELECT rate_date, rate FROM exchange_rates
          WHERE currency = $1 AND rate_kind = $2 AND rate_date <= $3
          ORDER BY rate_date DESC LIMIT 1",
    )
    .bind(currency.code())
    .bind(kind.as_str())
    .bind(latest_allowed)
    .fetch_optional(&mut *connection)
    .await?;
    let (rate_date, rate) = found.ok_or_else(|| {
        ApiError::Conflict(format!(
            "{} tarihi için {currency} kuru yok. Kurlar ekranından elle girin.",
            format::date(latest_allowed)
        ))
    })?;
    Ok(RateForDate {
        currency,
        kind,
        rate: rate.normalize(),
        rate_date,
        stale: is_stale(rate_date, latest_allowed),
    })
}

/// Taslak için geçici kurlar: bulunursa fatura tarihinin kuru, yoksa 1.
pub async fn provisional_rates(
    db: &sqlx::PgPool,
    date: Date,
    currency: Currency,
) -> (Decimal, Decimal) {
    let rate = match currency {
        Currency::Try => Decimal::ONE,
        other => rate_for(db, date, other)
            .await
            .map(|r| r.rate)
            .unwrap_or(Decimal::ONE),
    };
    let eur = rate_for(db, date, Currency::Eur)
        .await
        .map(|r| r.rate)
        .unwrap_or(Decimal::ONE);
    (rate, eur)
}

/// Belge para biriminin ve EUR'nun kuru; bulunamazsa açık bir hata.
pub async fn document_rates(
    db: &sqlx::PgPool,
    date: Date,
    currency: Currency,
) -> Result<(DocumentRates, Decimal, Decimal), ApiError> {
    document_rates_in(&mut *db.acquire().await?, date, currency).await
}

/// `document_rates`, verilen bağlantıda: işlem açıkken havuzdan ikinci bir bağlantı istemez.
pub async fn document_rates_in(
    connection: &mut sqlx::PgConnection,
    date: Date,
    currency: Currency,
) -> Result<(DocumentRates, Decimal, Decimal), ApiError> {
    let eur = rate_for_in(connection, date, Currency::Eur).await?;
    let rate = match currency {
        Currency::Try => Decimal::ONE,
        Currency::Eur => eur.rate,
        other => rate_for_in(connection, date, other).await?.rate,
    };
    let document = DocumentRates::new(currency, rate, eur.rate)
        .map_err(|e| ApiError::internal(e.to_string()))?;
    Ok((document, rate, eur.rate))
}

/// Elle kur girişi ya da düzeltmesi. Yalnızca `rate.edit` izni olan.
async fn save_manual(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path((date, currency, kind)): Path<(String, String, String)>,
    ApiJson(input): ApiJson<ManualRate>,
) -> Result<Json<ExchangeRateRow>, ApiError> {
    authz::require(&user, Permission::RateEdit)?;
    let mut errors = input::Errors::default();
    let date = date_param(&mut errors, "date", Some(&date));
    let currency = Currency::from_str(&currency)
        .ok()
        .filter(|c| CURRENCIES.contains(c));
    if currency.is_none() {
        errors.add("currency", "Kur yalnızca EUR ve USD için girilir.");
    }
    let kind = RateKind::from_db(&kind);
    if kind.is_none() {
        errors.add("kind", "Kur türü alış ya da satış olmalı.");
    }
    let rate = input.rate.normalize();
    if rate <= Decimal::ZERO {
        errors.add("rate", "Kur sıfırdan büyük olmalı.");
    } else {
        errors.decimal("rate", rate, "Kur", 6, Decimal::from(1_000_000_000_000_u64));
    }
    errors.finish()?;
    let (Some(date), Some(currency), Some(kind)) = (date, currency, kind) else {
        return Err(ApiError::BadRequest("geçersiz kur adresi".to_owned()));
    };

    let mut tx = state.db.begin().await?;
    let old: Option<(Decimal, String)> = sqlx::query_as(
        "SELECT rate, source FROM exchange_rates
          WHERE rate_date = $1 AND currency = $2 AND rate_kind = $3 FOR UPDATE",
    )
    .bind(date)
    .bind(currency.code())
    .bind(kind.as_str())
    .fetch_optional(&mut *tx)
    .await?;
    if old
        .as_ref()
        .is_some_and(|(old_rate, source)| old_rate.normalize() == rate && source == "manual")
    {
        // Aynı düzeltmenin tekrarı: değişiklik yok, iz de yok.
        tx.commit().await?;
        return Ok(Json(manual_row(date, currency, kind, rate, &user)));
    }
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source, entered_by)
         VALUES ($1, $2, $3, $4, 'manual', $5)
         ON CONFLICT (rate_date, currency, rate_kind) DO UPDATE
            SET rate = EXCLUDED.rate, source = 'manual', entered_by = EXCLUDED.entered_by,
                updated_at = now()",
    )
    .bind(date)
    .bind(currency.code())
    .bind(kind.as_str())
    .bind(rate)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;

    let kind_label = match kind {
        RateKind::Buying => "döviz alış",
        RateKind::Selling => "döviz satış",
    };
    let label = format!(
        "{} {currency} {kind_label} {}",
        format::date(date),
        format::decimal(rate, 6)
    );
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: if old.is_some() { "update" } else { "create" },
            entity_type: "exchange_rate",
            entity_id: None,
            summary: match &old {
                Some((old_rate, source)) => format!(
                    "Kur düzeltildi: {label} (önceki: {}{})",
                    format::decimal(*old_rate, 6),
                    if source == "tcmb" { ", TCMB" } else { "" }
                ),
                None => format!("Kur girildi: {label}"),
            },
            changes: old.as_ref().map(|(old_rate, _)| {
                serde_json::json!({"rate": [old_rate.normalize().to_string(), rate.to_string()]})
            }),
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(manual_row(date, currency, kind, rate, &user)))
}

fn manual_row(
    date: Date,
    currency: Currency,
    kind: RateKind,
    rate: Decimal,
    user: &CurrentUser,
) -> ExchangeRateRow {
    ExchangeRateRow {
        date,
        currency,
        kind,
        rate,
        source: RateSource::Manual,
        entered_by: Some(user.display_name.clone()),
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn reads_the_tcmb_bulletin() {
        let xml = include_str!("../tests/data/tcmb-2026-11-24.xml");
        let bulletin = parse_bulletin(xml).unwrap();
        assert_eq!(
            bulletin.date,
            Date::from_calendar_date(2026, Month::November, 24).unwrap()
        );
        assert_eq!(
            bulletin.rates,
            [
                (Currency::Eur, RateKind::Buying, dec!(55.219)),
                (Currency::Eur, RateKind::Selling, dec!(55.3185)),
                (Currency::Usd, RateKind::Buying, dec!(50.5376)),
                (Currency::Usd, RateKind::Selling, dec!(50.6286)),
            ]
        );
    }

    #[test]
    fn rates_are_divided_by_the_unit() {
        let xml = r#"<Tarih_Date Tarih="02.01.2026">
            <Currency CurrencyCode="EUR"><Unit>1</Unit><ForexBuying>50.1</ForexBuying><ForexSelling>50.2</ForexSelling></Currency>
            <Currency CurrencyCode="USD"><Unit>100</Unit><ForexBuying>4210.12345</ForexBuying><ForexSelling>4220</ForexSelling></Currency>
        </Tarih_Date>"#;
        let bulletin = parse_bulletin(xml).unwrap();
        assert_eq!(
            bulletin.rates[2],
            (Currency::Usd, RateKind::Buying, dec!(42.101235))
        );
        assert_eq!(
            bulletin.rates[3],
            (Currency::Usd, RateKind::Selling, dec!(42.2))
        );
    }

    #[test]
    fn a_broken_bulletin_is_an_error_not_a_zero_rate() {
        for xml in [
            "<html>bakım</html>",
            r#"<Tarih_Date Tarih="32.13.2026"></Tarih_Date>"#,
            r#"<Tarih_Date Tarih="02.01.2026"><Currency CurrencyCode="EUR"><Unit>1</Unit><ForexBuying></ForexBuying></Currency></Tarih_Date>"#,
            "değil xml",
        ] {
            assert!(parse_bulletin(xml).is_err(), "{xml}");
        }
    }
}
