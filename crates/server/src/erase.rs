//! "Ayarlar → Verileri sil": kurulumdaki bütün kayıtları siler. Kullanıcılar, roller, firma
//! ayarları ve tanımlar kalır; kurulum ilk günkü gibi boşalır ve aktarım dosyası yeniden
//! yüklenebilir (`transfer`).
//!
//! Silmeden hemen önce veritabanının yedeği alınır ve belge ekleri dizininin altına,
//! [`BACKUP_SUBDIR`] içine yazılır (servis yalnızca o dizine yazabilir; gece yedeği bu dizini de
//! arşivler). Yedek alınamazsa hiçbir şey silinmez. Silme tek transaction'dır: yarım kalmaz.
//! Transaction yedekten önce başlar ve silinecek tablolara yazmayı durdurur: yedek silinen
//! kayıtların tamamıdır.
//!
//! Defter, stok hareketleri ve değişiklik geçmişi yalnızca ekleme kabul eder; tetikleyicileri
//! `TRUNCATE`'i de reddeder. Silme bu tetikleyicileri aynı transaction içinde kapatır ve
//! sonunda yeniden açar. Değişiklik geçmişi de silinir; geçmişte tek kayıt kalır: silmenin
//! kendisi ve yedeğin adı.
//!
//! Her tablo ya [`KEEP`] ya [`ERASE`] listesindedir; yeni bir tablo eklenince test hangisine
//! gireceğini sorar (`tests/erase.rs`).

use std::io::Write;
use std::os::unix::fs::OpenOptionsExt;
use std::path::{Path, PathBuf};

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, EraseCount, EraseInput, EraseResult, EraseSummary, FieldError, Permission,
    is_erase_confirmation,
};
use sqlx::PgConnection;
use uuid::Uuid;

use crate::auth::password;
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, backup, input};

/// Silinmeyen tablolar: kullanıcılar ve oturumları, firma ayarları, baskı hizası, hesap planı ve
/// öteki tanımlar, kurlar, zamanlanmış işlerin ve beklenmeyen hataların kaydı. Kasa ve banka hesaplarının alt hesapları
/// `accounts` içindedir; onlar ayrıca silinir.
pub const KEEP: &[&str] = &[
    "_sqlx_migrations",
    "users",
    "roles",
    "role_permissions",
    "sessions",
    "company_settings",
    "company_logo",
    "print_layouts",
    "accounts",
    "posting_rules",
    "cost_transfers",
    "tax_rates",
    "currencies",
    "expense_categories",
    "exchange_rates",
    "job_runs",
    "server_errors",
    "e_invoice_accounts",
    "e_invoice_emblem",
];

/// Silinen tablolar.
pub const ERASE: &[&str] = &[
    // Kartlar
    "parties",
    "party_credit_limits",
    "employee_details",
    "products",
    "customer_prices",
    "money_accounts",
    "fixed_assets",
    // Satış ve alış
    "quotes",
    "quote_lines",
    "sales_invoices",
    "sales_invoice_lines",
    "sales_invoice_line_lots",
    "pending_sale_lines",
    "e_invoices",
    "incoming_e_invoices",
    "incoming_e_invoice_expenses",
    "supplier_items",
    "void_forms",
    "form_start",
    "purchase_invoices",
    "purchase_invoice_lines",
    "purchase_line_lots",
    "import_files",
    "import_costs",
    "import_cost_allocations",
    // Stok
    "lots",
    "lot_balances",
    "stock_movements",
    "stock_counts",
    "stock_count_lines",
    "stock_loans",
    "stock_loan_lines",
    "stock_loan_settlements",
    "production_entries",
    "production_inputs",
    "stock_issues",
    "stock_issue_lines",
    // Para
    "cheques",
    "payments",
    "opening_items",
    "payment_allocations",
    "money_transfers",
    "owner_movements",
    "expenses",
    "recurring_expenses",
    "payroll_accruals",
    "loans",
    "loan_installments",
    "loan_disbursements",
    "loan_payments",
    // Defter ve dönem sonu
    "journal_entries",
    "journal_lines",
    "document_series",
    "fx_revaluations",
    "fx_revaluation_lines",
    "year_end_closings",
    // Geçiş ve eski program
    "legacy_invoices",
    "legacy_invoice_lines",
    "legacy_payments",
    "legacy_purchases",
    "legacy_import_log",
    "legacy_links",
    "opening_proposals",
    "transfer_openings",
    "import_links",
    // Öteki
    "attachments",
    "audit_log",
    "weekly_reports",
    "reminder_log",
];

