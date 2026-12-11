//! Kredi ve taksit takibi (Faz 5 3.4): işletmenin bankadan aldığı kredi.
//!
//! Kredi kartı kullandırılana kadar taslaktır; ödeme planı elle girilir ya da üretilip
//! düzeltilir (bankanın planı esastır). Kullandırım ve taksit ödemesi kaydedilince kesinleşir ve
//! yevmiye fişi yazar (`domain::posting::LoanDisbursement`, `LoanRepayment`); düzeltme iptal
//! (ters fiş) ile yapılır.
//!
//! Dövizli kredide yevmiye satırları kredinin para birimi ve döviz tutarıyla yazılır. Anaparanın
//! defter değeri kullandırım kurudur. Ödemede kapanan anaparanın defter değeri kalan anaparadan
//! orantılı bulunur (kalanın tamamı ödeniyorsa kalanın kendisi; kuruş kalmaz), hesaptan çıkan
//! para ödeme günü kuruyla; fark kur farkıdır: kâr 646'ya, zarar KKTC Tek Düzen Hesap Planı
//! gereği finansman giderine (`loan.fx_loss`, 780). Tahsilattaki eşleştirmeyle aynı model
//! (`payments`, `domain::posting::settlement`).
//!
//! Yetki: kredi işletmenin borcu ve faiz gideridir. Maliyet ve kârı görebilen kullanıcı
//! (`cost.view`) görür ve işler; iptal ayrıca `invoice.cancel` ister.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelDocument, CurrentUser, DocumentStatus, DueInstallment, InstallmentState, Loan,
    LoanDisbursement, LoanInput, LoanInstallment, LoanInstallmentInput, LoanMovement,
    LoanMovementKind, LoanPayment, LoanPaymentInput, LoanPaymentKind, LoanPlanInput, LoanStatus,
    LoanSummary, Permission,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::loan::MAX_INSTALLMENTS;
use dirhem_domain::posting::{
    AccountRef, JournalEntry, LoanDisbursement as DisbursementPosting, LoanRepayment, Post, RuleKey,
};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::{PgConnection, PgPool};
use time::Date;
use uuid::Uuid;

use crate::cash::{account, cancel_reason, check_period, currency_of, date_param, internal, money};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, payments, rates};

/// Değişiklik geçmişinde kredinin kayıt türü; kullandırım ve ödemeler de krediye yazılır.
const ENTITY: &str = "loan";
/// Yevmiye kaynakları.
const DISBURSEMENT: &str = "loan_disbursement";
const PAYMENT: &str = "loan_payment";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/loans", get(list))
        .route("/api/v1/loans/installments", get(installments))
        .route("/api/v1/loans/{id}", get(one).put(save).delete(delete_loan))
        .route("/api/v1/loans/{id}/installments", put(save_plan))
        .route("/api/v1/loans/{id}/disburse", post(disburse))
        .route(
            "/api/v1/loans/{id}/disbursement/cancel",
            post(cancel_disbursement),
        )
        .route(
            "/api/v1/loan-payments/{id}",
            get(one_payment).put(save_payment),
        )
        .route("/api/v1/loan-payments/{id}/cancel", post(cancel_payment))
}

fn amount_text(amount: Decimal, currency: Currency) -> String {
    format!("{} {currency}", format::decimal(amount, 2))
}

fn document_status(text: &str) -> DocumentStatus {
    if text == "cancelled" {
        DocumentStatus::Cancelled
    } else {
        DocumentStatus::Posted
    }
}

fn payment_kind(text: &str) -> LoanPaymentKind {
    if text == "payoff" {
        LoanPaymentKind::Payoff
    } else {
        LoanPaymentKind::Installment
    }
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct LoanRow {
    id: Uuid,
    name: String,
    reference: Option<String>,
    lender_name: String,
    party_id: Option<Uuid>,
    party_name: Option<String>,
    money_account_id: Uuid,
    money_account_name: String,
    currency: String,
    principal: Decimal,
    disbursement_fee: Decimal,
    interest_rate: Option<Decimal>,
    disbursed_on: Date,
    notes: Option<String>,
}

const LOAN_SELECT: &str =
    "SELECT l.id, l.name, l.reference, l.lender_name, l.party_id, p.name AS party_name,
        l.money_account_id, m.name AS money_account_name, l.currency, l.principal,
        l.disbursement_fee, l.interest_rate, l.disbursed_on, l.notes
   FROM loans l
   JOIN money_accounts m ON m.id = l.money_account_id
   LEFT JOIN parties p ON p.id = l.party_id";

#[derive(sqlx::FromRow)]
struct DisbursementRow {
    id: Uuid,
    status: String,
    disbursed_on: Date,
    money_account_id: Uuid,
    money_account_name: String,
    principal: Decimal,
    fee: Decimal,
    rate_try: Decimal,
    principal_try: Decimal,
    principal_eur: Decimal,
    cancel_reason: Option<String>,
}

#[derive(sqlx::FromRow)]
struct InstallmentRow {
    id: Uuid,
    seq: i32,
    due_date: Date,
    principal: Decimal,
    interest: Decimal,
    charges: Decimal,
}

#[derive(sqlx::FromRow)]
struct PaymentRow {
    id: Uuid,
    loan_id: Uuid,
    loan_name: String,
    kind: String,
    installment_id: Option<Uuid>,
    installment_seq: Option<i32>,
    status: String,
    paid_on: Date,
    money_account_id: Uuid,
    money_account_name: String,
    currency: String,
    principal: Decimal,
    interest: Decimal,
    charges: Decimal,
    amount: Decimal,
    rate_try: Decimal,
    amount_try: Decimal,
    principal_book_try: Decimal,
    fx_difference_try: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
}

const PAYMENT_SELECT: &str =
    "SELECT p.id, p.loan_id, l.name AS loan_name, p.kind, p.installment_id,
        i.seq AS installment_seq, p.status, p.paid_on, p.money_account_id,
        m.name AS money_account_name, p.currency, p.principal, p.interest, p.charges, p.amount,
        p.rate_try, p.amount_try, p.principal_book_try, p.fx_difference_try, p.notes,
        p.cancel_reason
   FROM loan_payments p
   JOIN loans l ON l.id = p.loan_id
   JOIN money_accounts m ON m.id = p.money_account_id
   LEFT JOIN loan_installments i ON i.id = p.installment_id";

fn payment_view(row: &PaymentRow) -> Result<LoanPayment, ApiError> {
    Ok(LoanPayment {
        id: row.id,
        loan_id: row.loan_id,
        loan_name: row.loan_name.clone(),
        kind: payment_kind(&row.kind),
        installment_id: row.installment_id,
        installment_seq: row.installment_seq,
        status: document_status(&row.status),
        paid_on: row.paid_on,
        money_account_id: row.money_account_id,
        money_account_name: row.money_account_name.clone(),
        currency: currency_of(&row.currency)?,
        principal: row.principal,
        interest: row.interest,
        charges: row.charges,
        amount: row.amount,
        rate_try: row.rate_try,
        amount_try: row.amount_try,
        principal_book_try: row.principal_book_try,
        fx_difference_try: row.fx_difference_try,
        notes: row.notes.clone(),
        cancel_reason: row.cancel_reason.clone(),
    })
}

async fn load_payment(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<LoanPayment>, ApiError> {
    let row: Option<PaymentRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{PAYMENT_SELECT} WHERE p.id = $1"
    )))
    .bind(id)
    .fetch_optional(connection)
    .await?;
    row.as_ref().map(payment_view).transpose()
}

