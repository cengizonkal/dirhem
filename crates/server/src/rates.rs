//! Günlük kur tablosu (PLAN.md 6.4).
//!
//! Kurlar KKTC Merkez Bankası'nın bülteninden çekilir (`dirhem-server fetch-rates`, systemd
//! timer'ı çağırır). Merkez Bankası bir günün kurunu bir önceki iş günü yayımlar; cuma bülteni
//! hafta sonunu ve pazartesiyi, tatil öncesi bülten tatil günlerini de kapsar. Bülten geçerli
//! olduğu her güne ayrı satır olarak yazılır. Kaynak cevap vermezse tablo son kurla kalır,
//! deneme `job_runs`'a başarısız olarak yazılır ve ekranda uyarı görünür. Elle girilen kur
//! Merkez Bankası kuruna üstün gelir: sonraki çekme onu ezmez. Kesilmiş belgeler kendi kurunu
//! taşıdığı için kur düzeltmesi onları değiştirmez.
//!
//! 09.12.2026'ya kadar kurlar TCMB'den alınıyordu; o satırlar `tcmb` kaynağıyla kalır.

use std::process::Command;
use std::str::FromStr;

use axum::extract::{Path, Query, State};
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, DateCheck, DateWarning, ExchangeRateRow, ManualRate, Permission, RateForDate,
    RateKind, RateSource, RatesStatus,
};
use dirhem_domain::rates::{is_stale, latest_rate_date};
use dirhem_domain::{Currency, DocumentRates, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgPool;
use time::{Date, Duration, Month};

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, settings};

/// `job_runs` tablosundaki iş adı.
pub const JOB: &str = "rates.fetch";

/// Programın tuttuğu dövizler.
const CURRENCIES: [Currency; 2] = [Currency::Eur, Currency::Usd];

/// Kaynağın veritabanındaki adı (`exchange_rates.source`).
const SOURCE: &str = "kktcmb";

/// Bir çekmede en çok kaç gün geriye gidilir: Pi kapalı kaldıysa aradaki günler doldurulur.
const MAX_GAP_DAYS: i64 = 10;

/// Bir bültenin en çok kaç gün geçerli olabileceği (bayram tatili bile bunun altında kalır).
const MAX_VALID_DAYS: i64 = 15;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/rates", get(list))
        .route("/api/v1/rates/status", get(status))
        .route("/api/v1/rates/for", get(for_date))
        .route("/api/v1/date-check", get(date_check))
        .route("/api/v1/rates/{date}/{currency}/{kind}", put(save_manual))
}

// ---------------------------------------------------------------------------
// Bülten
// ---------------------------------------------------------------------------

/// KKTC Merkez Bankası bülteninden alınan kurlar.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bulletin {
    /// Bültenin tarihi (`Kur_Tarihi`).
    pub date: Date,
    /// Kurların geçerli olduğu ilk ve son gün, ikisi de dahil (`Gecerli_Tarih_Araligi`).
    pub valid_from: Date,
    pub valid_to: Date,
    pub rates: Vec<(Currency, RateKind, Decimal)>,
}

