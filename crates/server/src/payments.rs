//! Tahsilat ve tediye, belge eşleştirme, açık kalemler, cari ekstre ve bakiye listesi
//! (PLAN.md 6.3; Faz 2 3.6).
//!
//! Eşleştirme modeli: her eşleştirme iki değeri saklar. Kapanan kısım belgenin defter değeriyle
//! (`settled_*`: belgenin kuruyla), ödenen kısım ödemenin değeriyle (`paid_*`: ödeme günü
//! kuruyla); fark kur farkıdır (`fx_difference_try`). Ödeme kesinleşirken yapılan eşleştirmeler
//! ödemenin kendi fişindedir. Sonradan yapılan eşleştirme (ödemenin eşlenmemiş kısmından) ayrı
//! bir fiş yazar: cari satırında ödeme değeri belge değeriyle yer değiştirir, fark 646 / 656'ya
//! gider. Eşleştirmenin geri alınması bu fişin tersidir; ödenen kısım yeniden eşlenmemiş
//! (avans) olur. Ödemenin iptali bütün bu fişleri ve ödemenin fişini ters çevirir.

use std::collections::HashMap;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    Allocation, AllocationInput, CancelPayment, ChequeStatus, ChequeTotal, CurrencyBalance,
    CurrentUser, DocumentKind, DocumentStatus, LastPayment, MatchPayment, OpenItem, PartyAccount,
    PartyAdvance, PartyBalance, PartyMovement, PartySummary, Payment, PaymentDirection,
    PaymentInput, PaymentMethod, PaymentSummary, Permission, SearchHit, Statement, StatementLine,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::posting::{
    AccountRef, ChequeReceipt, Direction, JournalEntry, JournalLine, PartyPayment, Post, RuleKey,
    Settlement, Side,
};
use dirhem_domain::{Currency, DocumentRates, ExchangeRate, Money, aging, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::{AssertSqlSafe, PgConnection};
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, cheques, input, ledger, rates, settings};

pub const DOC_TYPE: &str = "payment";
/// Sonradan eşleme ve geri almanın fişlerinin kaynağı; kaynak kimliği eşleştirmenin kimliği.
pub const ALLOCATION_SOURCE: &str = "payment_allocation";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/payments", get(list))
        .route(
            "/api/v1/payments/{id}",
            get(one).put(save_draft).delete(delete_draft),
        )
        .route("/api/v1/payments/{id}/post", post(post_payment))
        .route("/api/v1/payments/{id}/cancel", post(cancel))
        .route("/api/v1/payments/{id}/allocations", post(match_payment))
        .route(
            "/api/v1/payment-allocations/{id}/void",
            post(void_allocation),
        )
        .route("/api/v1/open-items", get(open_items))
        .route("/api/v1/parties/{id}/statement", get(statement))
        .route("/api/v1/parties/{id}/statements", get(statements))
        .route("/api/v1/parties/{id}/summary", get(summary))
        .route("/api/v1/parties/{id}/statement.pdf", get(statement_pdf))
        .route("/api/v1/balances", get(balances))
}

// ---------------------------------------------------------------------------
// Ortak yardımcılar
// ---------------------------------------------------------------------------

pub fn direction_text(direction: PaymentDirection) -> &'static str {
    match direction {
        PaymentDirection::In => "in",
        PaymentDirection::Out => "out",
    }
}

fn direction_of(text: &str) -> Result<PaymentDirection, ApiError> {
    match text {
        "in" => Ok(PaymentDirection::In),
        "out" => Ok(PaymentDirection::Out),
        other => Err(ApiError::internal(format!(
            "bilinmeyen ödeme yönü: {other}"
        ))),
    }
}

fn method_text(method: PaymentMethod) -> &'static str {
    match method {
        PaymentMethod::Transfer => "transfer",
        PaymentMethod::Cash => "cash",
        PaymentMethod::Cheque => "cheque",
    }
}

fn method_of(text: &str) -> Result<PaymentMethod, ApiError> {
    match text {
        "transfer" => Ok(PaymentMethod::Transfer),
        "cash" => Ok(PaymentMethod::Cash),
        "cheque" => Ok(PaymentMethod::Cheque),
        other => Err(ApiError::internal(format!(
            "bilinmeyen ödeme şekli: {other}"
        ))),
    }
}

fn kind_of(text: &str) -> DocumentKind {
    match text {
        "sales_invoice" => DocumentKind::SalesInvoice,
        "purchase_invoice" => DocumentKind::PurchaseInvoice,
        _ => DocumentKind::Opening,
    }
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

pub fn currency_of(text: &str) -> Result<Currency, ApiError> {
    text.parse()
        .map_err(|_| ApiError::internal(format!("bilinmeyen para birimi: {text}")))
}

pub fn money(amount: Decimal, currency: Currency) -> Result<Money, ApiError> {
    Money::new(amount, currency).map_err(|e| ApiError::internal(e.to_string()))
}

fn domain_error(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

/// Firmanın saat dilimine göre bugün.
pub async fn today(connection: &mut PgConnection) -> Result<Date, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT (now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings),
                                             'Europe/Nicosia'))::date",
    )
    .fetch_one(connection)
    .await?)
}

/// Dönem kilidi: tarih kilit tarihine eşit ya da önceyse kayıt atılamaz.
pub async fn ensure_open_period(db: &sqlx::PgPool, date: Date) -> Result<(), ApiError> {
    ensure_open_period_in(&mut *db.acquire().await?, date).await
}

/// `ensure_open_period`, verilen bağlantıda: işlem açıkken havuzdan ikinci bir bağlantı istemez.
pub async fn ensure_open_period_in(
    connection: &mut PgConnection,
    date: Date,
) -> Result<(), ApiError> {
    if let Some(lock) = settings::load_in(connection).await?.period_lock_date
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
    Ok(())
}

/// Ödeme numarası: tahsilat `TH-2026-00012`, tediye `TD-2026-00007`.
pub async fn next_payment_no(
    connection: &mut PgConnection,
    direction: PaymentDirection,
    date: Date,
) -> Result<String, ApiError> {
    let (doc_type, prefix) = match direction {
        PaymentDirection::In => ("payment_in", "TH"),
        PaymentDirection::Out => ("payment_out", "TD"),
    };
    let year = date.year();
    let (prefix, number) = ledger::next_number(connection, doc_type, year, prefix).await?;
    Ok(format!("{prefix}-{year}-{number:05}"))
}

/// Kapatılabilecek belge: kesinleşmiş satış ya da alış faturası ya da açılış kalemi ve açık
/// kısmının defter değerleri.
#[derive(Debug, Clone)]
pub struct OpenDocument {
    pub kind: DocumentKind,
    pub id: Uuid,
    pub party_id: Uuid,
    pub party_name: String,
    pub document_no: String,
    pub document_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub gross: Decimal,
    /// Açık kısım: kendi para biriminde ve defterdeki TL ile EUR değeriyle.
    pub open: Amounts,
}

impl OpenDocument {
    /// `payment_allocations`'ta belgeyi gösteren sütun.
    fn link_column(&self) -> &'static str {
        match self.kind {
            DocumentKind::SalesInvoice => "sales_invoice_id",
            DocumentKind::PurchaseInvoice => "purchase_invoice_id",
            DocumentKind::Opening => "opening_item_id",
        }
    }
}

#[derive(sqlx::FromRow)]
struct OpenRow {
    id: Uuid,
    party_id: Uuid,
    party_name: String,
    document_no: String,
    document_date: Date,
    due_date: Date,
    currency: String,
    gross_amount: Decimal,
    gross_try: Decimal,
    gross_eur: Decimal,
    settled_amount: Decimal,
    settled_try: Decimal,
    settled_eur: Decimal,
}

/// Belgelerin açık kısımları: faturalar ve geçişte devralınan açık kalemler. `ids` boşsa bütün
/// belgeler (yalnızca açık olanlar), vade sırasıyla. `lock` ile belgeler kilitlenir: aynı anda
/// iki ödeme aynı açık tutarı kapatamaz.
pub async fn open_documents(
    connection: &mut PgConnection,
    direction: PaymentDirection,
    ids: Option<&[Uuid]>,
    party_id: Option<Uuid>,
    lock: bool,
) -> Result<Vec<OpenDocument>, ApiError> {
    let (kind, table, party, number, date, link, opening_direction) = match direction {
        PaymentDirection::In => (
            DocumentKind::SalesInvoice,
            "sales_invoices",
            "customer_id",
            "invoice_no",
            "invoice_date",
            "sales_invoice_id",
            "receivable",
        ),
        PaymentDirection::Out => (
            DocumentKind::PurchaseInvoice,
            "purchase_invoices",
            "supplier_id",
            "supplier_invoice_no",
            "invoice_date",
            "purchase_invoice_id",
            "payable",
        ),
    };
    if lock && let Some(ids) = ids {
        sqlx::query(AssertSqlSafe(format!(
            "SELECT id FROM {table} WHERE id = ANY($1) ORDER BY id FOR UPDATE"
        )))
        .bind(ids)
        .execute(&mut *connection)
        .await?;
        sqlx::query("SELECT id FROM opening_items WHERE id = ANY($1) ORDER BY id FOR UPDATE")
            .bind(ids)
            .execute(&mut *connection)
            .await?;
    }
    let invoices: Vec<OpenRow> = sqlx::query_as(AssertSqlSafe(format!(
        "SELECT d.id, d.{party} AS party_id, p.name AS party_name, d.{number} AS document_no,
                d.{date} AS document_date, d.due_date, d.currency, d.gross_amount, d.gross_try,
                d.gross_eur,
                coalesce(sum(a.settled_amount), 0) AS settled_amount,
                coalesce(sum(a.settled_try), 0) AS settled_try,
                coalesce(sum(a.settled_eur), 0) AS settled_eur
           FROM {table} d
           JOIN parties p ON p.id = d.{party}
           LEFT JOIN (payment_allocations a JOIN payments pay
                        ON pay.id = a.payment_id AND pay.status = 'posted')
                  ON a.{link} = d.id AND a.voided_at IS NULL
          WHERE d.status = 'posted'
            AND ($1::uuid[] IS NULL OR d.id = ANY($1))
            AND ($2::uuid IS NULL OR d.{party} = $2)
          GROUP BY d.id, p.name
         HAVING $1::uuid[] IS NOT NULL OR d.gross_amount - coalesce(sum(a.settled_amount), 0) > 0"
    )))
    .bind(ids)
    .bind(party_id)
    .fetch_all(&mut *connection)
    .await?;
    // Açılış kaleminin defter değeri, açılış fişinde onun için yazılan cari satırıdır (kaynak
    // `opening`; kalem düzeltildiyse düzeltme fişindeki satır, kaynak `opening_item`; aynı cari,
    // para birimi, tutar ve taraf). Aynı tutarlı iki kalemin satırları da aynı değerdedir.
    let openings: Vec<OpenRow> = sqlx::query_as(
        "SELECT o.id, o.party_id, p.name AS party_name,
                coalesce(o.doc_no, 'Açılış') AS document_no, o.doc_date AS document_date,
                o.due_date, o.currency, o.amount AS gross_amount,
                coalesce(b.book_try, round(o.amount * o.rate_try, 2)) AS gross_try,
                coalesce(b.book_eur, CASE WHEN o.currency = 'EUR' THEN o.amount ELSE 0 END)
                    AS gross_eur,
                coalesce(sum(a.settled_amount), 0) AS settled_amount,
                coalesce(sum(a.settled_try), 0) AS settled_try,
                coalesce(sum(a.settled_eur), 0) AS settled_eur
           FROM opening_items o
           JOIN parties p ON p.id = o.party_id
           LEFT JOIN LATERAL (
                SELECT l.debit_try + l.credit_try AS book_try, l.amount_eur AS book_eur
                  FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
                 WHERE e.source_type IN ('opening', 'opening_item') AND e.reverses_id IS NULL
                   AND l.party_id = o.party_id AND l.currency = o.currency
                   AND l.amount_orig = o.amount
                   AND CASE WHEN o.direction = 'receivable' THEN l.debit_try > 0
                            ELSE l.credit_try > 0 END
                 ORDER BY e.entry_date DESC, e.entry_no DESC
                 LIMIT 1) b ON true
           LEFT JOIN (payment_allocations a JOIN payments pay
                        ON pay.id = a.payment_id AND pay.status = 'posted')
                  ON a.opening_item_id = o.id AND a.voided_at IS NULL
          WHERE o.direction = $3
            AND ($1::uuid[] IS NULL OR o.id = ANY($1))
            AND ($2::uuid IS NULL OR o.party_id = $2)
          GROUP BY o.id, p.name, b.book_try, b.book_eur
         HAVING $1::uuid[] IS NOT NULL OR o.amount - coalesce(sum(a.settled_amount), 0) > 0",
    )
    .bind(ids)
    .bind(party_id)
    .bind(opening_direction)
    .fetch_all(&mut *connection)
    .await?;

    let mut documents = invoices
        .into_iter()
        .map(|row| (kind, row))
        .chain(openings.into_iter().map(|row| (DocumentKind::Opening, row)))
        .map(|(kind, row)| {
            let currency = currency_of(&row.currency)?;
            Ok(OpenDocument {
                kind,
                id: row.id,
                party_id: row.party_id,
                party_name: row.party_name,
                document_no: row.document_no,
                document_date: row.document_date,
                due_date: row.due_date,
                currency,
                gross: row.gross_amount,
                open: Amounts {
                    original: money(row.gross_amount - row.settled_amount, currency)?,
                    try_amount: money(row.gross_try - row.settled_try, Currency::Try)?,
                    eur_amount: money(row.gross_eur - row.settled_eur, Currency::Eur)?,
                },
            })
        })
        .collect::<Result<Vec<_>, ApiError>>()?;
    documents.sort_by(|a, b| {
        (a.due_date, a.document_date, &a.document_no).cmp(&(
            b.due_date,
            b.document_date,
            &b.document_no,
        ))
    });
    Ok(documents)
}