/// Krediyi bütün ayrıntısıyla okur. Gecikme firmanın bugününe göredir.
async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<Loan>, ApiError> {
    let row: Option<LoanRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{LOAN_SELECT} WHERE l.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let today = payments::today(connection).await?;
    let disbursements: Vec<DisbursementRow> = sqlx::query_as(
        "SELECT d.id, d.status, d.disbursed_on, d.money_account_id, m.name AS money_account_name,
                d.principal, d.fee, d.rate_try, d.principal_try, d.principal_eur, d.cancel_reason
           FROM loan_disbursements d JOIN money_accounts m ON m.id = d.money_account_id
          WHERE d.loan_id = $1 ORDER BY d.created_at",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let installments: Vec<InstallmentRow> = sqlx::query_as(
        "SELECT id, seq, due_date, principal, interest, charges
           FROM loan_installments WHERE loan_id = $1 ORDER BY seq",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let payments: Vec<PaymentRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{PAYMENT_SELECT} WHERE p.loan_id = $1 ORDER BY p.paid_on, p.created_at"
    )))
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    build(row, disbursements, installments, payments, today).map(Some)
}

fn build(
    row: LoanRow,
    disbursements: Vec<DisbursementRow>,
    installments: Vec<InstallmentRow>,
    payments: Vec<PaymentRow>,
    today: Date,
) -> Result<Loan, ApiError> {
    let currency = currency_of(&row.currency)?;
    let posted: Vec<&PaymentRow> = payments.iter().filter(|p| p.status == "posted").collect();
    let sum = |f: fn(&PaymentRow) -> Decimal| posted.iter().map(|p| f(p)).sum::<Decimal>();
    let paid_principal = sum(|p| p.principal);
    let paid_book_try = sum(|p| p.principal_book_try);
    let paid_off = posted.iter().any(|p| p.kind == "payoff");
    let disbursement = disbursements.iter().find(|d| d.status == "posted");
    let (status, remaining_principal, remaining_principal_try) = match disbursement {
        None => (LoanStatus::Draft, row.principal, Decimal::ZERO),
        Some(d) => {
            let remaining = d.principal - paid_principal;
            let status = if remaining > Decimal::ZERO {
                LoanStatus::Active
            } else {
                LoanStatus::Closed
            };
            (status, remaining, d.principal_try - paid_book_try)
        }
    };

    let mut overdue_count = 0;
    let mut overdue_amount = Decimal::ZERO;
    let installments: Vec<LoanInstallment> = installments
        .into_iter()
        .map(|i| {
            let total = i.principal + i.interest + i.charges;
            let payment = posted.iter().find(|p| p.installment_id == Some(i.id));
            let state = if payment.is_some() {
                InstallmentState::Paid
            } else if paid_off {
                InstallmentState::Settled
            } else if status == LoanStatus::Active && i.due_date < today {
                overdue_count += 1;
                overdue_amount += total;
                InstallmentState::Overdue
            } else {
                InstallmentState::Open
            };
            LoanInstallment {
                input: LoanInstallmentInput {
                    id: i.id,
                    due_date: i.due_date,
                    principal: i.principal,
                    interest: i.interest,
                    charges: i.charges,
                },
                seq: i.seq,
                total,
                state,
                payment_id: payment.map(|p| p.id),
                paid_on: payment.map(|p| p.paid_on),
                paid_amount: payment.map(|p| p.amount),
            }
        })
        .collect();

    // Ekstre: kullandırımlar önce, sonra ödemeler; aynı gündekiler bu sırayla kalır.
    let mut movements: Vec<LoanMovement> = disbursements
        .iter()
        .map(|d| LoanMovement {
            date: d.disbursed_on,
            kind: LoanMovementKind::Disbursement,
            document_id: d.id,
            status: document_status(&d.status),
            description: "Kullandırım".to_owned(),
            principal_in: d.principal,
            principal_out: Decimal::ZERO,
            interest: Decimal::ZERO,
            charges: d.fee,
            money: d.principal - d.fee,
            money_account_name: d.money_account_name.clone(),
            fx_difference_try: Decimal::ZERO,
            balance: Decimal::ZERO,
            cancel_reason: d.cancel_reason.clone(),
        })
        .chain(payments.iter().map(|p| LoanMovement {
            date: p.paid_on,
            kind: if p.kind == "payoff" {
                LoanMovementKind::Payoff
            } else {
                LoanMovementKind::Installment
            },
            document_id: p.id,
            status: document_status(&p.status),
            description: match p.installment_seq {
                Some(seq) if p.kind != "payoff" => format!("{seq}. taksit"),
                _ => "Erken kapama".to_owned(),
            },
            principal_in: Decimal::ZERO,
            principal_out: p.principal,
            interest: p.interest,
            charges: p.charges,
            money: p.amount,
            money_account_name: p.money_account_name.clone(),
            fx_difference_try: p.fx_difference_try,
            balance: Decimal::ZERO,
            cancel_reason: p.cancel_reason.clone(),
        }))
        .collect();
    movements.sort_by_key(|m| m.date);
    let mut balance = Decimal::ZERO;
    for movement in &mut movements {
        if movement.status == DocumentStatus::Posted {
            balance += movement.principal_in - movement.principal_out;
        }
        movement.balance = balance;
    }

    let payment_views = payments
        .iter()
        .map(payment_view)
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Loan {
        id: row.id,
        input: LoanInput {
            name: row.name,
            reference: row.reference,
            lender_name: row.lender_name,
            party_id: row.party_id,
            money_account_id: row.money_account_id,
            currency,
            principal: row.principal,
            disbursement_fee: row.disbursement_fee,
            interest_rate: row.interest_rate.map(|r| r.normalize()),
            disbursed_on: row.disbursed_on,
            notes: row.notes,
        },
        party_name: row.party_name,
        money_account_name: row.money_account_name,
        status,
        disbursement: disbursement.map(|d| LoanDisbursement {
            id: d.id,
            status: DocumentStatus::Posted,
            disbursed_on: d.disbursed_on,
            money_account_id: d.money_account_id,
            money_account_name: d.money_account_name.clone(),
            principal: d.principal,
            fee: d.fee,
            rate_try: d.rate_try,
            principal_try: d.principal_try,
            principal_eur: d.principal_eur,
            cancel_reason: None,
        }),
        installments,
        payments: payment_views,
        movements,
        remaining_principal,
        remaining_principal_try,
        paid_principal,
        paid_interest: sum(|p| p.interest),
        paid_charges: sum(|p| p.charges),
        fx_difference_try: sum(|p| p.fx_difference_try),
        overdue_count,
        overdue_amount,
        deletable: disbursements.is_empty() && payments.is_empty(),
    })
}

