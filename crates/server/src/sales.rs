//! Satış faturası (PLAN.md 6.5; Faz 2 3.1, 3.3, 3.4).
//!
//! Taslak serbestçe düzenlenir; stok ve muhasebeye yansımaz. Kesinleştirme tek transaction'dır:
//! program numarası, matbu numara, parti seçimi (FEFO ya da kullanıcının seçtiği), stok
//! hareketleri, yevmiye fişi ve denetim izi birlikte yazılır ya da hiçbiri yazılmaz.
//! Kesinleşmiş fatura değiştirilemez; iptal edilir (ters fiş, stok aynı partilere döner) ve
//! gerekirse kopyası taslak olarak açılıp düzeltilerek yeniden kesilir.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelSalesInvoice, CurrentUser, Delivery, DocumentStatus, EInvoiceEnvironment, IssuedLot,
    LotPick, PaymentDirection, PendingApproval, PendingReason, Permission, PostEInvoice,
    PostPreview, PostSalesInvoice, QuoteRef, SalesInvoice, SalesInvoiceInput, SalesInvoiceSummary,
    SalesLine, SalesLineInput, Shortage,
};
use dirhem_domain::e_invoice as e_invoice_rules;
use dirhem_domain::invoice::{self, Line, LineAmounts};
use dirhem_domain::posting::{
    AccountRef, LotIssue, Post, RuleKey, SalesInvoice as SalesPosting, SalesLine as PostingLine,
};
use dirhem_domain::stock::{AvailableLot, UnitCost, allocate_fefo};
use dirhem_domain::{Currency, Quantity, UnitPrice, VatRate, format};
use dirhem_print::{Customer, FormLayout, FormLine, InvoiceForm};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, e_invoice, input, ledger, payments, rates, settings};

/// `document_series` ve `journal_entries.source_type` için belge türü.
pub(crate) const DOC_TYPE: &str = "sales_invoice";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/sales-invoices", get(list))
        .route(
            "/api/v1/sales-invoices/{id}",
            get(one).put(save_draft).delete(delete_draft),
        )
        .route("/api/v1/sales-invoices/{id}/preview", get(preview))
        .route("/api/v1/sales-invoices/{id}/post", post(post_invoice))
        .route(
            "/api/v1/sales-invoices/{id}/post-e-invoice",
            post(post_e_invoice),
        )
        .route("/api/v1/sales-invoices/{id}/cancel", post(cancel))
        .route("/api/v1/sales-invoices/{id}/reissue", post(reissue))
        .route("/api/v1/sales-invoices/{id}/pdf", get(pdf))
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct HeaderRow {
    id: Uuid,
    status: String,
    invoice_no: Option<String>,
    form_no: Option<i32>,
    customer_id: Uuid,
    customer_name: String,
    invoice_date: Date,
    due_date: Date,
    currency: String,
    rate_try: Decimal,
    eur_rate_try: Decimal,
    net_amount: Decimal,
    vat_amount: Decimal,
    gross_amount: Decimal,
    gross_try: Decimal,
    gross_eur: Decimal,
    notes: Option<String>,
    replaces_id: Option<Uuid>,
    cancel_reason: Option<String>,
    quote_id: Option<Uuid>,
    quote_no: Option<String>,
    delivered_at: Option<String>,
    delivered_by: Option<String>,
}

