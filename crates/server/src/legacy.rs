//! Mevcut programdan aktarılan geçmiş faturalar (`legacy_invoices`) ve geçmiş alışlar
//! (`legacy_purchases`): salt okunur arşiv. Aktarımı `dirhem-migrate-legacy`, eski program
//! sayfası ya da aktarım dosyası yapar; burada yalnızca okunur. Arşivin kendisi muhasebe kaydı ve
//! stok hareketi yazmaz.

use axum::extract::{Path, Query, State};
use axum::routing::get;
use axum::{Json, Router};
use dirhem_api_types::{LegacyInvoice, LegacyInvoiceLine, LegacyInvoiceSummary, LegacyPurchase};
use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::cash::date_param;
use crate::error::ApiError;
use crate::{AppState, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/legacy-invoices", get(list))
        .route("/api/v1/legacy-invoices/{id}", get(one))
        .route("/api/v1/legacy-purchases", get(purchases))
}

#[derive(Deserialize)]
struct ListQuery {
    /// Eski numara, matbu numara ya da müşteri adı.
    #[serde(default)]
    q: String,
    customer_id: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
    /// `active` (iptal edilmemiş) ya da `cancelled`; boşsa hepsi.
    status: Option<String>,
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id: Uuid,
    legacy_no: String,
    form_no: Option<i32>,
    customer_id: Option<Uuid>,
    customer_name: String,
    invoice_date: Date,
    currency: String,
    net_amount: Option<Decimal>,
    vat_amount: Option<Decimal>,
    gross_amount: Decimal,
    is_cancelled: bool,
    cancel_reason: Option<String>,
    line_count: i64,
}

impl SummaryRow {
    fn into_summary(self) -> Result<LegacyInvoiceSummary, ApiError> {
        Ok(LegacyInvoiceSummary {
            id: self.id,
            legacy_no: self.legacy_no,
            form_no: self.form_no.and_then(|n| u32::try_from(n).ok()),
            customer_id: self.customer_id,
            customer_name: self.customer_name,
            invoice_date: self.invoice_date,
            currency: self.currency.parse::<Currency>().map_err(|_| {
                ApiError::internal(format!("bilinmeyen para birimi: {}", self.currency))
            })?,
            net_amount: self.net_amount,
            vat_amount: self.vat_amount,
            gross_amount: self.gross_amount,
            cancelled: self.is_cancelled,
            cancel_reason: self.cancel_reason,
            line_count: u32::try_from(self.line_count).unwrap_or(u32::MAX),
        })
    }
}

/// Liste ve tek fatura sorgusunun ortak kısmı (sqlx dinamik sorguyu `&'static str` ister).
macro_rules! summary_select {
    () => {
        "SELECT i.id, i.legacy_no, i.form_no, i.customer_id,
                coalesce(p.name, i.customer_name) AS customer_name, i.invoice_date,
                i.currency, i.net_amount, i.vat_amount, i.gross_amount,
                i.is_cancelled, i.cancel_reason,
                (SELECT count(*) FROM legacy_invoice_lines l WHERE l.invoice_id = i.id) AS line_count
           FROM legacy_invoices i LEFT JOIN parties p ON p.id = i.customer_id"
    };
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<LegacyInvoiceSummary>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    let cancelled = match query.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some("active") => Some(false),
        Some("cancelled") => Some(true),
        Some(_) => {
            errors.add("status", "Durum active ya da cancelled olmalı.");
            None
        }
    };
    errors.finish()?;
    let rows: Vec<SummaryRow> = sqlx::query_as(concat!(
        summary_select!(),
        " WHERE ($1::bool IS NULL OR i.is_cancelled = $1)
            AND ($2::uuid IS NULL OR i.customer_id = $2)
            AND ($3::date IS NULL OR i.invoice_date >= $3)
            AND ($4::date IS NULL OR i.invoice_date <= $4)
            AND search_fold(i.legacy_no || ' ' || coalesce(i.form_no::text, '') || ' '
                            || i.customer_name || ' ' || coalesce(p.name, ''))
                LIKE '%' || search_fold($5) || '%'
          ORDER BY i.invoice_date DESC, i.legacy_no DESC
          LIMIT 1000"
    ))
    .bind(cancelled)
    .bind(query.customer_id)
    .bind(from)
    .bind(to)
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(SummaryRow::into_summary)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<LegacyInvoice>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let invoice = load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::legacy_invoice)?;
    Ok(Json(invoice))
}