/// Ödemenin para birimindeki karşılık: belge para birimi aynıysa kendisi, değilse çevirme
/// kuruyla.
fn paid_for(
    settled: Money,
    payment_currency: Currency,
    conversion: Option<ExchangeRate>,
) -> Result<Money, ApiError> {
    if settled.currency() == payment_currency {
        return Ok(settled);
    }
    let rate = conversion.ok_or_else(|| {
        ApiError::field(
            "conversion_rate",
            &format!(
                "{} belge {} ile kapatılıyor: çevirme kurunu yazın.",
                settled.currency(),
                payment_currency
            ),
        )
    })?;
    rate.convert(settled).map_err(domain_error)
}

/// Bir eşleştirmenin defter değerleri.
#[derive(Debug, Clone, Copy)]
pub struct AllocationValues {
    pub settled: Amounts,
    pub paid: Amounts,
}

impl AllocationValues {
    /// Kur farkı, TL: artı kâr, eksi zarar.
    pub fn fx(&self, direction: PaymentDirection) -> Decimal {
        let difference = self.paid.try_amount.amount() - self.settled.try_amount.amount();
        match direction {
            PaymentDirection::In => difference,
            PaymentDirection::Out => -difference,
        }
    }
}

/// Sonradan eşleme fişi: cari satırında ödeme değeri belge değeriyle yer değiştirir.
/// Tahsilatta cari ödeme değeriyle borçlanır (avans kapanır), belge değeriyle alacaklanır
/// (fatura kapanır); tediyede tersi. Fark kur farkıdır.
fn match_entry(
    direction: PaymentDirection,
    party_account: RuleKey,
    party_id: Uuid,
    values: AllocationValues,
) -> Result<JournalEntry, ApiError> {
    let (debit, credit) = match direction {
        PaymentDirection::In => (values.paid, values.settled),
        PaymentDirection::Out => (values.settled, values.paid),
    };
    let account = AccountRef::Rule(party_account);
    let mut lines = vec![
        JournalLine::new(account, Side::Debit, debit)
            .map_err(domain_error)?
            .with_party(party_id),
        JournalLine::new(account, Side::Credit, credit)
            .map_err(domain_error)?
            .with_party(party_id),
    ];
    let difference_try = debit.try_amount.amount() - credit.try_amount.amount();
    let difference_eur = debit.eur_amount.amount() - credit.eur_amount.amount();
    if !difference_try.is_zero() {
        // Borç fazlaysa alacak eksik: kur farkı kârı; alacak fazlaysa zarar.
        let (key, side) = if difference_try > Decimal::ZERO {
            (RuleKey::FxGain, Side::Credit)
        } else {
            (RuleKey::FxLoss, Side::Debit)
        };
        let same_direction = (difference_eur > Decimal::ZERO) == (difference_try > Decimal::ZERO);
        let eur = if same_direction {
            difference_eur.abs()
        } else {
            Decimal::ZERO
        };
        let try_amount = money(difference_try.abs(), Currency::Try)?;
        lines.push(
            JournalLine::new(
                AccountRef::Rule(key),
                side,
                Amounts {
                    original: try_amount,
                    try_amount,
                    eur_amount: money(eur, Currency::Eur)?,
                },
            )
            .map_err(domain_error)?,
        );
    }
    JournalEntry::new(lines).map_err(domain_error)
}

