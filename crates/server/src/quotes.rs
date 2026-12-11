//! Teklif ve proforma (PLAN.md 6.5; Faz 3 3.1).
//!
//! Teklif stok düşürmez ve yevmiye yazmaz: bu modül stok hareketlerine ve fişlere hiç
//! dokunmaz. Taslak serbestçe düzenlenir ve silinir. "Gönderildi" yapılınca türünün
//! serisinden boşluksuz numara alır (`TK-2026-0001`, `PF-2026-0001`) ve içeriği değişmez
//! (veritabanı da korur, `0018_quotes.sql`); düzeltme gerekirse kopyası taslak olarak açılır.
//!
//! Durumlar: taslak → gönderildi → kabul edildi | reddedildi → faturalandı. Kabul ve ret
//! birbirine çevrilebilir (müşteri fikrini değiştirebilir). Gönderilmiş ya da kabul edilmiş
//! teklif tek adımda taslak satış faturasına dönüşür; fatura kesilirken partiler FEFO ile
//! seçilir. Faturası silinen ya da iptal edilen teklif yeniden dönüştürülebilir.

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    ConvertQuote, CopyQuote, CurrentUser, DocumentStatus, Quote, QuoteInput, QuoteInvoice,
    QuoteKind, QuoteLine, QuoteLineInput, QuoteStatus, QuoteSummary, RejectQuote, SalesInvoice,
};
use dirhem_domain::invoice::{self, Line, LineAmounts};
use dirhem_domain::{Currency, VatRate, format};
use dirhem_print::Header;
use dirhem_print::quote::{BankRow, QuoteDoc, QuoteRow, TotalRow, grouped_iban};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, input, ledger, payments, rates, sales, settings};

/// Denetim izindeki kayıt türü.
const ENTITY: &str = "quote";
/// Bir teklifte en çok kaç kalem olabilir. Matbu form sınırı yoktur (PDF sayfalara bölünür);
/// bu yalnızca yanlışlıkla dev belge oluşmasın diye.
const MAX_LINES: usize = 200;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/quotes", get(list))
        .route(
            "/api/v1/quotes/{id}",
            get(one).put(save_draft).delete(delete_draft),
        )
        .route("/api/v1/quotes/{id}/send", post(send))
        .route("/api/v1/quotes/{id}/accept", post(accept))
        .route("/api/v1/quotes/{id}/reject", post(reject))
        .route("/api/v1/quotes/{id}/invoice", post(convert))
        .route("/api/v1/quotes/{id}/copy", post(copy))
        .route("/api/v1/quotes/{id}/pdf", get(pdf))
}

/// Türün numara serisi: `document_series.doc_type` ve önek.
fn series(kind: QuoteKind) -> (&'static str, &'static str) {
    match kind {
        QuoteKind::Quote => ("quote", "TK"),
        QuoteKind::Proforma => ("proforma", "PF"),
    }
}

fn quote_number(prefix: &str, year: i32, number: i32) -> String {
    format!("{prefix}-{year}-{number:04}")
}

/// Cümlede belgenin adı: "Teklif", "Proforma".
fn noun(kind: QuoteKind) -> &'static str {
    kind.label()
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct HeaderRow {
    id: Uuid,
    kind: String,
    status: String,
    quote_no: Option<String>,
    customer_id: Uuid,
    customer_name: String,
    quote_date: Date,
    valid_until: Option<Date>,
    expired: bool,
    currency: String,
    net_amount: Decimal,
    vat_amount: Decimal,
    gross_amount: Decimal,
    notes: Option<String>,
    sent_at: Option<String>,
    sent_by: Option<String>,
    decided_at: Option<String>,
    decided_by: Option<String>,
    reject_reason: Option<String>,
    revises_no: Option<String>,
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
}

fn kind_of(text: &str) -> Result<QuoteKind, ApiError> {
    QuoteKind::from_db(text).ok_or_else(|| ApiError::internal(format!("bilinmeyen tür: {text}")))
}

fn status_of(text: &str) -> Result<QuoteStatus, ApiError> {
    QuoteStatus::from_db(text)
        .ok_or_else(|| ApiError::internal(format!("bilinmeyen teklif durumu: {text}")))
}

fn currency_of(text: &str) -> Result<Currency, ApiError> {
    text.parse()
        .map_err(|_| ApiError::internal("teklif: geçersiz para birimi"))
}