fn summary(loan: &Loan) -> LoanSummary {
    let next = (loan.status == LoanStatus::Active)
        .then(|| {
            loan.installments
                .iter()
                .find(|i| matches!(i.state, InstallmentState::Open | InstallmentState::Overdue))
        })
        .flatten();
    LoanSummary {
        id: loan.id,
        name: loan.input.name.clone(),
        reference: loan.input.reference.clone(),
        lender_name: loan.input.lender_name.clone(),
        currency: loan.input.currency,
        principal: loan.input.principal,
        disbursed_on: loan.input.disbursed_on,
        status: loan.status,
        remaining_principal: loan.remaining_principal,
        remaining_principal_try: loan.remaining_principal_try,
        next_due_date: next.map(|i| i.input.due_date),
        next_amount: next.map(|i| i.total),
        overdue_count: loan.overdue_count,
        overdue_amount: loan.overdue_amount,
    }
}

async fn one(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Loan>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::loan)
        .map(Json)
}

/// Krediler: devam edenler (vadesi yakın önce), kullandırılmayanlar, kapananlar.
async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<LoanSummary>>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut connection = state.db.acquire().await?;
    let ids: Vec<Uuid> =
        sqlx::query_scalar("SELECT id FROM loans ORDER BY disbursed_on DESC, created_at DESC")
            .fetch_all(&mut *connection)
            .await?;
    let mut out = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(loan) = load(&mut connection, id).await? {
            out.push(summary(&loan));
        }
    }
    let rank = |status: LoanStatus| match status {
        LoanStatus::Active => 0,
        LoanStatus::Draft => 1,
        LoanStatus::Closed => 2,
    };
    out.sort_by_key(|l| (rank(l.status), l.next_due_date.unwrap_or(Date::MAX)));
    Ok(Json(out))
}

async fn one_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<LoanPayment>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut connection = state.db.acquire().await?;
    load_payment(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::loan_payment)
        .map(Json)
}

// ---------------------------------------------------------------------------
// Vadesi gelen taksitler (hatırlatma)
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct DueRow {
    loan_id: Uuid,
    loan_name: String,
    lender_name: String,
    installment_id: Uuid,
    seq: i32,
    due_date: Date,
    currency: String,
    principal: Decimal,
    interest: Decimal,
    charges: Decimal,
    money_account_id: Uuid,
    money_account_name: String,
}

/// Ödenmemiş taksitler: vadesi `until` ve öncesi (dahil), vade sırasıyla. Yalnızca
/// kullandırılmış ve erken kapanmamış kredilerin taksitleri; gecikenler (`overdue`) de dahil.
/// Yetki denetimi çağıranındır.
pub async fn due_installments(db: &PgPool, until: Date) -> Result<Vec<DueInstallment>, ApiError> {
    let mut connection = db.acquire().await?;
    let today = payments::today(&mut connection).await?;
    let rows: Vec<DueRow> = sqlx::query_as(
        "SELECT l.id AS loan_id, l.name AS loan_name, l.lender_name, i.id AS installment_id, i.seq,
                i.due_date, l.currency, i.principal, i.interest, i.charges, l.money_account_id,
                m.name AS money_account_name
           FROM loan_installments i
           JOIN loans l ON l.id = i.loan_id
           JOIN money_accounts m ON m.id = l.money_account_id
          WHERE i.due_date <= $1
            AND EXISTS (SELECT 1 FROM loan_disbursements d
                         WHERE d.loan_id = l.id AND d.status = 'posted')
            AND NOT EXISTS (SELECT 1 FROM loan_payments p
                             WHERE p.installment_id = i.id AND p.status = 'posted')
            AND NOT EXISTS (SELECT 1 FROM loan_payments p
                             WHERE p.loan_id = l.id AND p.kind = 'payoff' AND p.status = 'posted')
          ORDER BY i.due_date, l.name, i.seq",
    )
    .bind(until)
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(DueInstallment {
                loan_id: row.loan_id,
                loan_name: row.loan_name,
                lender_name: row.lender_name,
                installment_id: row.installment_id,
                seq: row.seq,
                due_date: row.due_date,
                currency: currency_of(&row.currency)?,
                principal: row.principal,
                interest: row.interest,
                charges: row.charges,
                total: row.principal + row.interest + row.charges,
                money_account_id: row.money_account_id,
                money_account_name: row.money_account_name,
                overdue: row.due_date < today,
            })
        })
        .collect()
}