fn party_account(direction: PaymentDirection) -> RuleKey {
    match direction {
        PaymentDirection::In => RuleKey::SalesReceivable,
        PaymentDirection::Out => RuleKey::PurchasePayable,
    }
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct PaymentRow {
    id: Uuid,
    status: String,
    payment_no: Option<String>,
    direction: String,
    party_id: Uuid,
    party_name: String,
    payment_date: Date,
    method: String,
    money_account_id: Option<Uuid>,
    money_account_name: Option<String>,
    cheque_id: Option<Uuid>,
    import_file_id: Option<Uuid>,
    currency: String,
    amount: Decimal,
    conversion_rate: Option<Decimal>,
    rate_try: Decimal,
    eur_rate_try: Decimal,
    amount_try: Decimal,
    amount_eur: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct AllocationRow {
    id: Uuid,
    document_kind: String,
    document_id: Uuid,
    document_no: Option<String>,
    document_date: Date,
    document_currency: String,
    settled_amount: Decimal,
    paid_amount: Decimal,
    fx_difference_try: Decimal,
    voided: bool,
}

/// Cari tahsilatı ya da ödemesi. Maaş ödemeleri de `payments` tablosundadır ama personel
/// modülünündür (`server::payroll`): burada görünmez, buradan iptal edilmez ya da eşlenmez.
pub async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<Payment>, ApiError> {
    let row: Option<PaymentRow> = sqlx::query_as(
        "SELECT pay.id, pay.status, pay.payment_no, pay.direction, pay.party_id,
                p.name AS party_name, pay.payment_date, pay.method, pay.money_account_id,
                m.name AS money_account_name, pay.cheque_id, pay.import_file_id, pay.currency,
                pay.amount, pay.conversion_rate, pay.rate_try, pay.eur_rate_try, pay.amount_try,
                pay.amount_eur, pay.notes, pay.cancel_reason
           FROM payments pay
           JOIN parties p ON p.id = pay.party_id
           LEFT JOIN money_accounts m ON m.id = pay.money_account_id
          WHERE pay.id = $1 AND (p.is_customer OR p.is_supplier)",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let allocations: Vec<AllocationRow> = sqlx::query_as(
        "SELECT a.id,
                CASE WHEN a.sales_invoice_id IS NOT NULL THEN 'sales_invoice'
                     WHEN a.purchase_invoice_id IS NOT NULL THEN 'purchase_invoice'
                     ELSE 'opening' END AS document_kind,
                coalesce(a.sales_invoice_id, a.purchase_invoice_id, a.opening_item_id) AS document_id,
                coalesce(s.invoice_no, pi.supplier_invoice_no, o.doc_no, 'Açılış') AS document_no,
                coalesce(s.invoice_date, pi.invoice_date, o.doc_date) AS document_date,
                coalesce(s.currency, pi.currency, o.currency) AS document_currency,
                a.settled_amount, a.paid_amount, a.fx_difference_try,
                a.voided_at IS NOT NULL AS voided
           FROM payment_allocations a
           LEFT JOIN sales_invoices s ON s.id = a.sales_invoice_id
           LEFT JOIN purchase_invoices pi ON pi.id = a.purchase_invoice_id
           LEFT JOIN opening_items o ON o.id = a.opening_item_id
          WHERE a.payment_id = $1
          ORDER BY a.created_at, a.id",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let status = status_of(&row.status)?;
    let currency = currency_of(&row.currency)?;
    let posted = status != DocumentStatus::Draft;
    let used: Decimal = allocations
        .iter()
        .filter(|a| !a.voided)
        .map(|a| a.paid_amount)
        .sum();
    let cheque = match row.cheque_id {
        Some(cheque_id) => cheques::load(connection, cheque_id).await?,
        None => None,
    };
    Ok(Some(Payment {
        id: row.id,
        status,
        payment_no: row.payment_no,
        direction: direction_of(&row.direction)?,
        party_id: row.party_id,
        party_name: row.party_name,
        payment_date: row.payment_date,
        method: method_of(&row.method)?,
        money_account_id: row.money_account_id,
        money_account_name: row.money_account_name,
        cheque,
        currency,
        amount: row.amount,
        conversion_rate: row.conversion_rate.map(|r| r.normalize()),
        import_file_id: row.import_file_id,
        rate_try: posted.then_some(row.rate_try.normalize()),
        eur_rate_try: posted.then_some(row.eur_rate_try.normalize()),
        amount_try: posted.then_some(row.amount_try),
        amount_eur: posted.then_some(row.amount_eur),
        unapplied: if status == DocumentStatus::Cancelled {
            Decimal::ZERO
        } else {
            row.amount - used
        },
        notes: row.notes,
        cancel_reason: row.cancel_reason,
        allocations: allocations
            .into_iter()
            .map(|a| {
                Ok(Allocation {
                    id: a.id,
                    document_kind: kind_of(&a.document_kind),
                    document_id: a.document_id,
                    document_no: a.document_no.unwrap_or_default(),
                    document_date: a.document_date,
                    document_currency: currency_of(&a.document_currency)?,
                    settled_amount: a.settled_amount,
                    paid_amount: a.paid_amount,
                    fx_difference_try: a.fx_difference_try,
                    voided: a.voided,
                })
            })
            .collect::<Result<_, ApiError>>()?,
    }))
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Payment>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::payment)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    direction: Option<PaymentDirection>,
    party_id: Option<Uuid>,
    status: Option<String>,
    /// Ödeme numarası ya da cari adı.
    #[serde(default)]
    q: String,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<PaymentSummary>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        Option<String>,
        String,
        Uuid,
        String,
        Date,
        String,
        String,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT pay.id, pay.status, pay.payment_no, pay.direction, pay.party_id, p.name,
                pay.payment_date, pay.method, pay.currency, pay.amount,
                CASE WHEN pay.status = 'cancelled' THEN 0
                     ELSE pay.amount - coalesce((SELECT sum(a.paid_amount) FROM payment_allocations a
                                                  WHERE a.payment_id = pay.id AND a.voided_at IS NULL), 0)
                END
           FROM payments pay JOIN parties p ON p.id = pay.party_id
          -- Maaş ödemeleri personel ekranındadır (payroll.rs).
          WHERE (p.is_customer OR p.is_supplier)
            AND ($1::text IS NULL OR pay.direction = $1)
            AND ($2::uuid IS NULL OR pay.party_id = $2)
            AND ($3::text IS NULL OR pay.status = $3)
            AND search_fold(coalesce(pay.payment_no, '') || ' ' || p.name)
                LIKE '%' || search_fold($4) || '%'
          ORDER BY pay.status = 'draft' DESC, pay.payment_date DESC, pay.payment_no DESC NULLS FIRST
          LIMIT 500",
    )
    .bind(query.direction.map(direction_text))
    .bind(query.party_id)
    .bind(query.status.filter(|s| !s.trim().is_empty()))
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(
            |(
                id,
                status,
                no,
                direction,
                party_id,
                party_name,
                date,
                method,
                currency,
                amount,
                unapplied,
            )| {
                Ok(PaymentSummary {
                    id,
                    status: status_of(&status)?,
                    payment_no: no,
                    direction: direction_of(&direction)?,
                    party_id,
                    party_name,
                    payment_date: date,
                    method: method_of(&method)?,
                    currency: currency_of(&currency)?,
                    amount,
                    unapplied,
                })
            },
        )
        .collect::<Result<_, _>>()
        .map(Json)
}

// ---------------------------------------------------------------------------
// Taslak
// ---------------------------------------------------------------------------

/// Eşleştirme isteklerini denetler; ödemenin para birimindeki karşılıklarıyla döndürür.
#[allow(clippy::too_many_arguments)]
pub async fn check_allocations(
    connection: &mut PgConnection,
    errors: &mut input::Errors,
    direction: PaymentDirection,
    party_id: Uuid,
    payment_currency: Currency,
    conversion: Option<ExchangeRate>,
    requested: &[AllocationInput],
    lock: bool,
) -> Result<Vec<(OpenDocument, Money, Money)>, ApiError> {
    let ids: Vec<Uuid> = requested.iter().map(|a| a.document_id).collect();
    let documents = open_documents(connection, direction, Some(&ids), None, lock).await?;
    let mut checked = Vec::with_capacity(requested.len());
    let mut other_currency: Option<Currency> = None;
    for (index, allocation) in requested.iter().enumerate() {
        let field = format!("allocations[{index}]");
        if requested[..index]
            .iter()
            .any(|a| a.document_id == allocation.document_id)
        {
            errors.add(&field, "Aynı belge iki kez eşlenmiş.");
            continue;
        }
        let Some(document) = documents.iter().find(|d| d.id == allocation.document_id) else {
            errors.add(&field, "Kesinleşmiş belge bulunamadı.");
            continue;
        };
        if document.party_id != party_id {
            errors.add(&field, "Belge bu cariye ait değil.");
            continue;
        }
        let settled = allocation.settled_amount.normalize();
        if settled <= Decimal::ZERO || settled.scale() > 2 {
            errors.add(
                &field,
                "Kapanan tutar sıfırdan büyük, en çok iki ondalık olmalı.",
            );
            continue;
        }
        if settled > document.open.original.amount() {
            errors.add(
                &field,
                format!(
                    "{} belgesinin açık tutarı {} {}; daha fazlası kapatılamaz.",
                    document.document_no,
                    format::decimal(document.open.original.amount(), 2),
                    document.currency
                ),
            );
            continue;
        }
        if document.currency != payment_currency {
            match other_currency {
                Some(other) if other != document.currency => {
                    errors.add(
                        &field,
                        "Bir ödemeyle en çok bir başka para birimindeki belgeler kapatılır.",
                    );
                    continue;
                }
                _ => other_currency = Some(document.currency),
            }
        }
        let settled = money(settled, document.currency)?;
        let paid = match paid_for(settled, payment_currency, conversion) {
            Ok(paid) => paid,
            Err(ApiError::Validation(list)) => {
                for error in list {
                    errors.add(&error.field, error.message);
                }
                continue;
            }
            Err(other) => return Err(other),
        };
        checked.push((document.clone(), settled, paid));
    }
    Ok(checked)
}

pub fn conversion_for(
    errors: &mut input::Errors,
    rate: Option<Decimal>,
    allocations: &[AllocationInput],
    documents_currency: Option<Currency>,
    payment_currency: Currency,
) -> Option<ExchangeRate> {
    let rate = rate?;
    if allocations.is_empty() {
        return None;
    }
    let document = documents_currency.filter(|c| *c != payment_currency)?;
    match ExchangeRate::new(document, payment_currency, rate) {
        Ok(rate) => Some(rate),
        Err(error) => {
            errors.add("conversion_rate", error.to_string());
            None
        }
    }
}

/// İstekteki belgelerin (aynı ödemenin para biriminden farklı olan) para birimi.
pub async fn documents_currency(
    connection: &mut PgConnection,
    direction: PaymentDirection,
    allocations: &[AllocationInput],
    payment_currency: Currency,
) -> Result<Option<Currency>, ApiError> {
    let ids: Vec<Uuid> = allocations.iter().map(|a| a.document_id).collect();
    let table = match direction {
        PaymentDirection::In => "sales_invoices",
        PaymentDirection::Out => "purchase_invoices",
    };
    let currencies: Vec<String> = sqlx::query_scalar(AssertSqlSafe(format!(
        "SELECT currency FROM {table} WHERE id = ANY($1) AND currency <> $2
         UNION
         SELECT currency FROM opening_items WHERE id = ANY($1) AND currency <> $2"
    )))
    .bind(&ids)
    .bind(payment_currency.code())
    .fetch_all(&mut *connection)
    .await?;
    currencies.first().map(|c| currency_of(c)).transpose()
}

async fn save_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<PaymentInput>,
) -> Result<(StatusCode, Json<Payment>), ApiError> {
    let mut input = input;
    input.notes = input::optional(input.notes);
    input.amount = input.amount.normalize();
    if let Some(cheque) = &mut input.cheque {
        cheque.cheque_no = cheque.cheque_no.trim().to_owned();
        cheque.bank_name = cheque.bank_name.trim().to_owned();
        cheque.drawer = input::optional(cheque.drawer.take());
    }

    let mut tx = state.db.begin().await?;
    let old = load(&mut tx, id).await?;
    if old
        .as_ref()
        .is_some_and(|o| o.status != DocumentStatus::Draft)
    {
        return Err(ApiError::Conflict(
            "Kesinleşmiş ödeme değiştirilemez; iptal edip yeniden girin.".to_owned(),
        ));
    }

    let mut errors = input::Errors::default();
    let party: Option<(String, bool, bool, bool)> = sqlx::query_as(
        "SELECT name, is_customer, is_supplier, is_active FROM parties WHERE id = $1",
    )
    .bind(input.party_id)
    .fetch_optional(&mut *tx)
    .await?;
    let party_name = match (&party, input.direction) {
        (None, _) => {
            errors.add("party_id", "Cari seçin.");
            String::new()
        }
        (Some((_, _, _, false)), _) => {
            errors.add("party_id", "Cari pasif.");
            String::new()
        }
        (Some((_, false, _, _)), PaymentDirection::In) => {
            errors.add("party_id", "Tahsilat yalnızca müşteriden yapılır.");
            String::new()
        }
        (Some((_, _, false, _)), PaymentDirection::Out) => {
            errors.add("party_id", "Ödeme yalnızca tedarikçiye yapılır.");
            String::new()
        }
        (Some((name, ..)), _) => name.clone(),
    };
    if input.amount <= Decimal::ZERO {
        errors.add("amount", "Tutar sıfırdan büyük olmalı.");
    } else {
        errors.decimal("amount", input.amount, "Tutar", 2, input::amount_limit());
    }
    if let Some(rate) = input.conversion_rate
        && (rate <= Decimal::ZERO || rate.normalize().scale() > 6)
    {
        errors.add(
            "conversion_rate",
            "Çevirme kuru sıfırdan büyük, en çok altı ondalık olmalı.",
        );
    }
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);

    match input.method {
        PaymentMethod::Cheque => {
            if input.direction == PaymentDirection::Out {
                errors.add(
                    "method",
                    "Tedarikçiye çek, portföydeki çekin cirosuyla verilir (Çekler ekranı).",
                );
            }
            if input.money_account_id.is_some() {
                errors.add(
                    "money_account_id",
                    "Çekle tahsilatta kasa/banka hesabı seçilmez.",
                );
            }
            match &input.cheque {
                None => errors.add("cheque", "Çekin bilgilerini girin."),
                Some(cheque) => {
                    errors.required("cheque.cheque_no", &cheque.cheque_no, "Çek numarası", 50);
                    errors.required("cheque.bank_name", &cheque.bank_name, "Banka", 100);
                    errors.max_len_opt("cheque.drawer", cheque.drawer.as_ref(), "Keşideci", 200);
                }
            }
        }
        method => {
            if input.cheque.is_some() {
                errors.add("cheque", "Çek bilgisi yalnızca çekle tahsilatta girilir.");
            }
            match input.money_account_id {
                None => errors.add("money_account_id", "Kasa ya da banka hesabı seçin."),
                Some(account) => {
                    let found: Option<(String, String, bool)> = sqlx::query_as(
                        "SELECT kind, currency, is_active FROM money_accounts WHERE id = $1",
                    )
                    .bind(account)
                    .fetch_optional(&mut *tx)
                    .await?;
                    match found {
                        None => errors.add("money_account_id", "Hesap bulunamadı."),
                        Some((_, _, false)) => errors.add("money_account_id", "Hesap pasif."),
                        Some((kind, currency, true)) => {
                            if currency != input.currency.code() {
                                errors.add(
                                    "money_account_id",
                                    format!("Bu hesap {currency}; ödeme {}.", input.currency),
                                );
                            }
                            let expected = if method == PaymentMethod::Cash {
                                "cash"
                            } else {
                                "bank"
                            };
                            if kind != expected {
                                errors.add(
                                    "money_account_id",
                                    if method == PaymentMethod::Cash {
                                        "Nakit ödemede kasa hesabı seçin."
                                    } else {
                                        "Havalede banka hesabı seçin."
                                    },
                                );
                            }
                        }
                    }
                }
            }
        }
    }

    if let Some(file) = input.import_file_id {
        if input.direction != PaymentDirection::Out {
            errors.add(
                "import_file_id",
                "İthalat ön ödemesi yalnızca ödeme olarak girilir.",
            );
        }
        if !input.allocations.is_empty() {
            errors.add("allocations", "İthalat avansı fatura kapatmaz.");
        }
        let found: Option<(Uuid, String)> =
            sqlx::query_as("SELECT supplier_id, status FROM import_files WHERE id = $1")
                .bind(file)
                .fetch_optional(&mut *tx)
                .await?;
        match found {
            None => errors.add("import_file_id", "İthalat dosyası bulunamadı."),
            Some((supplier, _)) if supplier != input.party_id => {
                errors.add("import_file_id", "Dosyanın tedarikçisi bu cari değil.")
            }
            Some((_, status)) if status != "open" && status != "paid" => errors.add(
                "import_file_id",
                "Dosya açık değil; mal girişi yapılmış ya da kapanmış dosyaya avans ödenmez.",
            ),
            _ => {}
        }
    }

    let documents_currency =
        documents_currency(&mut tx, input.direction, &input.allocations, input.currency).await?;
    let conversion = conversion_for(
        &mut errors,
        input.conversion_rate,
        &input.allocations,
        documents_currency,
        input.currency,
    );
    let checked = check_allocations(
        &mut tx,
        &mut errors,
        input.direction,
        input.party_id,
        input.currency,
        conversion,
        &input.allocations,
        false,
    )
    .await?;
    let used = checked
        .iter()
        .try_fold(Money::zero(input.currency), |sum, (_, _, paid)| {
            sum.checked_add(*paid)
        })
        .map_err(domain_error)?;
    if used.amount() > input.amount {
        errors.add(
            "allocations",
            format!(
                "Eşlenen tutar ({} {}) ödemeyi aşıyor.",
                format::decimal(used.amount(), 2),
                input.currency
            ),
        );
    }
    errors.finish()?;

    let (rate_try, eur_rate_try) =
        rates::provisional_rates(&state.db, input.payment_date, input.currency).await;
    let cheque_id = match (&input.cheque, &old) {
        (Some(cheque), _) => Some(
            cheques::save_draft_cheque(
                &mut tx,
                &user,
                old.as_ref().and_then(|o| o.cheque.as_ref().map(|c| c.id)),
                input.party_id,
                input.payment_date,
                input.currency,
                input.amount,
                cheque,
            )
            .await?,
        ),
        (None, _) => None,
    };
    let amount_try = round2(input.amount * rate_try);
    let amount_eur = round2(amount_try / eur_rate_try);
    if old.is_none() {
        sqlx::query(
            "INSERT INTO payments (id, direction, party_id, payment_date, method, money_account_id,
                                   cheque_id, import_file_id, currency, amount, conversion_rate,
                                   rate_try, eur_rate_try, amount_try, amount_eur, notes, created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)",
        )
        .bind(id)
        .bind(direction_text(input.direction))
        .bind(input.party_id)
        .bind(input.payment_date)
        .bind(method_text(input.method))
        .bind(input.money_account_id)
        .bind(cheque_id)
        .bind(input.import_file_id)
        .bind(input.currency.code())
        .bind(input.amount)
        .bind(input.conversion_rate)
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(amount_try)
        .bind(amount_eur)
        .bind(&input.notes)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query("DELETE FROM payment_allocations WHERE payment_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        sqlx::query(
            "UPDATE payments
                SET direction = $2, party_id = $3, payment_date = $4, method = $5,
                    money_account_id = $6, cheque_id = $7, import_file_id = $8, currency = $9,
                    amount = $10, conversion_rate = $11, rate_try = $12, eur_rate_try = $13,
                    amount_try = $14, amount_eur = $15, notes = $16
              WHERE id = $1",
        )
        .bind(id)
        .bind(direction_text(input.direction))
        .bind(input.party_id)
        .bind(input.payment_date)
        .bind(method_text(input.method))
        .bind(input.money_account_id)
        .bind(cheque_id)
        .bind(input.import_file_id)
        .bind(input.currency.code())
        .bind(input.amount)
        .bind(input.conversion_rate)
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(amount_try)
        .bind(amount_eur)
        .bind(&input.notes)
        .execute(&mut *tx)
        .await?;
        // Çekten havaleye dönen taslağın çek kartı silinir.
        if let Some(old_cheque) = old.as_ref().and_then(|o| o.cheque.as_ref())
            && cheque_id != Some(old_cheque.id)
        {
            sqlx::query("DELETE FROM cheques WHERE id = $1")
                .bind(old_cheque.id)
                .execute(&mut *tx)
                .await?;
        }
    }
    for (document, settled, paid) in &checked {
        insert_allocation(&mut tx, &user, id, document, *settled, *paid, None).await?;
    }

    let label = format!(
        "{party_name} · {} {}",
        format::decimal(input.amount, 2),
        input.currency
    );
    let noun = match input.direction {
        PaymentDirection::In => "Taslak tahsilat",
        PaymentDirection::Out => "Taslak ödeme",
    };
    let audited = AuditedDraft {
        party: party_name.clone(),
        date: format::date(input.payment_date),
        currency: input.currency,
        amount: input.amount,
        allocations: checked.len(),
    };
    let old_audited = old.as_ref().map(|o| AuditedDraft {
        party: o.party_name.clone(),
        date: format::date(o.payment_date),
        currency: o.currency,
        amount: o.amount.normalize(),
        allocations: o.allocations.len(),
    });
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            noun,
            label: &label,
        },
        old_audited.as_ref(),
        &audited,
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok((
        if old.is_none() {
            StatusCode::CREATED
        } else {
            StatusCode::OK
        },
        Json(saved),
    ))
}

#[derive(serde::Serialize)]
struct AuditedDraft {
    party: String,
    date: String,
    currency: Currency,
    amount: Decimal,
    allocations: usize,
}

pub async fn insert_allocation(
    connection: &mut PgConnection,
    user: &CurrentUser,
    payment_id: Uuid,
    document: &OpenDocument,
    settled: Money,
    paid: Money,
    allocation_id: Option<Uuid>,
) -> Result<Uuid, ApiError> {
    let id = allocation_id.unwrap_or_else(Uuid::now_v7);
    let column = document.link_column();
    sqlx::query(AssertSqlSafe(format!(
        "INSERT INTO payment_allocations (id, payment_id, {column}, settled_amount, paid_amount,
                                          created_by)
         VALUES ($1, $2, $3, $4, $5, $6)"
    )))
    .bind(id)
    .bind(payment_id)
    .bind(document.id)
    .bind(settled.amount())
    .bind(paid.amount())
    .bind(user.id)
    .execute(&mut *connection)
    .await?;
    Ok(id)
}