macro_rules! header_select {
    () => {
        "SELECT i.id, i.status, i.invoice_no, i.form_no, i.customer_id, p.name AS customer_name,
                i.invoice_date, i.due_date, i.currency, i.rate_try, i.eur_rate_try, i.net_amount,
                i.vat_amount, i.gross_amount, i.gross_try, i.gross_eur, i.notes, i.replaces_id,
                i.cancel_reason, i.quote_id, q.quote_no,
                to_char(i.delivered_at AT TIME ZONE
                            coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI') AS delivered_at,
                du.display_name AS delivered_by
           FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
           LEFT JOIN quotes q ON q.id = i.quote_id
           LEFT JOIN users du ON du.id = i.delivered_by"
    };
}

#[derive(sqlx::FromRow)]
struct LineRow {
    id: Uuid,
    product_id: Uuid,
    product_code: String,
    description: String,
    quantity: i32,
    unit_price: Decimal,
    discount_percent: Decimal,
    vat_percent: Decimal,
    net_amount: Decimal,
    vat_amount: Decimal,
    pending_quantity: i32,
}

fn status_of(text: &str) -> Result<DocumentStatus, ApiError> {
    match text {
        "draft" => Ok(DocumentStatus::Draft),
        "posted" => Ok(DocumentStatus::Posted),
        "cancelled" => Ok(DocumentStatus::Cancelled),
        other => Err(ApiError::internal(format!(
            "bilinmeyen fatura durumu: {other}"
        ))),
    }
}

/// Kesinleşmiş faturaların ödenmemiş kısımları, fatura para biriminde. Tahsilat ekranının ve
/// vade listesinin kullandığı hesapla aynıdır (`payments::open_documents`): kesinleşmiş
/// tahsilatların geri alınmamış eşleştirmeleri düşülür. Taslak ve iptal fatura sonuçta yer
/// almaz.
pub(crate) async fn open_amounts(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Decimal>, ApiError> {
    if ids.is_empty() {
        return Ok(HashMap::new());
    }
    Ok(
        payments::open_documents(connection, PaymentDirection::In, Some(ids), None, false)
            .await?
            .into_iter()
            .map(|document| (document.id, document.open.original.amount()))
            .collect(),
    )
}

/// Faturayı satırları ve partileriyle okur.
pub(crate) async fn load(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<SalesInvoice>, ApiError> {
    let header: Option<HeaderRow> = sqlx::query_as(concat!(header_select!(), " WHERE i.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    let Some(header) = header else {
        return Ok(None);
    };
    let lines: Vec<LineRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, pr.code AS product_code, l.description, l.quantity,
                l.unit_price, l.discount_percent, l.vat_percent, l.net_amount, l.vat_amount,
                coalesce((SELECT ps.open_quantity FROM pending_sales ps WHERE ps.line_id = l.id), 0)::int
                    AS pending_quantity
           FROM sales_invoice_lines l JOIN products pr ON pr.id = l.product_id
          WHERE l.invoice_id = $1 ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let picks: Vec<(Uuid, Uuid, i32, Option<Date>)> = sqlx::query_as(
        "SELECT ll.line_id, ll.lot_id, ll.quantity, lo.expiry_date
           FROM sales_invoice_line_lots ll
           JOIN sales_invoice_lines l ON l.id = ll.line_id
           JOIN lots lo ON lo.id = ll.lot_id
          WHERE l.invoice_id = $1
          ORDER BY lo.expiry_date NULLS LAST, lo.received_on",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;

    let status = status_of(&header.status)?;
    let currency: Currency = header
        .currency
        .parse()
        .map_err(|_| ApiError::internal("fatura: geçersiz para birimi"))?;
    let open_amount = if status == DocumentStatus::Posted {
        open_amounts(&mut *connection, &[id])
            .await?
            .get(&id)
            .copied()
    } else {
        None
    };
    let e_invoice = e_invoice::issue::info(&mut *connection, id, header.invoice_date).await?;
    let posted = status != DocumentStatus::Draft;
    let count = |n: i32| u32::try_from(n).unwrap_or_default();
    let lines = lines
        .into_iter()
        .map(|line| {
            let own = picks.iter().filter(|(line_id, ..)| *line_id == line.id);
            let lots: Vec<LotPick> = own
                .clone()
                .map(|(_, lot_id, quantity, _)| LotPick {
                    lot_id: *lot_id,
                    quantity: count(*quantity),
                })
                .collect();
            let issued = if posted {
                own.map(|(_, lot_id, quantity, expiry)| IssuedLot {
                    lot_id: *lot_id,
                    quantity: count(*quantity),
                    expiry_date: *expiry,
                })
                .collect()
            } else {
                Vec::new()
            };
            SalesLine {
                input: SalesLineInput {
                    id: line.id,
                    product_id: line.product_id,
                    description: line.description,
                    quantity: count(line.quantity),
                    unit_price: line.unit_price.normalize(),
                    discount_percent: line.discount_percent.normalize(),
                    vat_percent: line.vat_percent.normalize(),
                    // Kesinleşmiş faturada seçim değil, düşülen partiler anlamlıdır.
                    lots: if posted { Vec::new() } else { lots },
                },
                product_code: line.product_code,
                net_amount: line.net_amount,
                vat_amount: line.vat_amount,
                issued,
                pending_quantity: count(line.pending_quantity),
            }
        })
        .collect();

    Ok(Some(SalesInvoice {
        id: header.id,
        status,
        invoice_no: header.invoice_no,
        form_no: header.form_no.map(count),
        e_invoice,
        customer_id: header.customer_id,
        customer_name: header.customer_name,
        invoice_date: header.invoice_date,
        due_date: header.due_date,
        currency,
        net_amount: header.net_amount,
        vat_amount: header.vat_amount,
        gross_amount: header.gross_amount,
        rate_try: posted.then_some(header.rate_try.normalize()),
        eur_rate_try: posted.then_some(header.eur_rate_try.normalize()),
        gross_try: posted.then_some(header.gross_try),
        gross_eur: posted.then_some(header.gross_eur),
        notes: header.notes,
        replaces_id: header.replaces_id,
        cancel_reason: header.cancel_reason,
        quote: header
            .quote_id
            .zip(header.quote_no)
            .map(|(id, quote_no)| QuoteRef { id, quote_no }),
        delivery: Delivery {
            delivered_at: header.delivered_at,
            delivered_by: header.delivered_by,
        },
        open_amount,
        lines,
    }))
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<SalesInvoice>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    /// Fatura numarası, matbu numara ya da müşteri adı.
    #[serde(default)]
    q: String,
    status: Option<String>,
    customer_id: Option<Uuid>,
    from: Option<String>,
    to: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<SalesInvoiceSummary>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    let status = match query.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(text @ ("draft" | "posted" | "cancelled")) => Some(text.to_owned()),
        Some(_) => {
            errors.add("status", "Durum draft, posted ya da cancelled olmalı.");
            None
        }
    };
    errors.finish()?;
    let mut connection = state.db.acquire().await?;
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        Option<String>,
        Option<i32>,
        Uuid,
        String,
        Date,
        Date,
        String,
        Decimal,
        i64,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT i.id, i.status, i.invoice_no, i.form_no, i.customer_id, p.name, i.invoice_date,
                i.due_date, i.currency, i.gross_amount,
                (SELECT count(*) FROM sales_invoice_lines l WHERE l.invoice_id = i.id),
                e.number, e.status
           FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
           LEFT JOIN e_invoices e ON e.invoice_id = i.id AND e.environment = 'production'
                                 AND e.status <> 'failed'
          WHERE ($1::text IS NULL OR i.status = $1)
            AND ($2::uuid IS NULL OR i.customer_id = $2)
            AND ($3::date IS NULL OR i.invoice_date >= $3)
            AND ($4::date IS NULL OR i.invoice_date <= $4)
            AND (search_fold(coalesce(i.invoice_no, '') || ' ' || coalesce(i.form_no::text, '')
                             || ' ' || coalesce(e.number, '')
                             || ' ' || p.name) LIKE '%' || search_fold($5) || '%')
          ORDER BY i.status = 'draft' DESC, i.invoice_date DESC, i.invoice_no DESC NULLS FIRST
          LIMIT 500",
    )
    .bind(status)
    .bind(query.customer_id)
    .bind(from)
    .bind(to)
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
                invoice_no,
                form_no,
                customer_id,
                customer_name,
                invoice_date,
                due_date,
                currency,
                gross,
                lines,
                e_invoice_no,
                e_invoice_status,
            )| {
                Ok(SalesInvoiceSummary {
                    id,
                    status: status_of(&status)?,
                    invoice_no,
                    form_no: form_no.and_then(|n| u32::try_from(n).ok()),
                    e_invoice_no,
                    e_invoice_status: e_invoice_status
                        .as_deref()
                        .map(e_invoice::issue::status_of)
                        .transpose()?,
                    customer_id,
                    customer_name,
                    invoice_date,
                    due_date,
                    currency: currency
                        .parse()
                        .map_err(|_| ApiError::internal("fatura: geçersiz para birimi"))?,
                    gross_amount: gross,
                    line_count: u32::try_from(lines).unwrap_or_default(),
                    open_amount: open.get(&id).copied(),
                })
            },
        )
        .collect::<Result<_, _>>()
        .map(Json)
}

fn date_param(errors: &mut input::Errors, field: &str, text: Option<&str>) -> Option<Date> {
    let text = text?.trim();
    if text.is_empty() {
        return None;
    }
    let date = input::parse_iso_date(text);
    if date.is_none() {
        errors.add(field, "Tarih YYYY-AA-GG biçiminde olmalı.");
    }
    date
}

// ---------------------------------------------------------------------------
// Taslak
// ---------------------------------------------------------------------------

/// Denetim izine yazılan taslak özeti (satırların tamamı değil).
#[derive(Serialize)]
struct AuditedDraft {
    customer: String,
    invoice_date: String,
    currency: Currency,
    lines: usize,
    gross: Decimal,
}

/// Satırın fatura hesabı girdisi.
pub(crate) fn invoice_line(line: &SalesLineInput) -> Result<Line, String> {
    let vat_rate = VatRate::from_percent(line.vat_percent).map_err(|e| e.to_string())?;
    Ok(Line {
        quantity: line.quantity,
        unit_price: line.unit_price,
        discount_percent: line.discount_percent,
        vat_rate,
    })
}

async fn save_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<SalesInvoiceInput>,
) -> Result<(StatusCode, Json<SalesInvoice>), ApiError> {
    let mut input = input;
    input.notes = input::optional(input.notes);
    for line in &mut input.lines {
        line.description = line.description.trim().to_owned();
        line.unit_price = line.unit_price.normalize();
        line.discount_percent = line.discount_percent.normalize();
        line.vat_percent = line.vat_percent.normalize();
        line.lots.retain(|pick| pick.quantity > 0);
    }

    let settings = settings::load(&state.db).await?.fields;
    let mut tx = state.db.begin().await?;
    #[allow(clippy::type_complexity)]
    let existing: Option<(String, String, Date, String, i64, Decimal)> = sqlx::query_as(
        "SELECT i.status, p.name, i.invoice_date, i.currency,
                (SELECT count(*) FROM sales_invoice_lines l WHERE l.invoice_id = i.id),
                i.gross_amount
           FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
          WHERE i.id = $1 FOR UPDATE OF i",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((status, ..)) = &existing
        && status != "draft"
    {
        return Err(ApiError::Conflict(
            "Kesinleşmiş fatura değiştirilemez; iptal edip düzelterek yeniden kesin.".to_owned(),
        ));
    }
    e_invoice::issue::ensure_not_sending(&mut tx, id).await?;

    let customer: Option<(String, bool, bool, Option<i32>)> = sqlx::query_as(
        "SELECT name, is_customer, is_active, payment_term_days FROM parties WHERE id = $1",
    )
    .bind(input.customer_id)
    .fetch_optional(&mut *tx)
    .await?;
    let product_ids: Vec<Uuid> = input.lines.iter().map(|l| l.product_id).collect();
    let products: Vec<(Uuid, bool)> =
        sqlx::query_as("SELECT id, is_active FROM products WHERE id = ANY($1)")
            .bind(&product_ids)
            .fetch_all(&mut *tx)
            .await?;

    let mut errors = input::Errors::default();
    let customer_name = match &customer {
        Some((name, true, active, _)) if *active || existing.is_some() => name.clone(),
        Some((_, false, ..)) => {
            errors.add("customer_id", "Seçilen cari müşteri değil.");
            String::new()
        }
        Some(_) => {
            errors.add("customer_id", "Müşteri pasif.");
            String::new()
        }
        None => {
            errors.add("customer_id", "Müşteri seçin.");
            String::new()
        }
    };
    let term = customer.as_ref().and_then(|(.., term)| *term).unwrap_or(0);
    let due_date = input
        .due_date
        .unwrap_or(input.invoice_date + Duration::days(i64::from(term)));
    if due_date < input.invoice_date {
        errors.add("due_date", "Vade fatura tarihinden önce olamaz.");
    }
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);
    // Kalem sınırı matbu formundur; e-Fatura kesme açıksa taslak onunla sınırlanmaz (matbu forma
    // kesilirken yine denetlenir).
    let max_lines = match e_invoice::account::load(&mut tx, EInvoiceEnvironment::Production).await?
    {
        Some(account) if account.enabled => e_invoice_rules::MAX_LINES,
        _ => settings.invoice_max_lines as usize,
    };
    if input.lines.len() > max_lines {
        errors.add(
            "lines",
            format!(
                "Bir faturada en çok {max_lines} kalem olabilir; kalanını ikinci faturayla kesin."
            ),
        );
    }
    let mut amounts: Vec<LineAmounts> = Vec::with_capacity(input.lines.len());
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        if !products.iter().any(|(pid, _)| *pid == line.product_id) {
            errors.add(&field, "Ürün bulunamadı.");
            continue;
        }
        if line.description.is_empty() || line.description.chars().count() > 200 {
            errors.add(&field, "Açıklama zorunlu, en çok 200 karakter.");
            continue;
        }
        if line.discount_percent.normalize().scale() > 2 || line.vat_percent.normalize().scale() > 2
        {
            errors.add(&field, "İskonto ve KDV en çok iki ondalık basamak taşır.");
            continue;
        }
        let picked: u32 = line.lots.iter().map(|p| p.quantity).sum();
        if !line.lots.is_empty() && picked != line.quantity {
            errors.add(
                &field,
                format!(
                    "Seçilen partilerin toplamı ({picked}) satır miktarına ({}) eşit olmalı.",
                    line.quantity
                ),
            );
            continue;
        }
        match invoice_line(line).and_then(|l| l.amounts(input.currency).map_err(|e| e.to_string()))
        {
            Ok(line_amounts) => amounts.push(line_amounts),
            Err(message) => errors.add(&field, sentence(&message)),
        }
    }
    errors.finish()?;
    let totals = invoice::totals(input.currency, &amounts)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    // Taslağın kurları geçicidir (şema boş bırakmaya izin vermez); kesinleşirken fatura
    // tarihinin kuru yazılır.
    let (rate_try, eur_rate_try) =
        rates::provisional_rates(&state.db, input.invoice_date, input.currency).await;
    if existing.is_none() {
        sqlx::query(
            "INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try,
                                         eur_rate_try, net_amount, vat_amount, gross_amount, notes,
                                         created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
        )
        .bind(id)
        .bind(input.customer_id)
        .bind(input.invoice_date)
        .bind(due_date)
        .bind(input.currency.code())
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE sales_invoices
                SET customer_id = $2, invoice_date = $3, due_date = $4, currency = $5,
                    rate_try = $6, eur_rate_try = $7, net_amount = $8, vat_amount = $9,
                    gross_amount = $10, notes = $11
              WHERE id = $1",
        )
        .bind(id)
        .bind(input.customer_id)
        .bind(input.invoice_date)
        .bind(due_date)
        .bind(input.currency.code())
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM sales_invoice_lines WHERE invoice_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for (index, (line, line_amounts)) in input.lines.iter().zip(&amounts).enumerate() {
        let written = sqlx::query(
            "INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description,
                                              quantity, unit_price, discount_percent, vat_percent,
                                              net_amount, vat_amount)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(line.id)
        .bind(id)
        .bind(index as i32 + 1)
        .bind(line.product_id)
        .bind(&line.description)
        .bind(line.quantity as i32)
        .bind(line.unit_price)
        .bind(line.discount_percent)
        .bind(line.vat_percent)
        .bind(line_amounts.net.amount())
        .bind(line_amounts.vat.amount())
        .execute(&mut *tx)
        .await;
        if let Err(sqlx::Error::Database(error)) = &written
            && error.is_unique_violation()
        {
            return Err(ApiError::Conflict(
                "Satır kimliği başka bir faturada kullanılıyor.".to_owned(),
            ));
        }
        written?;
        for pick in &line.lots {
            sqlx::query(
                "INSERT INTO sales_invoice_line_lots (line_id, lot_id, quantity) VALUES ($1, $2, $3)",
            )
            .bind(line.id)
            .bind(pick.lot_id)
            .bind(pick.quantity as i32)
            .execute(&mut *tx)
            .await?;
        }
    }

    let audited = AuditedDraft {
        customer: customer_name.clone(),
        invoice_date: format::date(input.invoice_date),
        currency: input.currency,
        lines: input.lines.len(),
        gross: totals.gross.amount().normalize(),
    };
    let label = format!(
        "{customer_name} · {} {}",
        format::decimal(totals.gross.amount(), 2),
        input.currency
    );
    let old = existing
        .as_ref()
        .map(|(_, customer, date, currency, lines, gross)| AuditedDraft {
            customer: customer.clone(),
            invoice_date: format::date(*date),
            currency: currency.parse().unwrap_or(Currency::Eur),
            lines: usize::try_from(*lines).unwrap_or_default(),
            gross: gross.normalize(),
        });
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            noun: "Taslak fatura",
            label: &label,
        },
        old.as_ref(),
        &audited,
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    tx.commit().await?;
    let status = if existing.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

