//! Hazırlık ve teslimat (PLAN.md 6.5; Faz 3 3.2): hazırlık listesi, teslim durumu, teslim
//! edilmemiş faturalar; müşteriyle paylaşılan fatura sureti (düz A4 PDF, Faz 3 3.3).
//!
//! Teslim durumu kesinleşmiş faturada değişebilen sütunlardandır (`protect_posted_document`
//! tetikleyicisi `delivery_status`, `delivered_at`, `delivered_by` sütunlarına izin verir);
//! fatura, stok ve yevmiye değişmez. "Teslim edildi" işaretini her kullanıcı koyar; tekrar eden
//! istek ilk zamanı ve kişiyi korur. Geri alma yöneticinindir (fatura iptal izni) ve neden ister.
//! Her değişiklik denetim izine faturanın kaydı olarak yazılır.

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, Delivery, DeliverySummary, DocumentStatus, Permission, PickingLine, PickingList,
    PickingLot, UndoDelivery,
};
use dirhem_domain::{Currency, format};
use dirhem_print::{FormLine, Header, InvoiceCopy};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, sales, settings};

/// Denetim izinde faturanın kayıt türü (satış faturasının geçmişinde görünür).
const ENTITY: &str = "sales_invoice";

/// Teslim zamanı, firmanın saat dilimine göre: `24.11.2026 14:05`.
macro_rules! local_time {
    ($column:literal) => {
        concat!(
            "to_char(",
            $column,
            " AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                     'DD.MM.YYYY HH24:MI')"
        )
    };
}

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/deliveries", get(list))
        .route("/api/v1/sales-invoices/{id}/picking", get(picking))
        .route("/api/v1/sales-invoices/{id}/deliver", post(deliver))
        .route("/api/v1/sales-invoices/{id}/undeliver", post(undeliver))
        .route("/api/v1/sales-invoices/{id}/copy.pdf", get(copy_pdf))
}

fn count(value: i64) -> u32 {
    u32::try_from(value).unwrap_or_default()
}

/// Faturanın teslim durumu.
async fn delivery_of(connection: &mut PgConnection, id: Uuid) -> Result<Delivery, ApiError> {
    let (delivered_at, delivered_by): (Option<String>, Option<String>) = sqlx::query_as(concat!(
        "SELECT ",
        local_time!("i.delivered_at"),
        ", u.display_name
           FROM sales_invoices i LEFT JOIN users u ON u.id = i.delivered_by
          WHERE i.id = $1"
    ))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(crate::error::missing::sales_invoice)?;
    Ok(Delivery {
        delivered_at,
        delivered_by,
    })
}

/// Kilitlenmiş fatura: durumu, numarası, müşterisi ve teslim edilip edilmediği.
struct Locked {
    status: String,
    invoice_no: String,
    customer: String,
    delivered: bool,
}

