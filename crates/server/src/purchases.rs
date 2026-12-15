//! Alış faturası (PLAN.md 6.6; Faz 2 3.5).
//!
//! Yerel alış (KKTC, Türkiye): her kalem kesinleşince bir parti açar (ürün + SKT + maliyet),
//! stoğa girer ve fiş 153 / 191 / 320 yazılır. İthalat dosyasına bağlı faturaların mal girişi
//! ithalat akışındadır (`imports.rs`): avans kapanışı ve masraf dağıtımı orada.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelPurchaseInvoice, CurrentUser, DocumentStatus, LastPurchasePrice, PaymentDirection,
    Permission, PurchaseInvoice, PurchaseInvoiceInput, PurchaseInvoiceSummary, PurchaseLine,
    PurchaseLineInput,
};
use dirhem_domain::invoice::{self, Line, LineAmounts};
use dirhem_domain::posting::{
    AccountRef, Post, PurchaseInvoice as PurchasePosting, PurchaseLine as PostingLine, RuleKey,
};
use dirhem_domain::stock::UnitCost;
use dirhem_domain::{Currency, DocumentRates, Money, Quantity, VatRate, format};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, payments, rates, settings};

pub const DOC_TYPE: &str = "purchase_invoice";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/purchase-invoices", get(list))
        .route("/api/v1/purchase-invoices/last-price", get(last_price))
        .route(
            "/api/v1/purchase-invoices/{id}",
            get(one).put(save_draft).delete(delete_draft),
        )
        .route("/api/v1/purchase-invoices/{id}/post", post(post_invoice))
        .route("/api/v1/purchase-invoices/{id}/cancel", post(cancel))
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct HeaderRow {
    id: Uuid,
    status: String,
    supplier_id: Uuid,
    supplier_name: String,
    supplier_invoice_no: String,
    invoice_date: Date,
    due_date: Date,
    received_on: Option<Date>,
    currency: String,
    import_file_id: Option<Uuid>,
    prices_include_vat: bool,
    rate_try: Decimal,
    eur_rate_try: Decimal,
    net_amount: Decimal,
    vat_amount: Decimal,
    gross_amount: Decimal,
    gross_try: Decimal,
    gross_eur: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
    incoming_code: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct LineRow {
    id: Uuid,
    product_id: Uuid,
    product_code: String,
    product_name: String,
    quantity: i32,
    unit_price: Decimal,
    vat_percent: Decimal,
    net_amount: Decimal,
    vat_amount: Decimal,
    expiry_date: Option<Date>,
    lot_no: Option<String>,
    lot_id: Option<Uuid>,
    unit_cost: Option<Decimal>,
}

pub fn status_of(text: &str) -> Result<DocumentStatus, ApiError> {
    match text {
        "draft" => Ok(DocumentStatus::Draft),
        "posted" => Ok(DocumentStatus::Posted),
        "cancelled" => Ok(DocumentStatus::Cancelled),
        other => Err(ApiError::internal(format!(
            "bilinmeyen belge durumu: {other}"
        ))),
    }
}

/// Kesinleşmiş alışların ödenmemiş kısımları, fatura para biriminde. Ödeme ekranının ve vade
/// listesinin kullandığı hesapla aynıdır (`payments::open_documents`): kesinleşmiş ödemelerin
/// (ithalat dosyasının ön ödemeleri dahil) geri alınmamış eşleştirmeleri düşülür. Taslak ve iptal
/// alış sonuçta yer almaz.
pub(crate) async fn open_amounts(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Decimal>, ApiError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(
        payments::open_documents(connection, PaymentDirection::Out, Some(ids), None, false)
            .await?
            .into_iter()
            .map(|document| (document.id, document.open.original.amount()))
            .collect(),
    )
}

pub async fn load(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<PurchaseInvoice>, ApiError> {
    let header: Option<HeaderRow> = sqlx::query_as(
        "SELECT i.id, i.status, i.supplier_id, p.name AS supplier_name, i.supplier_invoice_no,
                i.invoice_date, i.due_date, i.received_on, i.currency, i.import_file_id,
                i.prices_include_vat, i.rate_try, i.eur_rate_try, i.net_amount, i.vat_amount,
                i.gross_amount, i.gross_try, i.gross_eur, i.notes, i.cancel_reason,
                (SELECT x.code FROM incoming_e_invoices x WHERE x.purchase_id = i.id LIMIT 1)
                    AS incoming_code
           FROM purchase_invoices i JOIN parties p ON p.id = i.supplier_id
          WHERE i.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(header) = header else {
        return Ok(None);
    };
    let lines: Vec<LineRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, pr.code AS product_code, pr.name AS product_name, l.quantity,
                l.unit_price, l.vat_percent, l.net_amount, l.vat_amount, l.expiry_date, l.lot_no,
                pl.lot_id, lo.unit_cost_orig AS unit_cost
           FROM purchase_invoice_lines l
           JOIN products pr ON pr.id = l.product_id
           LEFT JOIN purchase_line_lots pl ON pl.line_id = l.id
           LEFT JOIN lots lo ON lo.id = pl.lot_id
          WHERE l.invoice_id = $1 ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let status = status_of(&header.status)?;
    let posted = status != DocumentStatus::Draft;
    let open_amount = if status == DocumentStatus::Posted {
        open_amounts(&mut *connection, &[id])
            .await?
            .get(&id)
            .copied()
    } else {
        None
    };
    Ok(Some(PurchaseInvoice {
        id: header.id,
        status,
        supplier_id: header.supplier_id,
        supplier_name: header.supplier_name,
        supplier_invoice_no: header.supplier_invoice_no,
        invoice_date: header.invoice_date,
        due_date: header.due_date,
        received_on: header.received_on,
        currency: header
            .currency
            .parse()
            .map_err(|_| ApiError::internal("alış: geçersiz para birimi"))?,
        import_file_id: header.import_file_id,
        prices_include_vat: header.prices_include_vat,
        net_amount: header.net_amount,
        vat_amount: header.vat_amount,
        gross_amount: header.gross_amount,
        rate_try: posted.then_some(header.rate_try.normalize()),
        eur_rate_try: posted.then_some(header.eur_rate_try.normalize()),
        gross_try: posted.then_some(header.gross_try),
        gross_eur: posted.then_some(header.gross_eur),
        notes: header.notes,
        cancel_reason: header.cancel_reason,
        incoming_code: header.incoming_code,
        open_amount,
        lines: lines
            .into_iter()
            .map(|line| PurchaseLine {
                input: PurchaseLineInput {
                    id: line.id,
                    product_id: line.product_id,
                    quantity: u32::try_from(line.quantity).unwrap_or_default(),
                    unit_price: line.unit_price.normalize(),
                    vat_percent: line.vat_percent.normalize(),
                    expiry_date: line.expiry_date,
                    lot_no: line.lot_no,
                },
                product_code: line.product_code,
                product_name: line.product_name,
                net_amount: line.net_amount,
                vat_amount: line.vat_amount,
                lot_id: line.lot_id,
                unit_cost: line.unit_cost.map(|c| c.normalize()),
            })
            .collect(),
    }))
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<PurchaseInvoice>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    status: Option<String>,
    supplier_id: Option<Uuid>,
    import_file_id: Option<Uuid>,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<PurchaseInvoiceSummary>>, ApiError> {
    let mut connection = state.db.acquire().await?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, Uuid, String, String, Date, Date, String, Decimal, Option<Uuid>)> =
        sqlx::query_as(
            "SELECT i.id, i.status, i.supplier_id, p.name, i.supplier_invoice_no, i.invoice_date,
                    i.due_date, i.currency, i.gross_amount, i.import_file_id
               FROM purchase_invoices i JOIN parties p ON p.id = i.supplier_id
              WHERE ($1::text IS NULL OR i.status = $1)
                AND ($2::uuid IS NULL OR i.supplier_id = $2)
                AND ($3::uuid IS NULL OR i.import_file_id = $3)
                AND search_fold(i.supplier_invoice_no || ' ' || p.name) LIKE '%' || search_fold($4) || '%'
              ORDER BY i.status = 'draft' DESC, i.invoice_date DESC
              LIMIT 500",
        )
        .bind(query.status.filter(|s| !s.trim().is_empty()))
        .bind(query.supplier_id)
        .bind(query.import_file_id)
        .bind(input::like_needle(&query.q))
        .fetch_all(&mut *connection)
        .await?;
    let posted: Vec<Uuid> = rows
        .iter()
        .filter(|row| row.1 == "posted")
        .map(|row| row.0)
        .collect();
    let open = open_amounts(&mut connection, &posted).await?;
    rows.into_iter()
        .map(
            |(
                id,
                status,
                supplier_id,
                supplier_name,
                no,
                date,
                due,
                currency,
                gross,
                import_file_id,
            )| {
                Ok(PurchaseInvoiceSummary {
                    id,
                    status: status_of(&status)?,
                    supplier_id,
                    supplier_name,
                    supplier_invoice_no: no,
                    invoice_date: date,
                    due_date: due,
                    currency: currency
                        .parse()
                        .map_err(|_| ApiError::internal("alış: geçersiz para birimi"))?,
                    gross_amount: gross,
                    import_file_id,
                    open_amount: open.get(&id).copied(),
                })
            },
        )
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct LastPriceQuery {
    product_id: Uuid,
    supplier_id: Option<Uuid>,
}

/// Ürünün son alış fiyatı (yeni alışta birim fiyatın altında öneri). Kesinleşmiş alışlardan;
/// tedarikçi verilmişse önce onun son alışı, yoksa herhangi bir tedarikçininki. Hiç alınmadıysa
/// `null`.
async fn last_price(
    State(state): State<AppState>,
    Query(query): Query<LastPriceQuery>,
) -> Result<Json<Option<LastPurchasePrice>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(Decimal, bool, Decimal, String, Date, Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT l.unit_price, i.prices_include_vat, l.vat_percent, i.currency, i.invoice_date,
                i.id, i.supplier_id, p.name
           FROM purchase_invoice_lines l
           JOIN purchase_invoices i ON i.id = l.invoice_id
           JOIN parties p ON p.id = i.supplier_id
          WHERE l.product_id = $1 AND i.status = 'posted'
          ORDER BY coalesce(i.supplier_id = $2, false) DESC, i.invoice_date DESC,
                   i.posted_at DESC NULLS LAST, l.line_no
          LIMIT 1",
    )
    .bind(query.product_id)
    .bind(query.supplier_id)
    .fetch_optional(&state.db)
    .await?;
    row.map(
        |(
            unit_price,
            prices_include_vat,
            vat_percent,
            currency,
            invoice_date,
            invoice_id,
            supplier_id,
            supplier_name,
        )| {
            Ok(LastPurchasePrice {
                unit_price: unit_price.normalize(),
                prices_include_vat,
                vat_percent: vat_percent.normalize(),
                currency: currency
                    .parse()
                    .map_err(|_| ApiError::internal("alış: geçersiz para birimi"))?,
                invoice_date,
                invoice_id,
                supplier_id,
                supplier_name,
            })
        },
    )
    .transpose()
    .map(Json)
}

// ---------------------------------------------------------------------------
// Taslak
// ---------------------------------------------------------------------------

/// Alış kaleminin tutarları: iskonto yok (fatura net fiyatla girilir). `prices_include_vat`:
/// birim fiyat KDV dahil yazıldı; KDV kalemin KDV dahil tutarının içinden çıkar.
pub fn line_amounts(
    line: &PurchaseLineInput,
    currency: Currency,
    prices_include_vat: bool,
) -> Result<LineAmounts, String> {
    let line = Line {
        quantity: line.quantity,
        unit_price: line.unit_price,
        discount_percent: Decimal::ZERO,
        vat_rate: VatRate::from_percent(line.vat_percent).map_err(|e| e.to_string())?,
    };
    if prices_include_vat {
        line.amounts_vat_included(currency)
    } else {
        line.amounts(currency)
    }
    .map_err(|e| e.to_string())
}

/// Tutarları belgeden alınan (ya da taslağa yazılmış) kalem.
fn given_amounts(
    net: Decimal,
    vat: Decimal,
    vat_percent: Decimal,
    currency: Currency,
) -> Result<LineAmounts, String> {
    let money = |amount| Money::new(amount, currency).map_err(|e| e.to_string());
    Ok(LineAmounts {
        list: money(net)?,
        discount: money(Decimal::ZERO)?,
        net: money(net)?,
        vat: money(vat)?,
        vat_rate: VatRate::from_percent(vat_percent).map_err(|e| e.to_string())?,
    })
}

/// Değişiklik geçmişinde birim fiyatların biçimi.
fn unit_prices_text(prices_include_vat: bool) -> &'static str {
    if prices_include_vat {
        "KDV dahil"
    } else {
        "KDV hariç"
    }
}

#[derive(Serialize)]
struct AuditedDraft {
    supplier: String,
    supplier_invoice_no: String,
    invoice_date: String,
    currency: Currency,
    unit_prices: &'static str,
    lines: usize,
    gross: Decimal,
}

async fn save_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<PurchaseInvoiceInput>,
) -> Result<(StatusCode, Json<PurchaseInvoice>), ApiError> {
    let mut tx = state.db.begin().await?;
    let (created, saved) = write_draft(&state.db, &mut tx, &user, id, input, None).await?;
    tx.commit().await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

/// Taslağı denetler ve `tx` içinde yazar (işlemi çağıran kapatır); yeni taslakta `true`.
/// `given`: kalemlerin KDV hariç tutarı ve KDV'si belgeden alınmıştır (gelen e-Fatura), fiyattan
/// yeniden hesaplanmaz; toplam belgenin toplamına kuruşu kuruşuna eşit kalır.
pub(crate) async fn write_draft(
    db: &sqlx::PgPool,
    tx: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
    mut input: PurchaseInvoiceInput,
    given: Option<&[(Decimal, Decimal)]>,
) -> Result<(bool, PurchaseInvoice), ApiError> {
    input.supplier_invoice_no = input.supplier_invoice_no.trim().to_owned();
    input.notes = input::optional(input.notes);
    for line in &mut input.lines {
        line.unit_price = line.unit_price.normalize();
        line.vat_percent = line.vat_percent.normalize();
        line.lot_no = input::optional(line.lot_no.take());
    }

    let old = load(&mut *tx, id).await?;
    if old
        .as_ref()
        .is_some_and(|o| o.status != DocumentStatus::Draft)
    {
        return Err(ApiError::Conflict(
            "Kesinleşmiş alış değiştirilemez; iptal edip yeniden girin.".to_owned(),
        ));
    }
    let supplier: Option<(String, bool, Option<i32>)> = sqlx::query_as(
        "SELECT name, is_supplier AND is_active, payment_term_days FROM parties WHERE id = $1",
    )
    .bind(input.supplier_id)
    .fetch_optional(&mut *tx)
    .await?;
    let product_ids: Vec<Uuid> = input.lines.iter().map(|l| l.product_id).collect();
    let products: Vec<(Uuid, String, bool)> =
        sqlx::query_as("SELECT id, kind, expiry_tracked FROM products WHERE id = ANY($1)")
            .bind(&product_ids)
            .fetch_all(&mut *tx)
            .await?;

    let mut errors = input::Errors::default();
    let supplier_name = match &supplier {
        Some((name, true, _)) => name.clone(),
        Some(_) => {
            errors.add("supplier_id", "Seçilen cari etkin bir tedarikçi değil.");
            String::new()
        }
        None => {
            errors.add("supplier_id", "Tedarikçi seçin.");
            String::new()
        }
    };
    errors.required(
        "supplier_invoice_no",
        &input.supplier_invoice_no,
        "Tedarikçinin fatura numarası",
        50,
    );
    let term = supplier.as_ref().and_then(|(.., t)| *t).unwrap_or(0);
    let due_date = input
        .due_date
        .unwrap_or(input.invoice_date + Duration::days(i64::from(term)));
    if due_date < input.invoice_date {
        errors.add("due_date", "Vade fatura tarihinden önce olamaz.");
    }
    if given.is_none() && input.lines.len() > 100 {
        errors.add("lines", "Bir alışta en çok 100 kalem olabilir.");
    }
    let mut amounts: Vec<LineAmounts> = Vec::with_capacity(input.lines.len());
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        match products.iter().find(|(pid, ..)| *pid == line.product_id) {
            None => {
                errors.add(&field, "Ürün bulunamadı.");
                continue;
            }
            Some((_, kind, _)) if kind == "service" => {
                errors.add(
                    &field,
                    "Hizmet alışı masraf olarak girilir; burada yalnızca mal.",
                );
                continue;
            }
            Some((.., true)) if line.expiry_date.is_none() => {
                errors.add(&field, "Bu üründe SKT takip ediliyor; SKT'yi girin.");
                continue;
            }
            _ => {}
        }
        if let Some(expiry) = line.expiry_date
            && expiry < input.invoice_date
        {
            errors.add(&field, "SKT fatura tarihinden önce olamaz.");
            continue;
        }
        if line.vat_percent.normalize().scale() > 2 {
            errors.add(&field, "KDV en çok iki ondalık basamak taşır.");
            continue;
        }
        let computed = match given.map(|rows| rows[index]) {
            Some((net, vat)) => given_amounts(net, vat, line.vat_percent, input.currency),
            None => line_amounts(line, input.currency, input.prices_include_vat),
        };
        match computed {
            Ok(line_amounts) => amounts.push(line_amounts),
            Err(message) => errors.add(&field, message),
        }
    }
    errors.finish()?;
    let totals = invoice::totals(input.currency, &amounts)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;
    if let Some(file) = input.import_file_id {
        let open: Option<String> =
            sqlx::query_scalar("SELECT status FROM import_files WHERE id = $1")
                .bind(file)
                .fetch_optional(&mut *tx)
                .await?;
        if open.is_none_or(|s| s == "closed" || s == "cancelled") {
            return Err(ApiError::field(
                "import_file_id",
                "İthalat dosyası bulunamadı ya da kapalı.",
            ));
        }
    }

    let (rate_try, eur_rate_try) =
        rates::provisional_rates(db, input.invoice_date, input.currency).await;
    if old.is_none() {
        sqlx::query(
            "INSERT INTO purchase_invoices (id, supplier_id, supplier_invoice_no, import_file_id,
                                            invoice_date, due_date, received_on, currency, rate_try,
                                            eur_rate_try, net_amount, vat_amount, gross_amount,
                                            notes, created_by, prices_include_vat)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        )
        .bind(id)
        .bind(input.supplier_id)
        .bind(&input.supplier_invoice_no)
        .bind(input.import_file_id)
        .bind(input.invoice_date)
        .bind(due_date)
        .bind(input.received_on)
        .bind(input.currency.code())
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .bind(user.id)
        .bind(input.prices_include_vat)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE purchase_invoices
                SET supplier_id = $2, supplier_invoice_no = $3, import_file_id = $4,
                    invoice_date = $5, due_date = $6, received_on = $7, currency = $8,
                    rate_try = $9, eur_rate_try = $10, net_amount = $11, vat_amount = $12,
                    gross_amount = $13, notes = $14, prices_include_vat = $15
              WHERE id = $1",
        )
        .bind(id)
        .bind(input.supplier_id)
        .bind(&input.supplier_invoice_no)
        .bind(input.import_file_id)
        .bind(input.invoice_date)
        .bind(due_date)
        .bind(input.received_on)
        .bind(input.currency.code())
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .bind(input.prices_include_vat)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM purchase_invoice_lines WHERE invoice_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for (index, (line, line_amounts)) in input.lines.iter().zip(&amounts).enumerate() {
        sqlx::query(
            "INSERT INTO purchase_invoice_lines (id, invoice_id, line_no, product_id, quantity,
                                                 unit_price, vat_percent, net_amount, vat_amount,
                                                 expiry_date, lot_no)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(line.id)
        .bind(id)
        .bind(index as i32 + 1)
        .bind(line.product_id)
        .bind(line.quantity as i32)
        .bind(line.unit_price)
        .bind(line.vat_percent)
        .bind(line_amounts.net.amount())
        .bind(line_amounts.vat.amount())
        .bind(line.expiry_date)
        .bind(&line.lot_no)
        .execute(&mut *tx)
        .await?;
    }

    let audited = AuditedDraft {
        supplier: supplier_name.clone(),
        supplier_invoice_no: input.supplier_invoice_no.clone(),
        invoice_date: format::date(input.invoice_date),
        currency: input.currency,
        unit_prices: unit_prices_text(input.prices_include_vat),
        lines: input.lines.len(),
        gross: totals.gross.amount().normalize(),
    };
    let old_audited = old.as_ref().map(|o| AuditedDraft {
        supplier: o.supplier_name.clone(),
        supplier_invoice_no: o.supplier_invoice_no.clone(),
        invoice_date: format::date(o.invoice_date),
        currency: o.currency,
        unit_prices: unit_prices_text(o.prices_include_vat),
        lines: o.lines.len(),
        gross: o.gross_amount.normalize(),
    });
    let label = format!("{supplier_name} · {}", input.supplier_invoice_no);
    audit::record_save(
        &mut *tx,
        user,
        audit::Card {
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            noun: "Taslak alış",
            label: &label,
        },
        old_audited.as_ref(),
        &audited,
    )
    .await?;
    let saved = load(&mut *tx, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)?;
    Ok((old.is_none(), saved))
}