async fn delete_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let found: Option<(String, String)> = sqlx::query_as(
        "SELECT i.status, p.name FROM sales_invoices i JOIN parties p ON p.id = i.customer_id
          WHERE i.id = $1 FOR UPDATE OF i",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((status, customer)) = found else {
        // Zaten silinmiş: tekrar eden istek başarılı sayılır.
        return Ok(StatusCode::NO_CONTENT);
    };
    if status != "draft" {
        return Err(ApiError::Conflict(
            "Kesinleşmiş fatura silinemez; iptal edin.".to_owned(),
        ));
    }
    e_invoice::issue::ensure_not_sending(&mut tx, id).await?;
    sqlx::query("DELETE FROM sales_invoices WHERE id = $1")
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
            summary: format!("Taslak fatura silindi: {customer}"),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Kesinleştirme
// ---------------------------------------------------------------------------

/// Satılabilir parti: SKT'si fatura tarihinden önce geçmemiş, miktarı olan.
#[derive(sqlx::FromRow, Clone)]
struct LotRow {
    id: Uuid,
    product_id: Uuid,
    expiry_date: Option<Date>,
    received_on: Date,
    quantity: i32,
    cost_currency: String,
    unit_cost_orig: Decimal,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
}

/// Bir satırın parti planı.
struct LinePlan {
    issues: Vec<(LotRow, u32)>,
    pending: u32,
}