async fn lock(connection: &mut PgConnection, id: Uuid) -> Result<Locked, ApiError> {
    let row: Option<(String, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT i.status, i.invoice_no, p.name, i.delivery_status = 'delivered'
           FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
          WHERE i.id = $1
            FOR UPDATE OF i",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let (status, invoice_no, customer, delivered) =
        row.ok_or_else(crate::error::missing::sales_invoice)?;
    Ok(Locked {
        status,
        invoice_no: invoice_no.unwrap_or_default(),
        customer,
        delivered,
    })
}

// ---------------------------------------------------------------------------
// Teslim durumu
// ---------------------------------------------------------------------------

/// "Teslim edildi": şimdiki zaman ve işaretleyen kullanıcı yazılır.
async fn deliver(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Delivery>, ApiError> {
    let mut tx = state.db.begin().await?;
    let invoice = lock(&mut tx, id).await?;
    match invoice.status.as_str() {
        "draft" => {
            return Err(ApiError::guided(
                "Taslak fatura teslim edilemez; önce kesinleştirin.".to_owned(),
                [dirhem_api_types::ProblemAction::new(
                    "Faturayı aç",
                    format!("/satis/{id}"),
                )],
            ));
        }
        "cancelled" => {
            return Err(ApiError::Conflict(
                "İptal edilmiş fatura teslim edilemez.".to_owned(),
            ));
        }
        _ => {}
    }
    if !invoice.delivered {
        sqlx::query(
            "UPDATE sales_invoices
                SET delivery_status = 'delivered', delivered_at = now(), delivered_by = $2
              WHERE id = $1",
        )
        .bind(id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        // Stoğu bekleyen kalem varken de işaretlenebilir (mal fiziken gelmiş, alışı girilmemiş
        // olabilir); iz bunu söyler.
        let pending: i64 = sqlx::query_scalar(
            "SELECT coalesce(sum(open_quantity), 0)::bigint FROM pending_sales WHERE invoice_id = $1",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
        let mut summary = format!(
            "Fatura teslim edildi: {} · {}",
            invoice.invoice_no, invoice.customer
        );
        if pending > 0 {
            summary.push_str(&format!(" · {pending} adet stoğu bekliyordu"));
        }
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "deliver",
                entity_type: ENTITY,
                entity_id: Some(id),
                summary,
                changes: None,
            },
        )
        .await?;
    }
    let delivery = delivery_of(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(delivery))
}

/// Teslimin geri alınması: fatura yeniden "hazırlanıyor" olur.
async fn undeliver(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<UndoDelivery>,
) -> Result<Json<Delivery>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "Geri alma nedeni", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let invoice = lock(&mut tx, id).await?;
    match invoice.status.as_str() {
        "draft" => {
            return Err(ApiError::Conflict(
                "Taslak faturanın teslim durumu yok.".to_owned(),
            ));
        }
        "cancelled" => {
            return Err(ApiError::Conflict(
                "İptal edilmiş faturanın teslim durumu değiştirilemez.".to_owned(),
            ));
        }
        _ => {}
    }
    if invoice.delivered {
        let before = delivery_of(&mut tx, id).await?;
        sqlx::query(
            "UPDATE sales_invoices
                SET delivery_status = 'preparing', delivered_at = NULL, delivered_by = NULL
              WHERE id = $1",
        )
        .bind(id)
        .execute(&mut *tx)
        .await?;
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "undeliver",
                entity_type: ENTITY,
                entity_id: Some(id),
                summary: format!(
                    "Teslim geri alındı: {} ({}, {}) · neden: {reason}",
                    invoice.invoice_no,
                    before.delivered_at.unwrap_or_default(),
                    before.delivered_by.unwrap_or_default()
                ),
                changes: None,
            },
        )
        .await?;
    }
    let delivery = delivery_of(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(delivery))
}

// ---------------------------------------------------------------------------
// Teslimat listesi
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct ListQuery {
    /// `preparing` (varsayılan) ya da `delivered`.
    status: Option<String>,
    /// Fatura numarası, matbu numara ya da müşteri adı.
    #[serde(default)]
    q: String,
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id: Uuid,
    invoice_no: Option<String>,
    form_no: Option<i32>,
    e_invoice_no: Option<String>,
    invoice_date: Date,
    customer_id: Uuid,
    customer_name: String,
    customer_address: Option<String>,
    currency: String,
    gross_amount: Decimal,
    line_count: i64,
    quantity: i64,
    pending_quantity: i64,
    delivered_at: Option<String>,
    delivered_by: Option<String>,
}