/// Eşleştirmenin defter değerlerini yazar.
pub async fn store_values(
    connection: &mut PgConnection,
    allocation_id: Uuid,
    direction: PaymentDirection,
    values: AllocationValues,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE payment_allocations
            SET settled_try = $2, settled_eur = $3, paid_try = $4, paid_eur = $5,
                fx_difference_try = $6
          WHERE id = $1",
    )
    .bind(allocation_id)
    .bind(values.settled.try_amount.amount())
    .bind(values.settled.eur_amount.amount())
    .bind(values.paid.try_amount.amount())
    .bind(values.paid.eur_amount.amount())
    .bind(values.fx(direction))
    .execute(&mut *connection)
    .await?;
    Ok(())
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
            "Kesinleşmiş ödeme silinemez; iptal edin.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM payment_allocations WHERE payment_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM payments WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    if let Some(cheque) = &old.cheque {
        sqlx::query("DELETE FROM cheques WHERE id = $1")
            .bind(cheque.id)
            .execute(&mut *tx)
            .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Taslak ödeme silindi: {} · {} {}",
                old.party_name,
                format::decimal(old.amount, 2),
                old.currency
            ),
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

async fn post_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Payment>, ApiError> {
    let mut tx = state.db.begin().await?;
    let status: String = sqlx::query_scalar("SELECT status FROM payments WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    let payment = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    if status != "draft" {
        // Aynı isteğin tekrarı.
        return Ok(Json(payment));
    }
    ensure_open_period(&state.db, payment.payment_date).await?;
    let party_active: bool = sqlx::query_scalar("SELECT is_active FROM parties WHERE id = $1")
        .bind(payment.party_id)
        .fetch_one(&mut *tx)
        .await?;
    if !party_active {
        return Err(ApiError::field("party_id", "Cari pasif."));
    }

    let (rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, payment.payment_date, payment.currency).await?;
    let requested: Vec<AllocationInput> = payment
        .allocations
        .iter()
        .map(|a| AllocationInput {
            id: Some(a.id),
            document_id: a.document_id,
            settled_amount: a.settled_amount,
        })
        .collect();
    let mut errors = input::Errors::default();
    let conversion = match (payment.conversion_rate, requested.is_empty()) {
        (Some(rate), false) => {
            let other =
                documents_currency(&mut tx, payment.direction, &requested, payment.currency)
                    .await?;
            conversion_for(&mut errors, Some(rate), &requested, other, payment.currency)
        }
        _ => None,
    };
    let checked = check_allocations(
        &mut tx,
        &mut errors,
        payment.direction,
        payment.party_id,
        payment.currency,
        conversion,
        &requested,
        true,
    )
    .await?;
    errors.finish()?;
    let settlements: Vec<Settlement> = checked
        .iter()
        .map(|(document, settled, _)| Settlement {
            open: document.open,
            settled: *settled,
        })
        .collect();
    let amount = money(payment.amount, payment.currency)?;

    let is_cheque = payment.method == PaymentMethod::Cheque;
    let (entry, value) = if is_cheque {
        let receipt = ChequeReceipt {
            customer_id: payment.party_id,
            amount,
            rates,
            settlements: settlements.clone(),
            conversion,
        };
        let value = receipt.cheque_value().map_err(post_error)?;
        (receipt.post().map_err(post_error)?, value)
    } else {
        let money_account_id = payment
            .money_account_id
            .ok_or_else(|| ApiError::internal("ödemede kasa/banka yok"))?;
        let party_account = match (payment.direction, payment.import_file_id) {
            (PaymentDirection::Out, Some(_)) => RuleKey::AdvancesGiven,
            (direction, _) => party_account(direction),
        };
        let entry = PartyPayment {
            direction: match payment.direction {
                PaymentDirection::In => Direction::In,
                PaymentDirection::Out => Direction::Out,
            },
            party_id: payment.party_id,
            party_account,
            money_account_id,
            amount,
            rates,
            settlements: settlements.clone(),
            conversion,
        }
        .post()
        .map_err(post_error)?;
        (entry, rates.amounts(amount).map_err(domain_error)?)
    };

    let payment_no = next_payment_no(&mut tx, payment.direction, payment.payment_date).await?;
    let kind = match payment.direction {
        PaymentDirection::In => "Tahsilat",
        PaymentDirection::Out if payment.import_file_id.is_some() => "İthalat avansı",
        PaymentDirection::Out => "Ödeme",
    };
    let description = format!("{kind} {payment_no} · {}", payment.party_name);
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: payment.payment_date,
            description: &description,
            source_type: DOC_TYPE,
            source_id: id,
        },
        &entry,
    )
    .await?;

    // Eşleştirmelerin defter değerleri.
    for ((document, settled, paid), allocation) in checked.iter().zip(&payment.allocations) {
        let settled_values = document.open.portion(*settled).map_err(domain_error)?;
        let paid_values = if is_cheque && paid.currency() == settled.currency() {
            // Çek 101'e kapattığı alacağın defter değeriyle girer (kur farkı tahsil günü).
            Amounts {
                original: *paid,
                ..settled_values
            }
        } else {
            rates.amounts(*paid).map_err(domain_error)?
        };
        store_values(
            &mut tx,
            allocation.id,
            payment.direction,
            AllocationValues {
                settled: settled_values,
                paid: paid_values,
            },
        )
        .await?;
    }

    sqlx::query(
        "UPDATE payments
            SET status = 'posted', payment_no = $2, rate_try = $3, eur_rate_try = $4,
                amount_try = $5, amount_eur = $6, posted_at = now(), posted_by = $7
          WHERE id = $1",
    )
    .bind(id)
    .bind(&payment_no)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(value.try_amount.amount())
    .bind(value.eur_amount.amount())
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    if let Some(cheque) = &payment.cheque {
        sqlx::query("UPDATE cheques SET value_try = $2, value_eur = $3 WHERE id = $1")
            .bind(cheque.id)
            .bind(value.try_amount.amount())
            .bind(value.eur_amount.amount())
            .execute(&mut *tx)
            .await?;
    }
    if let Some(file) = payment.import_file_id {
        let updated = sqlx::query(
            "UPDATE import_files SET status = 'paid' WHERE id = $1 AND status IN ('open', 'paid')",
        )
        .bind(file)
        .execute(&mut *tx)
        .await?;
        if updated.rows_affected() == 0 {
            return Err(ApiError::Conflict(
                "İthalat dosyası açık değil; mal girişi yapılmış dosyaya avans ödenmez.".to_owned(),
            ));
        }
    }

    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "post",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "{kind} kaydedildi: {payment_no} · {} · {} {}",
                payment.party_name,
                format::decimal(payment.amount, 2),
                payment.currency
            ),
            changes: None,
        },
    )
    .await?;
    let posted = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok(Json(posted))
}

/// Muhasebeleştirme hatası: kullanıcı girdisinden doğanlar çakışma, gerisi beklenmeyen.
fn post_error(error: dirhem_domain::posting::PostingError) -> ApiError {
    use dirhem_domain::posting::PostingError as E;
    match error {
        E::SettlementsExceedPayment => {
            ApiError::field("allocations", "Eşlenen tutar ödemeyi aşıyor.")
        }
        E::SettlementCurrency { payment, invoice } => ApiError::field(
            "conversion_rate",
            &format!("{invoice} belge {payment} ile kapatılıyor: çevirme kurunu yazın."),
        ),
        E::InvalidSettlement => ApiError::field(
            "allocations",
            "Kapanan tutar belgenin açık tutarını aşıyor.",
        ),
        other => ApiError::internal(other.to_string()),
    }
}

// ---------------------------------------------------------------------------
// Sonradan eşleme ve geri alma
// ---------------------------------------------------------------------------

/// Ödemenin kurları (kesinleşirken yazılan).
pub async fn payment_rates(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<DocumentRates, ApiError> {
    let (currency, rate_try, eur_rate_try): (String, Decimal, Decimal) =
        sqlx::query_as("SELECT currency, rate_try, eur_rate_try FROM payments WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *connection)
            .await?;
    DocumentRates::new(currency_of(&currency)?, rate_try, eur_rate_try).map_err(domain_error)
}

/// Kesinleşmiş ödemenin eşlenmemiş kısmını belgelere eşler.
async fn match_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<MatchPayment>,
) -> Result<Json<Payment>, ApiError> {
    let mut tx = state.db.begin().await?;
    let status: String = sqlx::query_scalar("SELECT status FROM payments WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    let payment = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    if status != "posted" {
        return Err(ApiError::Conflict(
            "Yalnızca kesinleşmiş ödeme sonradan eşlenir; taslakta eşleştirmeyi düzenleyin."
                .to_owned(),
        ));
    }
    if payment.import_file_id.is_some() {
        return Err(ApiError::Conflict(
            "İthalat avansı faturaya eşlenmez; mal girişinde kapanır.".to_owned(),
        ));
    }
    // Tekrar eden istek: kimliği verilmiş ve zaten var olan eşleştirmeler atlanır.
    let requested: Vec<AllocationInput> = request
        .allocations
        .into_iter()
        .filter(|a| {
            a.id.is_none_or(|aid| {
                !payment
                    .allocations
                    .iter()
                    .any(|existing| existing.id == aid)
            })
        })
        .collect();
    if requested.is_empty() {
        return Ok(Json(payment));
    }
    let date = today(&mut tx).await?;
    ensure_open_period(&state.db, date).await?;

    let rates = payment_rates(&mut tx, id).await?;
    let mut errors = input::Errors::default();
    let other =
        documents_currency(&mut tx, payment.direction, &requested, payment.currency).await?;
    let conversion = conversion_for(
        &mut errors,
        payment.conversion_rate,
        &requested,
        other,
        payment.currency,
    );
    let checked = check_allocations(
        &mut tx,
        &mut errors,
        payment.direction,
        payment.party_id,
        payment.currency,
        conversion,
        &requested,
        true,
    )
    .await?;
    let used: Decimal = checked.iter().map(|(_, _, paid)| paid.amount()).sum();
    if used > payment.unapplied {
        errors.add(
            "allocations",
            format!(
                "Ödemenin eşlenmemiş kısmı {} {}; daha fazlası eşlenemez.",
                format::decimal(payment.unapplied, 2),
                payment.currency
            ),
        );
    }
    errors.finish()?;

    for ((document, settled, paid), request) in checked.iter().zip(&requested) {
        let allocation_id =
            insert_allocation(&mut tx, &user, id, document, *settled, *paid, request.id).await?;
        let values = AllocationValues {
            settled: document.open.portion(*settled).map_err(domain_error)?,
            paid: rates.amounts(*paid).map_err(domain_error)?,
        };
        store_values(&mut tx, allocation_id, payment.direction, values).await?;
        let entry = match_entry(
            payment.direction,
            party_account(payment.direction),
            payment.party_id,
            values,
        )?;
        let description = format!(
            "Eşleştirme: {} → {} · {}",
            payment.payment_no.clone().unwrap_or_default(),
            document.document_no,
            payment.party_name
        );
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date,
                description: &description,
                source_type: ALLOCATION_SOURCE,
                source_id: allocation_id,
            },
            &entry,
        )
        .await?;
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "match",
                entity_type: DOC_TYPE,
                entity_id: Some(id),
                summary: format!(
                    "Eşleştirildi: {} → {} · {} {}",
                    payment.payment_no.clone().unwrap_or_default(),
                    document.document_no,
                    format::decimal(settled.amount(), 2),
                    settled.currency()
                ),
                changes: None,
            },
        )
        .await?;
    }
    let updated = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok(Json(updated))
}