/// Silmeden önceki yedeklerin dizini, belge ekleri dizininin altında. Ad onaltılık değildir:
/// eklerin `ab/abcdef…` dizinleriyle karışmaz.
pub const BACKUP_SUBDIR: &str = "silme-oncesi";
/// Saklanan en çok yedek; eskileri silinir.
const KEEP_BACKUPS: usize = 10;

/// Sayfada gösterilen sayılar: ekrandaki ad ve tablo.
const COUNTED: &[(&str, &str)] = &[
    ("Cariler ve personel", "parties"),
    ("Ürünler", "products"),
    ("Kasa ve banka hesapları", "money_accounts"),
    ("Satış faturaları", "sales_invoices"),
    ("Eski faturalar", "legacy_invoices"),
    ("Teklifler", "quotes"),
    ("Alış faturaları", "purchase_invoices"),
    ("Tahsilat ve ödemeler", "payments"),
    ("Çekler", "cheques"),
    ("Masraf fişleri", "expenses"),
    ("Krediler", "loans"),
    ("Demirbaşlar", "fixed_assets"),
    ("Stok hareketleri", "stock_movements"),
    ("Defter kayıtları", "journal_entries"),
    ("Belge ekleri", "attachments"),
    ("Değişiklik geçmişi", "audit_log"),
];

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/v1/system/erase", get(summary).post(erase))
}

/// Silmeyi yalnızca firma ayarlarını ve kullanıcıları yönetebilen kullanıcı yapar.
fn require(user: &CurrentUser) -> Result<(), ApiError> {
    authz::require(user, Permission::SettingsEdit)?;
    authz::require(user, Permission::UserManage)
}

async fn summary(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<EraseSummary>, ApiError> {
    require(&user)?;
    let mut connection = state.db.acquire().await?;
    let mut counts = Vec::new();
    for (label, table) in COUNTED {
        let count: i64 =
            sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
                .fetch_one(&mut *connection)
                .await?;
        if count > 0 {
            counts.push(EraseCount {
                label: (*label).to_owned(),
                count,
            });
        }
    }
    Ok(Json(EraseSummary {
        counts,
        can_back_up: state.database_url.is_some(),
    }))
}

async fn erase(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<EraseInput>,
) -> Result<Json<EraseResult>, ApiError> {
    require(&user)?;
    let mut errors = input::Errors::default();
    if !is_erase_confirmation(&input.confirm) {
        errors.add("confirm", "Onay için kutuya \"sil\" yazın.");
    }
    if input.password.is_empty() {
        errors.add("password", "Parolanızı yazın.");
    }
    errors.finish()?;
    let password_hash: String = sqlx::query_scalar("SELECT password_hash FROM users WHERE id = $1")
        .bind(user.id)
        .fetch_one(&state.db)
        .await?;
    let password = input.password;
    let matches = tokio::task::spawn_blocking(move || password::verify(&password, &password_hash))
        .await
        .map_err(ApiError::internal)?;
    if !matches {
        return Err(ApiError::Validation(vec![FieldError {
            field: "password".to_owned(),
            message: "Parola hatalı.".to_owned(),
        }]));
    }

    let Some(url) = state.database_url.as_deref() else {
        return Err(ApiError::Conflict(
            "Bu kurulumda yedek alınamıyor. Dirhem yedeksiz silmez.".to_owned(),
        ));
    };
    let stamp: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE
                    coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                'YYYYMMDD-HH24MISS')",
    )
    .fetch_one(&state.db)
    .await?;
    let mut tx = state.db.begin().await?;
    // Yedekle silme arasında yazılan kayıt yedeğe girmeden silinmesin: silinecek tablolara
    // yazmak silme bitene dek bekler. Okumak ve `pg_dump` (başka bağlantı) sürer.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "LOCK TABLE {} IN SHARE MODE",
        ERASE.join(", ")
    )))
    .execute(&mut *tx)
    .await?;
    let bytes = backup::dump(url).await?;
    let backup_file = format!("dirhem-silmeden-once-{stamp}.dump");
    let backup_dir = state.files_dir.join(BACKUP_SUBDIR);
    write_backup(&backup_dir, &backup_file, &bytes)
        .map_err(|error| ApiError::internal(format!("silme öncesi yedek yazılamadı: {error}")))?;

    let files = erase_all(&mut tx).await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "erase",
            entity_type: "database",
            entity_id: None,
            summary: format!(
                "Bütün veriler silindi. Silmeden önceki yedek: {backup_file} ({} KB)",
                bytes.len().div_ceil(1024)
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;

    // Kayıtlar gitti; dosyalar kalsa da bir şey bozulmaz. Silinemeyen dosya yalnızca günlüğe
    // yazılır.
    for sha256 in files {
        let path = attachment_path(&state.files_dir, &sha256);
        if let Err(error) = std::fs::remove_file(&path)
            && error.kind() != std::io::ErrorKind::NotFound
        {
            tracing::warn!("belge eki silinemedi: {}: {error}", path.display());
        }
        if let Some(dir) = path.parent() {
            // Boş değilse kalır.
            let _ = std::fs::remove_dir(dir);
        }
    }
    prune_backups(&backup_dir);
    Ok(Json(EraseResult { backup_file }))
}