/// Teklifi satırları ve faturalarıyla okur.
pub(crate) async fn load(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<Quote>, ApiError> {
    let header: Option<HeaderRow> = sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
         )
         SELECT q.id, q.kind, q.status, q.quote_no, q.customer_id, p.name AS customer_name,
                q.quote_date, q.valid_until,
                coalesce(q.status = 'sent'
                         AND q.valid_until < (now() AT TIME ZONE zone.tz)::date, false) AS expired,
                q.currency, q.net_amount, q.vat_amount, q.gross_amount, q.notes,
                to_char(q.sent_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI') AS sent_at,
                su.display_name AS sent_by,
                to_char(q.decided_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI') AS decided_at,
                du.display_name AS decided_by,
                q.reject_reason,
                (SELECT o.quote_no FROM quotes o WHERE o.id = q.revises_id) AS revises_no
           FROM quotes q CROSS JOIN zone
           JOIN parties p ON p.id = q.customer_id
           LEFT JOIN users su ON su.id = q.sent_by
           LEFT JOIN users du ON du.id = q.decided_by
          WHERE q.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(header) = header else {
        return Ok(None);
    };
    let lines: Vec<LineRow> = sqlx::query_as(
        "SELECT l.id, l.product_id, pr.code AS product_code, l.description, l.quantity,
                l.unit_price, l.discount_percent, l.vat_percent, l.net_amount, l.vat_amount
           FROM quote_lines l JOIN products pr ON pr.id = l.product_id
          WHERE l.quote_id = $1 ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let invoices: Vec<(Uuid, Option<String>, String)> = sqlx::query_as(
        "SELECT id, invoice_no, status FROM sales_invoices WHERE quote_id = $1
          ORDER BY created_at, id",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;

    Ok(Some(Quote {
        id: header.id,
        kind: kind_of(&header.kind)?,
        status: status_of(&header.status)?,
        quote_no: header.quote_no,
        customer_id: header.customer_id,
        customer_name: header.customer_name,
        quote_date: header.quote_date,
        valid_until: header.valid_until,
        expired: header.expired,
        currency: currency_of(&header.currency)?,
        net_amount: header.net_amount,
        vat_amount: header.vat_amount,
        gross_amount: header.gross_amount,
        notes: header.notes,
        sent_at: header.sent_at,
        sent_by: header.sent_by,
        decided_at: header.decided_at,
        decided_by: header.decided_by,
        reject_reason: header.reject_reason,
        revises_no: header.revises_no,
        invoices: invoices
            .into_iter()
            .map(|(id, invoice_no, status)| {
                Ok(QuoteInvoice {
                    id,
                    invoice_no,
                    status: payments::status_of(&status)?,
                })
            })
            .collect::<Result<_, ApiError>>()?,
        lines: lines
            .into_iter()
            .map(|line| QuoteLine {
                input: QuoteLineInput {
                    id: line.id,
                    product_id: line.product_id,
                    description: line.description,
                    quantity: u32::try_from(line.quantity).unwrap_or_default(),
                    unit_price: line.unit_price.normalize(),
                    discount_percent: line.discount_percent.normalize(),
                    vat_percent: line.vat_percent.normalize(),
                },
                product_code: line.product_code,
                net_amount: line.net_amount,
                vat_amount: line.vat_amount,
            })
            .collect(),
    }))
}

async fn one(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Quote>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::quote)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    /// Teklif numarası ya da müşteri adı.
    #[serde(default)]
    q: String,
    status: Option<String>,
    kind: Option<String>,
    customer_id: Option<Uuid>,
}

#[derive(sqlx::FromRow)]
struct SummaryRow {
    id: Uuid,
    kind: String,
    status: String,
    quote_no: Option<String>,
    customer_id: Uuid,
    customer_name: String,
    quote_date: Date,
    valid_until: Option<Date>,
    expired: bool,
    currency: String,
    gross_amount: Decimal,
    line_count: i64,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<QuoteSummary>>, ApiError> {
    let mut errors = input::Errors::default();
    let status = match query.status.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(text) => match QuoteStatus::from_db(text) {
            Some(status) => Some(status.as_str()),
            None => {
                errors.add(
                    "status",
                    "Durum draft, sent, accepted, rejected ya da invoiced olmalı.",
                );
                None
            }
        },
    };
    let kind = match query.kind.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(text) => match QuoteKind::from_db(text) {
            Some(kind) => Some(kind.as_str()),
            None => {
                errors.add("kind", "Tür quote ya da proforma olmalı.");
                None
            }
        },
    };
    errors.finish()?;
    let rows: Vec<SummaryRow> = sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
         )
         SELECT q.id, q.kind, q.status, q.quote_no, q.customer_id, p.name AS customer_name,
                q.quote_date, q.valid_until,
                coalesce(q.status = 'sent'
                         AND q.valid_until < (now() AT TIME ZONE zone.tz)::date, false) AS expired,
                q.currency, q.gross_amount,
                (SELECT count(*) FROM quote_lines l WHERE l.quote_id = q.id) AS line_count
           FROM quotes q CROSS JOIN zone JOIN parties p ON p.id = q.customer_id
          WHERE ($1::text IS NULL OR q.status = $1)
            AND ($2::text IS NULL OR q.kind = $2)
            AND ($3::uuid IS NULL OR q.customer_id = $3)
            AND search_fold(coalesce(q.quote_no, '') || ' ' || p.name)
                LIKE '%' || search_fold($4) || '%'
          ORDER BY q.status = 'draft' DESC, q.quote_date DESC, q.quote_no DESC NULLS FIRST,
                   q.created_at DESC
          LIMIT 500",
    )
    .bind(status)
    .bind(kind)
    .bind(query.customer_id)
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(QuoteSummary {
                id: row.id,
                kind: kind_of(&row.kind)?,
                status: status_of(&row.status)?,
                quote_no: row.quote_no,
                customer_id: row.customer_id,
                customer_name: row.customer_name,
                quote_date: row.quote_date,
                valid_until: row.valid_until,
                expired: row.expired,
                currency: currency_of(&row.currency)?,
                gross_amount: row.gross_amount,
                line_count: u32::try_from(row.line_count).unwrap_or_default(),
            })
        })
        .collect::<Result<_, ApiError>>()
        .map(Json)
}