#[derive(sqlx::FromRow)]
struct PlanLine {
    id: Uuid,
    product_id: Uuid,
    product_label: String,
    kind: String,
    quantity: i32,
}

/// Satırların partilerini seçer: kullanıcının seçimi varsa o, yoksa FEFO. Aynı ürünün birden
/// fazla satırı varsa sırayla tüketilir. Stok yetmeyen satırlar `shortages`'a düşer.
async fn plan_lots(
    connection: &mut PgConnection,
    invoice_id: Uuid,
    invoice_date: Date,
    lock: bool,
) -> Result<(HashMap<Uuid, LinePlan>, Vec<Shortage>), ApiError> {
    let lines: Vec<PlanLine> = sqlx::query_as(
        "SELECT l.id, l.product_id,
                p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code AS product_label,
                p.kind, l.quantity
           FROM sales_invoice_lines l JOIN products p ON p.id = l.product_id
          WHERE l.invoice_id = $1 ORDER BY l.line_no",
    )
    .bind(invoice_id)
    .fetch_all(&mut *connection)
    .await?;
    let product_ids: Vec<Uuid> = lines.iter().map(|l| l.product_id).collect();
    // Kesinleştirmede bakiyeler kilitlenir: aynı anda kesilen iki fatura aynı stoğu satamaz.
    let sql = if lock {
        "SELECT l.id, l.product_id, l.expiry_date, l.received_on, b.quantity, l.cost_currency,
                l.unit_cost_orig, l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE l.product_id = ANY($1) AND b.quantity > 0
          ORDER BY l.id FOR UPDATE OF b"
    } else {
        "SELECT l.id, l.product_id, l.expiry_date, l.received_on, b.quantity, l.cost_currency,
                l.unit_cost_orig, l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE l.product_id = ANY($1) AND b.quantity > 0"
    };
    let lots: Vec<LotRow> = sqlx::query_as(sql)
        .bind(&product_ids)
        .fetch_all(&mut *connection)
        .await?;
    let picks: Vec<(Uuid, Uuid, i32)> = sqlx::query_as(
        "SELECT ll.line_id, ll.lot_id, ll.quantity FROM sales_invoice_line_lots ll
           JOIN sales_invoice_lines l ON l.id = ll.line_id WHERE l.invoice_id = $1",
    )
    .bind(invoice_id)
    .fetch_all(&mut *connection)
    .await?;

    let mut remaining: HashMap<Uuid, u32> = lots
        .iter()
        .map(|lot| (lot.id, u32::try_from(lot.quantity).unwrap_or_default()))
        .collect();
    let sellable = |lot: &LotRow| lot.expiry_date.is_none_or(|expiry| expiry >= invoice_date);
    let mut plans = HashMap::new();
    let mut shortages = Vec::new();

    for line in lines {
        let wanted = u32::try_from(line.quantity).unwrap_or_default();
        if line.kind == "service" {
            plans.insert(
                line.id,
                LinePlan {
                    issues: Vec::new(),
                    pending: 0,
                },
            );
            continue;
        }
        let own_picks: Vec<(Uuid, u32)> = picks
            .iter()
            .filter(|(line_id, ..)| *line_id == line.id)
            .map(|(_, lot_id, quantity)| (*lot_id, u32::try_from(*quantity).unwrap_or_default()))
            .collect();
        let mut issues = Vec::new();
        let mut short = 0;
        if own_picks.is_empty() {
            let available: Vec<AvailableLot> = lots
                .iter()
                .filter(|lot| lot.product_id == line.product_id)
                .map(|lot| AvailableLot {
                    lot_id: lot.id,
                    expiry: lot.expiry_date,
                    received_on: lot.received_on,
                    on_hand: remaining[&lot.id],
                })
                .collect();
            let total: u32 = available
                .iter()
                .filter(|lot| !lot.is_expired(invoice_date))
                .map(|lot| lot.on_hand)
                .sum();
            // Yetmiyorsa elde olanın hepsi verilir, kalanı eksik sayılır.
            let take = wanted.min(total);
            if take > 0 {
                let quantity = Quantity::new(take).map_err(ApiError::internal)?;
                for allocation in
                    allocate_fefo(&available, quantity, invoice_date).map_err(ApiError::internal)?
                {
                    let lot = lots.iter().find(|l| l.id == allocation.lot_id).cloned();
                    if let Some(lot) = lot {
                        *remaining.entry(lot.id).or_default() -= allocation.quantity.get();
                        issues.push((lot, allocation.quantity.get()));
                    }
                }
            }
            short = wanted - take;
        } else {
            for (lot_id, quantity) in own_picks {
                let lot = lots
                    .iter()
                    .find(|l| l.id == lot_id && l.product_id == line.product_id)
                    .cloned();
                match lot {
                    Some(lot) if sellable(&lot) && remaining[&lot.id] >= quantity => {
                        *remaining.entry(lot.id).or_default() -= quantity;
                        issues.push((lot, quantity));
                    }
                    Some(lot) if !sellable(&lot) => {
                        return Err(ApiError::Conflict(format!(
                            "{}: seçilen partinin SKT'si ({}) fatura tarihinden önce geçmiş.",
                            line.product_label,
                            lot.expiry_date.map(format::date).unwrap_or_default()
                        )));
                    }
                    _ => short += quantity,
                }
            }
        }
        if short > 0 {
            shortages.push(Shortage {
                line_id: line.id,
                product: line.product_label.clone(),
                requested: wanted,
                available: wanted - short,
            });
        }
        plans.insert(
            line.id,
            LinePlan {
                issues,
                pending: short,
            },
        );
    }
    Ok((plans, shortages))
}