/// Eşleştirmenin geri alınması: fatura yeniden açılır, ödenen kısım eşlenmemiş (avans) olur.
/// Fiş, eşleştirmenin defter değerleriyle yazılan eşleme fişinin tersidir. Satır silinmez,
/// geri alındı olarak işaretlenir.
async fn void_allocation(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(allocation_id): Path<Uuid>,
) -> Result<Json<Payment>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let mut tx = state.db.begin().await?;
    let found: Option<(Uuid, bool)> = sqlx::query_as(
        "SELECT payment_id, voided_at IS NOT NULL FROM payment_allocations WHERE id = $1
            FOR UPDATE",
    )
    .bind(allocation_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (payment_id, voided) = found.ok_or(ApiError::NotFound)?;
    sqlx::query("SELECT id FROM payments WHERE id = $1 FOR UPDATE")
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;
    let payment = load(&mut tx, payment_id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    if voided {
        return Ok(Json(payment));
    }
    if payment.status != DocumentStatus::Posted {
        return Err(ApiError::Conflict(
            "Yalnızca kesinleşmiş ödemenin eşleştirmesi geri alınır.".to_owned(),
        ));
    }
    if payment.cheque.as_ref().is_some_and(|c| {
        c.status != ChequeStatus::Portfolio && payment.direction == PaymentDirection::In
    }) {
        return Err(ApiError::Conflict(
            "Çek portföyde değil; eşleştirmesi geri alınamaz.".to_owned(),
        ));
    }
    let date = today(&mut tx).await?;
    ensure_open_period(&state.db, date).await?;

    let values = stored_values(&mut tx, allocation_id, &payment).await?;
    let entry = match_entry(
        payment.direction,
        party_account(payment.direction),
        payment.party_id,
        values,
    )?
    .reversal();
    let allocation = payment
        .allocations
        .iter()
        .find(|a| a.id == allocation_id)
        .ok_or(ApiError::NotFound)?;
    let description = format!(
        "Eşleştirme geri alındı: {} → {} · {}",
        payment.payment_no.clone().unwrap_or_default(),
        allocation.document_no,
        payment.party_name
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date,
            description: &description,
            source_type: ALLOCATION_SOURCE,
            source_id: allocation_id,
        },
        &entry,
    )
    .await?;
    sqlx::query("UPDATE payment_allocations SET voided_at = now(), voided_by = $2 WHERE id = $1")
        .bind(allocation_id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "unmatch",
            entity_type: DOC_TYPE,
            entity_id: Some(payment_id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let updated = load(&mut tx, payment_id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok(Json(updated))
}

/// Saklanan defter değerleri.
async fn stored_values(
    connection: &mut PgConnection,
    allocation_id: Uuid,
    payment: &Payment,
) -> Result<AllocationValues, ApiError> {
    let allocation = payment
        .allocations
        .iter()
        .find(|a| a.id == allocation_id)
        .ok_or(ApiError::NotFound)?;
    let (settled_try, settled_eur, paid_try, paid_eur): (Decimal, Decimal, Decimal, Decimal) =
        sqlx::query_as(
            "SELECT settled_try, settled_eur, paid_try, paid_eur FROM payment_allocations
              WHERE id = $1",
        )
        .bind(allocation_id)
        .fetch_one(connection)
        .await?;
    Ok(AllocationValues {
        settled: Amounts {
            original: money(allocation.settled_amount, allocation.document_currency)?,
            try_amount: money(settled_try, Currency::Try)?,
            eur_amount: money(settled_eur, Currency::Eur)?,
        },
        paid: Amounts {
            original: money(allocation.paid_amount, payment.currency)?,
            try_amount: money(paid_try, Currency::Try)?,
            eur_amount: money(paid_eur, Currency::Eur)?,
        },
    })
}

// ---------------------------------------------------------------------------
// İptal
// ---------------------------------------------------------------------------

/// Ödemenin bütün eşleştirme fişlerini (sonradan eşleme ve geri alma) ters çevirir ve
/// eşleştirmeleri geri alındı olarak işaretler. Ödemenin kendi fişine dokunmaz.
pub async fn unwind_allocations(
    connection: &mut PgConnection,
    user: &CurrentUser,
    payment: &Payment,
    reason: &str,
) -> Result<(), ApiError> {
    for allocation in &payment.allocations {
        ledger::reverse_source(
            connection,
            user,
            ALLOCATION_SOURCE,
            allocation.id,
            &format!(
                "İptal: eşleştirme {} → {} · {reason}",
                payment.payment_no.clone().unwrap_or_default(),
                allocation.document_no
            ),
        )
        .await?;
    }
    sqlx::query(
        "UPDATE payment_allocations SET voided_at = now(), voided_by = $2
          WHERE payment_id = $1 AND voided_at IS NULL",
    )
    .bind(payment.id)
    .bind(user.id)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

async fn cancel(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelPayment>,
) -> Result<Json<Payment>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "İptal nedeni", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let status: String = sqlx::query_scalar("SELECT status FROM payments WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    let payment = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    match status.as_str() {
        "cancelled" => return Ok(Json(payment)),
        "draft" => {
            return Err(ApiError::Conflict(
                "Taslak iptal edilmez; silinebilir.".to_owned(),
            ));
        }
        _ => {}
    }
    ensure_open_period(&state.db, payment.payment_date).await?;
    if let Some(file) = payment.import_file_id {
        let file_status: String =
            sqlx::query_scalar("SELECT status FROM import_files WHERE id = $1 FOR UPDATE")
                .bind(file)
                .fetch_one(&mut *tx)
                .await?;
        if file_status != "open" && file_status != "paid" {
            return Err(ApiError::Conflict(
                "Mal girişi yapılmış dosyanın avansı iptal edilemez.".to_owned(),
            ));
        }
    }
    if let Some(cheque) = &payment.cheque {
        let expected = match payment.direction {
            PaymentDirection::In => ChequeStatus::Portfolio,
            PaymentDirection::Out => ChequeStatus::Endorsed,
        };
        if cheque.status != expected {
            return Err(ApiError::Conflict(match payment.direction {
                PaymentDirection::In => {
                    "Çek portföyde değil (tahsil, ciro ya da karşılıksız); tahsilat iptal edilemez."
                        .to_owned()
                }
                PaymentDirection::Out => "Çek bu ciroda değil.".to_owned(),
            }));
        }
    }

    unwind_allocations(&mut tx, &user, &payment, &reason).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        DOC_TYPE,
        id,
        &format!(
            "İptal: ödeme {} · {} · {reason}",
            payment.payment_no.clone().unwrap_or_default(),
            payment.party_name
        ),
    )
    .await?;
    sqlx::query(
        "UPDATE payments
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(user.id)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    if let Some(cheque) = &payment.cheque {
        match payment.direction {
            // Alınan çekin tahsilatı iptal: çek müşteriye iade sayılır.
            PaymentDirection::In => {
                sqlx::query(
                    "UPDATE cheques SET status = 'returned', status_date = $2,
                            notes = concat_ws(' · ', notes, $3::text)
                      WHERE id = $1",
                )
                .bind(cheque.id)
                .bind(payment.payment_date)
                .bind(format!("Tahsilat iptal: {reason}"))
                .execute(&mut *tx)
                .await?;
            }
            // Ciro iptal: çek portföye döner.
            PaymentDirection::Out => {
                sqlx::query(
                    "UPDATE cheques SET status = 'portfolio', endorsed_to_id = NULL,
                            status_date = $2
                      WHERE id = $1",
                )
                .bind(cheque.id)
                .bind(payment.payment_date)
                .execute(&mut *tx)
                .await?;
            }
        }
    }
    if let Some(file) = payment.import_file_id {
        // Dosyanın başka kesinleşmiş avansı kalmadıysa dosya yeniden "açık" olur.
        sqlx::query(
            "UPDATE import_files SET status = 'open'
              WHERE id = $1 AND status = 'paid'
                AND NOT EXISTS (SELECT 1 FROM payments
                                 WHERE import_file_id = $1 AND status = 'posted' AND direction = 'out')",
        )
        .bind(file)
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "cancel",
            entity_type: DOC_TYPE,
            entity_id: Some(id),
            summary: format!(
                "Ödeme iptal edildi: {} · {} · neden: {reason}",
                payment.payment_no.clone().unwrap_or_default(),
                payment.party_name
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}

// ---------------------------------------------------------------------------
// Açık kalemler, ekstre, bakiye listesi
// ---------------------------------------------------------------------------

#[derive(Deserialize, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum OpenDirection {
    Receivable,
    Payable,
}

#[derive(Deserialize)]
struct OpenQuery {
    direction: OpenDirection,
    party_id: Option<Uuid>,
    /// Bu tarihe kadar vadesi gelenler (dahil).
    due_before: Option<String>,
}

async fn open_items(
    State(state): State<AppState>,
    Query(query): Query<OpenQuery>,
) -> Result<Json<Vec<OpenItem>>, ApiError> {
    let mut errors = input::Errors::default();
    let due_before = match query.due_before.as_deref().map(str::trim) {
        None | Some("") => None,
        Some(text) => {
            let date = input::parse_iso_date(text);
            if date.is_none() {
                errors.add("due_before", "Tarih YYYY-AA-GG biçiminde olmalı.");
            }
            date
        }
    };
    errors.finish()?;
    let direction = match query.direction {
        OpenDirection::Receivable => PaymentDirection::In,
        OpenDirection::Payable => PaymentDirection::Out,
    };
    let mut connection = state.db.acquire().await?;
    let today = today(&mut connection).await?;
    let documents = open_documents(&mut connection, direction, None, query.party_id, false).await?;
    Ok(Json(
        documents
            .into_iter()
            .filter(|d| due_before.is_none_or(|limit| d.due_date <= limit))
            .map(|d| OpenItem {
                document_kind: d.kind,
                document_id: d.id,
                direction,
                document_no: d.document_no,
                party_id: d.party_id,
                party_name: d.party_name,
                document_date: d.document_date,
                due_date: d.due_date,
                overdue_days: (today - d.due_date).whole_days() as i32,
                currency: d.currency,
                gross_amount: d.gross,
                open_amount: d.open.original.amount(),
            })
            .collect(),
    ))
}

#[derive(Deserialize)]
struct StatementQuery {
    currency: Option<Currency>,
    from: Option<String>,
    to: Option<String>,
}

/// Ekstrenin sorgusu: tarih aralığı ve (isteğe bağlı) para birimi okunur; cari bulunur.
struct StatementRequest {
    party_name: String,
    default_currency: Currency,
    from: Option<Date>,
    to: Option<Date>,
    /// Carinin belgeleri, kaynak türü ve kimliğiyle: satırlara numara, vade ve bekleme yazar.
    documents: HashMap<(String, Uuid), LineDocument>,
}

/// Ekstre satırının belgesi.
struct LineDocument {
    number: Option<String>,
    date: Option<Date>,
    due_date: Option<Date>,
    /// Belgenin bugün ödenmemiş kısmı varsa belge tarihinden bugüne geçen gün.
    waiting_days: Option<i32>,
}

/// Carinin ekstrede satırı olabilecek belgeleri: faturalar, açılış kalemleri, tahsilat ve
/// ödemeler, çekler, masraf fişleri.
async fn line_documents(
    db: &sqlx::PgPool,
    party_id: Uuid,
) -> Result<HashMap<(String, Uuid), LineDocument>, ApiError> {
    let mut connection = db.acquire().await?;
    let today = today(&mut connection).await?;
    let mut open = HashMap::new();
    for direction in [PaymentDirection::In, PaymentDirection::Out] {
        for document in
            open_documents(&mut connection, direction, None, Some(party_id), false).await?
        {
            open.insert(
                document.id,
                aging::waiting_days(document.document_date, today),
            );
        }
    }
    #[allow(clippy::type_complexity)]
    let rows: Vec<(String, Uuid, Option<String>, Option<Date>, Option<Date>)> = sqlx::query_as(
        "SELECT 'sales_invoice', id, invoice_no, invoice_date, due_date
           FROM sales_invoices WHERE customer_id = $1 AND status <> 'draft'
         UNION ALL
         SELECT 'purchase_invoice', id, supplier_invoice_no, invoice_date, due_date
           FROM purchase_invoices WHERE supplier_id = $1 AND status <> 'draft'
         UNION ALL
         SELECT $2, id, doc_no, doc_date, due_date FROM opening_items WHERE party_id = $1
         UNION ALL
         SELECT 'payment', id, payment_no, payment_date, NULL
           FROM payments WHERE party_id = $1 AND status <> 'draft'
         UNION ALL
         SELECT 'cheque', id, cheque_no, NULL, NULL FROM cheques WHERE party_id = $1
         UNION ALL
         SELECT 'expense', id, document_no, expense_date, NULL
           FROM expenses WHERE payee_id = $1 AND status <> 'draft'",
    )
    .bind(party_id)
    .bind(crate::opening::ITEM_SOURCE)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(kind, id, number, date, due_date)| {
            let waiting_days = open.get(&id).copied();
            (
                (kind, id),
                LineDocument {
                    number: number.filter(|no| !no.trim().is_empty()),
                    date,
                    due_date,
                    waiting_days,
                },
            )
        })
        .collect())
}

/// Müşterinin elindeki fatura numaraları, belge kimliğiyle. Matbu forma program numarası
/// basılmaz: müşteri faturayı matbu numarasıyla bilir. Satış faturasında matbu numara,
/// e-Fatura'da Maliye numarası; eski
/// programdan devralınan açılış kaleminde aynı numaralı eski faturanın matbu numarası.
/// Müşteriye giden çıktılar (ekstre, hesap bildirisi) belge numarası yerine bunu basar.
/// Burada olmayan belgenin numarası değişmez.
pub async fn form_numbers(
    connection: &mut PgConnection,
    party_id: Uuid,
) -> Result<HashMap<Uuid, String>, ApiError> {
    let rows: Vec<(Uuid, String)> = sqlx::query_as(
        "SELECT id, form_no::text FROM sales_invoices
          WHERE customer_id = $1 AND status <> 'draft' AND form_no IS NOT NULL
         UNION ALL
         SELECT i.id, e.number
           FROM sales_invoices i JOIN e_invoices e ON e.invoice_id = i.id
          WHERE i.customer_id = $1 AND i.status <> 'draft' AND e.environment = 'production'
            AND e.status <> 'failed'
         UNION ALL
         SELECT o.id, l.form_no::text
           FROM opening_items o
           JOIN legacy_invoices l ON l.legacy_no = btrim(o.doc_no) AND l.customer_id = o.party_id
          WHERE o.party_id = $1 AND o.direction = 'receivable' AND l.form_no IS NOT NULL",
    )
    .bind(party_id)
    .fetch_all(&mut *connection)
    .await?;
    Ok(rows.into_iter().collect())
}

async fn statement_request(
    db: &sqlx::PgPool,
    party_id: Uuid,
    query: &StatementQuery,
) -> Result<StatementRequest, ApiError> {
    let mut errors = input::Errors::default();
    let parse =
        |errors: &mut input::Errors, field: &str, text: Option<&str>| match text.map(str::trim) {
            None | Some("") => None,
            Some(text) => {
                let date = input::parse_iso_date(text);
                if date.is_none() {
                    errors.add(field, "Tarih YYYY-AA-GG biçiminde olmalı.");
                }
                date
            }
        };
    let from = parse(&mut errors, "from", query.from.as_deref());
    let to = parse(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let party: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT name, default_currency FROM parties WHERE id = $1")
            .bind(party_id)
            .fetch_optional(db)
            .await?;
    let (party_name, default_currency) = party.ok_or(ApiError::NotFound)?;
    let default_currency = default_currency
        .as_deref()
        .map(currency_of)
        .transpose()?
        .unwrap_or(Currency::Eur);
    Ok(StatementRequest {
        party_name,
        default_currency,
        from,
        to,
        documents: line_documents(db, party_id).await?,
    })
}

/// Bir para biriminin ekstresi: hareketler, devir ve kapanış bakiyesi.
async fn statement_in(
    db: &sqlx::PgPool,
    party_id: Uuid,
    request: &StatementRequest,
    currency: Currency,
) -> Result<Statement, ApiError> {
    statement_and_use(db, party_id, request, currency)
        .await
        .map(|(statement, _)| statement)
}

/// Ekstre ve o para biriminin kullanılıp kullanılmadığı: `to`'ya kadar bir hareket ya da geçiş
/// öncesi kayıt var mı. Açılış kalemi başka para birimine düzeltilince eski para biriminde
/// görünen hareket kalmaz.
async fn statement_and_use(
    db: &sqlx::PgPool,
    party_id: Uuid,
    request: &StatementRequest,
    currency: Currency,
) -> Result<(Statement, bool), ApiError> {
    let moves = party_moves(db, party_id, currency, request.to).await?;
    let mut used = !moves.is_empty();
    let mut opening = Decimal::ZERO;
    let mut balance = Decimal::ZERO;
    let mut lines = Vec::new();
    for PartyMove {
        date,
        source_type,
        source_id,
        description,
        net,
        reversal,
        ..
    } in moves
    {
        let (debit, credit) = split_net(net);
        balance += net;
        if request.from.is_some_and(|from| date < from) {
            opening = balance;
            continue;
        }
        let document = request.documents.get(&(source_type.clone(), source_id));
        lines.push(StatementLine {
            date,
            description,
            debit,
            credit,
            balance,
            reversal,
            document_no: document.and_then(|d| d.number.clone()),
            document_date: document.and_then(|d| d.date),
            due_date: document.and_then(|d| d.due_date),
            // İptal satırı belgenin kendisi değildir: bekleme yazmaz.
            waiting_days: document.filter(|_| !reversal).and_then(|d| d.waiting_days),
            source_type,
            source_id,
        });
    }
    let history = statement_history(db, party_id, currency, request).await?;
    used |= !history.is_empty();
    Ok((
        Statement {
            party_id,
            party_name: request.party_name.clone(),
            currency,
            from: request.from,
            to: request.to,
            opening_balance: opening,
            lines,
            closing_balance: balance,
            history,
        },
        used,
    ))
}

/// Geçiş öncesi hareketler: eski faturalar (iptal edilmemiş, KDV dahil) ve aktarım dosyasının
/// geçmiş tahsilat ve ödemeleri. Muhasebe kaydı değildir; ekstrenin bakiyesine girmez.
async fn statement_history(
    db: &sqlx::PgPool,
    party_id: Uuid,
    currency: Currency,
    request: &StatementRequest,
) -> Result<Vec<StatementLine>, ApiError> {
    let rows: Vec<(Date, String, Uuid, String, Decimal, Decimal)> = sqlx::query_as(
        "SELECT invoice_date, 'legacy_invoice', id,
                'Eski fatura ' || legacy_no || coalesce(' · matbu ' || form_no, ''),
                gross_amount, 0::numeric
           FROM legacy_invoices
          WHERE customer_id = $1 AND currency = $2 AND NOT is_cancelled
            AND ($3::date IS NULL OR invoice_date >= $3)
            AND ($4::date IS NULL OR invoice_date <= $4)
         UNION ALL
         SELECT payment_date, 'legacy_payment', id,
                CASE direction WHEN 'in' THEN 'Tahsilat' ELSE 'Ödeme' END
                    || coalesce(' · ' || doc_no, '') || coalesce(' · ' || description, ''),
                CASE WHEN direction = 'out' THEN amount ELSE 0 END,
                CASE WHEN direction = 'in' THEN amount ELSE 0 END
           FROM legacy_payments
          WHERE party_id = $1 AND currency = $2
            AND ($3::date IS NULL OR payment_date >= $3)
            AND ($4::date IS NULL OR payment_date <= $4)
          ORDER BY 1, 2 DESC, 4",
    )
    .bind(party_id)
    .bind(currency.code())
    .bind(request.from)
    .bind(request.to)
    .fetch_all(db)
    .await?;
    let mut balance = Decimal::ZERO;
    Ok(rows
        .into_iter()
        .map(
            |(date, source_type, source_id, description, debit, credit)| {
                balance += debit - credit;
                StatementLine {
                    date,
                    source_type,
                    source_id,
                    description,
                    debit,
                    credit,
                    balance,
                    reversal: false,
                    document_no: None,
                    document_date: None,
                    due_date: None,
                    waiting_days: None,
                }
            },
        )
        .collect())
}

/// Cari ekstresi: carinin o para birimindeki hesap hareketleri (120, 159, 320, 335), devir
/// bakiyeli. Kur farkı satırları cari satırı olmadığı için görünmez. Para birimi verilmezse
/// carinin varsayılan para birimi.
async fn statement(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<StatementQuery>,
) -> Result<Json<Statement>, ApiError> {
    let request = statement_request(&state.db, party_id, &query).await?;
    let currency = query.currency.unwrap_or(request.default_currency);
    statement_in(&state.db, party_id, &request, currency)
        .await
        .map(Json)
}

/// Carinin hareketi olan bütün para birimlerinin ekstresi (para birimi verilirse yalnız o):
/// `GET /api/v1/parties/{id}/statements`. Varsayılan para birimi önce gelir. Hiç hareket
/// yoksa varsayılan para biriminin boş ekstresi döner. Tek para birimini gösteren ekstre
/// carinin öteki para birimindeki borcunu saklıyordu.
async fn statements(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<StatementQuery>,
) -> Result<Json<Vec<Statement>>, ApiError> {
    all_statements(&state.db, party_id, &query).await.map(Json)
}

async fn all_statements(
    db: &sqlx::PgPool,
    party_id: Uuid,
    query: &StatementQuery,
) -> Result<Vec<Statement>, ApiError> {
    let request = statement_request(db, party_id, query).await?;
    let currencies = match query.currency {
        Some(currency) => vec![currency],
        None => {
            let codes: Vec<String> = sqlx::query_scalar(
                "SELECT DISTINCT l.currency
                   FROM journal_lines l
                   JOIN accounts a ON a.id = l.account_id
                   JOIN journal_entries e ON e.id = l.entry_id
                  WHERE l.party_id = $1 AND a.requires_party
                    AND ($2::date IS NULL OR e.entry_date <= $2)",
            )
            .bind(party_id)
            .bind(request.to)
            .fetch_all(db)
            .await?;
            let mut list = codes
                .iter()
                .map(|code| currency_of(code))
                .collect::<Result<Vec<_>, _>>()?;
            list.sort_by_key(|c| (*c != request.default_currency, c.code()));
            if list.is_empty() {
                list.push(request.default_currency);
            }
            list
        }
    };
    // Görünen hareketi kalmayan para birimi (ör. açılış kalemleri başka para birimine
    // düzeltildi) boş bölüm olarak yazılmaz. Hiçbiri kalmazsa ilki (varsayılan) boş döner.
    let mut found = Vec::new();
    let mut unused = Vec::new();
    for currency in currencies {
        let (statement, used) = statement_and_use(db, party_id, &request, currency).await?;
        if used || query.currency.is_some() {
            found.push(statement);
        } else {
            unused.push(statement);
        }
    }
    if found.is_empty() {
        found.extend(unused.into_iter().next());
    }
    Ok(found)
}

/// Carinin bir para birimindeki hareketi; ekstrenin bir satırı.
struct PartyMove {
    date: Date,
    fiscal_year: i32,
    entry_no: i32,
    source_type: String,
    source_id: Uuid,
    description: String,
    /// Cariye borç artı, alacak eksi.
    net: Decimal,
    /// Fiş bir ters kayıttır (belge iptal edildi).
    reversal: bool,
}

/// Açılış fişlerinin ve açık kalem düzeltmelerinin kaynak türleri: cari satırları açık
/// kalemlerle eşlenir.
const OPENING_SOURCES: [&str; 2] = ["opening", crate::opening::ITEM_SOURCE];

/// Açılış fişinin (ya da kalem düzeltmesinin) bir cari satırı.
struct OpeningLine {
    key: MoveKey,
    account_id: Uuid,
    is_debit: bool,
    amount: Decimal,
    source_id: Uuid,
    description: String,
}

/// Hareketin ekstredeki sırası: tarih, fiş, satır.
type MoveKey = (Date, i32, i32, i32);

/// Carinin o para birimindeki hesap hareketleri (120, 159, 320, 335; `to`'ya kadar), fiş
/// sırasıyla. Bir fişin aynı carideki satırları tek satıra netlenir: eşleştirme ve geri alma
/// (avanstan alacağa aktarma) bakiyeyi değiştirmez, ekstreye girmez. Açılış fişinde her açık
/// kalem ayrı satırdır. Ekstre ve cari özeti bunu kullanır.
///
/// Açılışın cari satırları açık kalemlerle eşlenir (aynı tutar ve taraftaki k. satır, k.
/// kalem): ekstrede eski belgenin numarası ve vadesi görünür, satır kalemin sayfasını açar
/// (kaynak `opening_item`, kimlik kalemin kimliği). Geri alınan satır görünmez: kalem
/// düzeltilince ya da silinince eski satır ve onu geri alan satır (aynı gün, aynı hesap, aynı
/// tutar, karşı taraf) birbirini götürür; ekstre açılışı baştan doğru yazılmış gibi gösterir.
/// Geri alınan açılış fişi (aktarım dosyası yeniden yüklenince) de böyle kaybolur.
async fn party_moves(
    db: &sqlx::PgPool,
    party_id: Uuid,
    currency: Currency,
    to: Option<Date>,
) -> Result<Vec<PartyMove>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        i32,
        i32,
        i32,
        Date,
        String,
        Uuid,
        String,
        Uuid,
        bool,
        Decimal,
        bool,
    )> = sqlx::query_as(
        "SELECT e.id, e.fiscal_year, e.entry_no, l.line_no, e.entry_date, e.source_type,
                e.source_id, e.description, l.account_id, l.debit_try > 0, l.amount_orig,
                e.reverses_id IS NOT NULL
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE l.party_id = $1 AND l.currency = $2 AND a.requires_party
            AND ($3::date IS NULL OR e.entry_date <= $3)
          ORDER BY e.entry_date, e.fiscal_year, e.entry_no, l.line_no",
    )
    .bind(party_id)
    .bind(currency.code())
    .bind(to)
    .fetch_all(db)
    .await?;
    let mut moves: Vec<(MoveKey, PartyMove)> = Vec::new();
    let mut openings: Vec<OpeningLine> = Vec::new();
    let mut last_entry = None;
    for (
        entry_id,
        fiscal_year,
        entry_no,
        line_no,
        date,
        source_type,
        source_id,
        description,
        account_id,
        is_debit,
        amount,
        reversal,
    ) in rows
    {
        let key = (date, fiscal_year, entry_no, line_no);
        if OPENING_SOURCES.contains(&source_type.as_str()) {
            // Geri alma satırı, geri aldığı satırla birlikte düşer.
            let undone = openings.iter().rposition(|line| {
                line.key.0 == date
                    && line.account_id == account_id
                    && line.amount == amount
                    && line.is_debit != is_debit
            });
            match undone {
                Some(index) => {
                    openings.remove(index);
                }
                None => openings.push(OpeningLine {
                    key,
                    account_id,
                    is_debit,
                    amount,
                    source_id,
                    description,
                }),
            }
            last_entry = None;
            continue;
        }
        let net = if is_debit { amount } else { -amount };
        match moves.last_mut() {
            Some((_, last)) if last_entry == Some(entry_id) => last.net += net,
            _ => moves.push((
                key,
                PartyMove {
                    date,
                    fiscal_year,
                    entry_no,
                    source_type,
                    source_id,
                    description,
                    net,
                    reversal,
                },
            )),
        }
        last_entry = Some(entry_id);
    }
    if !openings.is_empty() {
        let mut items: Vec<(Uuid, Option<String>, Date, Date, Decimal, bool)> = sqlx::query_as(
            "SELECT id, doc_no, doc_date, due_date, amount, direction = 'receivable'
               FROM opening_items WHERE party_id = $1 AND currency = $2
              ORDER BY doc_date, id",
        )
        .bind(party_id)
        .bind(currency.code())
        .fetch_all(db)
        .await?;
        for line in openings {
            let (date, fiscal_year, entry_no, _) = line.key;
            let net = if line.is_debit {
                line.amount
            } else {
                -line.amount
            };
            let item = items
                .iter()
                .position(|(_, _, _, _, amount, is_debit)| {
                    *amount == line.amount && *is_debit == line.is_debit
                })
                .map(|index| items.remove(index));
            let (source_type, source_id, description) = match item {
                Some((id, doc_no, doc_date, due_date, ..)) => (
                    crate::opening::ITEM_SOURCE,
                    id,
                    format!(
                        "Açılış kalemi {}{} · vade {}",
                        doc_no.map(|no| format!("{no} · ")).unwrap_or_default(),
                        format::date(doc_date),
                        format::date(due_date)
                    ),
                ),
                None => ("opening", line.source_id, line.description),
            };
            moves.push((
                line.key,
                PartyMove {
                    date,
                    fiscal_year,
                    entry_no,
                    source_type: source_type.to_owned(),
                    source_id,
                    description,
                    net,
                    reversal: false,
                },
            ));
        }
        moves.sort_by_key(|(key, _)| *key);
    }
    let mut moves: Vec<PartyMove> = moves.into_iter().map(|(_, movement)| movement).collect();
    moves.retain(|m| !m.net.is_zero());
    Ok(moves)
}

/// Net hareketi borç ve alacak sütununa ayırır.
fn split_net(net: Decimal) -> (Decimal, Decimal) {
    if net > Decimal::ZERO {
        (net, Decimal::ZERO)
    } else {
        (Decimal::ZERO, -net)
    }
}

/// Bugünün kurlarıyla EUR karşılığı (bakiye listesi ve cari özeti). Kur yoksa karşılık yok.
struct EurToday {
    eur: Option<Decimal>,
    usd: Option<Decimal>,
}

impl EurToday {
    async fn load(state: &AppState) -> Result<Self, ApiError> {
        let mut connection = state.db.acquire().await?;
        let today = today(&mut connection).await?;
        let rate = async |currency| {
            rates::rate_for(&state.db, today, currency)
                .await
                .ok()
                .map(|r| r.rate)
        };
        Ok(Self {
            eur: rate(Currency::Eur).await,
            usd: rate(Currency::Usd).await,
        })
    }

    fn value(&self, currency: Currency, amount: Decimal) -> Option<Decimal> {
        match currency {
            Currency::Eur => Some(amount),
            Currency::Try => Some(amount / self.eur?),
            Currency::Usd => Some(amount * self.usd? / self.eur?),
        }
    }
}

/// Genel aramanın tahsilat, ödeme ve çek sonuçları (`needle`: `input::like_needle` ile
/// kaçırılmış metin). Çek sonucu, çeki getiren tahsilatın sayfasını açar.
pub async fn search_hits(
    db: &sqlx::PgPool,
    needle: &str,
) -> Result<(Vec<SearchHit>, Vec<SearchHit>), ApiError> {
    #[allow(clippy::type_complexity)]
    let payments: Vec<(Uuid, String, String, String, String, Date, Decimal, String)> =
        sqlx::query_as(
            "SELECT pay.id, pay.payment_no, pay.direction, pay.status, p.name, pay.payment_date,
                    pay.amount, pay.currency
               FROM payments pay JOIN parties p ON p.id = pay.party_id
              WHERE pay.payment_no ILIKE '%' || $1 || '%'
                -- Maaş ödemeleri personel ekranındadır.
                AND (p.is_customer OR p.is_supplier)
              ORDER BY pay.payment_date DESC, pay.payment_no DESC
              LIMIT 8",
        )
        .bind(needle)
        .fetch_all(db)
        .await?;
    #[allow(clippy::type_complexity)]
    let cheques: Vec<(Uuid, String, String, String, String, Date, Decimal, String)> =
        sqlx::query_as(
            "SELECT pay.id, c.cheque_no, c.bank_name, c.status, p.name, c.due_date, c.amount,
                    c.currency
               FROM cheques c
               JOIN payments pay ON pay.cheque_id = c.id
               JOIN parties p ON p.id = c.party_id
              WHERE c.cheque_no ILIKE '%' || $1 || '%'
              ORDER BY c.due_date DESC, c.cheque_no
              LIMIT 8",
        )
        .bind(needle)
        .fetch_all(db)
        .await?;
    let payments = payments
        .into_iter()
        .map(
            |(id, no, direction, status, party, date, amount, currency)| SearchHit {
                id,
                label: format!("{no} · {party}"),
                detail: format!(
                    "{} · {} · {} {currency}{}",
                    if direction == "in" {
                        "Tahsilat"
                    } else {
                        "Ödeme"
                    },
                    format::date(date),
                    format::decimal(amount, 2),
                    if status == "cancelled" {
                        " · iptal"
                    } else {
                        ""
                    }
                ),
            },
        )
        .collect();
    let cheques = cheques
        .into_iter()
        .map(
            |(id, no, bank, status, party, due, amount, currency)| SearchHit {
                id,
                label: format!("Çek {no} · {bank} · {party}"),
                detail: format!(
                    "Çek · vade {} · {} {currency} · {}",
                    format::date(due),
                    format::decimal(amount, 2),
                    match status.as_str() {
                        "portfolio" => "portföyde",
                        "collected" => "tahsil edildi",
                        "endorsed" => "ciro edildi",
                        "bounced" => "karşılıksız",
                        _ => "iade edildi",
                    }
                ),
            },
        )
        .collect();
    Ok((payments, cheques))
}

/// Cari özetinde gösterilen son hareket sayısı.
const SUMMARY_RECENT: usize = 10;

/// Cari sayfasının özeti: para birimi bazında borç, alacak, bakiye, açık ve vadesi geçmiş
/// kalemler; son hareketler (ekstreyle aynı satırlar), son tahsilat ve ödeme, portföydeki çekler.
async fn summary(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
) -> Result<Json<PartySummary>, ApiError> {
    let found: Option<(Uuid,)> = sqlx::query_as("SELECT id FROM parties WHERE id = $1")
        .bind(party_id)
        .fetch_optional(&state.db)
        .await?;
    found.ok_or(ApiError::NotFound)?;
    let currencies: Vec<(String,)> = sqlx::query_as(
        "SELECT DISTINCT l.currency
           FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id
          WHERE l.party_id = $1 AND a.requires_party
          ORDER BY 1",
    )
    .bind(party_id)
    .fetch_all(&state.db)
    .await?;
    let (today, receivable, payable) = {
        let mut connection = state.db.acquire().await?;
        let today = today(&mut connection).await?;
        let receivable = open_documents(
            &mut connection,
            PaymentDirection::In,
            None,
            Some(party_id),
            false,
        )
        .await?;
        let payable = open_documents(
            &mut connection,
            PaymentDirection::Out,
            None,
            Some(party_id),
            false,
        )
        .await?;
        (today, receivable, payable)
    };

    let empty = |currency| PartyAccount {
        currency,
        debit: Decimal::ZERO,
        credit: Decimal::ZERO,
        balance: Decimal::ZERO,
        receivable_open: Decimal::ZERO,
        receivable_overdue: Decimal::ZERO,
        payable_open: Decimal::ZERO,
        payable_overdue: Decimal::ZERO,
    };
    let mut accounts: Vec<PartyAccount> = Vec::new();
    let mut recent: Vec<(i32, i32, PartyMovement)> = Vec::new();
    for (code,) in currencies {
        let currency = currency_of(&code)?;
        let moves = party_moves(&state.db, party_id, currency, None).await?;
        if moves.is_empty() {
            continue;
        }
        let mut account = empty(currency);
        for PartyMove {
            date,
            fiscal_year,
            entry_no,
            source_type,
            source_id,
            description,
            net,
            ..
        } in moves
        {
            let (debit, credit) = split_net(net);
            account.debit += debit;
            account.credit += credit;
            recent.push((
                fiscal_year,
                entry_no,
                PartyMovement {
                    date,
                    source_type,
                    source_id,
                    description,
                    currency,
                    debit,
                    credit,
                },
            ));
        }
        account.balance = account.debit - account.credit;
        accounts.push(account);
    }
    for (documents, receivable) in [(receivable, true), (payable, false)] {
        for document in documents {
            let open = document.open.original.amount();
            let overdue = if document.due_date < today {
                open
            } else {
                Decimal::ZERO
            };
            let index = match accounts
                .iter()
                .position(|a| a.currency == document.currency)
            {
                Some(index) => index,
                None => {
                    accounts.push(empty(document.currency));
                    accounts.len() - 1
                }
            };
            let account = &mut accounts[index];
            if receivable {
                account.receivable_open += open;
                account.receivable_overdue += overdue;
            } else {
                account.payable_open += open;
                account.payable_overdue += overdue;
            }
        }
    }
    accounts.sort_by_key(|a| a.currency.code());
    // Yeniden eskiye: tarih, sonra fiş sırası.
    recent.sort_by(|(a_year, a_no, a), (b_year, b_no, b)| {
        (b.date, b_year, b_no).cmp(&(a.date, a_year, a_no))
    });
    let recent = recent
        .into_iter()
        .take(SUMMARY_RECENT)
        .map(|(_, _, movement)| movement)
        .collect();

    let eur = EurToday::load(&state).await?;
    let total_eur = (!accounts.is_empty())
        .then(|| {
            accounts
                .iter()
                .map(|a| eur.value(a.currency, a.balance))
                .sum::<Option<Decimal>>()
                .map(round2)
        })
        .flatten();

    let last_payment =
        async |direction: PaymentDirection| -> Result<Option<LastPayment>, ApiError> {
            let row: Option<(Uuid, Option<String>, Date, String, String, Decimal)> =
                sqlx::query_as(
                    "SELECT id, payment_no, payment_date, method, currency, amount
               FROM payments
              WHERE party_id = $1 AND direction = $2 AND status = 'posted'
              ORDER BY payment_date DESC, posted_at DESC NULLS LAST
              LIMIT 1",
                )
                .bind(party_id)
                .bind(match direction {
                    PaymentDirection::In => "in",
                    PaymentDirection::Out => "out",
                })
                .fetch_optional(&state.db)
                .await?;
            row.map(|(id, payment_no, payment_date, method, currency, amount)| {
                Ok(LastPayment {
                    id,
                    payment_no,
                    payment_date,
                    method: method_of(&method)?,
                    currency: currency_of(&currency)?,
                    amount,
                })
            })
            .transpose()
        };
    let last_collection = last_payment(PaymentDirection::In).await?;
    let last_disbursement = last_payment(PaymentDirection::Out).await?;

    let cheques: Vec<(String, i64, Decimal)> = sqlx::query_as(
        "SELECT currency, count(*), sum(amount)
           FROM cheques
          WHERE party_id = $1 AND status = 'portfolio'
          GROUP BY currency
          ORDER BY currency",
    )
    .bind(party_id)
    .fetch_all(&state.db)
    .await?;
    let portfolio_cheques = cheques
        .into_iter()
        .map(|(currency, count, amount)| {
            Ok(ChequeTotal {
                currency: currency_of(&currency)?,
                count: u32::try_from(count).unwrap_or(u32::MAX),
                amount,
            })
        })
        .collect::<Result<_, ApiError>>()?;

    // Eşlenmemiş avanslar: bakiye açık tutarlardan bunlar kadar farklıdır.
    #[allow(clippy::type_complexity)]
    let advances: Vec<(Uuid, Option<String>, String, String, Decimal, bool)> = sqlx::query_as(
        "SELECT id, payment_no, direction, currency, unapplied, is_import
           FROM (SELECT pay.id, pay.payment_no, pay.direction, pay.currency, pay.payment_date,
                        pay.import_file_id IS NOT NULL AS is_import,
                        pay.amount - coalesce((SELECT sum(a.paid_amount) FROM payment_allocations a
                                                WHERE a.payment_id = pay.id AND a.voided_at IS NULL), 0)
                            AS unapplied
                   FROM payments pay
                  WHERE pay.party_id = $1 AND pay.status = 'posted') p
          WHERE unapplied > 0
          ORDER BY payment_date, payment_no",
    )
    .bind(party_id)
    .fetch_all(&state.db)
    .await?;
    let advances = advances
        .into_iter()
        .map(
            |(payment_id, payment_no, direction, currency, unapplied, import_prepayment)| {
                Ok(PartyAdvance {
                    payment_id,
                    payment_no,
                    direction: direction_of(&direction)?,
                    currency: currency_of(&currency)?,
                    unapplied,
                    import_prepayment,
                })
            },
        )
        .collect::<Result<_, ApiError>>()?;

    Ok(Json(PartySummary {
        party_id,
        accounts,
        total_eur,
        recent,
        last_collection,
        last_disbursement,
        portfolio_cheques,
        advances,
    }))
}

/// Bakiye listesi: cari başına para birimi bazında bakiye; bugünün kuruyla EUR karşılığı ve
/// en eski açık belgenin tarihi (Cariler sayfası borcu eskiden yeniye sıralar).
async fn balances(State(state): State<AppState>) -> Result<Json<Vec<PartyBalance>>, ApiError> {
    let rows: Vec<(Uuid, String, String, Decimal)> = sqlx::query_as(
        "SELECT l.party_id, p.name, l.currency,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
           FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id
           JOIN parties p ON p.id = l.party_id
          WHERE a.requires_party
          GROUP BY l.party_id, p.name, l.currency
         HAVING sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) <> 0
          ORDER BY p.name COLLATE \"tr-x-icu\", l.party_id, l.currency",
    )
    .fetch_all(&state.db)
    .await?;
    let eur = EurToday::load(&state).await?;
    let mut result: Vec<PartyBalance> = Vec::new();
    for (party_id, party_name, currency, amount) in rows {
        let currency = currency_of(&currency)?;
        match result.last_mut() {
            Some(last) if last.party_id == party_id => {
                last.balances.push(CurrencyBalance { currency, amount })
            }
            _ => result.push(PartyBalance {
                party_id,
                party_name,
                balances: vec![CurrencyBalance { currency, amount }],
                total_eur: None,
                oldest_receivable: None,
                oldest_payable: None,
            }),
        }
    }
    let mut connection = state.db.acquire().await?;
    let mut oldest: HashMap<(Uuid, bool), Date> = HashMap::new();
    for direction in [PaymentDirection::In, PaymentDirection::Out] {
        let receivable = direction == PaymentDirection::In;
        for document in open_documents(&mut connection, direction, None, None, false).await? {
            oldest
                .entry((document.party_id, receivable))
                .and_modify(|date| *date = (*date).min(document.document_date))
                .or_insert(document.document_date);
        }
    }
    for party in &mut result {
        party.total_eur = party
            .balances
            .iter()
            .map(|b| eur.value(b.currency, b.amount))
            .sum::<Option<Decimal>>()
            .map(round2);
        party.oldest_receivable = oldest.get(&(party.party_id, true)).copied();
        party.oldest_payable = oldest.get(&(party.party_id, false)).copied();
    }
    Ok(Json(result))
}

