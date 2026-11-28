//! Firma ayarları (tek satırlık `company_settings` tablosu).

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CompanySettings, CurrentUser, Permission, RateDateRule, RateKind, ReminderRules, Settings,
};
use time::Date;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, reminders};

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/v1/settings", get(read).put(save))
}

type Row = (
    String,
    Option<String>,
    Option<String>,
    Option<String>,
    Option<String>,
    String,
    String,
    Vec<i32>,
    i32,
    Option<Date>,
    bool,
);

/// Ayarlar; hiç kaydedilmediyse varsayılanlar (veritabanındaki varsayılanlarla aynı).
pub async fn load(db: &sqlx::PgPool) -> Result<Settings, ApiError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT legal_name, tax_office, tax_no, address, phone, rate_kind, rate_date_rule,
                expiry_warn_days, invoice_max_lines, period_lock_date, import_vat_deductible
           FROM company_settings",
    )
    .fetch_optional(db)
    .await?;
    // Dirhem'deki ilk kayıt (ters kayıtlar sayılmaz).
    let books_start: Option<Date> =
        sqlx::query_scalar("SELECT min(entry_date) FROM journal_entries WHERE reverses_id IS NULL")
            .fetch_one(db)
            .await?;
    let Some((
        legal_name,
        tax_office,
        tax_no,
        address,
        phone,
        rate_kind,
        rate_date_rule,
        expiry_warn_days,
        invoice_max_lines,
        period_lock_date,
        import_vat_deductible,
    )) = row
    else {
        return Ok(Settings {
            configured: false,
            fields: CompanySettings {
                legal_name: String::new(),
                tax_office: None,
                tax_no: None,
                address: None,
                phone: None,
                rate_kind: RateKind::Buying,
                rate_date_rule: RateDateRule::SameDay,
                expiry_warn_days: vec![180, 90],
                invoice_max_lines: 15,
                import_vat_deductible: true,
                reminders: ReminderRules::default(),
            },
            period_lock_date: None,
            books_start,
        });
    };
    let corrupt = |what: &str| ApiError::internal(format!("firma ayarları: geçersiz {what}"));
    Ok(Settings {
        configured: true,
        fields: CompanySettings {
            legal_name,
            tax_office,
            tax_no,
            address,
            phone,
            rate_kind: RateKind::from_db(&rate_kind).ok_or_else(|| corrupt("kur türü"))?,
            rate_date_rule: RateDateRule::from_db(&rate_date_rule)
                .ok_or_else(|| corrupt("kur günü kuralı"))?,
            expiry_warn_days: expiry_warn_days
                .into_iter()
                .map(u32::try_from)
                .collect::<Result<_, _>>()
                .map_err(|_| corrupt("SKT eşiği"))?,
            invoice_max_lines: u32::try_from(invoice_max_lines)
                .map_err(|_| corrupt("kalem sınırı"))?,
            import_vat_deductible,
            reminders: reminders::rules(&mut *db.acquire().await?).await?,
        },
        period_lock_date,
        books_start,
    })
}

async fn read(State(state): State<AppState>) -> Result<Json<Settings>, ApiError> {
    load(&state.db).await.map(Json)
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<CompanySettings>,
) -> Result<Json<Settings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut input = input;
    input.legal_name = input.legal_name.trim().to_owned();
    for field in [
        &mut input.tax_office,
        &mut input.tax_no,
        &mut input.address,
        &mut input.phone,
    ] {
        *field = input::optional(field.take());
    }
    // Eşikler büyükten küçüğe ve tekrarsız saklanır.
    input.expiry_warn_days.sort_unstable_by(|a, b| b.cmp(a));
    input.expiry_warn_days.dedup();

    let mut errors = input::Errors::default();
    errors.required("legal_name", &input.legal_name, "Unvan", 200);
    errors.max_len_opt(
        "tax_office",
        input.tax_office.as_ref(),
        "Vergi dairesi",
        100,
    );
    errors.max_len_opt("tax_no", input.tax_no.as_ref(), "Vergi numarası", 20);
    errors.max_len_opt("address", input.address.as_ref(), "Adres", 500);
    errors.max_len_opt("phone", input.phone.as_ref(), "Telefon", 50);
    if input.expiry_warn_days.is_empty() || input.expiry_warn_days.len() > 3 {
        errors.add(
            "expiry_warn_days",
            "Bir ile üç arasında SKT uyarı eşiği girin.",
        );
    } else if input
        .expiry_warn_days
        .iter()
        .any(|days| !(1..=3650).contains(days))
    {
        errors.add(
            "expiry_warn_days",
            "SKT uyarı eşiği 1 ile 3650 gün arasında olmalı.",
        );
    }
    if !(1..=100).contains(&input.invoice_max_lines) {
        errors.add(
            "invoice_max_lines",
            "Kalem sınırı 1 ile 100 arasında olmalı.",
        );
    }
    reminders::check_rules(&mut errors, &input.reminders);
    errors.finish()?;

    let old = load(&state.db).await?;
    let mut tx = state.db.begin().await?;
    let days: Vec<i32> = input
        .expiry_warn_days
        .iter()
        .map(|&days| days as i32)
        .collect();
    sqlx::query(
        "INSERT INTO company_settings (id, legal_name, tax_office, tax_no, address, phone,
                                       rate_kind, rate_date_rule, expiry_warn_days, invoice_max_lines,
                                       import_vat_deductible)
         VALUES (true, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
         ON CONFLICT (id) DO UPDATE
            SET legal_name = $1, tax_office = $2, tax_no = $3, address = $4, phone = $5,
                rate_kind = $6, rate_date_rule = $7, expiry_warn_days = $8, invoice_max_lines = $9,
                import_vat_deductible = $10",
    )
    .bind(&input.legal_name)
    .bind(&input.tax_office)
    .bind(&input.tax_no)
    .bind(&input.address)
    .bind(&input.phone)
    .bind(input.rate_kind.as_str())
    .bind(input.rate_date_rule.as_str())
    .bind(&days)
    .bind(input.invoice_max_lines as i32)
    .bind(input.import_vat_deductible)
    .execute(&mut *tx)
    .await?;
    reminders::save_rules(&mut tx, &input.reminders).await?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "settings",
            entity_id: None,
            noun: "Firma ayarları",
            label: &input.legal_name,
        },
        old.configured.then_some(&old.fields),
        &input,
    )
    .await?;
    tx.commit().await?;
    load(&state.db).await.map(Json)
}