async fn preview(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<PostPreview>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let invoice = load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice.status != DocumentStatus::Draft {
        return Err(ApiError::Conflict("Fatura zaten kesinleşmiş.".to_owned()));
    }
    let (_, shortages) = plan_lots(&mut connection, id, invoice.invoice_date, false).await?;
    let (rate, eur_rate, rate_problem, rate_actions) = {
        let eur = rates::rate_for(&state.db, invoice.invoice_date, Currency::Eur).await;
        let own = match invoice.currency {
            Currency::Try | Currency::Eur => None,
            other => Some(rates::rate_for(&state.db, invoice.invoice_date, other).await),
        };
        let (problem, actions) = match (&eur, &own) {
            (Err(error), _) | (_, Some(Err(error))) => {
                (Some(error.to_string()), error.actions().to_vec())
            }
            _ => (None, Vec::new()),
        };
        let eur = eur.ok();
        let rate = match invoice.currency {
            Currency::Try => None,
            Currency::Eur => eur.clone(),
            _ => own.and_then(Result::ok),
        };
        (rate, eur, problem, actions)
    };
    let year = invoice.invoice_date.year();
    let (prefix, last): (Option<String>, Option<i32>) = sqlx::query_as(
        "SELECT (SELECT prefix FROM document_series WHERE doc_type = $1 AND year = $2),
                (SELECT last_number FROM document_series WHERE doc_type = $1 AND year = $2)",
    )
    .bind(DOC_TYPE)
    .bind(year)
    .fetch_one(&mut *connection)
    .await?;
    let e_invoice = e_invoice::issue::offer(&mut connection, &user, &invoice).await?;
    // Yönetici ilk matbu numarayı yazdıysa ondan küçük önerilmez (`month_end::next_form_no`).
    let suggested = crate::month_end::next_form_no(&state.db).await?;
    Ok(Json(PostPreview {
        rate,
        eur_rate,
        rate_problem,
        rate_actions,
        suggested_form_no: suggested,
        shortages,
        next_invoice_no: invoice_number(
            &match prefix {
                Some(prefix) => prefix,
                None => settings::invoice_prefix(&mut connection).await?,
            },
            year,
            last.unwrap_or(0) + 1,
        ),
        e_invoice,
    }))
}

fn invoice_number(prefix: &str, year: i32, number: i32) -> String {
    format!("{prefix}-{year}-{number:05}")
}

/// Faturanın kesildiği form.
#[derive(Clone, Copy)]
pub(crate) enum Form<'a> {
    /// Matbu form ve numarası.
    Printed(u32),
    /// e-Fatura ve Maliye numarası.
    EInvoice(&'a str),
}

/// Matbu forma kesme.
async fn post_invoice(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<PostSalesInvoice>,
) -> Result<Json<SalesInvoice>, ApiError> {
    let mut tx = state.db.begin().await?;
    let posted = post_in(
        &mut tx,
        &state,
        &user,
        id,
        Form::Printed(request.form_no),
        &request.pending,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(posted))
}

/// e-Fatura olarak kesme.
async fn post_e_invoice(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<PostEInvoice>,
) -> Result<Json<SalesInvoice>, ApiError> {
    e_invoice::issue::issue(&state, &user, id, request.pending)
        .await
        .map(Json)
}