pub async fn load(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<LegacyInvoice>, ApiError> {
    let Some(row) = sqlx::query_as::<_, SummaryRow>(concat!(summary_select!(), " WHERE i.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?
    else {
        return Ok(None);
    };
    #[allow(clippy::type_complexity)]
    let lines: Vec<(
        Option<Uuid>,
        Option<String>,
        String,
        i32,
        Option<Decimal>,
        Option<Decimal>,
    )> = sqlx::query_as(
        "SELECT l.product_id, pr.code, coalesce(pr.name, l.product_name), l.quantity,
                    l.unit_price, l.vat_percent
               FROM legacy_invoice_lines l LEFT JOIN products pr ON pr.id = l.product_id
              WHERE l.invoice_id = $1
              ORDER BY l.id",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Some(LegacyInvoice {
        invoice: row.into_summary()?,
        lines: lines
            .into_iter()
            .map(
                |(product_id, product_code, product_name, quantity, unit_price, vat_percent)| {
                    LegacyInvoiceLine {
                        product_id,
                        product_code,
                        product_name,
                        quantity,
                        unit_price: unit_price.map(|price| price.normalize()),
                        vat_percent: vat_percent.map(|percent| percent.normalize()),
                    }
                },
            )
            .collect(),
    }))
}

#[derive(Deserialize)]
struct PurchaseQuery {
    /// Tedarikçi adı ya da fatura numarası.
    #[serde(default)]
    q: String,
    supplier_id: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
}

type PurchaseRow = (
    Uuid,
    Option<Uuid>,
    String,
    Option<String>,
    Date,
    String,
    Decimal,
    Decimal,
    Decimal,
    Option<String>,
);

/// Geçmiş alışlar, yeniden eskiye.
async fn purchases(
    State(state): State<AppState>,
    Query(query): Query<PurchaseQuery>,
) -> Result<Json<Vec<LegacyPurchase>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let rows: Vec<PurchaseRow> = sqlx::query_as(
        "SELECT l.id, l.party_id, coalesce(p.name, l.party_name), l.doc_no, l.purchase_date,
                l.currency, l.net_amount, l.vat_amount, l.gross_amount, l.description
           FROM legacy_purchases l LEFT JOIN parties p ON p.id = l.party_id
          WHERE ($1::uuid IS NULL OR l.party_id = $1)
            AND ($2::date IS NULL OR l.purchase_date >= $2)
            AND ($3::date IS NULL OR l.purchase_date <= $3)
            AND search_fold(l.party_name || ' ' || coalesce(p.name, '') || ' '
                            || coalesce(l.doc_no, ''))
                LIKE '%' || search_fold($4) || '%'
          ORDER BY l.purchase_date DESC, l.party_name
          LIMIT 1000",
    )
    .bind(query.supplier_id)
    .bind(from)
    .bind(to)
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(
            |(
                id,
                supplier_id,
                supplier_name,
                doc_no,
                date,
                currency,
                net,
                vat,
                gross,
                description,
            )| {
                Ok(LegacyPurchase {
                    id,
                    supplier_id,
                    supplier_name,
                    doc_no,
                    purchase_date: date,
                    currency: currency.parse::<Currency>().map_err(|_| {
                        ApiError::internal(format!("bilinmeyen para birimi: {currency}"))
                    })?,
                    net_amount: net,
                    vat_amount: vat,
                    gross_amount: gross,
                    description,
                })
            },
        )
        .collect::<Result<_, ApiError>>()
        .map(Json)
}