// ---------------------------------------------------------------------------
// Taslak
// ---------------------------------------------------------------------------

/// Denetim izine yazılan taslak özeti (satırların tamamı değil).
#[derive(Serialize)]
struct AuditedDraft {
    kind: QuoteKind,
    customer: String,
    quote_date: String,
    valid_until: Option<String>,
    currency: Currency,
    lines: usize,
    gross: Decimal,
}

/// Satırın tutar hesabı girdisi.
fn line_of(line: &QuoteLineInput) -> Result<Line, String> {
    let vat_rate = VatRate::from_percent(line.vat_percent).map_err(|e| e.to_string())?;
    Ok(Line {
        quantity: line.quantity,
        unit_price: line.unit_price,
        discount_percent: line.discount_percent,
        vat_rate,
    })
}

#[allow(clippy::type_complexity)]
async fn save_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<QuoteInput>,
) -> Result<(StatusCode, Json<Quote>), ApiError> {
    let mut input = input;
    input.notes = input::optional(input.notes);
    for line in &mut input.lines {
        line.description = line.description.trim().to_owned();
        line.unit_price = line.unit_price.normalize();
        line.discount_percent = line.discount_percent.normalize();
        line.vat_percent = line.vat_percent.normalize();
    }

    let mut tx = state.db.begin().await?;
    let existing: Option<(
        String,
        String,
        String,
        Date,
        Option<Date>,
        String,
        i64,
        Decimal,
    )> = sqlx::query_as(
        "SELECT q.status, q.kind, p.name, q.quote_date, q.valid_until, q.currency,
                (SELECT count(*) FROM quote_lines l WHERE l.quote_id = q.id), q.gross_amount
           FROM quotes q JOIN parties p ON p.id = q.customer_id
          WHERE q.id = $1 FOR UPDATE OF q",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((status, kind, ..)) = &existing
        && status != "draft"
    {
        return Err(ApiError::Conflict(format!(
            "Gönderilmiş {} değiştirilemez; \"Kopyala\" ile yeni taslak açıp düzeltin.",
            noun(kind_of(kind)?).to_lowercase()
        )));
    }

    let customer: Option<(String, bool, bool)> =
        sqlx::query_as("SELECT name, is_customer, is_active FROM parties WHERE id = $1")
            .bind(input.customer_id)
            .fetch_optional(&mut *tx)
            .await?;
    let product_ids: Vec<Uuid> = input.lines.iter().map(|l| l.product_id).collect();
    let known: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM products WHERE id = ANY($1)")
        .bind(&product_ids)
        .fetch_all(&mut *tx)
        .await?;

    let mut errors = input::Errors::default();
    let customer_name = match &customer {
        Some((name, true, active)) if *active || existing.is_some() => name.clone(),
        Some((_, false, _)) => {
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
    if let Some(until) = input.valid_until
        && until < input.quote_date
    {
        errors.add(
            "valid_until",
            "Geçerlilik tarihi teklif tarihinden önce olamaz.",
        );
    }
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 2000);
    if input.lines.len() > MAX_LINES {
        errors.add(
            "lines",
            format!("Bir teklifte en çok {MAX_LINES} kalem olabilir."),
        );
    }
    let mut amounts: Vec<LineAmounts> = Vec::with_capacity(input.lines.len());
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        if !known.contains(&line.product_id) {
            errors.add(&field, "Ürün bulunamadı.");
            continue;
        }
        if line.description.is_empty() || line.description.chars().count() > 200 {
            errors.add(&field, "Açıklama zorunlu, en çok 200 karakter.");
            continue;
        }
        if line.quantity == 0 || i32::try_from(line.quantity).is_err() {
            errors.add(&field, "Miktar artı bir tam sayı olmalı.");
            continue;
        }
        if line.discount_percent.scale() > 2 || line.vat_percent.scale() > 2 {
            errors.add(&field, "İskonto ve KDV en çok iki ondalık basamak taşır.");
            continue;
        }
        match line_of(line).and_then(|l| l.amounts(input.currency).map_err(|e| e.to_string())) {
            Ok(line_amounts) => amounts.push(line_amounts),
            Err(message) => errors.add(&field, sentence(&message)),
        }
    }
    errors.finish()?;
    let totals = invoice::totals(input.currency, &amounts)
        .map_err(|e| ApiError::BadRequest(e.to_string()))?;

    if existing.is_none() {
        sqlx::query(
            "INSERT INTO quotes (id, kind, customer_id, quote_date, valid_until, currency,
                                 net_amount, vat_amount, gross_amount, notes, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(id)
        .bind(input.kind.as_str())
        .bind(input.customer_id)
        .bind(input.quote_date)
        .bind(input.valid_until)
        .bind(input.currency.code())
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE quotes
                SET kind = $2, customer_id = $3, quote_date = $4, valid_until = $5, currency = $6,
                    net_amount = $7, vat_amount = $8, gross_amount = $9, notes = $10
              WHERE id = $1",
        )
        .bind(id)
        .bind(input.kind.as_str())
        .bind(input.customer_id)
        .bind(input.quote_date)
        .bind(input.valid_until)
        .bind(input.currency.code())
        .bind(totals.net.amount())
        .bind(totals.vat.amount())
        .bind(totals.gross.amount())
        .bind(&input.notes)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM quote_lines WHERE quote_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for (index, (line, line_amounts)) in input.lines.iter().zip(&amounts).enumerate() {
        let written = sqlx::query(
            "INSERT INTO quote_lines (id, quote_id, line_no, product_id, description, quantity,
                                      unit_price, discount_percent, vat_percent, net_amount,
                                      vat_amount)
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
                "Satır kimliği başka bir teklifte kullanılıyor.".to_owned(),
            ));
        }
        written?;
    }

    let audited = AuditedDraft {
        kind: input.kind,
        customer: customer_name.clone(),
        quote_date: format::date(input.quote_date),
        valid_until: input.valid_until.map(format::date),
        currency: input.currency,
        lines: input.lines.len(),
        gross: totals.gross.amount().normalize(),
    };
    let old = match &existing {
        Some((_, kind, customer, date, until, currency, lines, gross)) => Some(AuditedDraft {
            kind: kind_of(kind)?,
            customer: customer.clone(),
            quote_date: format::date(*date),
            valid_until: until.map(format::date),
            currency: currency_of(currency)?,
            lines: usize::try_from(*lines).unwrap_or_default(),
            gross: gross.normalize(),
        }),
        None => None,
    };
    let label = format!(
        "{customer_name} · {} {}",
        format::decimal(totals.gross.amount(), 2),
        input.currency
    );
    let noun = format!("Taslak {}", noun(input.kind).to_lowercase());
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: ENTITY,
            entity_id: Some(id),
            noun: &noun,
            label: &label,
        },
        old.as_ref(),
        &audited,
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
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
    let found: Option<(String, String, String)> = sqlx::query_as(
        "SELECT q.status, q.kind, p.name FROM quotes q JOIN parties p ON p.id = q.customer_id
          WHERE q.id = $1 FOR UPDATE OF q",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((status, kind, customer)) = found else {
        // Zaten silinmiş: tekrar eden istek başarılı sayılır.
        return Ok(StatusCode::NO_CONTENT);
    };
    let kind = kind_of(&kind)?;
    if status != "draft" {
        return Err(ApiError::Conflict(format!(
            "Gönderilmiş {} silinemez; gerekiyorsa reddedildi olarak işaretleyin.",
            noun(kind).to_lowercase()
        )));
    }
    sqlx::query("DELETE FROM quotes WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!("Taslak {} silindi: {customer}", noun(kind).to_lowercase()),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Durum geçişleri
// ---------------------------------------------------------------------------

/// Teklifi kilitleyip okur; yoksa 404.
async fn lock(connection: &mut PgConnection, id: Uuid) -> Result<Quote, ApiError> {
    let found: Option<Uuid> = sqlx::query_scalar("SELECT id FROM quotes WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    if found.is_none() {
        return Err(crate::error::missing::quote());
    }
    load(connection, id)
        .await?
        .ok_or_else(crate::error::missing::quote)
}

/// Denetim izi cümlesindeki ad: "Teklif TK-2026-0001 · Müşteri".
fn title(quote: &Quote) -> String {
    format!(
        "{} {} · {}",
        noun(quote.kind),
        quote.quote_no.as_deref().unwrap_or("(taslak)"),
        quote.customer_name
    )
}

/// Gönderildi: numara verilir, içerik dondurulur.
async fn send(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Quote>, ApiError> {
    let mut tx = state.db.begin().await?;
    let quote = lock(&mut tx, id).await?;
    if quote.status != QuoteStatus::Draft {
        // Aynı isteğin tekrarı: teklif olduğu gibi döner.
        return Ok(Json(quote));
    }
    let mut errors = input::Errors::default();
    if quote.lines.is_empty() {
        errors.add("lines", "Teklifte kalem yok.");
    }
    let customer_active: bool =
        sqlx::query_scalar("SELECT is_active AND is_customer FROM parties WHERE id = $1")
            .bind(quote.customer_id)
            .fetch_one(&mut *tx)
            .await?;
    if !customer_active {
        errors.add("customer_id", "Müşteri pasif ya da müşteri değil.");
    }
    errors.finish()?;

    let year = quote.quote_date.year();
    let (doc_type, default_prefix) = series(quote.kind);
    let (prefix, number) = ledger::next_number(&mut tx, doc_type, year, default_prefix).await?;
    let quote_no = quote_number(&prefix, year, number);
    sqlx::query(
        "UPDATE quotes SET status = 'sent', quote_no = $2, sent_at = now(), sent_by = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(&quote_no)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "send",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!(
                "{} gönderildi: {quote_no} · {} · {} {}",
                noun(quote.kind),
                quote.customer_name,
                format::decimal(quote.gross_amount, 2),
                quote.currency
            ),
            changes: None,
        },
    )
    .await?;
    // Yeni sürüm gönderildi: eski teklif (karar bekliyor ya da kabul edilmişse) kapanır.
    let revised: Option<(Uuid, String)> = sqlx::query_as(
        "UPDATE quotes o
            SET status = 'rejected', decided_at = now(), decided_by = $2,
                reject_reason = 'Yerine ' || $3 || ' gönderildi.'
          FROM quotes q
         WHERE q.id = $1 AND o.id = q.revises_id AND o.status IN ('sent', 'accepted')
         RETURNING o.id, o.quote_no",
    )
    .bind(id)
    .bind(user.id)
    .bind(&quote_no)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((old_id, old_no)) = revised {
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "reject",
                entity_type: ENTITY,
                entity_id: Some(old_id),
                summary: format!("{old_no} kapandı: yerine {quote_no} gönderildi"),
                changes: None,
            },
        )
        .await?;
    }
    let sent = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    tx.commit().await?;
    Ok(Json(sent))
}

