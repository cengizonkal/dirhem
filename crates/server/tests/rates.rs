//! Kur tablosu testleri: çekme, elle düzeltme, belge tarihine göre kur seçimi.

use crate::common;

use std::sync::Mutex;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CompanySettings, ExchangeRateRow, ManualRate, RateDateRule, RateForDate, RateKind, RateSource,
    RatesStatus,
};
use dirhem_domain::Currency;
use dirhem_server::rates::{self, Source};
use rust_decimal::dec;
use sqlx::PgPool;
use time::{Date, Duration, Month};

/// KKTC Merkez Bankası'nın 09.12.2026 (çarşamba) bülteni.
const BULLETIN: &str = include_str!("data/kktcmb-2026-12-09.xml");
/// 07.12.2026 bülteni: cuma yayımlandı, 05.12–07.12 için geçerli.
const WEEKEND: &str = include_str!("data/kktcmb-2026-12-07.xml");
/// Yayımlanmamış gün için Merkez Bankası'nın cevabı.
const NOT_PUBLISHED: &str = "Seçtiğiniz tarihe ait döviz kurları bulunamadı!";

/// Hangi gün istenirse istensin aynı cevabı döndüren sahte kaynak.
struct Fake(Result<String, String>);

impl Source for Fake {
    fn fetch(&self, _date: Date) -> Result<String, String> {
        self.0.clone()
    }
}

/// Her güne o günün tek günlük bültenini döndüren sahte kaynak; `published` gününden sonrası
/// yayımlanmamıştır. İstenen günleri sırayla kaydeder.
struct Daily {
    published: Date,
    asked: Mutex<Vec<Date>>,
}

impl Daily {
    fn until(published: Date) -> Self {
        Daily {
            published,
            asked: Mutex::new(Vec::new()),
        }
    }

    fn asked(&self) -> Vec<Date> {
        self.asked.lock().unwrap().clone()
    }
}

impl Source for Daily {
    fn fetch(&self, date: Date) -> Result<String, String> {
        self.asked.lock().unwrap().push(date);
        Ok(if date > self.published {
            NOT_PUBLISHED.to_owned()
        } else {
            bulletin_for(date)
        })
    }
}

fn december(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::December, day).unwrap()
}

/// 09.12.2026 bülteni, yalnız verilen gün için geçerli.
fn bulletin_for(date: Date) -> String {
    let text = format!(
        "{:02}/{:02}/{}",
        date.day(),
        u8::from(date.month()),
        date.year()
    );
    BULLETIN.replace("09/12/2026", &text)
}

/// Firmanın saat dilimine göre bugün (sunucunun kullandığıyla aynı).
async fn today(db: &PgPool) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn rate_for(client: &Client, date: &str, currency: &str) -> RateForDate {
    let reply = client
        .get(&format!(
            "/api/v1/rates/for?date={date}&currency={currency}"
        ))
        .await;
    assert_eq!(reply.status, StatusCode::OK, "{date} {currency}");
    reply.json()
}