async fn delete_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let Some(old) = load(&mut tx, id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if old.status != DocumentStatus::Draft {
        return Err(ApiError::Conflict(
            "Kesinleşmiş alış silinemez; iptal edin.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM purchase_invoices WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Taslak alış silindi: {} · {}",
                old.supplier_name, old.supplier_invoice_no
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Kesinleştirme ve iptal
// ---------------------------------------------------------------------------

/// Kesinleştirmenin ortak ön denetimleri; taslağı kilitli olarak döndürür. Belge zaten
/// kesinleşmişse `Ok(Err(belge))` döner (tekrar eden istek).
pub async fn begin_post(
    connection: &mut PgConnection,
    id: Uuid,
    period_lock: Option<Date>,
) -> Result<Result<PurchaseInvoice, PurchaseInvoice>, ApiError> {
    let status: String =
        sqlx::query_scalar("SELECT status FROM purchase_invoices WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *connection)
            .await?
            .ok_or_else(crate::error::missing::purchase_invoice)?;
    let invoice = load(connection, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)?;
    if status != "draft" {
        return Ok(Err(invoice));
    }
    if invoice.lines.is_empty() {
        return Err(ApiError::field("lines", "Alışta kalem yok."));
    }
    let date = invoice.received_on.unwrap_or(invoice.invoice_date);
    if let Some(lock) = period_lock
        && date <= lock
    {
        return Err(ApiError::guided(
            format!(
                "Dönem kilitli: {} ve öncesine kayıt atılamaz.",
                format::date(lock)
            ),
            [crate::error::period_lock_action()],
        ));
    }
    let duplicate: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM purchase_invoices
                         WHERE supplier_id = $1 AND supplier_invoice_no = $2
                           AND status = 'posted' AND id <> $3)",
    )
    .bind(invoice.supplier_id)
    .bind(&invoice.supplier_invoice_no)
    .bind(id)
    .fetch_one(&mut *connection)
    .await?;
    if duplicate {
        return Err(ApiError::field(
            "supplier_invoice_no",
            "Bu tedarikçinin bu numaralı faturası zaten girilmiş.",
        ));
    }
    Ok(Ok(invoice))
}

/// Kalemlerin partilerini açar ve stoğa sokar. Partinin maliyeti `cost(satır)` ile verilir
/// (yerel alışta kalem tutarı; ithalatta masraf payları eklenmiş). Tutarlar taslağa yazılandır:
/// gelen e-Fatura'da fiyattan yeniden hesaplanmaz. Muhasebeleştirme girdisini döndürür.
pub async fn receive_lines(
    connection: &mut PgConnection,
    user: &CurrentUser,
    invoice: &PurchaseInvoice,
    rates: DocumentRates,
) -> Result<Vec<PostingLine>, ApiError> {
    let received_on = invoice.received_on.unwrap_or(invoice.invoice_date);
    let mut posting = Vec::with_capacity(invoice.lines.len());
    for line in &invoice.lines {
        let amounts = given_amounts(
            line.net_amount,
            line.vat_amount,
            line.input.vat_percent,
            invoice.currency,
        )
        .map_err(ApiError::internal)?;
        let quantity = Quantity::new(line.input.quantity).map_err(ApiError::internal)?;
        let total = rates
            .amounts(amounts.net)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        let cost =
            UnitCost::from_total(total, quantity).map_err(|e| ApiError::internal(e.to_string()))?;
        let lot_id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO lots (id, product_id, expiry_date, lot_no, source_type, source_id,
                               received_on, cost_currency, unit_cost_orig, unit_cost_try,
                               unit_cost_eur)
             VALUES ($1, $2, $3, $4, 'purchase', $5, $6, $7, $8, $9, $10)",
        )
        .bind(lot_id)
        .bind(line.input.product_id)
        .bind(line.input.expiry_date)
        .bind(&line.input.lot_no)
        .bind(invoice.id)
        .bind(received_on)
        .bind(invoice.currency.code())
        .bind(cost.original().amount())
        .bind(cost.try_cost().amount())
        .bind(cost.eur_cost().amount())
        .execute(&mut *connection)
        .await?;
        sqlx::query("INSERT INTO purchase_line_lots (line_id, lot_id) VALUES ($1, $2)")
            .bind(line.input.id)
            .bind(lot_id)
            .execute(&mut *connection)
            .await?;
        sqlx::query(
            "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                          unit_cost_eur, source_type, source_id, source_line_id,
                                          moved_on, created_by)
             VALUES ($1, $2, 'purchase', $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(Uuid::now_v7())
        .bind(lot_id)
        .bind(line.input.quantity as i32)
        .bind(cost.try_cost().amount())
        .bind(cost.eur_cost().amount())
        .bind(DOC_TYPE)
        .bind(invoice.id)
        .bind(line.input.id)
        .bind(received_on)
        .bind(user.id)
        .execute(&mut *connection)
        .await?;
        posting.push(PostingLine { lot_id, amounts });
    }
    Ok(posting)
}

async fn post_invoice(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<PurchaseInvoice>, ApiError> {
    let mut tx = state.db.begin().await?;
    let posted = post_in(&state.db, &mut tx, &user, id).await?;
    tx.commit().await?;
    Ok(Json(posted))
}

/// Taslağı `tx` içinde kesinleştirir (işlemi çağıran kapatır). Zaten kesinleşmişse belgeyi
/// olduğu gibi döndürür.
pub(crate) async fn post_in(
    db: &sqlx::PgPool,
    tx: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
) -> Result<PurchaseInvoice, ApiError> {
    let settings = settings::load_in(&mut *tx).await?;
    let invoice = match begin_post(&mut *tx, id, settings.period_lock_date).await? {
        Ok(invoice) => invoice,
        Err(already) => return Ok(already),
    };
    if invoice.import_file_id.is_some() {
        return Err(ApiError::Conflict(
            "İthalat dosyasına bağlı alış, dosyanın \"mal geldi\" adımıyla kesinleşir.".to_owned(),
        ));
    }
    let (rates, rate_try, eur_rate_try) =
        rates::document_rates(db, invoice.invoice_date, invoice.currency).await?;
    let lines = receive_lines(&mut *tx, user, &invoice, rates).await?;
    let entry = PurchasePosting {
        supplier_id: invoice.supplier_id,
        rates,
        lines,
    }
    .post()
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let payable = entry
        .lines()
        .iter()
        .find(|l| l.account() == AccountRef::Rule(RuleKey::PurchasePayable))
        .map(|l| l.amounts())
        .ok_or_else(|| ApiError::internal("alış fişinde 320 satırı yok"))?;
    let description = format!(
        "Alış faturası {} · {}",
        invoice.supplier_invoice_no, invoice.supplier_name
    );
    ledger::write(
        &mut *tx,
        user,
        ledger::Header {
            date: invoice.invoice_date,
            description: &description,
            source_type: DOC_TYPE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    sqlx::query(
        "UPDATE purchase_invoices
            SET status = 'posted', rate_try = $2, eur_rate_try = $3, gross_try = $4, gross_eur = $5,
                received_on = coalesce(received_on, invoice_date), posted_at = now(), posted_by = $6
          WHERE id = $1",
    )
    .bind(id)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(payable.try_amount.amount())
    .bind(payable.eur_amount.amount())
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut *tx,
        user,
        audit::Entry {
            action: "post",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Alış girildi: {} · {} · {} {} · {} kalem stoğa girdi",
                invoice.supplier_name,
                invoice.supplier_invoice_no,
                format::decimal(invoice.gross_amount, 2),
                invoice.currency,
                invoice.lines.len()
            ),
            changes: None,
        },
    )
    .await?;
    load(&mut *tx, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)
}

/// Alış iptali: partilerden hiç çıkış yapılmadıysa. Satılmış maldan iade faturasıyla dönülür.
async fn cancel(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelPurchaseInvoice>,
) -> Result<Json<PurchaseInvoice>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "İptal nedeni", 500);
    errors.finish()?;
    let settings = settings::load(&state.db).await?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM purchase_invoices WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or_else(crate::error::missing::purchase_invoice)?;
    let invoice = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)?;
    match status.as_str() {
        "cancelled" => return Ok(Json(invoice)),
        "draft" => {
            return Err(ApiError::Conflict(
                "Taslak iptal edilmez; silinebilir.".to_owned(),
            ));
        }
        _ => {}
    }
    if let Some(lock) = settings.period_lock_date
        && invoice.invoice_date <= lock
    {
        return Err(ApiError::guided(
            format!(
                "Dönem kilitli ({} ve öncesi): bu alış iptal edilemez.",
                format::date(lock)
            ),
            [crate::error::period_lock_action()],
        ));
    }
    // Partilerden çıkış yapıldıysa (satış, eşleme, hediye, imha, sayım farkı) iptal edilmez.
    // Alış iadesi ekranı yoktur: ileti kullanıcının yapabileceğini söyler (çıkışları geri almak).
    let touched: Vec<String> = sqlx::query_scalar(
        "SELECT pr.name || ' · ' || pr.code
           FROM purchase_invoice_lines l
           JOIN purchase_line_lots pl ON pl.line_id = l.id
           JOIN lot_balances b ON b.lot_id = pl.lot_id
           JOIN products pr ON pr.id = l.product_id
          WHERE l.invoice_id = $1 AND b.quantity <> l.quantity
          FOR UPDATE OF b",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    if !touched.is_empty() {
        return Err(ApiError::Conflict(format!(
            "Bu alıştan gelen maldan çıkış yapılmış ({}). Önce o çıkışları geri alın: satış \
             faturasını, hediye ya da imha kaydını iptal edin; sayım farkını yeni bir sayımla \
             düzeltin. Çıkışlar geri alınamıyorsa bu alış iptal edilemez.",
            touched.join(", ")
        )));
    }
    for line in &invoice.lines {
        let Some(lot_id) = line.lot_id else { continue };
        sqlx::query(
            "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                          unit_cost_eur, source_type, source_id, source_line_id,
                                          moved_on, created_by)
             SELECT $1, lo.id, 'purchase_return', $2, lo.unit_cost_try, lo.unit_cost_eur, $3, $4,
                    $5, $6, $7
               FROM lots lo WHERE lo.id = $8",
        )
        .bind(Uuid::now_v7())
        .bind(-(line.input.quantity as i32))
        .bind(DOC_TYPE)
        .bind(id)
        .bind(line.input.id)
        .bind(invoice.received_on.unwrap_or(invoice.invoice_date))
        .bind(user.id)
        .bind(lot_id)
        .execute(&mut *tx)
        .await?;
    }
    ledger::reverse_source(
        &mut tx,
        &user,
        DOC_TYPE,
        id,
        &format!(
            "İptal: alış {} · {} · {reason}",
            invoice.supplier_invoice_no, invoice.supplier_name
        ),
    )
    .await?;
    sqlx::query(
        "UPDATE purchase_invoices
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "cancel",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Alış iptal edildi: {} · {} · neden: {reason}",
                invoice.supplier_name, invoice.supplier_invoice_no
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::purchase_invoice)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
