//! Aktarım dosyası ("Ayarlar → Aktarım", `settings.edit`; docs/aktarim-dosyasi.md).
//!
//! Firma eski programından tek bir Excel dosyasıyla geçer. Dosyanın sayfaları ve sütunları
//! `model`de tanımlıdır; şablon (`template`), okuyucu (`read`) ve denetim (`validate`) bu
//! tanımı kullanır. Eski programlar için çeviriciler aynı dosyayı üretir.
//!
//! Yollar:
//! - `GET /api/v1/transfer/template`: boş şablon;
//! - `GET /api/v1/transfer/sample`: sahte verili örnek;
//! - `POST /api/v1/transfer/check`: yüklenen dosyayı denetler; hata yoksa aktarımı dener ve
//!   geri alır (ön izleme: rapor yazılacak olanın tam kendisidir);
//! - `POST /api/v1/transfer/import`: aynı dosyayı tek transaction'da yazar. Dosyada hata varsa
//!   hiçbir şey yazılmaz.

pub mod apply;
pub mod cells;
pub mod export;
pub mod history;
pub mod marked;
pub mod model;
pub mod opening;
pub mod problems;
pub mod read;
pub mod sample;
pub mod template;
pub mod validate;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, Permission, TransferReport, TransferSheetCount};
use dirhem_domain::Currency;
use rust_decimal::Decimal;
use time::Date;

use crate::error::ApiError;
use crate::old_program::fold;
use crate::reports::excel;
use crate::{AppState, audit, authz};

use model::{Info, SHEETS, Transfer};
use problems::Problems;
use validate::{Known, KnownAccount, KnownParty, KnownProduct};

/// Yüklenen dosyanın en büyük boyutu.
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/transfer/template", get(template_file))
        .route("/api/v1/transfer/sample", get(sample_file))
        .route("/api/v1/transfer/export", get(export_file))
        .route(
            "/api/v1/transfer/check",
            post(check).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route(
            "/api/v1/transfer/import",
            post(import).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route(
            "/api/v1/transfer/marked",
            post(marked_file).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
}

fn file_error(message: impl std::fmt::Display) -> ApiError {
    ApiError::field("file", &message.to_string())
}

fn xlsx(transfer: &Transfer, file_name: &str) -> Result<Response, ApiError> {
    let bytes = template::workbook(transfer)
        .map_err(|error| ApiError::internal(format!("Excel: {error}")))?;
    Ok(excel::response(bytes, file_name))
}

async fn template_file(Extension(user): Extension<CurrentUser>) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    xlsx(&Transfer::default(), "dirhem-aktarim-sablonu.xlsx")
}

async fn sample_file(Extension(user): Extension<CurrentUser>) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    xlsx(&sample::sample(), "dirhem-aktarim-ornegi.xlsx")
}

/// "Tüm verimi indir": Dirhem'in bugünkü durumu aktarım dosyası olarak.
async fn export_file(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("SET TRANSACTION ISOLATION LEVEL REPEATABLE READ, READ ONLY")
        .execute(&mut *tx)
        .await?;
    let transfer = export::export(&mut tx, &user.display_name).await?;
    tx.commit().await?;
    let day = transfer
        .info
        .transition_day
        .map(|day| day.to_string())
        .unwrap_or_default();
    let mut connection = state.db.acquire().await?;
    audit::record(
        &mut connection,
        &user,
        audit::Entry {
            action: "export",
            entity_type: "transfer",
            entity_id: None,
            summary: "Bütün veri aktarım dosyası olarak indirildi.".to_owned(),
            changes: None,
        },
    )
    .await?;
    xlsx(&transfer, &format!("dirhem-tum-veri-{day}.xlsx"))
}

async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<TransferReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    run(&state, &user, &body, false).await.map(Json)
}

async fn import(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<TransferReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let report = run(&state, &user, &body, true).await?;
    if !report.applied {
        return Err(ApiError::Conflict(format!(
            "Dosyada {} hata var. Hiçbir şey yazılmadı. Önce hataları düzeltin.",
            report.errors()
        )));
    }
    Ok(Json(report))
}

/// Hataları işaretli dosya: denetimin (ve ön izlemenin) bulduğu sorunlar hücrelerinde.
async fn marked_file(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let report = run(&state, &user, &body, false).await?;
    let bytes = marked::workbook(&body, &report.problems).map_err(file_error)?;
    Ok(excel::response(bytes, "dirhem-aktarim-hatalar.xlsx"))
}