/// Taslak ya da faturalanmış teklifin kararı değişmez.
fn decision_allowed(quote: &Quote) -> Result<(), ApiError> {
    match quote.status {
        QuoteStatus::Draft => Err(ApiError::Conflict(format!(
            "Taslak {} için karar girilmez; önce gönderildi olarak işaretleyin.",
            noun(quote.kind).to_lowercase()
        ))),
        QuoteStatus::Invoiced => Err(ApiError::Conflict(format!(
            "Faturaya dönüştürülmüş {} için karar değişmez.",
            noun(quote.kind).to_lowercase()
        ))),
        _ => Ok(()),
    }
}

/// Müşteri kabul etti. Reddedilmiş teklif de kabul edilebilir (müşteri fikrini değiştirdi).
async fn accept(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Quote>, ApiError> {
    let mut tx = state.db.begin().await?;
    let quote = lock(&mut tx, id).await?;
    if quote.status == QuoteStatus::Accepted {
        return Ok(Json(quote));
    }
    decision_allowed(&quote)?;
    sqlx::query(
        "UPDATE quotes SET status = 'accepted', decided_at = now(), decided_by = $2,
                           reject_reason = NULL
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "accept",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!("Kabul edildi: {}", title(&quote)),
            changes: None,
        },
    )
    .await?;
    let accepted = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    tx.commit().await?;
    Ok(Json(accepted))
}