/// Taslağı verilen işlemde kesinleştirir: numara, partiler, stok, yevmiye ve denetim izi.
/// İşlemi çağıran kesinleştirir; e-Fatura'da bu, Maliye'nin cevabından sonradır.
pub(crate) async fn post_in(
    tx: &mut PgConnection,
    state: &AppState,
    user: &CurrentUser,
    id: Uuid,
    form: Form<'_>,
    pending: &[PendingApproval],
) -> Result<SalesInvoice, ApiError> {
    let settings = settings::load(&state.db).await?;
    let invoice = sqlx::query_scalar::<_, String>(
        "SELECT status FROM sales_invoices WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice != "draft" {
        // Aynı isteğin tekrarı: fatura zaten kesinleşmişse olduğu gibi döner.
        return load(&mut *tx, id)
            .await?
            .ok_or_else(crate::error::missing::sales_invoice);
    }
    if matches!(form, Form::Printed(_)) {
        e_invoice::issue::ensure_not_sending(&mut *tx, id).await?;
    }
    let invoice = load(&mut *tx, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;

    let mut errors = input::Errors::default();
    if invoice.lines.is_empty() {
        errors.add("lines", "Faturada kalem yok.");
    }
    if matches!(form, Form::Printed(_))
        && invoice.lines.len() > settings.fields.invoice_max_lines as usize
    {
        errors.add(
            "lines",
            format!(
                "Matbu forma en çok {} kalem sığar; kalanını ikinci faturayla kesin.",
                settings.fields.invoice_max_lines
            ),
        );
    }
    let form_no = match form {
        Form::Printed(number) => {
            let number = i32::try_from(number).ok().filter(|number| *number > 0);
            if number.is_none() {
                errors.add("form_no", "Matbu numarayı yazın.");
            }
            number
        }
        Form::EInvoice(_) => None,
    };
    errors.finish()?;
    if let Some(lock) = settings.period_lock_date
        && invoice.invoice_date <= lock
    {
        return Err(ApiError::guided(
            format!(
                "Dönem kilitli: {} ve öncesine fatura kesilemez.",
                format::date(lock)
            ),
            [crate::error::period_lock_action()],
        ));
    }
    let voided: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM void_forms WHERE form_no = $1)")
            .bind(form_no)
            .fetch_one(&mut *tx)
            .await?;
    if voided {
        return Err(ApiError::field(
            "form_no",
            "Bu matbu numara boşa giden form olarak kaydedilmiş.",
        ));
    }
    let customer_active: bool =
        sqlx::query_scalar("SELECT is_active AND is_customer FROM parties WHERE id = $1")
            .bind(invoice.customer_id)
            .fetch_one(&mut *tx)
            .await?;
    if !customer_active {
        return Err(ApiError::field(
            "customer_id",
            "Müşteri pasif ya da müşteri değil.",
        ));
    }

    let (rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, invoice.invoice_date, invoice.currency).await?;
    let (plans, shortages) = plan_lots(&mut *tx, id, invoice.invoice_date, true).await?;
    if !shortages.is_empty() {
        let approved = |line_id: Uuid| pending.iter().any(|p| p.line_id == line_id);
        let unapproved: Vec<&Shortage> =
            shortages.iter().filter(|s| !approved(s.line_id)).collect();
        if !unapproved.is_empty() || !user.can(Permission::StockPendingSale) {
            let list = shortages
                .iter()
                .map(|s| {
                    format!(
                        "{}: {} istendi, {} var",
                        s.product, s.requested, s.available
                    )
                })
                .collect::<Vec<_>>()
                .join("; ");
            let hint = if user.can(Permission::StockPendingSale) {
                " Eksik kısım \"stoğu bekleyen satış\" olarak onaylanabilir."
            } else {
                " Stokta olmayan mal yalnızca yönetici izniyle satılabilir."
            };
            return Err(ApiError::Conflict(format!("Stok yetmiyor. {list}.{hint}")));
        }
    }

    // Muhasebeleştirme girdisi: satır tutarları ve düşülen partilerin maliyeti.
    let mut posting_lines = Vec::with_capacity(invoice.lines.len());
    for line in &invoice.lines {
        let amounts = invoice_line(&line.input)
            .and_then(|l| l.amounts(invoice.currency).map_err(|e| e.to_string()))
            .map_err(ApiError::internal)?;
        let plan = &plans[&line.input.id];
        let mut lots = Vec::with_capacity(plan.issues.len());
        for (lot, quantity) in &plan.issues {
            lots.push(LotIssue {
                lot_id: lot.id,
                quantity: Quantity::new(*quantity).map_err(ApiError::internal)?,
                unit_cost: unit_cost(lot)?,
            });
        }
        posting_lines.push(PostingLine { amounts, lots });
    }
    let entry = SalesPosting {
        customer_id: invoice.customer_id,
        rates,
        lines: posting_lines,
    }
    .post()
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let receivable = entry
        .lines()
        .iter()
        .find(|l| l.account() == AccountRef::Rule(RuleKey::SalesReceivable))
        .map(|l| l.amounts())
        .ok_or_else(|| ApiError::internal("satış fişinde 120 satırı yok"))?;

    let year = invoice.invoice_date.year();
    let default_prefix = settings::invoice_prefix(&mut *tx).await?;
    let (prefix, number) = ledger::next_number(&mut *tx, DOC_TYPE, year, &default_prefix).await?;
    let invoice_no = invoice_number(&prefix, year, number);

    // Taslaktaki parti seçimi yerine düşülen partiler yazılır.
    sqlx::query(
        "DELETE FROM sales_invoice_line_lots
          WHERE line_id IN (SELECT id FROM sales_invoice_lines WHERE invoice_id = $1)",
    )
    .bind(id)
    .execute(&mut *tx)
    .await?;
    for line in &invoice.lines {
        let plan = &plans[&line.input.id];
        for (lot, quantity) in &plan.issues {
            sqlx::query(
                "INSERT INTO sales_invoice_line_lots (line_id, lot_id, quantity) VALUES ($1, $2, $3)",
            )
            .bind(line.input.id)
            .bind(lot.id)
            .bind(*quantity as i32)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                              unit_cost_eur, source_type, source_id, source_line_id,
                                              moved_on, created_by)
                 VALUES ($1, $2, 'sale', $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(Uuid::now_v7())
            .bind(lot.id)
            .bind(-(*quantity as i32))
            .bind(lot.unit_cost_try)
            .bind(lot.unit_cost_eur)
            .bind(DOC_TYPE)
            .bind(id)
            .bind(line.input.id)
            .bind(invoice.invoice_date)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        }
        if plan.pending > 0 {
            let reason = pending
                .iter()
                .find(|p| p.line_id == line.input.id)
                .map(|p| p.reason)
                .unwrap_or(PendingReason::Other);
            sqlx::query(
                "INSERT INTO pending_sale_lines (line_id, quantity, reason, approved_by)
                 VALUES ($1, $2, $3, $4)",
            )
            .bind(line.input.id)
            .bind(plan.pending as i32)
            .bind(match reason {
                PendingReason::LoanExpected => "loan_expected",
                PendingReason::ToBeProduced => "to_be_produced",
                PendingReason::PurchaseNotEntered => "purchase_not_entered",
                PendingReason::Other => "other",
            })
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        }
    }

    let description = format!("Satış faturası {invoice_no} · {}", invoice.customer_name);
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

    let updated = sqlx::query(
        "UPDATE sales_invoices
            SET status = 'posted', invoice_no = $2, form_no = $3, rate_try = $4, eur_rate_try = $5,
                gross_try = $6, gross_eur = $7, posted_at = now(), posted_by = $8, kind = $9
          WHERE id = $1",
    )
    .bind(id)
    .bind(&invoice_no)
    .bind(form_no)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(receivable.try_amount.amount())
    .bind(receivable.eur_amount.amount())
    .bind(user.id)
    .bind(match form {
        Form::Printed(_) => "printed",
        Form::EInvoice(_) => "e_invoice",
    })
    .execute(&mut *tx)
    .await;
    match updated {
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() && form_no.is_some() => {
            return Err(ApiError::field(
                "form_no",
                &format!(
                    "{} matbu numarası başka bir faturada kullanılmış.",
                    form_no.unwrap_or_default()
                ),
            ));
        }
        other => {
            other?;
        }
    }

    audit::record(
        &mut *tx,
        user,
        audit::Entry {
            action: "post",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Fatura kesildi: {invoice_no} ({}) · {} · {} {}",
                match form {
                    Form::Printed(number) => format!("matbu {number}"),
                    Form::EInvoice(number) => format!("e-Fatura {number}"),
                },
                invoice.customer_name,
                format::decimal(invoice.gross_amount, 2),
                invoice.currency
            ),
            changes: None,
        },
    )
    .await?;
    load(&mut *tx, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)
}