/// Ekstre satırının belge türü, basılacak adıyla.
/// Ekstre satırının belge türü. Ödeme kaydı yönüne göre adlanır: carinin borcunu azaltan
/// (`incoming`) tahsilattır.
fn source_label(source: &str, incoming: bool) -> &'static str {
    match source {
        "sales_invoice" => "Satış faturası",
        "purchase_invoice" => "Alış faturası",
        "payment" if incoming => "Tahsilat",
        "payment" => "Ödeme",
        "payment_allocation" => "Eşleştirme",
        "cheque" => "Çek",
        "opening" | "opening_item" => "Açılış",
        "import_cost" => "İthalat masrafı",
        "expense" => "Masraf",
        "payroll_accrual" => "Yazılan maaş",
        "salary_payment" => "Maaş ödemesi",
        "money_transfer" => "Virman",
        "owner_movement" => "Sahip hareketi",
        _ => "Kayıt",
    }
}

/// Basılı ekstredeki belge türü. Açılış kalemi devralınan faturadır: tarafına göre satış ya da
/// alış faturası yazar. İptal satırı belgenin karşı tarafındadır ve "… iptali" yazar.
fn printed_kind(line: &StatementLine) -> String {
    let own_debit = line.debit.is_zero() == line.reversal;
    let label = match line.source_type.as_str() {
        crate::opening::ITEM_SOURCE if own_debit => "Satış faturası",
        crate::opening::ITEM_SOURCE => "Alış faturası",
        other => source_label(other, !own_debit),
    };
    if line.reversal {
        format!("{label} iptali")
    } else {
        label.to_owned()
    }
}

