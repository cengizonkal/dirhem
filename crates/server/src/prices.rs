//! Fiyat önerisi, fiyat geçmişi ve müşteriye özel (anlaşmalı) fiyatlar (PLAN.md 6.5).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, CustomerPrice, CustomerPriceInput, Permission, PriceHistoryRow, PriceSource,
    PriceSuggestion,
};
use dirhem_domain::price::{PriceSource as DomainSource, suggest_price};
use dirhem_domain::{Currency, UnitPrice, format};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/prices/suggest", get(suggest))
        .route("/api/v1/prices/history", get(history))
        .route("/api/v1/customer-prices", get(customer_prices))
        .route(
            "/api/v1/customer-prices/{customer_id}/{product_id}",
            put(save_agreed).delete(delete_agreed),
        )
}

#[derive(Deserialize)]
struct SuggestQuery {
    customer_id: Uuid,
    product_id: Uuid,
    currency: Currency,
}

/// Son kesinleşmiş fatura fiyatı: (fiyat, para birimi, tarih, numara). Dirhem'de fatura yoksa
/// eski programdan aktarılan faturanın (arşiv) kalem fiyatı; aynı gün ikisi de varsa Dirhem'in.
type LastPrice = (Decimal, String, Date, String);

async fn last_invoice_price(
    db: &sqlx::PgPool,
    customer_id: Uuid,
    product_id: Uuid,
    currency: Option<Currency>,
) -> Result<Option<LastPrice>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT unit_price, currency, invoice_date, invoice_no FROM (
             SELECT l.unit_price, i.currency, i.invoice_date, i.invoice_no, 1 AS rank,
                    i.posted_at, l.line_no
               FROM sales_invoice_lines l JOIN sales_invoices i ON i.id = l.invoice_id
              WHERE i.status = 'posted' AND i.customer_id = $1 AND l.product_id = $2
                AND ($3::text IS NULL OR i.currency = $3)
             UNION ALL
             SELECT l.unit_price, i.currency, i.invoice_date, i.legacy_no, 0, NULL, 0
               FROM legacy_invoice_lines l JOIN legacy_invoices i ON i.id = l.invoice_id
              WHERE NOT i.is_cancelled AND i.customer_id = $1 AND l.product_id = $2
                AND l.unit_price IS NOT NULL
                AND ($3::text IS NULL OR i.currency = $3)
         ) prices
         ORDER BY invoice_date DESC, rank DESC, posted_at DESC NULLS LAST, line_no
         LIMIT 1",
    )
    .bind(customer_id)
    .bind(product_id)
    .bind(currency.map(|c| c.code()))
    .fetch_optional(db)
    .await?)
}

/// Öneri: anlaşmalı → son fatura → liste fiyatı; yalnızca faturanın para biriminde.
async fn suggest(
    State(state): State<AppState>,
    Query(query): Query<SuggestQuery>,
) -> Result<Json<Option<PriceSuggestion>>, ApiError> {
    let agreed: Option<(Decimal, String)> = sqlx::query_as(
        "SELECT unit_price, currency FROM customer_prices WHERE customer_id = $1 AND product_id = $2",
    )
    .bind(query.customer_id)
    .bind(query.product_id)
    .fetch_optional(&state.db)
    .await?;
    let last = last_invoice_price(
        &state.db,
        query.customer_id,
        query.product_id,
        Some(query.currency),
    )
    .await?;
    let list: Option<(Option<Decimal>, String)> =
        sqlx::query_as("SELECT list_price, default_currency FROM products WHERE id = $1")
            .bind(query.product_id)
            .fetch_optional(&state.db)
            .await?;

    let price = |amount: Decimal, currency: &str| {
        currency
            .parse::<Currency>()
            .ok()
            .and_then(|c| UnitPrice::new(amount.normalize(), c).ok())
    };
    let suggestion = suggest_price(
        query.currency,
        agreed.as_ref().and_then(|(a, c)| price(*a, c)),
        last.as_ref().and_then(|(a, c, ..)| price(*a, c)),
        list.as_ref().and_then(|(a, c)| a.and_then(|a| price(a, c))),
    );
    Ok(Json(suggestion.map(|s| {
        let from_invoice = s.source == DomainSource::LastInvoice;
        PriceSuggestion {
            unit_price: s.price.amount().normalize(),
            source: match s.source {
                DomainSource::Agreed => PriceSource::Agreed,
                DomainSource::LastInvoice => PriceSource::LastInvoice,
                DomainSource::ListPrice => PriceSource::ListPrice,
            },
            invoice_date: last
                .as_ref()
                .filter(|_| from_invoice)
                .map(|(_, _, d, _)| *d),
            invoice_no: last
                .as_ref()
                .filter(|_| from_invoice)
                .map(|(.., no)| no.clone()),
        }
    })))
}

#[derive(Deserialize)]
struct HistoryQuery {
    customer_id: Uuid,
    product_id: Uuid,
}