#[derive(Debug, thiserror::Error)]
pub enum BulletinError {
    /// Merkez Bankası o günün kurunu henüz yayımlamamış.
    #[error("bu tarihin kuru henüz yayımlanmamış")]
    NotPublished,
    #[error("kur dosyası okunamadı: {0}")]
    Xml(#[from] roxmltree::Error),
    #[error("kur dosyası beklenen biçimde değil: {0}")]
    Unexpected(String),
    #[error("kur dosyasında bülten tarihi ya da geçerlilik aralığı yok ya da geçersiz")]
    Date,
    #[error("kur dosyasında {0} kuru yok ya da geçersiz")]
    Missing(Currency),
}

/// KKTC Merkez Bankası'nın günlük XML bültenini okur
/// (`…/kur_sorgulama/XML/YYYY-AA-GG`). Kur = döviz alış/satış ÷ birim, altı basamağa
/// yuvarlanmış. Yayımlanmamış gün için Merkez Bankası XML yerine düz bir cümle döndürür.
pub fn parse_bulletin(text: &str) -> Result<Bulletin, BulletinError> {
    let text = text.trim();
    if !text.starts_with('<') {
        if text.contains("bulunamad") {
            return Err(BulletinError::NotPublished);
        }
        return Err(BulletinError::Unexpected(text.chars().take(80).collect()));
    }
    let document = roxmltree::Document::parse(text)?;
    let root = document.root_element();
    if !root.has_tag_name("KKTCMB_Doviz_Kurlari") {
        return Err(BulletinError::Unexpected(root.tag_name().name().to_owned()));
    }
    let date = child_text(root, "Kur_Tarihi")
        .and_then(parse_slash_date)
        .ok_or(BulletinError::Date)?;
    let (valid_from, valid_to) = match child_text(root, "Gecerli_Tarih_Araligi") {
        None | Some("") => (date, date),
        Some(range) => {
            let mut parts = range.splitn(2, '-');
            let from = parts
                .next()
                .and_then(parse_slash_date)
                .ok_or(BulletinError::Date)?;
            let to = match parts.next() {
                Some(to) => parse_slash_date(to).ok_or(BulletinError::Date)?,
                None => from,
            };
            (from, to)
        }
    };
    if valid_to < valid_from || (valid_to - valid_from).whole_days() >= MAX_VALID_DAYS {
        return Err(BulletinError::Date);
    }

    let official = root
        .children()
        .find(|n| n.has_tag_name("Resmi_Kurlar"))
        .ok_or(BulletinError::Unexpected("Resmi_Kurlar yok".to_owned()))?;
    let mut rates = Vec::new();
    for currency in CURRENCIES {
        let node = official
            .children()
            .find(|n| {
                n.has_tag_name("Resmi_Kur") && child_text(*n, "Sembol") == Some(currency.code())
            })
            .ok_or(BulletinError::Missing(currency))?;
        let number =
            |tag: &str| child_text(node, tag).and_then(|text| Decimal::from_str(text).ok());
        let unit = number("Birim")
            .filter(|unit| *unit > Decimal::ZERO)
            .ok_or(BulletinError::Missing(currency))?;
        for (kind, tag) in [
            (RateKind::Buying, "Doviz_Alis"),
            (RateKind::Selling, "Doviz_Satis"),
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
    Ok(Bulletin {
        date,
        valid_from,
        valid_to,
        rates,
    })
}

/// Düğümün verilen adlı ilk alt düğümünün metni, boşlukları atılmış.
fn child_text<'a>(node: roxmltree::Node<'a, '_>, tag: &str) -> Option<&'a str> {
    node.children()
        .find(|n| n.has_tag_name(tag))
        .and_then(|n| n.text())
        .map(str::trim)
}

/// `09/12/2026` → tarih.
fn parse_slash_date(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '/');
    let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.trim().parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.trim().parse().ok()?, month, day.trim().parse().ok()?).ok()
}

/// Bülteni geçerli olduğu her güne yazar. Elle girilmiş kur olduğu gibi kalır; Merkez
/// Bankası'nın (ya da eskiden TCMB'nin) kuru yenilenir.
pub async fn store(db: &PgPool, bulletin: &Bulletin) -> Result<(), sqlx::Error> {
    let mut tx = db.begin().await?;
    let mut day = bulletin.valid_from;
    loop {
        for (currency, kind, rate) in &bulletin.rates {
            sqlx::query(
                "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
                 VALUES ($1, $2, $3, $4, $5)
                 ON CONFLICT (rate_date, currency, rate_kind) DO UPDATE
                    SET rate = EXCLUDED.rate, source = EXCLUDED.source, updated_at = now()
                  WHERE exchange_rates.source <> 'manual'",
            )
            .bind(day)
            .bind(currency.code())
            .bind(kind.as_str())
            .bind(rate)
            .bind(SOURCE)
            .execute(&mut *tx)
            .await?;
        }
        match day.next_day() {
            Some(next) if next <= bulletin.valid_to => day = next,
            _ => break,
        }
    }
    tx.commit().await
}

/// Kur dosyasını getiren işlem; testlerde yerine sahte bir kaynak konur.
pub trait Source {
    fn fetch(&self, date: Date) -> Result<String, String>;
}

/// KKTC Merkez Bankası'ndan `curl` ile. Pi'de `curl` kuruludur; sunucuya TLS kütüphanesi
/// eklemek gerekmez.
pub struct KktcMerkezBankasi;

impl Source for KktcMerkezBankasi {
    fn fetch(&self, date: Date) -> Result<String, String> {
        let url = format!(
            "https://www.kktcmerkezbankasi.org/tr/veriler/doviz_kurlari/kur_sorgulama/XML/{y:04}-{m:02}-{d:02}",
            y = date.year(),
            m = u8::from(date.month()),
            d = date.day()
        );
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
            return Err(format!("KKTC Merkez Bankası'na ulaşılamadı: {message}"));
        }
        String::from_utf8(output.stdout).map_err(|_| "kur dosyası UTF-8 değil".to_owned())
    }
}