/// Kayıtları siler; silinen belge eklerinin dosyalarını (içerik özetleri) döndürür.
async fn erase_all(connection: &mut PgConnection) -> Result<Vec<String>, ApiError> {
    let files: Vec<String> = sqlx::query_scalar("SELECT DISTINCT sha256 FROM attachments")
        .fetch_all(&mut *connection)
        .await?;
    let ledger_accounts: Vec<Uuid> = sqlx::query_scalar("SELECT account_id FROM money_accounts")
        .fetch_all(&mut *connection)
        .await?;

    // `TRUNCATE`'i reddeden tetikleyiciler (yalnızca ekleme kabul eden tablolar).
    let guards: Vec<(String, String)> = sqlx::query_as(
        "SELECT c.relname::text, t.tgname::text
           FROM pg_trigger t
           JOIN pg_class c ON c.oid = t.tgrelid
          WHERE NOT t.tgisinternal
            AND t.tgtype & 32 <> 0
            AND c.relnamespace = (SELECT oid FROM pg_namespace WHERE nspname = current_schema())
            AND c.relname = ANY($1)",
    )
    .bind(ERASE)
    .fetch_all(&mut *connection)
    .await?;
    for (table, trigger) in &guards {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE {table} DISABLE TRIGGER {trigger}"
        )))
        .execute(&mut *connection)
        .await?;
    }
    // `CASCADE` yok: silinmeyen bir tablo silinen bir tabloya bağlıysa hata verir, hiçbir şey
    // silinmez.
    sqlx::query(sqlx::AssertSqlSafe(format!(
        "TRUNCATE {} RESTART IDENTITY",
        ERASE.join(", ")
    )))
    .execute(&mut *connection)
    .await?;
    for (table, trigger) in &guards {
        sqlx::query(sqlx::AssertSqlSafe(format!(
            "ALTER TABLE {table} ENABLE TRIGGER {trigger}"
        )))
        .execute(&mut *connection)
        .await?;
    }

    // Kasa ve banka hesaplarının alt hesapları (100.01, 102.01 …). Üst hesap ilk alt hesapla
    // kayda kapanmıştı; alt hesabı kalmayınca yeniden açılır.
    let parents: Vec<Uuid> =
        sqlx::query_scalar("DELETE FROM accounts WHERE id = ANY($1) RETURNING parent_id")
            .bind(&ledger_accounts)
            .fetch_all(&mut *connection)
            .await?;
    sqlx::query(
        "UPDATE accounts a SET is_postable = true
          WHERE a.id = ANY($1)
            AND NOT EXISTS (SELECT 1 FROM accounts c WHERE c.parent_id = a.id)",
    )
    .bind(&parents)
    .execute(&mut *connection)
    .await?;
    // Kayıt yokken dönem kilidi anlamsızdır; geçiş gününden önceki tarihli açılışı da engeller.
    sqlx::query("UPDATE company_settings SET period_lock_date = NULL")
        .execute(&mut *connection)
        .await?;
    Ok(files)
}

/// Belge ekinin dosyası (`attachments.rs` ile aynı düzen).
fn attachment_path(dir: &Path, sha256: &str) -> PathBuf {
    dir.join(sha256.get(..2).unwrap_or_default()).join(sha256)
}

/// Yedeği yalnızca sahibinin okuyabileceği bir dosyaya yazar. Önce geçici adla yazılır: yarım
/// dosya yedek adını almaz.
fn write_backup(dir: &Path, name: &str, bytes: &[u8]) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let partial = dir.join(format!("{name}.partial"));
    let mut file = std::fs::OpenOptions::new()
        .write(true)
        .create(true)
        .truncate(true)
        .mode(0o600)
        .open(&partial)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    std::fs::rename(&partial, dir.join(name))
}

/// En yeni [`KEEP_BACKUPS`] yedek kalır. Adlar tarih-saat içerdiği için ad sırası zaman sırasıdır.
fn prune_backups(dir: &Path) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    let mut names: Vec<String> = entries
        .filter_map(|entry| entry.ok()?.file_name().into_string().ok())
        .filter(|name| name.starts_with("dirhem-silmeden-once-") && name.ends_with(".dump"))
        .collect();
    names.sort_unstable();
    let surplus = names.len().saturating_sub(KEEP_BACKUPS);
    for name in &names[..surplus] {
        let _ = std::fs::remove_file(dir.join(name));
    }
}