/// Müşteri reddetti; neden isteğe bağlı. Kabul edilmiş teklif de reddedilebilir.
async fn reject(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<RejectQuote>,
) -> Result<Json<Quote>, ApiError> {
    let reason = input::optional(request.reason);
    let mut errors = input::Errors::default();
    errors.max_len_opt("reason", reason.as_ref(), "Neden", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let quote = lock(&mut tx, id).await?;
    if quote.status == QuoteStatus::Rejected {
        return Ok(Json(quote));
    }
    decision_allowed(&quote)?;
    sqlx::query(
        "UPDATE quotes SET status = 'rejected', decided_at = now(), decided_by = $2,
                           reject_reason = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    let because = reason
        .as_deref()
        .map(|r| format!(" · neden: {r}"))
        .unwrap_or_default();
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "reject",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!("Reddedildi: {}{because}", title(&quote)),
            changes: None,
        },
    )
    .await?;
    let rejected = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    tx.commit().await?;
    Ok(Json(rejected))
}

// ---------------------------------------------------------------------------
// Faturaya dönüştürme ve kopya
// ---------------------------------------------------------------------------

/// Tekliften tek adımda taslak satış faturası: aynı müşteri, kalemler, fiyatlar, iskonto,
/// KDV ve para birimi. Parti seçilmez; kesinleşirken SKT'si en yakın partiler (FEFO) düşülür.
/// Kalem sayısı matbu forma sığmıyorsa taslak yine açılır; fatura ekranı uyarır.
async fn convert(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<ConvertQuote>,
) -> Result<(StatusCode, Json<SalesInvoice>), ApiError> {
    let mut tx = state.db.begin().await?;
    let quote = lock(&mut tx, id).await?;
    // Aynı isteğin tekrarı: açılmış fatura döner, ikincisi açılmaz.
    if let Some(existing) = sales::load(&mut tx, request.id).await? {
        if existing.quote.as_ref().is_some_and(|q| q.id == id) {
            return Ok((StatusCode::OK, Json(existing)));
        }
        return Err(ApiError::Conflict(
            "Bu kimlik başka bir faturada.".to_owned(),
        ));
    }
    let what = noun(quote.kind).to_lowercase();
    match quote.status {
        QuoteStatus::Draft => {
            return Err(ApiError::Conflict(format!(
                "Taslak {what} faturaya dönüştürülemez; önce gönderildi olarak işaretleyin."
            )));
        }
        QuoteStatus::Rejected => {
            return Err(ApiError::Conflict(format!(
                "Reddedilmiş {what} faturaya dönüştürülemez; müşteri onayladıysa önce kabul \
                 edildi olarak işaretleyin."
            )));
        }
        QuoteStatus::Invoiced if quote.has_live_invoice() => {
            let invoice = quote
                .invoices
                .iter()
                .find(|i| i.status != DocumentStatus::Cancelled)
                .and_then(|i| i.invoice_no.clone())
                .unwrap_or_else(|| "taslak fatura".to_owned());
            return Err(ApiError::Conflict(format!(
                "Bu {what} zaten faturaya dönüştürüldü ({invoice})."
            )));
        }
        QuoteStatus::Sent | QuoteStatus::Accepted | QuoteStatus::Invoiced => {}
    }
    let customer: (bool, Option<i32>) = sqlx::query_as(
        "SELECT is_active AND is_customer, payment_term_days FROM parties WHERE id = $1",
    )
    .bind(quote.customer_id)
    .fetch_one(&mut *tx)
    .await?;
    if !customer.0 {
        return Err(ApiError::guided(
            "Müşteri pasif ya da müşteri değil; faturası kesilemez.".to_owned(),
            [dirhem_api_types::ProblemAction::new(
                "Cari kartını aç",
                format!("/cariler/{}/duzenle", quote.customer_id),
            )
            .needs(dirhem_api_types::Permission::CardWrite)],
        ));
    }
    let invoice_date = match request.invoice_date {
        Some(date) => date,
        None => payments::today(&mut tx).await?,
    };
    let due_date = invoice_date + Duration::days(i64::from(customer.1.unwrap_or(0).max(0)));
    // Taslağın kurları geçicidir; kesinleşirken fatura tarihinin kuru yazılır.
    let (rate_try, eur_rate_try) =
        rates::provisional_rates(&state.db, invoice_date, quote.currency).await;
    sqlx::query(
        "INSERT INTO sales_invoices (id, customer_id, invoice_date, due_date, currency, rate_try,
                                     eur_rate_try, net_amount, vat_amount, gross_amount, quote_id,
                                     created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(request.id)
    .bind(quote.customer_id)
    .bind(invoice_date)
    .bind(due_date)
    .bind(quote.currency.code())
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(quote.net_amount)
    .bind(quote.vat_amount)
    .bind(quote.gross_amount)
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    for (index, line) in quote.lines.iter().enumerate() {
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
    // Gönderilmişken doğrudan dönüştürülen teklif kabul edilmiş sayılır.
    sqlx::query(
        "UPDATE quotes SET status = 'invoiced', decided_at = coalesce(decided_at, now()),
                           decided_by = coalesce(decided_by, $2)
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let quote_no = quote.quote_no.clone().unwrap_or_default();
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "invoice",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!("Faturaya dönüştürüldü: {} → taslak fatura", title(&quote)),
            changes: None,
        },
    )
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "create",
            entity_type: "sales_invoice",
            entity_id: Some(request.id),
            summary: format!(
                "{} taslak fatura açıldı: {quote_no} · {} · {} {}",
                match quote.kind {
                    QuoteKind::Quote => "Tekliften",
                    QuoteKind::Proforma => "Proformadan",
                },
                quote.customer_name,
                format::decimal(quote.gross_amount, 2),
                quote.currency
            ),
            changes: None,
        },
    )
    .await?;
    let draft = sales::load(&mut tx, request.id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(draft)))
}