#[derive(Deserialize)]
struct DueQuery {
    due_before: Option<String>,
}

/// `GET /api/v1/loans/installments?due_before=YYYY-AA-GG`: o güne kadar (dahil) vadesi gelen
/// ödenmemiş taksitler; tarih yoksa bütün ödenmemiş taksitler.
async fn installments(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<DueQuery>,
) -> Result<Json<Vec<DueInstallment>>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut errors = input::Errors::default();
    let until = date_param(&mut errors, "due_before", query.due_before.as_deref());
    errors.finish()?;
    // Tarih yoksa takvimin sonu: Postgres `date` aralığının içinde.
    let until = until.unwrap_or(Date::MAX);
    due_installments(&state.db, until).await.map(Json)
}

// ---------------------------------------------------------------------------
// Kredi kartı
// ---------------------------------------------------------------------------

/// Kartın değişiklik geçmişindeki hali: kimlikler yerine adlar.
#[derive(Serialize)]
struct LoanAudit {
    name: String,
    reference: Option<String>,
    lender_name: String,
    party: Option<String>,
    money_account: String,
    currency: String,
    principal: Decimal,
    disbursement_fee: Decimal,
    interest_rate: Option<Decimal>,
    disbursed_on: Date,
    notes: Option<String>,
}

fn audit_view(loan: &Loan) -> LoanAudit {
    LoanAudit {
        name: loan.input.name.clone(),
        reference: loan.input.reference.clone(),
        lender_name: loan.input.lender_name.clone(),
        party: loan.party_name.clone(),
        money_account: loan.money_account_name.clone(),
        currency: loan.input.currency.code().to_owned(),
        principal: loan.input.principal.normalize(),
        disbursement_fee: loan.input.disbursement_fee.normalize(),
        interest_rate: loan.input.interest_rate.map(|r| r.normalize()),
        disbursed_on: loan.input.disbursed_on,
        notes: loan.input.notes.clone(),
    }
}

/// Kilit: aynı kredide iki işlem aynı anda kalan anaparayı okuyup yazmasın.
async fn lock_loan(connection: &mut PgConnection, id: Uuid) -> Result<bool, ApiError> {
    Ok(
        sqlx::query_scalar::<_, Uuid>("SELECT id FROM loans WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(connection)
            .await?
            .is_some(),
    )
}

/// Kesinleşmiş kullandırım: kimlik, tarih, anapara ve defter değeri.
async fn posted_disbursement(
    connection: &mut PgConnection,
    loan_id: Uuid,
) -> Result<Option<(Uuid, Date, Decimal, Decimal, Decimal)>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT id, disbursed_on, principal, principal_try, principal_eur
           FROM loan_disbursements WHERE loan_id = $1 AND status = 'posted'",
    )
    .bind(loan_id)
    .fetch_optional(connection)
    .await?)
}

