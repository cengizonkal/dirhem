//! Parti ve stok listesi (salt okunur) ve genel arama.

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, LotCost, LotSource, LotSourceKind, LotStock, Permission, SearchHit, SearchResults,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use time::Date;
use uuid::Uuid;

use crate::error::ApiError;
use crate::{AppState, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/stock", get(lots))
        .route("/api/v1/search", get(search))
}

#[derive(Deserialize)]
struct StockQuery {
    /// Ürün adı, marka ya da kodda aranacak metin.
    #[serde(default)]
    q: String,
    /// Miktarı sıfıra inmiş partiler de listelensin mi.
    #[serde(default)]
    include_empty: bool,
    /// Yalnızca bu ürünün partileri (fatura satırında parti seçimi).
    product_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct LotRow {
    lot_id: Uuid,
    product_id: Uuid,
    product_code: String,
    product_name: String,
    product_brand: Option<String>,
    expiry_date: Option<Date>,
    days_left: Option<i32>,
    lot_no: Option<String>,
    received_on: Date,
    quantity: i32,
    cost_currency: String,
    unit_cost_orig: Decimal,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
    cost_is_estimated: bool,
    source_type: String,
    source_id: Uuid,
}

/// Partiyi açan kaydın türü; bilinmeyen tür yok sayılır (bağlantı gösterilmez).
fn lot_source(source_type: &str, id: Uuid) -> Option<LotSource> {
    let kind = match source_type {
        "opening" => LotSourceKind::Opening,
        "purchase" => LotSourceKind::Purchase,
        "loan" => LotSourceKind::Loan,
        "production" => LotSourceKind::Production,
        "count" => LotSourceKind::Count,
        _ => return None,
    };
    Some(LotSource { kind, id })
}

/// Partiler: ürün adına, sonra SKT'ye göre (SKT'si en yakın önce; satışta önerilecek sıra).
async fn lots(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<StockQuery>,
) -> Result<Json<Vec<LotStock>>, ApiError> {
    let rows: Vec<LotRow> = sqlx::query_as(
        "SELECT l.id AS lot_id, p.id AS product_id, p.code AS product_code, p.name AS product_name,
                p.brand AS product_brand, l.expiry_date,
                l.expiry_date - (now() AT TIME ZONE
                    coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date AS days_left,
                l.lot_no, l.received_on, b.quantity,
                l.cost_currency, l.unit_cost_orig, l.unit_cost_try, l.unit_cost_eur,
                l.cost_is_estimated, l.source_type, l.source_id
           FROM lots l
           JOIN lot_balances b ON b.lot_id = l.id
           JOIN products p ON p.id = l.product_id
          WHERE ($1 OR b.quantity > 0)
            AND ($3::uuid IS NULL OR l.product_id = $3)
            AND search_fold(p.name || ' ' || coalesce(p.brand, '') || ' ' || p.code)
                LIKE '%' || search_fold($2) || '%'
          ORDER BY p.name COLLATE \"tr-x-icu\", p.code, l.expiry_date NULLS LAST, l.received_on
          LIMIT 2000",
    )
    .bind(query.include_empty)
    .bind(input::like_needle(&query.q))
    .bind(query.product_id)
    .fetch_all(&state.db)
    .await?;
    let show_cost = user.can(Permission::CostView);
    rows.into_iter()
        .map(|row| {
            let corrupt = || ApiError::internal(format!("parti {}: geçersiz kayıt", row.lot_id));
            Ok(LotStock {
                cost: if show_cost {
                    Some(LotCost {
                        currency: row.cost_currency.parse().map_err(|_| corrupt())?,
                        unit_cost: row.unit_cost_orig.normalize(),
                        unit_cost_try: row.unit_cost_try.normalize(),
                        unit_cost_eur: row.unit_cost_eur.normalize(),
                        estimated: row.cost_is_estimated,
                    })
                } else {
                    None
                },
                quantity: u32::try_from(row.quantity).map_err(|_| corrupt())?,
                lot_id: row.lot_id,
                product_id: row.product_id,
                product_code: row.product_code,
                product_name: row.product_name,
                product_brand: row.product_brand,
                expiry_date: row.expiry_date,
                days_left: row.days_left,
                lot_no: row.lot_no,
                received_on: row.received_on,
                source: lot_source(&row.source_type, row.source_id),
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct SearchQuery {
    #[serde(default)]
    q: String,
}

/// Genel arama kutusu: ürün ve cari. Fatura ve matbu numarası Faz 2'de eklenir.
async fn search(
    State(state): State<AppState>,
    Query(query): Query<SearchQuery>,
) -> Result<Json<SearchResults>, ApiError> {
    let needle = input::like_needle(&query.q);
    if needle.chars().count() < 2 {
        return Ok(Json(SearchResults {
            products: Vec::new(),
            parties: Vec::new(),
            invoices: Vec::new(),
            legacy_invoices: Vec::new(),
            quotes: Vec::new(),
            payments: Vec::new(),
            cheques: Vec::new(),
        }));
    }
    // Aktif kayıtlar önce; adın başında geçen eşleşme içinde geçenden önce.
    let products: Vec<(Uuid, String, Option<String>, String, bool)> = sqlx::query_as(
        "SELECT id, name, brand, code, is_active FROM products
          WHERE search_fold(name || ' ' || coalesce(brand, '') || ' ' || code)
                LIKE '%' || search_fold($1) || '%'
          ORDER BY is_active DESC,
                   search_fold(name) LIKE search_fold($1) || '%' DESC,
                   name COLLATE \"tr-x-icu\"
          LIMIT 8",
    )
    .bind(&needle)
    .fetch_all(&state.db)
    .await?;
    let parties: Vec<(Uuid, String, bool, bool, bool)> = sqlx::query_as(
        "SELECT id, name, is_customer, is_supplier, is_active FROM parties
          WHERE (is_customer OR is_supplier)
            AND search_fold(name || ' ' || coalesce(tax_no, '') || ' ' || coalesce(phone, ''))
                LIKE '%' || search_fold($1) || '%'
          ORDER BY is_active DESC,
                   search_fold(name) LIKE search_fold($1) || '%' DESC,
                   name COLLATE \"tr-x-icu\"
          LIMIT 8",
    )
    .bind(&needle)
    .fetch_all(&state.db)
    .await?;

    // Faturalar: program numarası (KM-2026-00236 ya da yalnızca 236) ve matbu numara.
    #[allow(clippy::type_complexity)]
    let invoices: Vec<(
        Uuid,
        Option<String>,
        Option<i32>,
        Option<String>,
        String,
        String,
        Date,
        Decimal,
        String,
    )> = sqlx::query_as(
        "SELECT i.id, i.invoice_no, i.form_no, e.number, i.status, p.name, i.invoice_date,
                    i.gross_amount, i.currency
               FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
               LEFT JOIN e_invoices e ON e.invoice_id = i.id AND e.environment = 'production'
                                     AND e.status <> 'failed'
              WHERE i.status <> 'draft'
                AND (i.invoice_no ILIKE '%' || $1 || '%' OR i.form_no::text = $1
                     OR e.number ILIKE '%' || $1 || '%')
              ORDER BY i.invoice_date DESC, i.invoice_no DESC
              LIMIT 8",
    )
    .bind(query.q.trim())
    .fetch_all(&state.db)
    .await?;

    // Eski faturalar: eski numara (KM-2026-00143, GEC-…) ya da matbu numara.
    #[allow(clippy::type_complexity)]
    let legacy: Vec<(
        Uuid,
        String,
        Option<i32>,
        String,
        Date,
        Decimal,
        String,
        bool,
    )> = sqlx::query_as(
        "SELECT i.id, i.legacy_no, i.form_no, coalesce(p.name, i.customer_name),
                    i.invoice_date, i.gross_amount, i.currency, i.is_cancelled
               FROM legacy_invoices i LEFT JOIN parties p ON p.id = i.customer_id
              WHERE i.legacy_no ILIKE '%' || $1 || '%' OR i.form_no::text = $1
              ORDER BY i.invoice_date DESC, i.legacy_no DESC
              LIMIT 8",
    )
    .bind(query.q.trim())
    .fetch_all(&state.db)
    .await?;

    // Teklif ve proformalar: numara (TK-2026-0007 ya da yalnızca 7).
    #[allow(clippy::type_complexity)]
    let quotes: Vec<(Uuid, String, String, String, String, Date, Decimal, String)> = sqlx::query_as(
        "SELECT q.id, q.quote_no, q.kind, q.status, p.name, q.quote_date, q.gross_amount, q.currency
           FROM quotes q JOIN parties p ON p.id = q.customer_id
          WHERE q.quote_no ILIKE '%' || $1 || '%'
          ORDER BY q.quote_date DESC, q.quote_no DESC
          LIMIT 8",
    )
    .bind(query.q.trim())
    .fetch_all(&state.db)
    .await?;

    // Tahsilat, ödeme ve çekler: numara.
    let (payments, cheques) = crate::payments::search_hits(&state.db, &needle).await?;

    let passive = |active: bool| if active { "" } else { " · pasif" };
    Ok(Json(SearchResults {
        payments,
        cheques,
        products: products
            .into_iter()
            .map(|(id, name, brand, code, active)| SearchHit {
                id,
                label: match brand {
                    Some(brand) => format!("{name} · {brand} · {code}"),
                    None => format!("{name} · {code}"),
                },
                detail: format!("Ürün{}", passive(active)),
            })
            .collect(),
        parties: parties
            .into_iter()
            .map(|(id, name, customer, supplier, active)| SearchHit {
                id,
                label: name,
                detail: format!(
                    "{}{}",
                    match (customer, supplier) {
                        (true, true) => "Müşteri ve tedarikçi",
                        (true, false) => "Müşteri",
                        _ => "Tedarikçi",
                    },
                    passive(active)
                ),
            })
            .collect(),
        invoices: invoices
            .into_iter()
            .map(
                |(id, no, form_no, e_invoice_no, status, customer, date, gross, currency)| {
                    SearchHit {
                        id,
                        label: format!(
                            "{}{} · {customer}",
                            no.unwrap_or_default(),
                            form_no
                                .map(|n| format!(" · matbu no {n}"))
                                .or_else(|| e_invoice_no.map(|no| format!(" · e-Fatura {no}")))
                                .unwrap_or_default()
                        ),
                        detail: format!(
                            "Fatura · {} · {} {currency}{}",
                            dirhem_domain::format::date(date),
                            dirhem_domain::format::decimal(gross, 2),
                            if status == "cancelled" {
                                " · iptal"
                            } else {
                                ""
                            }
                        ),
                    }
                },
            )
            .collect(),
        quotes: quotes
            .into_iter()
            .map(
                |(id, no, kind, status, customer, date, gross, currency)| SearchHit {
                    id,
                    label: format!("{no} · {customer}"),
                    detail: format!(
                        "{} · {} · {} {currency} · {}",
                        dirhem_api_types::QuoteKind::from_db(&kind).map_or("Teklif", |k| k.label()),
                        dirhem_domain::format::date(date),
                        dirhem_domain::format::decimal(gross, 2),
                        dirhem_api_types::QuoteStatus::from_db(&status)
                            .map_or(status.as_str(), |s| s.label())
                    ),
                },
            )
            .collect(),
        legacy_invoices: legacy
            .into_iter()
            .map(
                |(id, no, form_no, customer, date, gross, currency, cancelled)| SearchHit {
                    id,
                    label: format!(
                        "{no}{} · {customer}",
                        form_no
                            .map(|n| format!(" · matbu no {n}"))
                            .unwrap_or_default()
                    ),
                    detail: format!(
                        "Eski fatura · {} · {} {currency}{}",
                        dirhem_domain::format::date(date),
                        dirhem_domain::format::decimal(gross, 2),
                        if cancelled { " · iptal" } else { "" }
                    ),
                },
            )
            .collect(),
    }))
}

/// Partinin birim maliyeti (`lots` satırındaki sütunlardan).
pub fn unit_cost_of(
    cost_currency: &str,
    unit_cost_orig: Decimal,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
) -> Result<dirhem_domain::stock::UnitCost, ApiError> {
    use dirhem_domain::{Currency, UnitPrice};
    let currency: Currency = cost_currency
        .parse()
        .map_err(|_| ApiError::internal("parti: geçersiz maliyet para birimi"))?;
    let price = |amount: Decimal, currency| {
        UnitPrice::new(amount.normalize(), currency).map_err(|e| ApiError::internal(e.to_string()))
    };
    dirhem_domain::stock::UnitCost::new(
        price(unit_cost_orig, currency)?,
        price(unit_cost_try, Currency::Try)?,
        price(unit_cost_eur, Currency::Eur)?,
    )
    .map_err(|e| ApiError::internal(e.to_string()))
}