/// Basılı ekstrenin satırları: tarih, belge türü, numara, vade, bekleme ve tutarlar. Açıklama
/// basılmaz. Açılış kaleminde tarih eski belgenin tarihidir (açılış günü değil); satırlar
/// basılan tarihe göre sıralanır ve bakiye bu sırayla yeniden toplanır. Kapanış değişmez.
/// Satış faturasının numarası matbu numaradır (`form_numbers`).
fn printed_rows(
    statement: &Statement,
    form_numbers: &HashMap<Uuid, String>,
) -> Vec<dirhem_print::StatementRow> {
    let amount = |value: Decimal| {
        if value.is_zero() {
            String::new()
        } else {
            format::decimal(value, 2)
        }
    };
    let mut lines: Vec<(Date, &StatementLine)> = statement
        .lines
        .iter()
        .map(|line| {
            let date = match line.source_type.as_str() {
                crate::opening::ITEM_SOURCE => line.document_date.unwrap_or(line.date),
                _ => line.date,
            };
            (date, line)
        })
        .collect();
    lines.sort_by_key(|(date, _)| *date);
    let mut balance = statement.opening_balance;
    lines
        .into_iter()
        .map(|(date, line)| {
            balance += line.debit - line.credit;
            dirhem_print::StatementRow {
                date: format::date(date),
                document: printed_kind(line),
                number: form_numbers
                    .get(&line.source_id)
                    .or(line.document_no.as_ref())
                    .cloned()
                    .unwrap_or_default(),
                due: line
                    .due_date
                    .filter(|_| !line.reversal)
                    .map(format::date)
                    .unwrap_or_default(),
                waiting: line
                    .waiting_days
                    .map(|days| format!("{days} gün"))
                    .unwrap_or_default(),
                debit: amount(line.debit),
                credit: amount(line.credit),
                balance: format::decimal(balance, 2),
            }
        })
        .collect()
}