/// Teklifin kopyası yeni taslak olarak açılır: bugünün tarihiyle, aynı geçerlilik süresiyle.
/// Gönderilmiş teklifi düzeltmenin yolu budur. Yeni sürümde (`revise`, "Düzenle") taslak
/// gönderilince eski teklif "reddedildi" olur: müşteride tek geçerli teklif kalır.
async fn copy(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CopyQuote>,
) -> Result<(StatusCode, Json<Quote>), ApiError> {
    let mut tx = state.db.begin().await?;
    let original = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    if let Some(existing) = load(&mut tx, request.id).await? {
        // Aynı isteğin tekrarı: kopya zaten açılmış.
        if existing.status == QuoteStatus::Draft && existing.customer_id == original.customer_id {
            return Ok((StatusCode::OK, Json(existing)));
        }
        return Err(ApiError::Conflict(
            "Bu kimlik başka bir teklifte.".to_owned(),
        ));
    }
    if request.revise {
        if !original.can_revise() {
            return Err(ApiError::Conflict(
                "Yalnız gönderilmiş ya da kabul edilmiş teklif düzenlenir.".to_owned(),
            ));
        }
        // Açık bir yeni sürüm varsa o açılır: aynı teklifin iki taslağı olmaz.
        let open: Option<Uuid> = sqlx::query_scalar(
            "SELECT id FROM quotes WHERE revises_id = $1 AND status = 'draft'
              ORDER BY created_at LIMIT 1",
        )
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?;
        if let Some(open) = open {
            let draft = load(&mut tx, open)
                .await?
                .ok_or_else(crate::error::missing::quote)?;
            return Ok((StatusCode::OK, Json(draft)));
        }
    }
    let today = payments::today(&mut tx).await?;
    let valid_until = original
        .valid_until
        .map(|until| today + (until - original.quote_date));
    sqlx::query(
        "INSERT INTO quotes (id, kind, customer_id, quote_date, valid_until, currency, net_amount,
                             vat_amount, gross_amount, notes, created_by, revises_id)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(request.id)
    .bind(original.kind.as_str())
    .bind(original.customer_id)
    .bind(today)
    .bind(valid_until)
    .bind(original.currency.code())
    .bind(original.net_amount)
    .bind(original.vat_amount)
    .bind(original.gross_amount)
    .bind(&original.notes)
    .bind(user.id)
    .bind(request.revise.then_some(id))
    .execute(&mut *tx)
    .await?;
    for (index, line) in original.lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO quote_lines (id, quote_id, line_no, product_id, description, quantity,
                                      unit_price, discount_percent, vat_percent, net_amount,
                                      vat_amount)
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
            entity_type: ENTITY,
            entity_id: Some(request.id),
            summary: if request.revise {
                format!("Taslak açıldı: {} yeni sürümü", title(&original))
            } else {
                format!("Taslak açıldı: {} kopyası", title(&original))
            },
            changes: None,
        },
    )
    .await?;
    let draft = load(&mut tx, request.id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(draft)))
}