/// Kurları çeker, kaydeder ve sonucu `job_runs`'a yazar. Başarısızlıkta tablo son kurla kalır.
///
/// Tarih verilirse yalnız o günün bülteni çekilir. Verilmezse bugünden yarına kadar çekilir
/// (yarının kuru bugün yayımlanır); son çekilen kurla bugün arasında boşluk varsa (Pi kapalı
/// kaldıysa) en çok [`MAX_GAP_DAYS`] gün geriden başlanır. Bülten birden çok güne geçerliyse
/// kapsadığı günler yeniden çekilmez.
pub async fn fetch_and_store(
    db: &PgPool,
    source: &impl Source,
    date: Option<Date>,
) -> Result<String, String> {
    let result = fetch_days(db, source, date).await;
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

async fn fetch_days(
    db: &PgPool,
    source: &impl Source,
    date: Option<Date>,
) -> Result<String, String> {
    let (mut day, today) = match date {
        Some(date) => (date, date),
        None => {
            let mut connection = db
                .acquire()
                .await
                .map_err(|error| format!("veritabanına bağlanılamadı: {error}"))?;
            let today = crate::payments::today(&mut connection)
                .await
                .map_err(|error| format!("bugünün tarihi okunamadı: {error}"))?;
            let last: Option<Date> = sqlx::query_scalar(
                "SELECT max(rate_date) FROM exchange_rates WHERE source = $1 AND rate_date <= $2",
            )
            .bind(SOURCE)
            .bind(today)
            .fetch_one(&mut *connection)
            .await
            .map_err(|error| format!("kur tablosu okunamadı: {error}"))?;
            let start = match last.and_then(Date::next_day) {
                Some(next) if next < today => next.max(today - Duration::days(MAX_GAP_DAYS)),
                _ => today,
            };
            (start, today)
        }
    };
    // Yarın: Merkez Bankası yarının kurunu bugün yayımlar. Tarih verildiyse yalnız o gün.
    let last_day = if date.is_some() {
        today
    } else {
        today.next_day().unwrap_or(today)
    };
    let mut stored: Option<(Date, Date)> = None;
    while day <= last_day {
        let text = source.fetch(day)?;
        let bulletin = match parse_bulletin(&text) {
            Ok(bulletin) => bulletin,
            // Yarının kuru henüz yayımlanmadıysa çekme yine başarılıdır.
            Err(BulletinError::NotPublished) if day > today && stored.is_some() => break,
            Err(BulletinError::NotPublished) => {
                return Err(format!(
                    "KKTC Merkez Bankası {} kurunu yayımlamamış.",
                    format::date(day)
                ));
            }
            Err(error) => return Err(error.to_string()),
        };
        store(db, &bulletin)
            .await
            .map_err(|error| format!("kurlar kaydedilemedi: {error}"))?;
        stored = Some(match stored {
            None => (bulletin.valid_from, bulletin.valid_to),
            Some((from, to)) => (from.min(bulletin.valid_from), to.max(bulletin.valid_to)),
        });
        // Bülten istenen günü kapsamıyorsa (eski bülten döndüyse) daha ileri gidilmez.
        if bulletin.valid_to < day {
            break;
        }
        match bulletin.valid_to.next_day() {
            Some(next) => day = next,
            None => break,
        }
    }
    let Some((from, to)) = stored else {
        return Err("kur çekilmedi".to_owned());
    };
    Ok(if from == to {
        format!("EUR ve USD kurları kaydedildi ({}).", format::date(from))
    } else {
        format!(
            "EUR ve USD kurları kaydedildi ({}–{}).",
            format::date(from),
            format::date(to)
        )
    })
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
                    "kktcmb" => RateSource::Kktcmb,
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
            "Kurlar KKTC Merkez Bankası'ndan alınamadı ({at}): {message}. {}",
            match latest {
                Some(date) => format!("Son kur ({}) kullanılıyor.", format::date(date)),
                None => "Kur elle girilebilir.".to_owned(),
            }
        )),
        (_, None) => Some(
            "Henüz kur yok. Kurlar her gün KKTC Merkez Bankası'ndan alınır; elle de girilebilir."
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

#[derive(Deserialize)]
struct CheckQuery {
    date: String,
    /// Belgenin para birimi; verilmezse TL.
    #[serde(default)]
    currency: Option<String>,
}

/// Belge tarihinin ön denetimi: form, kullanıcı tarihi seçince sorar. Kayıt sırasındaki
/// denetimlerin cümlelerini ve düğmelerini verir (dönem kilidi, eksik kur); hiçbir şey yazmaz.
/// Her belge rapor için EUR kurunu da ister; bu yüzden TL belgede de EUR kuruna bakılır.
async fn date_check(
    State(state): State<AppState>,
    Query(query): Query<CheckQuery>,
) -> Result<Json<DateCheck>, ApiError> {
    let mut errors = input::Errors::default();
    let date = date_param(&mut errors, "date", Some(&query.date));
    errors.finish()?;
    let Some(date) = date else {
        return Err(ApiError::field("date", "Tarih zorunlu."));
    };
    let currency = query
        .currency
        .as_deref()
        .and_then(|code| Currency::from_str(code).ok())
        .unwrap_or(Currency::Try);

    let mut warnings = Vec::new();
    if let Err(error) = crate::cash::check_period(&state.db, date).await {
        warnings.push(blocking(error)?);
    }
    let mut connection = state.db.acquire().await?;
    let mut needed = vec![Currency::Eur];
    if !matches!(currency, Currency::Try | Currency::Eur) {
        needed.push(currency);
    }
    for currency in needed {
        match rate_for_in(&mut connection, date, currency).await {
            Err(error) => warnings.push(blocking(error)?),
            Ok(rate) if rate.stale => warnings.push(DateWarning {
                text: format!(
                    "{currency} kuru {} tarihli; daha yeni kur yok. Belge bu kurla kaydedilir. \
                     Kuru \"Kurlar\" sayfasında denetleyin.",
                    format::date(rate.rate_date)
                ),
                blocks: false,
                actions: vec![dirhem_api_types::ProblemAction::new(
                    "Kurları aç",
                    "/kurlar",
                )],
            }),
            Ok(_) => {}
        }
    }
    Ok(Json(DateCheck { warnings }))
}

/// İş kuralı hatası ön uyarıya çevrilir; başka hata (veritabanı) olduğu gibi döner.
fn blocking(error: ApiError) -> Result<DateWarning, ApiError> {
    match error.conflict_message() {
        Some(text) => Ok(DateWarning {
            text: text.to_owned(),
            blocks: true,
            actions: error.actions().to_vec(),
        }),
        None => Err(error),
    }
}

/// Belge tarihine uygulanacak kur. Faz 2'de belge kaydı da bunu kullanır.
pub async fn rate_for(
    db: &PgPool,
    date: Date,
    currency: Currency,
) -> Result<RateForDate, ApiError> {
    rate_for_in(&mut *db.acquire().await?, date, currency).await
}

/// Eksik kurun yazılacağı yerin düğmesi: "Kurlar" sayfası o gün, o para birimi ve belgelerin
/// kullandığı kur türü seçili açılır. Yalnız kur girebilen görür; öteki kullanıcı cümleyi okur
/// ve yöneticisine sorar.
fn rate_action(date: Date, currency: Currency, kind: RateKind) -> dirhem_api_types::ProblemAction {
    dirhem_api_types::ProblemAction::new(
        "Kuru gir",
        format!(
            "/kurlar?tarih={date}&para={}&tur={}",
            currency.code(),
            kind.as_str()
        ),
    )
    .needs(Permission::RateEdit)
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
        ApiError::guided(
            format!(
                "{} tarihi için {currency} kuru yok. Kuru \"Kurlar\" sayfasında yazın.",
                format::date(latest_allowed)
            ),
            [rate_action(latest_allowed, currency, kind)],
        )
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
                    match source.as_str() {
                        "kktcmb" => ", KKTC Merkez Bankası",
                        "tcmb" => ", TCMB",
                        _ => "",
                    }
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

    fn date(day: u8, month: Month) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    #[test]
    fn reads_the_kktc_central_bank_bulletin() {
        let xml = include_str!("../tests/data/kktcmb-2026-12-09.xml");
        let bulletin = parse_bulletin(xml).unwrap();
        assert_eq!(bulletin.date, date(9, Month::December));
        assert_eq!(
            (bulletin.valid_from, bulletin.valid_to),
            (date(9, Month::December), date(9, Month::December))
        );
        assert_eq!(
            bulletin.rates,
            [
                (Currency::Eur, RateKind::Buying, dec!(55.315)),
                (Currency::Eur, RateKind::Selling, dec!(55.4147)),
                (Currency::Usd, RateKind::Buying, dec!(50.955)),
                (Currency::Usd, RateKind::Selling, dec!(51.0468)),
            ]
        );
    }

    #[test]
    fn a_friday_bulletin_covers_the_weekend() {
        let xml = include_str!("../tests/data/kktcmb-2026-12-07.xml");
        let bulletin = parse_bulletin(xml).unwrap();
        assert_eq!(bulletin.date, date(7, Month::December));
        assert_eq!(
            (bulletin.valid_from, bulletin.valid_to),
            (date(5, Month::December), date(7, Month::December))
        );
    }

    #[test]
    fn rates_are_divided_by_the_unit() {
        let xml = r#"<KKTCMB_Doviz_Kurlari><Kur_Tarihi>02/01/2026</Kur_Tarihi>
            <Gecerli_Tarih_Araligi>02/01/2026</Gecerli_Tarih_Araligi>
            <Resmi_Kurlar>
            <Resmi_Kur><Birim>1</Birim><Sembol>EUR</Sembol><Doviz_Alis>50.1</Doviz_Alis><Doviz_Satis>50.2</Doviz_Satis></Resmi_Kur>
            <Resmi_Kur><Birim>100</Birim><Sembol>USD</Sembol><Doviz_Alis>4210.12345</Doviz_Alis><Doviz_Satis>4220</Doviz_Satis></Resmi_Kur>
            </Resmi_Kurlar></KKTCMB_Doviz_Kurlari>"#;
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
    fn an_unpublished_day_is_told_apart_from_a_broken_bulletin() {
        assert!(matches!(
            parse_bulletin("Seçtiğiniz tarihe ait döviz kurları bulunamadı!"),
            Err(BulletinError::NotPublished)
        ));
        for xml in [
            "Geçersiz tarih!",
            "<html>bakım</html>",
            "<KKTCMB_Doviz_Kurlari><Kur_Tarihi>32/13/2026</Kur_Tarihi></KKTCMB_Doviz_Kurlari>",
            "<KKTCMB_Doviz_Kurlari><Kur_Tarihi>07/12/2026</Kur_Tarihi>\
             <Gecerli_Tarih_Araligi>07/12/2026 - 05/12/2026</Gecerli_Tarih_Araligi>\
             </KKTCMB_Doviz_Kurlari>",
            "<KKTCMB_Doviz_Kurlari><Kur_Tarihi>02/01/2026</Kur_Tarihi><Resmi_Kurlar>\
             <Resmi_Kur><Birim>1</Birim><Sembol>EUR</Sembol><Doviz_Alis></Doviz_Alis></Resmi_Kur>\
             </Resmi_Kurlar></KKTCMB_Doviz_Kurlari>",
            "değil xml",
        ] {
            let error = parse_bulletin(xml).unwrap_err();
            assert!(!matches!(error, BulletinError::NotPublished), "{xml}");
        }
    }
}