async fn stored_days(db: &PgPool) -> Vec<Date> {
    sqlx::query_scalar(
        "SELECT DISTINCT rate_date FROM exchange_rates WHERE source = 'kktcmb' ORDER BY 1",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_fetch_stores_the_bulletin_and_a_repeat_changes_nothing(db: PgPool) {
    let message = rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();
    assert_eq!(message, "EUR ve USD kurları kaydedildi (09.12.2026).");
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();

    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let rows: Vec<ExchangeRateRow> = client
        .get("/api/v1/rates?from=2026-12-01&to=2026-12-31")
        .await
        .json();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].date, december(9));
    assert_eq!(
        (rows[0].currency, rows[0].kind, rows[0].rate, rows[0].source),
        (
            Currency::Eur,
            RateKind::Buying,
            dec!(55.315),
            RateSource::Kktcmb
        )
    );
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM job_runs WHERE ok")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(runs, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_weekend_bulletin_is_stored_for_every_day_it_covers(db: PgPool) {
    // Pazar istenir; cuma yayımlanan bülten cumartesi, pazar ve pazartesi için geçerlidir.
    let message = rates::fetch_and_store(&db, &Fake(Ok(WEEKEND.to_owned())), Some(december(6)))
        .await
        .unwrap();
    assert_eq!(
        message,
        "EUR ve USD kurları kaydedildi (05.12.2026–07.12.2026)."
    );
    assert_eq!(
        stored_days(&db).await,
        [december(5), december(6), december(7)]
    );
    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    for day in ["2026-12-05", "2026-12-06", "2026-12-07"] {
        let rate = rate_for(&client, day, "EUR").await;
        assert_eq!(rate.rate, dec!(54.8849), "{day}");
        assert_eq!(rate.rate_date.to_string(), day);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_daily_run_fetches_today_and_tomorrow_and_fills_a_gap(db: PgPool) {
    let today = today(&db).await;
    let tomorrow = today + Duration::days(1);

    // Yarının kuru yayımlandı: bugün ve yarın yazılır.
    let source = Daily::until(tomorrow);
    rates::fetch_and_store(&db, &source, None).await.unwrap();
    assert_eq!(source.asked(), [today, tomorrow]);
    assert_eq!(stored_days(&db).await, [today, tomorrow]);

    // Yarının kuru henüz yayımlanmadı: çekme yine başarılıdır.
    sqlx::query("DELETE FROM exchange_rates")
        .execute(&db)
        .await
        .unwrap();
    let source = Daily::until(today);
    rates::fetch_and_store(&db, &source, None).await.unwrap();
    assert_eq!(stored_days(&db).await, [today]);

    // Pi üç gün kapalı kaldı: son kurdan sonraki günler de çekilir.
    sqlx::query("DELETE FROM exchange_rates WHERE rate_date > $1")
        .bind(today - Duration::days(4))
        .execute(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ($1, 'EUR', 'buying', 50, 'kktcmb')",
    )
    .bind(today - Duration::days(4))
    .execute(&db)
    .await
    .unwrap();
    let source = Daily::until(today);
    rates::fetch_and_store(&db, &source, None).await.unwrap();
    assert_eq!(
        source.asked(),
        (0..5)
            .map(|n| today - Duration::days(3) + Duration::days(n))
            .collect::<Vec<_>>()
    );

    // Bugünün kuru yoksa çekme başarısızdır.
    let error = rates::fetch_and_store(&db, &Fake(Ok(NOT_PUBLISHED.to_owned())), None)
        .await
        .unwrap_err();
    assert!(error.contains("yayımlamamış"), "{error}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn when_the_source_is_down_the_last_rate_stays_and_a_warning_shows(db: PgPool) {
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();
    let error = rates::fetch_and_store(
        &db,
        &Fake(Err(
            "KKTC Merkez Bankası'na ulaşılamadı: zaman aşımı".to_owned()
        )),
        Some(december(10)),
    )
    .await
    .unwrap_err();
    assert!(error.contains("zaman aşımı"));
    // Bozuk cevap da kur yazmaz.
    rates::fetch_and_store(
        &db,
        &Fake(Ok("<html>bakım</html>".to_owned())),
        Some(december(10)),
    )
    .await
    .unwrap_err();

    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let status: RatesStatus = client.get("/api/v1/rates/status").await.json();
    assert_eq!(status.latest_date, Some(december(9)));
    assert_eq!(status.last_run_ok, Some(false));
    let warning = status.warning.expect("uyarı olmalı");
    assert!(
        warning.contains("KKTC Merkez Bankası'ndan alınamadı"),
        "{warning}"
    );
    assert!(
        warning.contains("Son kur (09.12.2026) kullanılıyor"),
        "{warning}"
    );
    // Belge yine son kurla kesilebilir.
    assert_eq!(
        rate_for(&client, "2026-12-10", "EUR").await.rate,
        dec!(55.315)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_manual_correction_wins_over_the_next_fetch(db: PgPool) {
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let reply = admin
        .put(
            "/api/v1/rates/2026-12-09/EUR/buying",
            &ManualRate { rate: dec!(55.25) },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let row: ExchangeRateRow = reply.json();
    assert_eq!(row.source, RateSource::Manual);
    assert_eq!(row.entered_by.as_deref(), Some("ali"));
    // Aynı düzeltmenin tekrarı iz bırakmaz.
    admin
        .put(
            "/api/v1/rates/2026-12-09/EUR/buying",
            &ManualRate { rate: dec!(55.250) },
        )
        .await;

    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();
    assert_eq!(
        rate_for(&admin, "2026-12-09", "EUR").await.rate,
        dec!(55.25)
    );

    let summaries: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_log WHERE entity_type = 'exchange_rate' ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        summaries,
        [
            "Kur düzeltildi: 09.12.2026 EUR döviz alış 55,250000 (önceki: 55,315000, KKTC Merkez \
             Bankası)"
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_old_tcmb_rate_is_replaced_by_the_central_bank_rate(db: PgPool) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-12-09', 'EUR', 'buying', 51.5, 'tcmb')",
    )
    .execute(&db)
    .await
    .unwrap();
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), Some(december(9)))
        .await
        .unwrap();
    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let rows: Vec<ExchangeRateRow> = client
        .get("/api/v1/rates?from=2026-12-09&to=2026-12-09")
        .await
        .json();
    let euro = rows
        .iter()
        .find(|r| r.currency == Currency::Eur && r.kind == RateKind::Buying)
        .unwrap();
    assert_eq!((euro.rate, euro.source), (dec!(55.315), RateSource::Kktcmb));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_rate_editors_enter_rates_and_input_is_checked(db: PgPool) {
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee
            .put(
                "/api/v1/rates/2026-11-24/EUR/buying",
                &ManualRate { rate: dec!(50) }
            )
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let problem = admin
        .put(
            "/api/v1/rates/2026-02-31/TRY/middle",
            &ManualRate { rate: dec!(0) },
        )
        .await
        .problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["date", "currency", "kind", "rate"]);
    let problem = admin
        .put(
            "/api/v1/rates/2026-11-24/USD/selling",
            &ManualRate {
                rate: dec!(42.1234567),
            },
        )
        .await
        .problem();
    assert_eq!(problem.errors[0].field, "rate");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_document_date_picks_the_rate_by_the_company_rule(db: PgPool) {
    // Hafta sonu bülteni (05.12–07.12) ve salı 08.12 bülteni.
    rates::fetch_and_store(&db, &Fake(Ok(WEEKEND.to_owned())), Some(december(7)))
        .await
        .unwrap();
    rates::fetch_and_store(&db, &Fake(Ok(bulletin_for(december(8)))), Some(december(8)))
        .await
        .unwrap();
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    admin
        .put(
            "/api/v1/rates/2026-12-08/EUR/buying",
            &ManualRate { rate: dec!(56) },
        )
        .await;

    // Varsayılan: belge günü, döviz alış. Cumartesi faturası cumartesi geçerli olan kuru alır.
    let saturday = rate_for(&admin, "2026-12-05", "EUR").await;
    assert_eq!(
        (saturday.rate_date, saturday.rate, saturday.stale),
        (december(5), dec!(54.8849), false)
    );
    assert_eq!(rate_for(&admin, "2026-12-08", "EUR").await.rate, dec!(56));
    // TL belgede kur 1'dir.
    let lira = rate_for(&admin, "2026-12-08", "TRY").await;
    assert_eq!((lira.rate, lira.rate_date), (dec!(1), december(8)));

    // Önceki gün kuralı ve döviz satış: salı faturası pazartesi kurunu alır.
    admin
        .put(
            "/api/v1/settings",
            &CompanySettings {
                legal_name: "Firma".to_owned(),
                tax_office: None,
                tax_no: None,
                address: None,
                phone: None,
                short_name: None,
                email: None,
                invoice_prefix: "KM".to_owned(),
                rate_kind: RateKind::Selling,
                rate_date_rule: RateDateRule::PreviousBusinessDay,
                expiry_warn_days: vec![180, 90],
                invoice_max_lines: 15,
                import_vat_deductible: true,
                reminders: Default::default(),
            },
        )
        .await;
    let tuesday = rate_for(&admin, "2026-12-08", "EUR").await;
    assert_eq!(
        (tuesday.rate_date, tuesday.kind, tuesday.rate),
        (december(7), RateKind::Selling, dec!(54.9838))
    );
    // Kur çok eskiyse yine verilir ama eski olduğu söylenir.
    assert!(rate_for(&admin, "2026-12-20", "USD").await.stale);
    // Hiç kur yoksa açık bir hata.
    let reply = admin
        .get("/api/v1/rates/for?date=2026-11-01&currency=EUR")
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_empty_table_asks_for_a_rate(db: PgPool) {
    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let status: RatesStatus = client.get("/api/v1/rates/status").await.json();
    assert_eq!(status.latest_date, None);
    assert!(status.warning.unwrap().starts_with("Henüz kur yok"));
}