/// Ürünün bu müşteriye kesilmiş son 20 fiyatı. Öneriyle aynı kaynaklardan
/// (`last_invoice_price`): Dirhem'de kesilen faturalar ve eski programdan aktarılan faturaların
/// (eski fatura) fiyatlı kalemleri; aynı gün ikisi de varsa Dirhem'inki önce.
async fn history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<PriceHistoryRow>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, Date, String, Decimal, Decimal, i32, bool)> = sqlx::query_as(
        "SELECT id, invoice_no, invoice_date, currency, unit_price, discount_percent, quantity,
                legacy
           FROM (
             SELECT i.id, i.invoice_no, i.invoice_date, i.currency, l.unit_price,
                    l.discount_percent, l.quantity, false AS legacy, i.posted_at, l.line_no
               FROM sales_invoice_lines l JOIN sales_invoices i ON i.id = l.invoice_id
              WHERE i.status = 'posted' AND i.customer_id = $1 AND l.product_id = $2
             UNION ALL
             SELECT i.id, i.legacy_no, i.invoice_date, i.currency, l.unit_price, 0,
                    l.quantity, true, NULL, 0
               FROM legacy_invoice_lines l JOIN legacy_invoices i ON i.id = l.invoice_id
              WHERE NOT i.is_cancelled AND i.customer_id = $1 AND l.product_id = $2
                AND l.unit_price IS NOT NULL
           ) prices
          ORDER BY invoice_date DESC, legacy, posted_at DESC NULLS LAST, line_no
          LIMIT 20",
    )
    .bind(query.customer_id)
    .bind(query.product_id)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(
            |(id, no, date, currency, price, discount, quantity, legacy)| {
                Ok(PriceHistoryRow {
                    invoice_id: id,
                    invoice_no: no,
                    invoice_date: date,
                    currency: currency
                        .parse()
                        .map_err(|_| ApiError::internal("fatura: geçersiz para birimi"))?,
                    unit_price: price.normalize(),
                    discount_percent: discount.normalize(),
                    quantity: u32::try_from(quantity).unwrap_or_default(),
                    legacy,
                })
            },
        )
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct CustomerQuery {
    customer_id: Uuid,
}

/// Müşterinin anlaşmalı fiyat listesi, son fatura fiyatıyla yan yana.
async fn customer_prices(
    State(state): State<AppState>,
    Query(query): Query<CustomerQuery>,
) -> Result<Json<Vec<CustomerPrice>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, String, Decimal, Option<Decimal>, String)> = sqlx::query_as(
        "SELECT cp.product_id,
                p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                cp.currency, cp.unit_price,
                (SELECT l.unit_price FROM sales_invoice_lines l
                   JOIN sales_invoices i ON i.id = l.invoice_id
                  WHERE i.status = 'posted' AND i.customer_id = cp.customer_id
                    AND l.product_id = cp.product_id AND i.currency = cp.currency
                  ORDER BY i.invoice_date DESC, i.posted_at DESC LIMIT 1),
                u.display_name
           FROM customer_prices cp
           JOIN products p ON p.id = cp.product_id
           JOIN users u ON u.id = cp.updated_by
          WHERE cp.customer_id = $1
          ORDER BY p.name COLLATE \"tr-x-icu\", p.code",
    )
    .bind(query.customer_id)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|(product_id, product, currency, price, last, by)| {
            Ok(CustomerPrice {
                product_id,
                product,
                currency: currency
                    .parse()
                    .map_err(|_| ApiError::internal("fiyat: geçersiz para birimi"))?,
                unit_price: price.normalize(),
                last_invoice_price: last.map(|p| p.normalize()),
                updated_by: by,
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Serialize)]
struct AuditedPrice {
    currency: Currency,
    unit_price: Decimal,
}

async fn save_agreed(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path((customer_id, product_id)): Path<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<CustomerPriceInput>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let price = input.unit_price.normalize();
    let mut errors = input::Errors::default();
    errors.decimal(
        "unit_price",
        price,
        "Fiyat",
        4,
        Decimal::from(100_000_000_000_000_u64),
    );
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let names: Option<(String, String)> = sqlx::query_as(
        "SELECT c.name, p.name || ' · ' || p.code FROM parties c, products p
          WHERE c.id = $1 AND c.is_customer AND p.id = $2",
    )
    .bind(customer_id)
    .bind(product_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (customer, product) = names.ok_or(ApiError::NotFound)?;
    let old: Option<(String, Decimal)> = sqlx::query_as(
        "SELECT currency, unit_price FROM customer_prices
          WHERE customer_id = $1 AND product_id = $2 FOR UPDATE",
    )
    .bind(customer_id)
    .bind(product_id)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO customer_prices (customer_id, product_id, currency, unit_price, updated_by)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (customer_id, product_id) DO UPDATE
            SET currency = $3, unit_price = $4, updated_at = now(), updated_by = $5",
    )
    .bind(customer_id)
    .bind(product_id)
    .bind(input.currency.code())
    .bind(price)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let label = format!(
        "{customer} · {product}: {} {}",
        format::unit_price(price),
        input.currency
    );
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "customer_price",
            entity_id: Some(customer_id),
            noun: "Anlaşmalı fiyat",
            label: &label,
        },
        old.map(|(currency, price)| AuditedPrice {
            currency: currency.parse().unwrap_or(Currency::Eur),
            unit_price: price.normalize(),
        })
        .as_ref(),
        &AuditedPrice {
            currency: input.currency,
            unit_price: price,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn delete_agreed(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path((customer_id, product_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let mut tx = state.db.begin().await?;
    let removed: Option<(String, String)> = sqlx::query_as(
        "DELETE FROM customer_prices cp USING parties c, products p
          WHERE cp.customer_id = $1 AND cp.product_id = $2 AND c.id = cp.customer_id
            AND p.id = cp.product_id
         RETURNING c.name, p.name || ' · ' || p.code",
    )
    .bind(customer_id)
    .bind(product_id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((customer, product)) = removed {
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "delete",
                entity_type: "customer_price",
                entity_id: Some(customer_id),
                summary: format!("Anlaşmalı fiyat kaldırıldı: {customer} · {product}"),
                changes: None,
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}
