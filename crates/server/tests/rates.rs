//! Kur tablosu testleri: çekme, elle düzeltme, belge tarihine göre kur seçimi.

use crate::common;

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
use time::{Date, Month};

const BULLETIN: &str = include_str!("data/tcmb-2026-11-24.xml");

/// Verilen cevabı döndüren sahte kaynak.
struct Fake(Result<String, String>);

impl Source for Fake {
    fn fetch(&self, _date: Option<Date>) -> Result<String, String> {
        self.0.clone()
    }
}

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

/// 24.11.2026 bülteninin tarihini değiştirir.
fn bulletin_for(date: &str) -> String {
    BULLETIN.replace("Tarih=\"24.11.2026\"", &format!("Tarih=\"{date}\""))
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

#[sqlx::test(migrations = "../../migrations")]
async fn a_fetch_stores_the_bulletin_and_a_repeat_changes_nothing(db: PgPool) {
    let message = rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), None)
        .await
        .unwrap();
    assert_eq!(
        message,
        "EUR ve USD kurları kaydedildi (24.11.2026 bülteni)."
    );
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), None)
        .await
        .unwrap();

    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let rows: Vec<ExchangeRateRow> = client
        .get("/api/v1/rates?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    assert_eq!(rows.len(), 4);
    assert_eq!(rows[0].date, day(24));
    assert_eq!(
        (rows[0].currency, rows[0].kind, rows[0].rate, rows[0].source),
        (
            Currency::Eur,
            RateKind::Buying,
            dec!(55.219),
            RateSource::Tcmb
        )
    );
    let runs: i64 = sqlx::query_scalar("SELECT count(*) FROM job_runs WHERE ok")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(runs, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn when_the_source_is_down_the_last_rate_stays_and_a_warning_shows(db: PgPool) {
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), None)
        .await
        .unwrap();
    let error = rates::fetch_and_store(
        &db,
        &Fake(Err("TCMB'ye ulaşılamadı: zaman aşımı".to_owned())),
        None,
    )
    .await
    .unwrap_err();
    assert!(error.contains("zaman aşımı"));
    // Bozuk cevap da kur yazmaz.
    rates::fetch_and_store(&db, &Fake(Ok("<html>bakım</html>".to_owned())), None)
        .await
        .unwrap_err();

    let client = Client::signed_in(&db, "calisan", "Çalışan").await;
    let status: RatesStatus = client.get("/api/v1/rates/status").await.json();
    assert_eq!(status.latest_date, Some(day(24)));
    assert_eq!(status.last_run_ok, Some(false));
    let warning = status.warning.expect("uyarı olmalı");
    assert!(warning.contains("alınamadı"), "{warning}");
    assert!(
        warning.contains("Son kur (24.11.2026) kullanılıyor"),
        "{warning}"
    );
    // Belge yine son kurla kesilebilir.
    assert_eq!(
        rate_for(&client, "2026-11-25", "EUR").await.rate,
        dec!(55.219)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_manual_correction_wins_over_the_next_fetch(db: PgPool) {
    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), None)
        .await
        .unwrap();
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let reply = admin
        .put(
            "/api/v1/rates/2026-11-24/EUR/buying",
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
            "/api/v1/rates/2026-11-24/EUR/buying",
            &ManualRate { rate: dec!(55.250) },
        )
        .await;

    rates::fetch_and_store(&db, &Fake(Ok(BULLETIN.to_owned())), None)
        .await
        .unwrap();
    assert_eq!(
        rate_for(&admin, "2026-11-24", "EUR").await.rate,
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
        ["Kur düzeltildi: 24.11.2026 EUR döviz alış 55,250000 (önceki: 55,219000, TCMB)"]
    );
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
    // Cuma 20.11 ve pazartesi 23.11 bültenleri.
    for date in ["20.11.2026", "23.11.2026"] {
        rates::fetch_and_store(&db, &Fake(Ok(bulletin_for(date))), None)
            .await
            .unwrap();
    }
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    admin
        .put(
            "/api/v1/rates/2026-11-23/EUR/buying",
            &ManualRate { rate: dec!(56) },
        )
        .await;

    // Varsayılan: belge günü, döviz alış. Hafta sonu faturası cuma kurunu alır.
    let saturday = rate_for(&admin, "2026-11-21", "EUR").await;
    assert_eq!((saturday.rate_date, saturday.stale), (day(20), false));
    assert_eq!(rate_for(&admin, "2026-11-23", "EUR").await.rate, dec!(56));
    // TL belgede kur 1'dir.
    let lira = rate_for(&admin, "2026-11-23", "TRY").await;
    assert_eq!((lira.rate, lira.rate_date), (dec!(1), day(23)));

    // Önceki iş günü kuralı ve döviz satış: pazartesi faturası cuma kurunu alır.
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
    let monday = rate_for(&admin, "2026-11-23", "EUR").await;
    assert_eq!(
        (monday.rate_date, monday.kind, monday.rate),
        (day(20), RateKind::Selling, dec!(55.3185))
    );
    // Kur çok eskiyse yine verilir ama eski olduğu söylenir.
    assert!(rate_for(&admin, "2026-12-10", "USD").await.stale);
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