fn unit_cost(lot: &LotRow) -> Result<UnitCost, ApiError> {
    let currency: Currency = lot
        .cost_currency
        .parse()
        .map_err(|_| ApiError::internal("parti: geçersiz maliyet para birimi"))?;
    let price = |amount: Decimal, currency| {
        UnitPrice::new(amount.normalize(), currency).map_err(|e| ApiError::internal(e.to_string()))
    };
    UnitCost::new(
        price(lot.unit_cost_orig, currency)?,
        price(lot.unit_cost_try, Currency::Try)?,
        price(lot.unit_cost_eur, Currency::Eur)?,
    )
    .map_err(|e| ApiError::internal(e.to_string()))
}

// ---------------------------------------------------------------------------
// İptal ve yeniden kesme
// ---------------------------------------------------------------------------

async fn cancel(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelSalesInvoice>,
) -> Result<Json<SalesInvoice>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "İptal nedeni", 500);
    errors.finish()?;
    // İptal kendi görevinde yürür: tarayıcı kapanırsa Maliye'deki iptalle programdaki iptal
    // birbirinden ayrılmaz.
    let ip = audit::client_ip();
    tokio::spawn(audit::CLIENT_IP.scope(ip, async move {
        cancel_posted(&state, &user, id, &reason).await
    }))
    .await
    .map_err(ApiError::internal)?
    .map(Json)
}

async fn cancel_posted(
    state: &AppState,
    user: &CurrentUser,
    id: Uuid,
    reason: &str,
) -> Result<SalesInvoice, ApiError> {
    let settings = settings::load(&state.db).await?;
    let e_invoice_date: Option<Date> = sqlx::query_scalar(
        "SELECT invoice_date FROM sales_invoices
          WHERE id = $1 AND kind = 'e_invoice' AND status = 'posted'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let _turn = match e_invoice_date {
        Some(_) => Some(state.e_invoice.turn.lock().await),
        None => None,
    };
    if e_invoice_date.is_some() {
        e_invoice::issue::settle_before_cancel(state, id).await?;
    }
    let mut tx = state.db.begin().await?;
    let found: Option<(String, Date, Option<String>)> = sqlx::query_as(
        "SELECT status, invoice_date, invoice_no FROM sales_invoices WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (status, invoice_date, invoice_no) =
        found.ok_or_else(crate::error::missing::sales_invoice)?;
    match status.as_str() {
        "cancelled" => {
            let current = load(&mut tx, id)
                .await?
                .ok_or_else(crate::error::missing::sales_invoice)?;
            return Ok(current);
        }
        "draft" => {
            return Err(ApiError::Conflict(
                "Taslak iptal edilmez; silinebilir.".to_owned(),
            ));
        }
        _ => {}
    }
    if let Some(lock) = settings.period_lock_date
        && invoice_date <= lock
    {
        return Err(ApiError::guided(
            format!(
                "Dönem kilitli ({} ve öncesi): bu fatura iptal edilemez. Gerekirse iade faturası kesin.",
                format::date(lock)
            ),
            [crate::error::period_lock_action()],
        ));
    }
    let settled: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payment_allocations a JOIN payments p ON p.id = a.payment_id
                         WHERE a.sales_invoice_id = $1 AND a.voided_at IS NULL AND p.status = 'posted')",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if settled {
        return Err(ApiError::Conflict(
            "Bu faturaya tahsilat eşlenmiş; önce eşleştirmeyi geri alın.".to_owned(),
        ));
    }

    let invoice_no = invoice_no.unwrap_or_default();
    // Stok aynı partilere döner.
    let issues: Vec<(Uuid, Uuid, i32, Decimal, Decimal)> = sqlx::query_as(
        "SELECT ll.line_id, ll.lot_id, ll.quantity, lo.unit_cost_try, lo.unit_cost_eur
           FROM sales_invoice_line_lots ll
           JOIN sales_invoice_lines l ON l.id = ll.line_id
           JOIN lots lo ON lo.id = ll.lot_id
          WHERE l.invoice_id = $1",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    for (line_id, lot_id, quantity, cost_try, cost_eur) in issues {
        sqlx::query(
            "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                          unit_cost_eur, source_type, source_id, source_line_id,
                                          moved_on, created_by)
             VALUES ($1, $2, 'sale_cancel', $3, $4, $5, $6, $7, $8, $9, $10)",
        )
        .bind(Uuid::now_v7())
        .bind(lot_id)
        .bind(quantity)
        .bind(cost_try)
        .bind(cost_eur)
        .bind(DOC_TYPE)
        .bind(id)
        .bind(line_id)
        .bind(invoice_date)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }
    ledger::reverse_source(
        &mut tx,
        user,
        DOC_TYPE,
        id,
        &format!("İptal: satış faturası {invoice_no} · {reason}"),
    )
    .await?;
    sqlx::query(
        "UPDATE sales_invoices
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        user,
        audit::Entry {
            action: "cancel",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!("Fatura iptal edildi: {invoice_no} · neden: {reason}"),
            changes: None,
        },
    )
    .await?;
    // En son Maliye'de: buraya kadar bir denetim takılırsa orada iptal edilmemiş olur.
    if let Some(date) = e_invoice_date {
        e_invoice::issue::begin_cancel(state, id, date).await?;
        e_invoice::issue::cancel(state, &mut tx, id).await?;
    }
    let cancelled = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    tx.commit().await?;
    Ok(cancelled)
}