/// Kredi kartını açar ya da değiştirir. Aynı istek tekrar gelirse iz yazılmaz.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<LoanInput>,
) -> Result<(StatusCode, Json<Loan>), ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut input = input;
    input.name = input.name.trim().to_owned();
    input.lender_name = input.lender_name.trim().to_owned();
    input.reference = input::optional(input.reference.take());
    input.notes = input::optional(input.notes.take());
    input.principal = input.principal.normalize();
    input.disbursement_fee = input.disbursement_fee.normalize();
    input.interest_rate = input.interest_rate.map(|r| r.normalize());
    let mut errors = input::Errors::default();
    errors.required("name", &input.name, "Kredinin adı", 200);
    errors.required("lender_name", &input.lender_name, "Banka", 200);
    errors.max_len_opt("reference", input.reference.as_ref(), "Kredi numarası", 100);
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);
    errors.decimal(
        "principal",
        input.principal,
        "Kredi tutarı",
        2,
        input::amount_limit(),
    );
    if input.principal <= Decimal::ZERO && !errors.has("principal") {
        errors.add("principal", "Kredi tutarı sıfırdan büyük olmalı.");
    }
    errors.decimal(
        "disbursement_fee",
        input.disbursement_fee,
        "Kullandırım masrafı",
        2,
        input::amount_limit(),
    );
    if input.disbursement_fee >= input.principal && !errors.has("principal") {
        errors.add("disbursement_fee", "Masraf kredi tutarından küçük olmalı.");
    }
    if let Some(rate) = input.interest_rate {
        errors.decimal("interest_rate", rate, "Faiz oranı", 4, Decimal::from(1000));
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let exists = lock_loan(&mut tx, id).await?;
    let old = if exists {
        load(&mut tx, id).await?
    } else {
        None
    };
    let disbursed = posted_disbursement(&mut tx, id).await?.is_some();
    if let Some(old) = &old
        && disbursed
        && (old.input.currency != input.currency
            || old.input.principal != input.principal
            || old.input.disbursement_fee != input.disbursement_fee
            || old.input.disbursed_on != input.disbursed_on
            || old.input.money_account_id != input.money_account_id)
    {
        return Err(ApiError::field(
            "principal",
            "Kullandırılmış kredinin tutarı, para birimi, masrafı, tarihi ve hesabı değişmez; önce kullandırımı iptal edin.",
        ));
    }
    let money_account = account(&mut tx, input.money_account_id)
        .await?
        .ok_or_else(|| ApiError::field("money_account_id", "Kasa/banka hesabı bulunamadı."))?;
    let account_changed = old
        .as_ref()
        .is_none_or(|o| o.input.money_account_id != input.money_account_id);
    if account_changed && !money_account.is_active {
        return Err(ApiError::field(
            "money_account_id",
            "Etkin bir kasa/banka hesabı seçin.",
        ));
    }
    if currency_of(&money_account.currency)? != input.currency {
        return Err(ApiError::field(
            "money_account_id",
            &format!(
                "{} hesabı {}; kredinin para birimindeki hesabı seçin.",
                money_account.name, money_account.currency
            ),
        ));
    }
    if let Some(party) = input.party_id {
        let found: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1)")
            .bind(party)
            .fetch_one(&mut *tx)
            .await?;
        if !found {
            return Err(ApiError::field("party_id", "Cari bulunamadı."));
        }
    }
    sqlx::query(
        "INSERT INTO loans (id, name, reference, lender_name, party_id, money_account_id, currency,
                            principal, disbursement_fee, interest_rate, disbursed_on, notes,
                            created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         ON CONFLICT (id) DO UPDATE
            SET name = $2, reference = $3, lender_name = $4, party_id = $5, money_account_id = $6,
                currency = $7, principal = $8, disbursement_fee = $9, interest_rate = $10,
                disbursed_on = $11, notes = $12",
    )
    .bind(id)
    .bind(&input.name)
    .bind(&input.reference)
    .bind(&input.lender_name)
    .bind(input.party_id)
    .bind(input.money_account_id)
    .bind(input.currency.code())
    .bind(input.principal)
    .bind(input.disbursement_fee)
    .bind(input.interest_rate)
    .bind(input.disbursed_on)
    .bind(&input.notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: ENTITY,
            entity_id: Some(id),
            noun: "Kredi",
            label: &saved.input.name,
        },
        old.as_ref().map(audit_view).as_ref(),
        &audit_view(&saved),
    )
    .await?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

/// Kullandırılmamış ve ödemesi olmayan krediyi siler (yanlış açılan kart).
async fn delete_loan(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut tx = state.db.begin().await?;
    if !lock_loan(&mut tx, id).await? {
        return Err(crate::error::missing::loan());
    }
    let loan = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    if !loan.deletable {
        return Err(ApiError::Conflict(
            "Kullandırımı ya da ödemesi olan kredi silinmez; kayıtları iptal edin.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM loan_installments WHERE loan_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM loans WHERE id = $1")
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
            summary: format!("Kredi silindi: {}", loan.input.name),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Ödeme planı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ExistingInstallment {
    id: Uuid,
    seq: i32,
    due_date: Date,
    principal: Decimal,
    interest: Decimal,
    charges: Decimal,
    /// Kesinleşmiş ödemesi var.
    paid: bool,
    /// Herhangi bir ödeme (iptal edilmiş de) bu taksiti gösteriyor.
    referenced: bool,
}

/// Planın tamamını kaydeder: yeni taksitler eklenir, değişenler düzeltilir, listede olmayanlar
/// silinir. Ödenmiş taksit değişmez. Sıra numaraları vadeye göre yeniden verilir.
async fn save_plan(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<LoanPlanInput>,
) -> Result<Json<Loan>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut rows = input.installments;
    let mut errors = input::Errors::default();
    if rows.is_empty() {
        errors.add("installments", "Planda en az bir taksit olmalı.");
    }
    if rows.len() > MAX_INSTALLMENTS as usize {
        errors.add(
            "installments",
            format!("Planda en çok {MAX_INSTALLMENTS} taksit olur."),
        );
    }
    for (index, row) in rows.iter_mut().enumerate() {
        row.principal = row.principal.normalize();
        row.interest = row.interest.normalize();
        row.charges = row.charges.normalize();
        let n = index + 1;
        let field = format!("installments[{index}]");
        for (value, label) in [
            (row.principal, "anaparası"),
            (row.interest, "faizi"),
            (row.charges, "masrafı"),
        ] {
            let label = format!("{n}. taksitin {label}");
            errors.decimal(&field, value, &label, 2, input::amount_limit());
        }
        if row.principal + row.interest + row.charges <= Decimal::ZERO {
            errors.add(&field, format!("{n}. taksitin tutarı sıfır."));
        }
    }
    let mut ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    ids.sort();
    ids.dedup();
    if ids.len() != rows.len() {
        errors.add("installments", "Aynı taksit iki kez yazılmış.");
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    if !lock_loan(&mut tx, id).await? {
        return Err(crate::error::missing::loan());
    }
    let (name, currency, principal): (String, String, Decimal) =
        sqlx::query_as("SELECT name, currency, principal FROM loans WHERE id = $1")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    let currency = currency_of(&currency)?;
    let paid_off: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM loan_payments
                         WHERE loan_id = $1 AND kind = 'payoff' AND status = 'posted')",
    )
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if paid_off {
        return Err(ApiError::Conflict(
            "Kredi erken kapatıldı; planı değişmez. Önce erken kapama ödemesini iptal edin."
                .to_owned(),
        ));
    }
    let foreign: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM loan_installments WHERE id = ANY($1) AND loan_id <> $2)",
    )
    .bind(&ids)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if foreign {
        return Err(ApiError::Conflict(
            "Taksitlerden biri başka bir krediye ait.".to_owned(),
        ));
    }
    let existing: Vec<ExistingInstallment> = sqlx::query_as(
        "SELECT i.id, i.seq, i.due_date, i.principal, i.interest, i.charges,
                EXISTS (SELECT 1 FROM loan_payments p
                         WHERE p.installment_id = i.id AND p.status = 'posted') AS paid,
                EXISTS (SELECT 1 FROM loan_payments p WHERE p.installment_id = i.id) AS referenced
           FROM loan_installments i WHERE i.loan_id = $1 ORDER BY i.seq",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    for old in &existing {
        let new = rows.iter().find(|r| r.id == old.id);
        if old.paid
            && new.is_none_or(|n| {
                (n.due_date, n.principal, n.interest, n.charges)
                    != (old.due_date, old.principal, old.interest, old.charges)
            })
        {
            return Err(ApiError::field(
                "installments",
                &format!(
                    "{}. taksit ödendi; vadesi ve tutarları değişmez, silinmez.",
                    old.seq
                ),
            ));
        }
        if new.is_none() && old.referenced {
            return Err(ApiError::field(
                "installments",
                &format!(
                    "{}. taksitin iptal edilmiş bir ödemesi var; silmek yerine tutarlarını düzeltin.",
                    old.seq
                ),
            ));
        }
    }
    let total_principal: Decimal = rows.iter().map(|r| r.principal).sum();
    if total_principal != principal {
        return Err(ApiError::field(
            "installments",
            &format!(
                "Taksitlerin anapara toplamı ({}) kredi tutarına ({}) eşit olmalı.",
                amount_text(total_principal, currency),
                amount_text(principal, currency)
            ),
        ));
    }

    let removed: Vec<Uuid> = existing
        .iter()
        .filter(|old| !ids.contains(&old.id))
        .map(|old| old.id)
        .collect();
    sqlx::query("DELETE FROM loan_installments WHERE id = ANY($1)")
        .bind(&removed)
        .execute(&mut *tx)
        .await?;
    // Vade sırası; aynı gündekiler gönderildiği sırada kalır.
    rows.sort_by_key(|r| r.due_date);
    for (index, row) in rows.iter().enumerate() {
        sqlx::query(
            "INSERT INTO loan_installments (id, loan_id, seq, due_date, principal, interest, charges)
             VALUES ($1, $2, $3, $4, $5, $6, $7)
             ON CONFLICT (id) DO UPDATE
                SET seq = $3, due_date = $4, principal = $5, interest = $6, charges = $7",
        )
        .bind(row.id)
        .bind(id)
        .bind(index as i32 + 1)
        .bind(row.due_date)
        .bind(row.principal)
        .bind(row.interest)
        .bind(row.charges)
        .execute(&mut *tx)
        .await?;
    }
    let interest: Decimal = rows.iter().map(|r| r.interest).sum();
    let charges: Decimal = rows.iter().map(|r| r.charges).sum();
    let mut summary = format!(
        "Ödeme planı kaydedildi: {name} · {} taksit · anapara {} · faiz {}",
        rows.len(),
        amount_text(total_principal, currency),
        amount_text(interest, currency)
    );
    if !charges.is_zero() {
        summary.push_str(&format!(" · masraf {}", amount_text(charges, currency)));
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary,
            changes: None,
        },
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    tx.commit().await?;
    Ok(Json(saved))
}

