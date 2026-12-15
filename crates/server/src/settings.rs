//! Firma ayarları (tek satırlık `company_settings` tablosu).

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CompanySettings, CurrentUser, DEFAULT_INVOICE_PREFIX, Permission, RateDateRule, RateKind,
    ReminderRules, Settings,
};
use sqlx::PgConnection;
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
    Option<String>,
    Option<String>,
    String,
    String,
    String,
    Vec<i32>,
    i32,
    Option<Date>,
    bool,
);

/// Ayarlar; hiç kaydedilmediyse varsayılanlar (veritabanındaki varsayılanlarla aynı).
pub async fn load(db: &sqlx::PgPool) -> Result<Settings, ApiError> {
    load_in(&mut *db.acquire().await?).await
}

/// `load`, verilen bağlantıda. İşlem (transaction) açıkken kullanılır: havuzdan ikinci bir
/// bağlantı istemez.
pub async fn load_in(connection: &mut sqlx::PgConnection) -> Result<Settings, ApiError> {
    let row: Option<Row> = sqlx::query_as(
        "SELECT legal_name, short_name, tax_office, tax_no, address, phone, email, invoice_prefix,
                rate_kind, rate_date_rule, expiry_warn_days, invoice_max_lines, period_lock_date,
                import_vat_deductible
           FROM company_settings",
    )
    .fetch_optional(&mut *connection)
    .await?;
    // Dirhem'deki ilk kayıt (ters kayıtlar sayılmaz); logo; bu yıl numara alan fatura (önek
    // yıl içinde değişmez).
    #[allow(clippy::type_complexity)]
    let (books_start, has_logo, invoice_prefix_locked, e_invoice): (
        Option<Date>,
        bool,
        bool,
        bool,
    ) = sqlx::query_as(
        "SELECT (SELECT min(entry_date) FROM journal_entries WHERE reverses_id IS NULL),
                    EXISTS (SELECT 1 FROM company_logo),
                    EXISTS (SELECT 1 FROM sales_invoices
                             WHERE invoice_no IS NOT NULL
                               AND invoice_date >= date_trunc('year',
                                       now() AT TIME ZONE coalesce(
                                           (SELECT timezone FROM company_settings),
                                           'Europe/Nicosia'))::date),
                    EXISTS (SELECT 1 FROM e_invoice_accounts WHERE enabled)",
    )
    .fetch_one(&mut *connection)
    .await?;
    let Some((
        legal_name,
        short_name,
        tax_office,
        tax_no,
        address,
        phone,
        email,
        invoice_prefix,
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
                short_name: None,
                tax_office: None,
                tax_no: None,
                address: None,
                phone: None,
                email: None,
                invoice_prefix: DEFAULT_INVOICE_PREFIX.to_owned(),
                rate_kind: RateKind::Buying,
                rate_date_rule: RateDateRule::SameDay,
                expiry_warn_days: vec![180, 90],
                invoice_max_lines: 15,
                import_vat_deductible: true,
                reminders: ReminderRules::default(),
            },
            period_lock_date: None,
            books_start,
            invoice_prefix_locked,
            has_logo,
            e_invoice,
        });
    };
    let corrupt = |what: &str| ApiError::internal(format!("firma ayarları: geçersiz {what}"));
    Ok(Settings {
        configured: true,
        fields: CompanySettings {
            legal_name,
            short_name,
            tax_office,
            tax_no,
            address,
            phone,
            email,
            invoice_prefix,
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
            reminders: reminders::rules(&mut *connection).await?,
        },
        period_lock_date,
        books_start,
        invoice_prefix_locked,
        has_logo,
        e_invoice,
    })
}

/// Satış faturası numarasının öneki (ayar yoksa varsayılan).
pub async fn invoice_prefix(connection: &mut PgConnection) -> Result<String, ApiError> {
    let prefix: Option<String> = sqlx::query_scalar("SELECT invoice_prefix FROM company_settings")
        .fetch_optional(connection)
        .await?;
    Ok(prefix.unwrap_or_else(|| DEFAULT_INVOICE_PREFIX.to_owned()))
}

/// Baskı başlığındaki firma: unvan, adres, vergi dairesi ve numarası, telefon ve e-posta.
pub fn print_header(company: &CompanySettings) -> dirhem_print::Header {
    let join = |parts: [Option<&String>; 2]| {
        parts
            .into_iter()
            .flatten()
            .map(String::as_str)
            .collect::<Vec<_>>()
            .join(" · ")
    };
    dirhem_print::Header {
        name: company.legal_name.clone(),
        address: company.address.clone().unwrap_or_default(),
        tax: join([company.tax_office.as_ref(), company.tax_no.as_ref()]),
        phone: join([company.phone.as_ref(), company.email.as_ref()]),
    }
}