#[derive(Deserialize)]
struct ReissueRequest {
    /// Açılacak taslağın kimliği (arayüz üretir; tekrar eden istek ikinci taslak açmaz).
    id: Uuid,
}

/// İptal edilmiş faturanın kopyasını taslak olarak açar ("iptal et ve düzelterek yeniden kes").
async fn reissue(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<ReissueRequest>,
) -> Result<(StatusCode, Json<SalesInvoice>), ApiError> {
    let mut tx = state.db.begin().await?;
    if let Some(existing) = load(&mut tx, request.id).await? {
        if existing.replaces_id == Some(id) {
            return Ok((StatusCode::OK, Json(existing)));
        }
        return Err(ApiError::Conflict(
            "Bu kimlik başka bir faturada.".to_owned(),
        ));
    }
    let original = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if original.status != DocumentStatus::Cancelled {
        return Err(ApiError::Conflict(
            "Yalnızca iptal edilmiş fatura yeniden kesilir; önce iptal edin.".to_owned(),
        ));
    }
    // e-Fatura 14 günden eski tarihle kesilemez: yeni fatura bugünün tarihini alır, vade aynı
    // gün sayısı kadar ileri gider.
    let (_, today) = e_invoice::document::issue_time(&mut tx, original.invoice_date).await?;
    let (invoice_date, due_date) = if original.e_invoice.is_some()
        && original.invoice_date < e_invoice_rules::oldest_date(today)
    {
        (
            today,
            today.saturating_add(original.due_date - original.invoice_date),
        )
    } else {
        (original.invoice_date, original.due_date)
    };
    let (rate_try, eur_rate_try) =
        rates::provisional_rates(&state.db, invoice_date, original.currency).await;
    sqlx::query(
        "INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try,
                                     eur_rate_try, net_amount, vat_amount, gross_amount, notes,
                                     replaces_id, created_by, quote_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)",
    )
    .bind(request.id)
    .bind(original.customer_id)
    .bind(invoice_date)
    .bind(due_date)
    .bind(original.currency.code())
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(original.net_amount)
    .bind(original.vat_amount)
    .bind(original.gross_amount)
    .bind(&original.notes)
    .bind(id)
    .bind(user.id)
    // Tekliften gelen faturanın yenisi de teklife bağlı kalır: teklif ikinci kez faturaya
    // dönüştürülmesin.
    .bind(original.quote.as_ref().map(|q| q.id))
    .execute(&mut *tx)
    .await?;
    for (index, line) in original.lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO sales_invoice_lines (id, invoice_id, line_no, product_id, description,
                                              quantity, unit_price, discount_percent, vat_percent,
                                              net_amount, vat_amount)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(Uuid::now_v7())
        .bind(request.id)
        .bind(index as i32 + 1)
        .bind(line.input.product_id)
        .bind(&line.input.description)
        .bind(line.input.quantity as i32)
        .bind(line.input.unit_price)
        .bind(line.input.discount_percent)
        .bind(line.input.vat_percent)
        .bind(line.net_amount)
        .bind(line.vat_amount)
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "create",
            entity_type: DOC_TYPE,
            entity_id: Some(request.id),
            summary: format!(
                "Taslak fatura açıldı: {} yerine düzeltilerek yeniden kesilecek",
                original.invoice_no.unwrap_or_default()
            ),
            changes: None,
        },
    )
    .await?;
    let draft = load(&mut tx, request.id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(draft)))
}

// ---------------------------------------------------------------------------
// Baskı
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct PdfQuery {
    #[serde(default)]
    ruler: bool,
}

/// Kesinleşmiş faturanın matbu form çıktısı (A4, iki eş yarı).
async fn pdf(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(options): Query<PdfQuery>,
) -> Result<Response, ApiError> {
    let mut connection = state.db.acquire().await?;
    let invoice = load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice.e_invoice.is_some() {
        drop(connection);
        return e_invoice::pdf::invoice_pdf(&state, &invoice).await;
    }
    if invoice.status != DocumentStatus::Posted {
        return Err(ApiError::Conflict(
            "Yalnızca kesinleşmiş fatura basılır.".to_owned(),
        ));
    }
    let customer: (String, Option<String>, Option<String>, Option<String>) =
        sqlx::query_as("SELECT name, address, tax_office, tax_no FROM parties WHERE id = $1")
            .bind(invoice.customer_id)
            .fetch_one(&mut *connection)
            .await?;
    let mut lines = Vec::with_capacity(invoice.lines.len());
    for line in &invoice.lines {
        lines.push(FormLine {
            code: line.product_code.clone(),
            description: line.input.description.clone(),
            line: invoice_line(&line.input).map_err(ApiError::internal)?,
        });
    }
    let invoice_no = invoice.invoice_no.clone().unwrap_or_default();
    let form = InvoiceForm {
        date: format::date(invoice.invoice_date),
        currency: invoice.currency,
        customer: Customer {
            name: customer.0,
            address: customer.1.unwrap_or_default(),
            tax_office: customer.2.unwrap_or_default(),
            tax_no: customer.3.unwrap_or_default(),
        },
        lines,
    };
    let layout = FormLayout {
        ruler: options.ruler,
        ..crate::print::invoice_layout(&state.db).await?
    };
    let rendered = tokio::task::spawn_blocking(move || form.render(&layout))
        .await
        .map_err(ApiError::internal)?
        .map_err(|error| ApiError::Conflict(sentence(&error.to_string())))?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{invoice_no}.pdf\""),
            ),
        ],
        rendered.pdf,
    )
        .into_response())
}

/// İlk harfi büyük, sonda nokta.
fn sentence(text: &str) -> String {
    let mut chars = text.trim().chars();
    let mut out: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !out.ends_with('.') {
        out.push('.');
    }
    out
}