// ---------------------------------------------------------------------------
// Kullandırım
// ---------------------------------------------------------------------------

/// Kur farkı: 646 alacak artı, finansman giderindeki kur zararı (780) borç eksi.
fn fx_of(entry: &JournalEntry) -> Decimal {
    entry
        .lines()
        .iter()
        .map(|line| match line.account() {
            AccountRef::Rule(RuleKey::FxGain) => line.credit_try().amount(),
            AccountRef::Rule(RuleKey::FxLoss | RuleKey::LoanFxLoss) => -line.debit_try().amount(),
            _ => Decimal::ZERO,
        })
        .sum()
}

/// Kredi kartındaki tarih, hesap, tutar ve masrafla kullandırımı kesinleştirir: hesaba para
/// girer, 300 alacaklanır. Ödeme planının anapara toplamı kredi tutarına eşit olmalı. Kredi
/// zaten kullandırılmışsa olduğu gibi döner.
async fn disburse(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<(StatusCode, Json<Loan>), ApiError> {
    authz::require(&user, Permission::CostView)?;
    let mut tx = state.db.begin().await?;
    if !lock_loan(&mut tx, id).await? {
        return Err(crate::error::missing::loan());
    }
    let loan = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    if loan.disbursement.is_some() {
        return Ok((StatusCode::OK, Json(loan)));
    }
    let currency = loan.input.currency;
    if loan.installments.is_empty() {
        return Err(ApiError::Conflict(
            "Önce ödeme planını girin; kullandırım planla birlikte kesinleşir.".to_owned(),
        ));
    }
    let planned: Decimal = loan.installments.iter().map(|i| i.input.principal).sum();
    if planned != loan.input.principal {
        return Err(ApiError::Conflict(format!(
            "Ödeme planının anapara toplamı ({}) kredi tutarına ({}) eşit değil; planı düzeltin.",
            amount_text(planned, currency),
            amount_text(loan.input.principal, currency)
        )));
    }
    let money_account = account(&mut tx, loan.input.money_account_id)
        .await?
        .filter(|a| a.is_active)
        .ok_or_else(|| {
            ApiError::field(
                "money_account_id",
                "Kredinin hesabı etkin değil; kartta etkin bir hesap seçin.",
            )
        })?;
    if currency_of(&money_account.currency)? != currency {
        return Err(ApiError::field(
            "money_account_id",
            "Kredinin hesabı kredinin para biriminde olmalı.",
        ));
    }
    let date = loan.input.disbursed_on;
    check_period(&state.db, date).await?;
    let (doc_rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, date, currency).await?;
    let entry = DisbursementPosting {
        money_account_id: money_account.id,
        principal: money(loan.input.principal, currency)?,
        fee: money(loan.input.disbursement_fee, currency)?,
        rates: doc_rates,
    }
    .post()
    .map_err(internal)?;
    let booked = entry
        .lines()
        .iter()
        .find(|l| l.account() == AccountRef::Rule(RuleKey::LoanPrincipal))
        .map(|l| l.amounts())
        .ok_or_else(|| ApiError::internal("kullandırım fişinde anapara satırı yok"))?;
    let disbursement_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO loan_disbursements (id, loan_id, disbursed_on, money_account_id, currency,
                                         principal, fee, rate_try, eur_rate_try, principal_try,
                                         principal_eur, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
    )
    .bind(disbursement_id)
    .bind(id)
    .bind(date)
    .bind(money_account.id)
    .bind(currency.code())
    .bind(loan.input.principal)
    .bind(loan.input.disbursement_fee)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(booked.try_amount.amount())
    .bind(booked.eur_amount.amount())
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let description = format!(
        "Kredi kullandırımı: {} · {} ({})",
        loan.input.name,
        amount_text(loan.input.principal, currency),
        money_account.name
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date,
            description: &description,
            source_type: DISBURSEMENT,
            source_id: disbursement_id,
        },
        &entry,
    )
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "disburse",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// Kullandırımı ters fişle iptal eder; kredi yeniden taslak olur. Kesinleşmiş ödemesi olan
/// kredinin kullandırımı iptal edilmez.
async fn cancel_disbursement(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<Loan>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    if !lock_loan(&mut tx, id).await? {
        return Err(crate::error::missing::loan());
    }
    let loan = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    let Some(disbursement) = &loan.disbursement else {
        return Ok(Json(loan));
    };
    if loan
        .payments
        .iter()
        .any(|p| p.status == DocumentStatus::Posted)
    {
        return Err(ApiError::Conflict(
            "Kredinin kesinleşmiş ödemeleri var; önce onları iptal edin.".to_owned(),
        ));
    }
    check_period(&state.db, disbursement.disbursed_on).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        DISBURSEMENT,
        disbursement.id,
        &format!("İptal: kredi kullandırımı {} · {reason}", loan.input.name),
    )
    .await?;
    sqlx::query(
        "UPDATE loan_disbursements
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(disbursement.id)
    .bind(user.id)
    .bind(&reason)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "cancel",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!(
                "Kredi kullandırımı iptal edildi: {} · neden: {reason}",
                loan.input.name
            ),
            changes: None,
        },
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan)?;
    tx.commit().await?;
    Ok(Json(saved))
}