/// Kesinleşmiş faturalar teslim durumuna göre. Hazırlananlar en eski faturadan, teslim
/// edilenler en son teslimden başlar.
async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<DeliverySummary>>, ApiError> {
    let mut errors = input::Errors::default();
    let status = match query.status.as_deref().map(str::trim) {
        None | Some("") | Some("preparing") => "preparing",
        Some("delivered") => "delivered",
        Some(_) => {
            errors.add("status", "Durum preparing ya da delivered olmalı.");
            "preparing"
        }
    };
    errors.finish()?;
    let rows: Vec<SummaryRow> = sqlx::query_as(concat!(
        "SELECT i.id, i.invoice_no, i.form_no, e.number AS e_invoice_no, i.invoice_date,
                i.customer_id,
                p.name AS customer_name, p.address AS customer_address, i.currency, i.gross_amount,
                (SELECT count(*) FROM sales_invoice_lines l WHERE l.invoice_id = i.id) AS line_count,
                (SELECT coalesce(sum(l.quantity), 0)::bigint FROM sales_invoice_lines l
                  WHERE l.invoice_id = i.id) AS quantity,
                (SELECT coalesce(sum(ps.open_quantity), 0)::bigint FROM pending_sales ps
                  WHERE ps.invoice_id = i.id) AS pending_quantity, ",
        local_time!("i.delivered_at"),
        " AS delivered_at, du.display_name AS delivered_by
           FROM sales_invoices i
           JOIN parties p ON p.id = i.customer_id
           LEFT JOIN users du ON du.id = i.delivered_by
           LEFT JOIN e_invoices e ON e.invoice_id = i.id AND e.environment = 'production'
                                 AND e.status <> 'failed'
          WHERE i.status = 'posted' AND i.delivery_status = $1
            AND search_fold(coalesce(i.invoice_no, '') || ' ' || coalesce(i.form_no::text, '')
                            || ' ' || coalesce(e.number, '') || ' ' || p.name) LIKE '%' || search_fold($2) || '%'
          ORDER BY CASE WHEN $1 = 'preparing' THEN i.invoice_date END,
                   i.delivered_at DESC NULLS LAST, i.invoice_no
          LIMIT 300"
    ))
    .bind(status)
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    // Ödenmemiş kısım: teslimden sonra "Tahsilat gir" yalnızca açık faturada görünür.
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut connection = state.db.acquire().await?;
    let open = sales::open_amounts(&mut connection, &ids).await?;
    rows.into_iter()
        .map(|row| {
            Ok(DeliverySummary {
                open_amount: open.get(&row.id).copied().unwrap_or_default(),
                invoice_id: row.id,
                invoice_no: row.invoice_no.unwrap_or_default(),
                form_no: row.form_no.and_then(|n| u32::try_from(n).ok()),
                e_invoice_no: row.e_invoice_no,
                invoice_date: row.invoice_date,
                customer_id: row.customer_id,
                customer_name: row.customer_name,
                customer_address: row.customer_address,
                currency: currency_of(&row.currency)?,
                gross_amount: row.gross_amount,
                line_count: count(row.line_count),
                quantity: count(row.quantity),
                pending_quantity: count(row.pending_quantity),
                delivery: Delivery {
                    delivered_at: row.delivered_at,
                    delivered_by: row.delivered_by,
                },
            })
        })
        .collect::<Result<_, ApiError>>()
        .map(Json)
}

fn currency_of(code: &str) -> Result<Currency, ApiError> {
    code.parse()
        .map_err(|_| ApiError::internal("fatura: geçersiz para birimi"))
}

// ---------------------------------------------------------------------------
// Hazırlık listesi
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct PickingHeader {
    status: String,
    invoice_no: Option<String>,
    form_no: Option<i32>,
    e_invoice_no: Option<String>,
    invoice_date: Date,
    customer_id: Uuid,
    customer_name: String,
    customer_address: Option<String>,
    customer_phone: Option<String>,
    notes: Option<String>,
}

