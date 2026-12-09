//! Firma ayarları API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{CompanySettings, RateDateRule, RateKind, ReminderRules, Settings};
use sqlx::PgPool;

fn company() -> CompanySettings {
    CompanySettings {
        legal_name: " Örnek Laboratuvar Ltd. ".to_owned(),
        tax_office: Some("Lefkoşa".to_owned()),
        tax_no: Some("MŞ 12345".to_owned()),
        address: Some("Lefkoşa, KKTC".to_owned()),
        phone: Some(" ".to_owned()),
        short_name: None,
        email: None,
        invoice_prefix: "KM".to_owned(),
        rate_kind: RateKind::Selling,
        rate_date_rule: RateDateRule::PreviousBusinessDay,
        expiry_warn_days: vec![90, 180, 90],
        invoice_max_lines: 15,
        import_vat_deductible: true,
        reminders: ReminderRules::default(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn defaults_until_saved_then_the_saved_values(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let initial: Settings = admin.get("/api/v1/settings").await.json();
    assert!(!initial.configured);
    assert_eq!(initial.fields.rate_kind, RateKind::Buying);
    assert_eq!(initial.fields.rate_date_rule, RateDateRule::SameDay);
    assert_eq!(initial.fields.expiry_warn_days, [180, 90]);

    let reply = admin.put("/api/v1/settings", &company()).await;
    assert_eq!(reply.status, StatusCode::OK);
    let saved: Settings = reply.json();
    assert!(saved.configured);
    assert_eq!(saved.fields.legal_name, "Örnek Laboratuvar Ltd.");
    assert_eq!(saved.fields.phone, None);
    assert_eq!(saved.fields.expiry_warn_days, [180, 90]);
    assert_eq!(
        saved.fields.rate_date_rule,
        RateDateRule::PreviousBusinessDay
    );

    // Çalışan okur ama değiştiremez.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let read: Settings = employee.get("/api/v1/settings").await.json();
    assert_eq!(read, saved);
    assert_eq!(
        employee.put("/api/v1/settings", &company()).await.status,
        StatusCode::FORBIDDEN
    );

    let mut changed = company();
    changed.invoice_max_lines = 12;
    admin.put("/api/v1/settings", &changed).await;
    admin.put("/api/v1/settings", &changed).await;
    let summaries: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_log WHERE entity_type = 'settings' ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        summaries,
        [
            "Firma ayarları eklendi: Örnek Laboratuvar Ltd.",
            "Firma ayarları değiştirildi: Örnek Laboratuvar Ltd."
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn settings_input_is_checked(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = company();
    input.legal_name = String::new();
    input.expiry_warn_days = vec![0];
    input.invoice_max_lines = 0;
    let problem = admin.put("/api/v1/settings", &input).await.problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(
        fields,
        ["legal_name", "expiry_warn_days", "invoice_max_lines"]
    );
    input = company();
    input.expiry_warn_days = vec![];
    let problem = admin.put("/api/v1/settings", &input).await.problem();
    assert_eq!(problem.errors[0].field, "expiry_warn_days");
}