/// Cari ekstresinin PDF'i (düz A4): müşteriye gönderilir ya da basılır.
async fn statement_pdf(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<StatementQuery>,
) -> Result<axum::response::Response, ApiError> {
    use axum::response::IntoResponse;
    use dirhem_domain::format;
    use dirhem_print::{Header, StatementDoc, StatementSection};

    // Para birimi verilmezse carinin bütün para birimleri, her biri kendi bölümünde.
    let statements = all_statements(&state.db, party_id, &query).await?;
    let Some(first) = statements.first() else {
        return Err(ApiError::NotFound);
    };
    let (party_name, from, to) = (first.party_name.clone(), first.from, first.to);
    let company = crate::settings::load(&state.db).await?.fields;
    #[allow(clippy::type_complexity)]
    let party: (
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    ) = sqlx::query_as("SELECT address, tax_office, tax_no, phone FROM parties WHERE id = $1")
        .bind(party_id)
        .fetch_one(&state.db)
        .await?;
    let printed_at: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI')",
    )
    .fetch_one(&state.db)
    .await?;
    let tax = |office: Option<String>, no: Option<String>| {
        [office, no]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    };
    // Bakiyenin en eski ödenmemiş belgesi: bakiye artıysa carinin borcu (alacaklarımız),
    // eksiyse bizim borcumuz. "Bakiye kaç gündür ödenmedi" sorusunun yanıtıdır.
    let (today, receivable, payable, form_numbers) = {
        let mut connection = state.db.acquire().await?;
        let today = today(&mut connection).await?;
        let form_numbers = form_numbers(&mut connection, party_id).await?;
        let receivable = open_documents(
            &mut connection,
            PaymentDirection::In,
            None,
            Some(party_id),
            false,
        )
        .await?;
        let payable = open_documents(
            &mut connection,
            PaymentDirection::Out,
            None,
            Some(party_id),
            false,
        )
        .await?;
        (today, receivable, payable, form_numbers)
    };
    let oldest = |statement: &Statement| {
        let documents = if statement.closing_balance > Decimal::ZERO {
            &receivable
        } else if statement.closing_balance < Decimal::ZERO {
            &payable
        } else {
            return String::new();
        };
        documents
            .iter()
            .filter(|document| document.currency == statement.currency)
            .min_by_key(|document| (document.document_date, document.due_date))
            .map(|document| {
                format!(
                    "En eski ödenmemiş belge: {} · {} · {} gündür açık",
                    form_numbers
                        .get(&document.id)
                        .unwrap_or(&document.document_no),
                    format::date(document.document_date),
                    aging::waiting_days(document.document_date, today)
                )
            })
            .unwrap_or_default()
    };
    let sections = statements
        .iter()
        .map(|statement| StatementSection {
            currency: statement.currency.to_string(),
            opening: format::decimal(statement.opening_balance, 2),
            lines: printed_rows(statement, &form_numbers),
            total_debit: format::decimal(
                statement.lines.iter().map(|l| l.debit).sum::<Decimal>(),
                2,
            ),
            total_credit: format::decimal(
                statement.lines.iter().map(|l| l.credit).sum::<Decimal>(),
                2,
            ),
            closing: format::decimal(statement.closing_balance, 2),
            oldest: oldest(statement),
        })
        .collect::<Vec<_>>();
    let file_name = match statements.as_slice() {
        [only] => format!("ekstre-{}.pdf", only.currency),
        _ => "ekstre.pdf".to_owned(),
    };
    let doc = StatementDoc {
        company: crate::settings::print_header(&company),
        logo: crate::logo::load(&state.db).await?,
        party: Header {
            name: party_name,
            address: party.0.unwrap_or_default(),
            tax: tax(party.1, party.2),
            phone: party.3.unwrap_or_default(),
        },
        period: match (from, to) {
            (None, None) => "Tüm hareketler".to_owned(),
            (from, to) => format!(
                "{} – {}",
                from.map(format::date)
                    .unwrap_or_else(|| "başlangıç".to_owned()),
                to.map(format::date).unwrap_or_else(|| "bugün".to_owned())
            ),
        },
        sections,
        printed_at,
        note: format!(
            "Artı bakiye carinin bize borcunu, eksi bakiye bizim cariye borcumuzu gösterir. \
             Bekleme, ödenmemiş belgenin tarihinden bugüne ({}) geçen gündür. Kur farkı \
             kayıtları cari hesaba yazılmadığı için ekstrede yer almaz.",
            format::date(today)
        ),
    };
    let rendered = tokio::task::spawn_blocking(move || doc.render())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/pdf".to_owned(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{file_name}\""),
            ),
        ],
        rendered.pdf,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;
    use time::Month;

    use super::*;

    fn on(month: Month, day: u8) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    fn line(source: &str, date: Date, debit: Decimal, credit: Decimal) -> StatementLine {
        StatementLine {
            date,
            source_type: source.to_owned(),
            source_id: Uuid::nil(),
            description: "Basılmaz".to_owned(),
            debit,
            credit,
            balance: Decimal::ZERO,
            reversal: false,
            document_no: None,
            document_date: None,
            due_date: None,
            waiting_days: None,
        }
    }

    #[test]
    fn the_printed_statement_shows_each_document_on_its_own_date_with_number_and_waiting() {
        let opened = on(Month::November, 27);
        // Faturanın ve eski faturanın matbu numarası bilinir; ötekilerin numarası değişmez.
        let (invoice, old_invoice) = (Uuid::from_u128(1), Uuid::from_u128(2));
        let form_numbers =
            HashMap::from([(invoice, "228".to_owned()), (old_invoice, "218".to_owned())]);
        let statement = Statement {
            party_id: Uuid::nil(),
            party_name: "Klinik".to_owned(),
            currency: Currency::Eur,
            from: None,
            to: None,
            opening_balance: dec!(10),
            lines: vec![
                // Açılış gününden önce kesilmiş fatura: defterde açılış kalemlerinden öncedir.
                StatementLine {
                    source_id: invoice,
                    document_no: Some("KM-3".to_owned()),
                    document_date: Some(on(Month::November, 24)),
                    due_date: Some(on(Month::December, 24)),
                    waiting_days: Some(9),
                    ..line("sales_invoice", on(Month::November, 24), dec!(100), dec!(0))
                },
                StatementLine {
                    source_id: old_invoice,
                    document_no: Some("KM-1".to_owned()),
                    document_date: Some(on(Month::October, 27)),
                    due_date: Some(on(Month::October, 27)),
                    waiting_days: Some(37),
                    ..line("opening_item", opened, dec!(2000), dec!(0))
                },
                StatementLine {
                    document_no: Some("A-9".to_owned()),
                    document_date: Some(on(Month::September, 1)),
                    due_date: Some(on(Month::September, 30)),
                    ..line("opening_item", opened, dec!(0), dec!(20))
                },
                StatementLine {
                    document_no: Some("T-1".to_owned()),
                    document_date: Some(on(Month::December, 1)),
                    ..line("payment", on(Month::December, 1), dec!(0), dec!(50))
                },
                StatementLine {
                    reversal: true,
                    document_no: Some("T-1".to_owned()),
                    ..line("payment", on(Month::December, 2), dec!(50), dec!(0))
                },
                line("opening", opened, dec!(0), dec!(5)),
            ],
            closing_balance: dec!(2085),
            history: Vec::new(),
        };
        let rows = printed_rows(&statement, &form_numbers);
        let seen: Vec<_> = rows
            .iter()
            .map(|r| {
                (
                    r.date.as_str(),
                    r.document.as_str(),
                    r.number.as_str(),
                    r.due.as_str(),
                    r.waiting.as_str(),
                    r.balance.as_str(),
                )
            })
            .collect();
        assert_eq!(
            seen,
            [
                (
                    "01.09.2026",
                    "Alış faturası",
                    "A-9",
                    "30.09.2026",
                    "",
                    "-10,00"
                ),
                (
                    "27.10.2026",
                    "Satış faturası",
                    "218",
                    "27.10.2026",
                    "37 gün",
                    "1.990,00"
                ),
                (
                    "24.11.2026",
                    "Satış faturası",
                    "228",
                    "24.12.2026",
                    "9 gün",
                    "2.090,00"
                ),
                ("27.11.2026", "Açılış", "", "", "", "2.085,00"),
                ("01.12.2026", "Tahsilat", "T-1", "", "", "2.035,00"),
                ("02.12.2026", "Tahsilat iptali", "T-1", "", "", "2.085,00"),
            ]
        );
    }
}