/// Hazırlık listesi: kalemler ve her kalem için hangi partiden kaç adet alınacağı.
async fn picking(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<PickingList>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let header: PickingHeader = sqlx::query_as(
        "SELECT i.status, i.invoice_no, i.form_no, e.number AS e_invoice_no, i.invoice_date,
                i.customer_id, p.name AS customer_name, p.address AS customer_address,
                p.phone AS customer_phone, i.notes
           FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
           LEFT JOIN e_invoices e ON e.invoice_id = i.id AND e.environment = 'production'
                                 AND e.status <> 'failed'
          WHERE i.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(crate::error::missing::sales_invoice)?;
    match header.status.as_str() {
        "draft" => {
            return Err(ApiError::Conflict(
                "Hazırlık listesi fatura kesinleşince çıkar.".to_owned(),
            ));
        }
        "cancelled" => {
            return Err(ApiError::Conflict(
                "İptal edilmiş faturanın hazırlık listesi yok.".to_owned(),
            ));
        }
        _ => {}
    }
    #[allow(clippy::type_complexity)]
    let lines: Vec<(Uuid, String, String, Option<String>, String, i32, i32)> = sqlx::query_as(
        "SELECT l.id, pr.code, l.description, pr.brand, pr.kind, l.quantity,
                coalesce((SELECT ps.open_quantity FROM pending_sales ps WHERE ps.line_id = l.id),
                         0)::int
           FROM sales_invoice_lines l JOIN products pr ON pr.id = l.product_id
          WHERE l.invoice_id = $1
          ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    #[allow(clippy::type_complexity)]
    let lots: Vec<(Uuid, Uuid, Option<String>, Option<Date>, i32)> = sqlx::query_as(
        "SELECT ll.line_id, ll.lot_id, lo.lot_no, lo.expiry_date, ll.quantity
           FROM sales_invoice_line_lots ll
           JOIN sales_invoice_lines l ON l.id = ll.line_id
           JOIN lots lo ON lo.id = ll.lot_id
          WHERE l.invoice_id = $1
          ORDER BY lo.expiry_date NULLS LAST, lo.received_on, lo.id",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let delivery = delivery_of(&mut connection, id).await?;
    let quantity = |n: i32| u32::try_from(n).unwrap_or_default();
    Ok(Json(PickingList {
        invoice_id: id,
        invoice_no: header.invoice_no.unwrap_or_default(),
        form_no: header.form_no.and_then(|n| u32::try_from(n).ok()),
        e_invoice_no: header.e_invoice_no,
        invoice_date: header.invoice_date,
        customer_id: header.customer_id,
        customer_name: header.customer_name,
        customer_address: header.customer_address,
        customer_phone: header.customer_phone,
        notes: header.notes,
        delivery,
        lines: lines
            .into_iter()
            .map(
                |(line_id, code, description, brand, kind, line_quantity, pending)| PickingLine {
                    product_code: code,
                    description,
                    brand,
                    service: kind == "service",
                    quantity: quantity(line_quantity),
                    lots: lots
                        .iter()
                        .filter(|lot| lot.0 == line_id)
                        .map(|(_, lot_id, lot_no, expiry, n)| PickingLot {
                            lot_id: *lot_id,
                            lot_no: lot_no.clone(),
                            expiry_date: *expiry,
                            quantity: quantity(*n),
                        })
                        .collect(),
                    pending_quantity: quantity(pending),
                },
            )
            .collect(),
    }))
}

// ---------------------------------------------------------------------------
// Fatura sureti
// ---------------------------------------------------------------------------

/// Faturanın düz A4 sureti (logolu başlık): müşteriyle paylaşılır. Asıl fatura matbu formdur.
async fn copy_pdf(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let mut connection = state.db.acquire().await?;
    let invoice = sales::load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice.e_invoice.is_some() {
        // e-Fatura'nın sureti yoktur; müşteriye aslı gider.
        drop(connection);
        return crate::e_invoice::pdf::invoice_pdf(&state, &invoice).await;
    }
    if invoice.status != DocumentStatus::Posted {
        return Err(ApiError::Conflict(
            "Yalnızca kesinleşmiş faturanın sureti alınır.".to_owned(),
        ));
    }
    let company = settings::load(&state.db).await?.fields;
    #[allow(clippy::type_complexity)]
    let customer: (
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as(
        "SELECT name, address, tax_office, tax_no, phone FROM parties WHERE id = $1",
    )
    .bind(invoice.customer_id)
    .fetch_one(&mut *connection)
    .await?;
    let printed_at: String = sqlx::query_scalar(concat!("SELECT ", local_time!("now()")))
        .fetch_one(&mut *connection)
        .await?;
    let tax = |office: Option<String>, no: Option<String>| {
        [office, no]
            .into_iter()
            .flatten()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let mut lines = Vec::with_capacity(invoice.lines.len());
    for line in &invoice.lines {
        lines.push(FormLine {
            code: line.product_code.clone(),
            description: line.input.description.clone(),
            line: sales::invoice_line(&line.input).map_err(ApiError::internal)?,
        });
    }
    let foreign = invoice.currency != Currency::Try;
    let invoice_no = invoice.invoice_no.clone().unwrap_or_default();
    let copy = InvoiceCopy {
        company: crate::settings::print_header(&company),
        logo: crate::logo::load(&state.db).await?,
        customer: Header {
            name: customer.0,
            address: customer.1.unwrap_or_default(),
            tax: tax(customer.2, customer.3),
            phone: customer.4.unwrap_or_default(),
        },
        invoice_no: invoice_no.clone(),
        form_no: invoice.form_no.map(|n| n.to_string()).unwrap_or_default(),
        date: format::date(invoice.invoice_date),
        due_date: format::date(invoice.due_date),
        currency: invoice.currency,
        rate: invoice
            .rate_try
            .filter(|_| foreign)
            .map(|rate| format!("1 {} = {} TL", invoice.currency, format::decimal(rate, 4)))
            .unwrap_or_default(),
        gross_try: invoice
            .gross_try
            .filter(|_| foreign)
            .map(|amount| format!("{} TL", format::decimal(amount, 2)))
            .unwrap_or_default(),
        notes: invoice.notes.clone().unwrap_or_default(),
        lines,
        printed_at,
    };
    let rendered = tokio::task::spawn_blocking(move || copy.render())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{invoice_no}-suret.pdf\""),
            ),
        ],
        rendered.pdf,
    )
        .into_response())
}