/// Önek: 1–6 karakter, büyük harf (A–Z) ya da rakam. Türkçe harf numarada sorun çıkarır.
pub fn is_valid_invoice_prefix(prefix: &str) -> bool {
    (1..=6).contains(&prefix.len())
        && prefix
            .chars()
            .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit())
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
    input.invoice_prefix = input.invoice_prefix.trim().to_ascii_uppercase();
    for field in [
        &mut input.short_name,
        &mut input.tax_office,
        &mut input.tax_no,
        &mut input.address,
        &mut input.phone,
        &mut input.email,
    ] {
        *field = input::optional(field.take());
    }
    // Eşikler büyükten küçüğe ve tekrarsız saklanır.
    input.expiry_warn_days.sort_unstable_by(|a, b| b.cmp(a));
    input.expiry_warn_days.dedup();

    let old = load(&state.db).await?;
    let mut errors = input::Errors::default();
    errors.required("legal_name", &input.legal_name, "Unvan", 200);
    errors.max_len_opt("short_name", input.short_name.as_ref(), "Kısa ad", 40);
    errors.max_len_opt("email", input.email.as_ref(), "E-posta", 200);
    if input
        .email
        .as_ref()
        .is_some_and(|email| !looks_like_email(email))
    {
        errors.add("email", "E-posta adresini ad@firma.com biçiminde yazın.");
    }
    if !is_valid_invoice_prefix(&input.invoice_prefix) {
        errors.add(
            "invoice_prefix",
            "Önek 1–6 karakter olmalı: büyük harf (A–Z) ya da rakam.",
        );
    } else if old.invoice_prefix_locked && input.invoice_prefix != old.fields.invoice_prefix {
        errors.add(
            "invoice_prefix",
            "Bu yıl fatura kesildi: önek yıl içinde değişmez.",
        );
    }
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

    let mut tx = state.db.begin().await?;
    let days: Vec<i32> = input
        .expiry_warn_days
        .iter()
        .map(|&days| days as i32)
        .collect();
    sqlx::query(
        "INSERT INTO company_settings (id, legal_name, tax_office, tax_no, address, phone,
                                       rate_kind, rate_date_rule, expiry_warn_days, invoice_max_lines,
                                       import_vat_deductible, short_name, email, invoice_prefix)
         VALUES (true, $1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         ON CONFLICT (id) DO UPDATE
            SET legal_name = $1, tax_office = $2, tax_no = $3, address = $4, phone = $5,
                rate_kind = $6, rate_date_rule = $7, expiry_warn_days = $8, invoice_max_lines = $9,
                import_vat_deductible = $10, short_name = $11, email = $12, invoice_prefix = $13",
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
    .bind(&input.short_name)
    .bind(&input.email)
    .bind(&input.invoice_prefix)
    .execute(&mut *tx)
    .await?;
    // Yeni önek bu yılın ve sonraki yılların serisine yazılır. Bu yıl kesilmiş fatura yoktur
    // (yukarıdaki denetim): numaraların sırası bozulmaz.
    if input.invoice_prefix != old.fields.invoice_prefix {
        let year = crate::payments::today(&mut tx).await?.year();
        sqlx::query(
            "UPDATE document_series SET prefix = $1
              WHERE doc_type = 'sales_invoice' AND year >= $2",
        )
        .bind(&input.invoice_prefix)
        .bind(year)
        .execute(&mut *tx)
        .await?;
    }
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

/// Kaba bir denetim: bir "@", önünde ve arkasında metin, alan adında nokta, boşluk yok.
fn looks_like_email(email: &str) -> bool {
    let Some((name, domain)) = email.split_once('@') else {
        return false;
    };
    !name.is_empty()
        && domain.contains('.')
        && !domain.starts_with('.')
        && !domain.ends_with('.')
        && !email.contains(char::is_whitespace)
        && !domain.contains('@')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invoice_prefixes() {
        for prefix in ["KM", "A", "FT2026", "X1"] {
            assert!(is_valid_invoice_prefix(prefix), "{prefix}");
        }
        for prefix in ["", "km", "ŞK", "A-B", "ABCDEFG", "A B"] {
            assert!(!is_valid_invoice_prefix(prefix), "{prefix}");
        }
    }

    #[test]
    fn email_addresses() {
        for email in ["ofis@firma.com", "a.b@c.com.tr"] {
            assert!(looks_like_email(email), "{email}");
        }
        for email in [
            "ofis",
            "@firma.com",
            "ofis@firma",
            "ofis@.com",
            "a b@c.com",
            "a@b@c.com",
        ] {
            assert!(!looks_like_email(email), "{email}");
        }
    }
}