// ---------------------------------------------------------------------------
// PDF
// ---------------------------------------------------------------------------

/// Teklifin PDF'i (A4, logolu). Taslağın PDF'i de alınır; üstünde "TASLAK" yazar.
async fn pdf(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    let mut connection = state.db.acquire().await?;
    let quote = load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::quote)?;
    let company = settings::load(&state.db).await?.fields;
    #[allow(clippy::type_complexity)]
    let customer: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as("SELECT address, tax_office, tax_no, phone FROM parties WHERE id = $1")
        .bind(quote.customer_id)
        .fetch_one(&mut *connection)
        .await?;
    let banks: Vec<(String, String, String)> = if quote.kind == QuoteKind::Proforma {
        sqlx::query_as(
            "SELECT name, currency, iban FROM money_accounts
              WHERE kind = 'bank' AND is_active AND iban IS NOT NULL
              ORDER BY currency = $1 DESC, name",
        )
        .bind(quote.currency.code())
        .fetch_all(&mut *connection)
        .await?
    } else {
        Vec::new()
    };
    let printed_at: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings),
                                                    'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI')",
    )
    .fetch_one(&mut *connection)
    .await?;
    drop(connection);

    let tax = |office: Option<String>, no: Option<String>| {
        [office, no]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let mut amounts = Vec::with_capacity(quote.lines.len());
    let mut rows = Vec::with_capacity(quote.lines.len());
    for (index, line) in quote.lines.iter().enumerate() {
        let input = &line.input;
        amounts.push(
            line_of(input)
                .and_then(|l| l.amounts(quote.currency).map_err(|e| e.to_string()))
                .map_err(ApiError::internal)?,
        );
        rows.push(QuoteRow {
            no: (index + 1).to_string(),
            code: line.product_code.clone(),
            description: input.description.clone(),
            quantity: format::decimal(Decimal::from(input.quantity), 0),
            unit_price: format::unit_price(input.unit_price),
            discount: if input.discount_percent.is_zero() {
                String::new()
            } else {
                format!("%{}", format::percent(input.discount_percent))
            },
            vat: format!("%{}", format::percent(input.vat_percent)),
            amount: format::decimal(line.net_amount, 2),
        });
    }
    let totals = invoice::totals(quote.currency, &amounts).map_err(ApiError::internal)?;
    let money = |amount: Decimal| format::decimal(amount, 2);
    let mut total_rows = Vec::new();
    if !totals.discount.is_zero() {
        total_rows.push(TotalRow {
            label: "Ara toplam".to_owned(),
            value: money(totals.list.amount()),
        });
        total_rows.push(TotalRow {
            label: "İskonto".to_owned(),
            value: money(-totals.discount.amount()),
        });
    }
    total_rows.push(TotalRow {
        label: "KDV hariç toplam".to_owned(),
        value: money(totals.net.amount()),
    });
    for (rate, vat) in &totals.vat_by_rate {
        total_rows.push(TotalRow {
            label: format!("KDV %{}", format::percent(rate.percent())),
            value: money(vat.amount()),
        });
    }

    let validity = quote
        .valid_until
        .map(|until| {
            format!(
                "Bu {} {} tarihine kadar geçerlidir.",
                match quote.kind {
                    QuoteKind::Quote => "teklif",
                    QuoteKind::Proforma => "proforma fatura",
                },
                format::date(until)
            )
        })
        .unwrap_or_default();
    let footnote = match quote.kind {
        QuoteKind::Quote => validity,
        QuoteKind::Proforma => {
            format!("{validity} Proforma fatura ödeme ve ön bilgi içindir; fatura yerine geçmez.")
                .trim()
                .to_owned()
        }
    };
    let number = quote
        .quote_no
        .clone()
        .unwrap_or_else(|| "Taslak".to_owned());
    let doc = QuoteDoc {
        title: match quote.kind {
            QuoteKind::Quote => "TEKLİF",
            QuoteKind::Proforma => "PROFORMA FATURA",
        }
        .to_owned(),
        number: number.clone(),
        draft: quote.status == QuoteStatus::Draft,
        date: format::date(quote.quote_date),
        valid_until: quote.valid_until.map(format::date).unwrap_or_default(),
        company: crate::settings::print_header(&company),
        logo: crate::logo::load(&state.db).await?,
        customer: Header {
            name: quote.customer_name.clone(),
            address: customer.0.unwrap_or_default(),
            tax: tax(customer.1, customer.2),
            phone: customer.3.unwrap_or_default(),
        },
        currency: quote.currency.to_string(),
        lines: rows,
        totals: total_rows,
        gross: format!("{} {}", money(quote.gross_amount), quote.currency),
        notes: quote.notes.clone().unwrap_or_default(),
        banks: banks
            .into_iter()
            .map(|(name, currency, iban)| BankRow {
                name,
                currency,
                iban: grouped_iban(&iban),
            })
            .collect(),
        footnote,
        printed_at,
    };
    let file_name = match &quote.quote_no {
        Some(no) => format!("{no}.pdf"),
        None => format!("{}-taslak.pdf", noun(quote.kind).to_lowercase()),
    };
    let rendered = tokio::task::spawn_blocking(move || doc.render())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{file_name}\""),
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