// ---------------------------------------------------------------------------
// Taksit ödemesi ve erken kapama
// ---------------------------------------------------------------------------

/// Taksit ödemesini ya da erken kapamayı kaydeder ve kesinleştirir. Aynı kimlikle tekrar gelen
/// istek ikinci ödeme açmaz.
async fn save_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<LoanPaymentInput>,
) -> Result<(StatusCode, Json<LoanPayment>), ApiError> {
    authz::require(&user, Permission::CostView)?;
    let notes = input::optional(input.notes.clone());
    let interest_input = input.interest.map(|v| v.normalize());
    let charges_input = input.charges.map(|v| v.normalize());
    let mut errors = input::Errors::default();
    for (field, value, label) in [
        ("interest", interest_input, "Faiz"),
        ("charges", charges_input, "Masraf"),
    ] {
        if let Some(value) = value {
            errors.decimal(field, value, label, 2, input::amount_limit());
        }
    }
    match (input.kind, input.installment_id) {
        (LoanPaymentKind::Installment, None) => {
            errors.add("installment_id", "Ödenen taksiti seçin.");
        }
        (LoanPaymentKind::Payoff, Some(_)) => {
            errors.add(
                "installment_id",
                "Erken kapama bir taksite bağlanmaz; kalan anaparanın tamamını kapatır.",
            );
        }
        _ => {}
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    if let Some(existing) = load_payment(&mut tx, id).await? {
        return Ok((StatusCode::OK, Json(existing)));
    }
    if !lock_loan(&mut tx, input.loan_id).await? {
        return Err(ApiError::field("loan_id", "Kredi bulunamadı."));
    }
    let (loan_name, currency): (String, String) =
        sqlx::query_as("SELECT name, currency FROM loans WHERE id = $1")
            .bind(input.loan_id)
            .fetch_one(&mut *tx)
            .await?;
    let currency = currency_of(&currency)?;
    let Some((_, disbursed_on, disbursed, disbursed_try, disbursed_eur)) =
        posted_disbursement(&mut tx, input.loan_id).await?
    else {
        return Err(ApiError::Conflict(
            "Kredi kullandırılmadı; önce kullandırımı kaydedin.".to_owned(),
        ));
    };
    let (paid, paid_try, paid_eur): (Decimal, Decimal, Decimal) = sqlx::query_as(
        "SELECT coalesce(sum(principal), 0), coalesce(sum(principal_book_try), 0),
                coalesce(sum(principal_book_eur), 0)
           FROM loan_payments WHERE loan_id = $1 AND status = 'posted'",
    )
    .bind(input.loan_id)
    .fetch_one(&mut *tx)
    .await?;
    let remaining = disbursed - paid;
    if remaining <= Decimal::ZERO {
        return Err(ApiError::Conflict(
            "Kredinin anaparası kapanmış; ödenecek taksit yok.".to_owned(),
        ));
    }
    let (principal, plan_interest, plan_charges, seq) = match input.installment_id {
        Some(installment_id) => {
            let found: Option<(i32, Decimal, Decimal, Decimal, bool)> = sqlx::query_as(
                "SELECT i.seq, i.principal, i.interest, i.charges,
                        EXISTS (SELECT 1 FROM loan_payments p
                                 WHERE p.installment_id = i.id AND p.status = 'posted')
                   FROM loan_installments i WHERE i.id = $1 AND i.loan_id = $2",
            )
            .bind(installment_id)
            .bind(input.loan_id)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((seq, principal, interest, charges, already)) = found else {
                return Err(ApiError::field(
                    "installment_id",
                    "Taksit bu krediye ait değil.",
                ));
            };
            if already {
                return Err(ApiError::Conflict(format!("{seq}. taksit ödenmiş.")));
            }
            if principal > remaining {
                return Err(ApiError::Conflict(format!(
                    "{seq}. taksitin anaparası ({}) kalan anaparayı ({}) aşıyor; ödeme planını düzeltin.",
                    amount_text(principal, currency),
                    amount_text(remaining, currency)
                )));
            }
            (principal, interest, charges, Some(seq))
        }
        None => (remaining, Decimal::ZERO, Decimal::ZERO, None),
    };
    let interest = interest_input.unwrap_or(plan_interest);
    let charges = charges_input.unwrap_or(plan_charges);
    let amount = principal + interest + charges;
    if amount <= Decimal::ZERO {
        return Err(ApiError::field("interest", "Ödenecek tutar sıfır."));
    }
    let money_account = account(&mut tx, input.money_account_id)
        .await?
        .filter(|a| a.is_active)
        .ok_or_else(|| ApiError::field("money_account_id", "Etkin bir kasa/banka hesabı seçin."))?;
    if currency_of(&money_account.currency)? != currency {
        return Err(ApiError::field(
            "money_account_id",
            &format!(
                "{} hesabı {}; kredi {}. Taksit kredinin para birimindeki hesaptan ödenir.",
                money_account.name, money_account.currency, currency
            ),
        ));
    }
    if input.paid_on < disbursed_on {
        return Err(ApiError::field(
            "paid_on",
            &format!(
                "Ödeme tarihi kullandırımdan ({}) önce olamaz.",
                format::date(disbursed_on)
            ),
        ));
    }
    check_period(&state.db, input.paid_on).await?;
    let (doc_rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, input.paid_on, currency).await?;
    // Kalan anaparanın defter değeri; ödenen kısım ondan orantılı (kalanın tamamıysa kendisi).
    let open = Amounts {
        original: money(remaining, currency)?,
        try_amount: money(disbursed_try - paid_try, Currency::Try)?,
        eur_amount: money(disbursed_eur - paid_eur, Currency::Eur)?,
    };
    let book = if principal.is_zero() {
        Amounts::zero(currency)
    } else {
        open.portion(money(principal, currency)?)
            .map_err(internal)?
    };
    let entry = LoanRepayment {
        money_account_id: money_account.id,
        principal: book,
        interest: money(interest, currency)?,
        charges: money(charges, currency)?,
        rates: doc_rates,
    }
    .post()
    .map_err(internal)?;
    let fx = fx_of(&entry);
    let amount_try = entry
        .lines()
        .iter()
        .find(|l| l.account() == AccountRef::MoneyAccount(money_account.id))
        .map(|l| l.credit_try().amount())
        .unwrap_or_default();
    let kind = match input.kind {
        LoanPaymentKind::Installment => "installment",
        LoanPaymentKind::Payoff => "payoff",
    };
    sqlx::query(
        "INSERT INTO loan_payments (id, loan_id, kind, installment_id, paid_on, money_account_id,
                                    currency, principal, interest, charges, amount, rate_try,
                                    eur_rate_try, amount_try, principal_book_try,
                                    principal_book_eur, fx_difference_try, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18,
                 $19)",
    )
    .bind(id)
    .bind(input.loan_id)
    .bind(kind)
    .bind(input.installment_id)
    .bind(input.paid_on)
    .bind(money_account.id)
    .bind(currency.code())
    .bind(principal)
    .bind(interest)
    .bind(charges)
    .bind(amount)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(amount_try)
    .bind(book.try_amount.amount())
    .bind(book.eur_amount.amount())
    .bind(fx)
    .bind(&notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let what = match seq {
        Some(seq) => format!("{seq}. taksit"),
        None => "erken kapama".to_owned(),
    };
    let description = format!(
        "Kredi ödemesi: {loan_name} · {what} · {} ({})",
        amount_text(amount, currency),
        money_account.name
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: input.paid_on,
            description: &description,
            source_type: PAYMENT,
            source_id: id,
        },
        &entry,
    )
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "repay",
            entity_type: ENTITY,
            entity_id: Some(input.loan_id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan_payment)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

/// Ödemeyi ters fişle iptal eder; taksit yeniden ödenmemiş olur. Kredi erken kapatıldıysa önce
/// erken kapama iptal edilir.
async fn cancel_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<LoanPayment>, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let loan_id: Uuid = sqlx::query_scalar("SELECT loan_id FROM loan_payments WHERE id = $1")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    lock_loan(&mut tx, loan_id).await?;
    sqlx::query("SELECT id FROM loan_payments WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let payment = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan_payment)?;
    if payment.status == DocumentStatus::Cancelled {
        return Ok(Json(payment));
    }
    if payment.kind == LoanPaymentKind::Installment {
        let paid_off: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM loan_payments
                             WHERE loan_id = $1 AND kind = 'payoff' AND status = 'posted')",
        )
        .bind(loan_id)
        .fetch_one(&mut *tx)
        .await?;
        if paid_off {
            return Err(ApiError::Conflict(
                "Kredi erken kapatıldı; önce erken kapama ödemesini iptal edin.".to_owned(),
            ));
        }
    }
    check_period(&state.db, payment.paid_on).await?;
    let what = match payment.installment_seq {
        Some(seq) if payment.kind == LoanPaymentKind::Installment => format!("{seq}. taksit"),
        _ => "erken kapama".to_owned(),
    };
    ledger::reverse_source(
        &mut tx,
        &user,
        PAYMENT,
        id,
        &format!(
            "İptal: kredi ödemesi {} · {what} · {reason}",
            payment.loan_name
        ),
    )
    .await?;
    sqlx::query(
        "UPDATE loan_payments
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
            entity_type: ENTITY,
            entity_id: Some(loan_id),
            summary: format!(
                "Kredi ödemesi iptal edildi: {} · {what} · {} · neden: {reason}",
                payment.loan_name,
                amount_text(payment.amount, payment.currency)
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::loan_payment)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
