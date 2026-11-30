//! Aktarım dosyası ("Ayarlar → Aktarım", `settings.edit`; docs/aktarim-dosyasi.md).
//!
//! Firma eski programından tek bir Excel dosyasıyla geçer. Dosyanın sayfaları ve sütunları
//! `model`de tanımlıdır; şablon (`template`), okuyucu (`read`) ve denetim (`validate`) bu
//! tanımı kullanır. Eski programlar için çeviriciler aynı dosyayı üretir.
//!
//! Yollar:
//! - `GET /api/v1/transfer/template`: boş şablon;
//! - `GET /api/v1/transfer/sample`: sahte verili örnek;
//! - `POST /api/v1/transfer/check`: yüklenen dosyayı denetler, hiçbir şey yazmaz.

pub mod cells;
pub mod model;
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
use dirhem_api_types::{CurrentUser, Permission, TransferCheck, TransferSheetCount};
use dirhem_domain::Currency;
use rust_decimal::Decimal;

use crate::error::ApiError;
use crate::old_program::fold;
use crate::reports::excel;
use crate::{AppState, authz};

use model::{Info, SHEETS, Transfer};
use problems::Problems;
use validate::{Known, KnownAccount, KnownParty, KnownProduct};

/// Yüklenen dosyanın en büyük boyutu.
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/transfer/template", get(template_file))
        .route("/api/v1/transfer/sample", get(sample_file))
        .route(
            "/api/v1/transfer/check",
            post(check).layer(DefaultBodyLimit::max(MAX_BYTES)),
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

async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<TransferCheck>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    if body.is_empty() {
        return Err(file_error("Dosya seçilmedi."));
    }
    let (transfer, mut problems) = read::read(&body).map_err(file_error)?;
    let known = known(&state.db).await?;
    validate::validate(&transfer, &known, &mut problems);
    Ok(Json(report(&transfer, problems)))
}

fn report(transfer: &Transfer, problems: Problems) -> TransferCheck {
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
    TransferCheck {
        transition_day: transfer
            .info
            .transition_day
            .map(dirhem_domain::format::date),
        source: transfer.info.source.clone(),
        sheets,
        problems: problems.sorted(&order),
    }
}

/// Denetim için Dirhem'deki kartlar, hesaplar ve oranlar.
pub async fn known(db: &sqlx::PgPool) -> Result<Known, ApiError> {
    let company: Option<String> = sqlx::query_scalar("SELECT legal_name FROM company_settings")
        .fetch_optional(db)
        .await?;
    let products: Vec<(String, bool, String, Option<Decimal>)> =
        sqlx::query_as("SELECT code, expiry_tracked, kind, list_price FROM products")
            .fetch_all(db)
            .await?;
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
        products: products
            .into_iter()
            .map(|(code, expiry_tracked, kind, list_price)| {
                (
                    code,
                    KnownProduct {
                        expiry_tracked,
                        service: kind == "service",
                        list_price,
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