/// Dosyayı okur ve denetler. Hata yoksa aktarımı yapar: `apply` ise yazar, değilse geri alır.
async fn run(
    state: &AppState,
    user: &CurrentUser,
    bytes: &[u8],
    apply: bool,
) -> Result<TransferReport, ApiError> {
    if bytes.is_empty() {
        return Err(file_error("Dosya seçilmedi."));
    }
    let (transfer, mut problems) = read::read(bytes).map_err(file_error)?;
    let known = known(&state.db).await?;
    validate::validate(&transfer, &known, &mut problems);
    if problems.has_errors() {
        return Ok(report(&transfer, problems, None));
    }
    let mut tx = state.db.begin().await?;
    // Aynı anda iki aktarım olmasın.
    sqlx::query("LOCK TABLE import_links IN EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let mut writer = apply::Apply::new(&state.db, user, &transfer, &mut problems);
    writer.cards(&mut tx).await?;
    writer.openings(&mut tx).await?;
    writer.history(&mut tx).await?;
    writer.finish_changes();
    let result = Written {
        sections: std::mem::take(&mut writer.sections),
        changes: std::mem::take(&mut writer.changes),
        next_invoice_no: writer.next_invoice_no.take(),
        next_form_no: writer.next_form_no.take(),
        controls: std::mem::take(&mut writer.controls),
    };
    drop(writer);
    // Yazarken bulunan hata (ör. işlem görmüş açılış, geçiş günü kuru yok): hiçbir şey yazılmaz.
    if problems.has_errors() {
        tx.rollback().await?;
        return Ok(report(&transfer, problems, Some(result)));
    }
    let summary = result
        .sections
        .iter()
        .map(|s| format!("{} {}+{}", s.title.to_lowercase(), s.added, s.updated))
        .collect::<Vec<_>>()
        .join(", ");
    audit::record(
        &mut tx,
        user,
        audit::Entry {
            action: "import",
            entity_type: "transfer",
            entity_id: None,
            summary: format!(
                "Aktarım dosyası{}: {summary} (eklenen+değişen)",
                transfer
                    .info
                    .source
                    .as_ref()
                    .map(|source| format!(" ({source})"))
                    .unwrap_or_default()
            ),
            changes: None,
        },
    )
    .await?;
    if apply {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    let mut report = report(&transfer, problems, Some(result));
    report.applied = apply;
    Ok(report)
}

/// Aktarımın yazdıkları.
struct Written {
    sections: Vec<dirhem_api_types::TransferSection>,
    changes: Vec<String>,
    next_invoice_no: Option<String>,
    next_form_no: Option<i32>,
    controls: Vec<dirhem_api_types::TransferControl>,
}

fn report(transfer: &Transfer, problems: Problems, written: Option<Written>) -> TransferReport {
    let sheets = SHEETS
        .iter()
        .zip(transfer.counts())
        .filter(|(_, rows)| *rows > 0)
        .map(|(sheet, rows)| TransferSheetCount {
            sheet: (*sheet).to_owned(),
            rows: u32::try_from(rows).unwrap_or(u32::MAX),
        })
        .collect();
    let mut order = vec![Info::TITLE];
    order.extend(SHEETS);
    let written = written.unwrap_or(Written {
        sections: Vec::new(),
        changes: Vec::new(),
        next_invoice_no: None,
        next_form_no: None,
        controls: Vec::new(),
    });
    TransferReport {
        applied: false,
        transition_day: transfer
            .info
            .transition_day
            .map(dirhem_domain::format::date),
        source: transfer.info.source.clone(),
        sheets,
        problems: problems.sorted(&order),
        sections: written.sections,
        changes: written.changes,
        next_invoice_no: written.next_invoice_no,
        next_form_no: written.next_form_no,
        controls: written.controls,
    }
}

/// Denetim için Dirhem'deki kartlar, hesaplar ve oranlar.
pub async fn known(db: &sqlx::PgPool) -> Result<Known, ApiError> {
    let company: Option<String> = sqlx::query_scalar("SELECT legal_name FROM company_settings")
        .fetch_optional(db)
        .await?;
    let products: Vec<(String, bool, String, Option<Decimal>)> = sqlx::query_as(
        "SELECT code, expiry_tracked, kind,
                CASE WHEN default_currency = 'EUR' THEN list_price END
           FROM products",
    )
    .fetch_all(db)
    .await?;
    let has_records: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM journal_entries)")
        .fetch_one(db)
        .await?;
    let period_lock: Option<Date> =
        sqlx::query_scalar("SELECT period_lock_date FROM company_settings")
            .fetch_optional(db)
            .await?
            .flatten();
    let parties: Vec<(String, bool, bool, bool)> =
        sqlx::query_as("SELECT name, is_customer, is_supplier, is_employee FROM parties")
            .fetch_all(db)
            .await?;
    let money_accounts: Vec<(String, String)> =
        sqlx::query_as("SELECT name, currency FROM money_accounts")
            .fetch_all(db)
            .await?;
    let tax_rates: Vec<Decimal> =
        sqlx::query_scalar("SELECT percent FROM tax_rates WHERE is_active ORDER BY percent")
            .fetch_all(db)
            .await?;
    let accounts: Vec<(String, bool, bool)> =
        sqlx::query_as("SELECT code, is_postable, requires_party FROM accounts WHERE is_active")
            .fetch_all(db)
            .await?;
    let mut known = Known {
        company: company.filter(|name| !name.trim().is_empty()),
        period_lock,
        has_records,
        products: products
            .into_iter()
            .map(|(code, expiry_tracked, kind, list_price)| {
                (
                    code,
                    KnownProduct {
                        expiry_tracked,
                        service: kind == "service",
                        eur_list_price: list_price,
                    },
                )
            })
            .collect(),
        money_accounts: money_accounts
            .into_iter()
            .filter_map(|(name, currency)| Some((fold(&name), currency.parse::<Currency>().ok()?)))
            .collect(),
        tax_rates,
        accounts: accounts
            .into_iter()
            .map(|(code, postable, requires_party)| {
                (
                    code,
                    KnownAccount {
                        postable,
                        requires_party,
                    },
                )
            })
            .collect(),
        ..Known::default()
    };
    for (name, customer, supplier, employee) in parties {
        known
            .parties
            .entry(fold(&name))
            .or_default()
            .push(KnownParty {
                customer,
                supplier,
                employee,
            });
    }
    Ok(known)
}
