//! Para, gider ve personel uçlarının istemcisi: tahsilat/tediye, çek, açık kalemler, ekstre,
//! bakiyeler, kasa/banka işlemleri, masraflar, personel ve maaş. Ortak yardımcılar `api.rs`'te.

use dirhem_api_types::{
    AccountOption, Attachment, BounceCheque, CancelDocument, CancelPayment, Cheque, ChequeStatus,
    CollectCheque, Employee, EmployeeInput, EmployeeStatement, EndorseCheque, Expense,
    ExpenseCategory, ExpenseCategoryInput, ExpenseInput, MatchPayment, MoneyAccountBalance,
    MoneyAccountStatement, MoneyTransfer, MoneyTransferInput, OpenItem, OpenStatement,
    OwnerMovement, OwnerMovementInput, PartyBalance, PartySummary, Payment, PaymentDirection,
    PaymentInput, PaymentSummary, PayrollAccrual, PayrollAccrualInput, SalaryPayment,
    SalaryPaymentInput, Statement,
};
use dirhem_domain::Currency;
use gloo_net::http::Request;
use uuid::Uuid;

use crate::api::{ApiError, Fetch, empty, get, post, put, read};

fn direction_text(direction: PaymentDirection) -> &'static str {
    match direction {
        PaymentDirection::In => "in",
        PaymentDirection::Out => "out",
    }
}

/// Boş olmayan parametrelerle sorgu dizgisi.
fn query(params: &[(&str, Option<String>)]) -> String {
    let pairs: Vec<String> = params
        .iter()
        .filter_map(|(key, value)| {
            let value = value.as_ref()?.trim();
            (!value.is_empty()).then(|| format!("{key}={}", encode(value)))
        })
        .collect();
    if pairs.is_empty() {
        String::new()
    } else {
        format!("?{}", pairs.join("&"))
    }
}

/// URL bileşeni kodlama (RFC 3986 ayrılmamış karakterler dışında her bayt).
fn encode(text: &str) -> String {
    text.bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b"-_.~".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect()
}

// ---------------------------------------------------------------------------
// Tahsilat ve tediye
// ---------------------------------------------------------------------------

pub async fn payments(
    direction: PaymentDirection,
    search: String,
    status: String,
) -> Result<Vec<PaymentSummary>, ApiError> {
    get(&format!(
        "/api/v1/payments{}",
        query(&[
            ("direction", Some(direction_text(direction).to_owned())),
            ("q", Some(search)),
            ("status", Some(status)),
        ])
    ))
    .await
}

pub async fn payment(id: Uuid) -> Result<Payment, ApiError> {
    get(&format!("/api/v1/payments/{id}")).await
}

pub async fn save_payment(id: Uuid, input: &PaymentInput) -> Result<Payment, ApiError> {
    put(&format!("/api/v1/payments/{id}"), input).await
}

pub async fn delete_payment(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/payments/{id}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn post_payment(id: Uuid) -> Result<Payment, ApiError> {
    post(
        &format!("/api/v1/payments/{id}/post"),
        &serde_json::json!({}),
    )
    .await
}

pub async fn cancel_payment(id: Uuid, reason: String) -> Result<Payment, ApiError> {
    post(
        &format!("/api/v1/payments/{id}/cancel"),
        &CancelPayment { reason },
    )
    .await
}

pub async fn match_payment(id: Uuid, request: &MatchPayment) -> Result<Payment, ApiError> {
    post(&format!("/api/v1/payments/{id}/allocations"), request).await
}

pub async fn void_allocation(id: Uuid) -> Result<Payment, ApiError> {
    post(
        &format!("/api/v1/payment-allocations/{id}/void"),
        &serde_json::json!({}),
    )
    .await
}

/// Açık kalemler: `receivable` (müşteri) ya da `payable` (tedarikçi).
pub async fn open_items(
    receivable: bool,
    party_id: Option<Uuid>,
    due_before: Option<String>,
) -> Result<Vec<OpenItem>, ApiError> {
    get(&format!(
        "/api/v1/open-items{}",
        query(&[
            (
                "direction",
                Some(if receivable { "receivable" } else { "payable" }.to_owned()),
            ),
            ("party_id", party_id.map(|id| id.to_string())),
            ("due_before", due_before),
        ])
    ))
    .await
}

/// Cari ekstresi: para birimi verilmezse carinin bütün para birimleri, her biri ayrı ekstre.
pub async fn statements(
    party_id: Uuid,
    currency: Option<Currency>,
    from: String,
    to: String,
) -> Result<Vec<Statement>, ApiError> {
    get(&format!(
        "/api/v1/parties/{party_id}/statements{}",
        query(&[
            ("currency", currency.map(|c| c.to_string())),
            ("from", Some(from)),
            ("to", Some(to)),
        ])
    ))
    .await
}

/// Hesap bildirisi: carinin bugün açık faturaları, bekleme günü ve durumuyla. Para birimi
/// verilmezse bütün para birimleri.
pub async fn open_statement(
    party_id: Uuid,
    currency: Option<Currency>,
) -> Result<OpenStatement, ApiError> {
    get(&format!(
        "/api/v1/parties/{party_id}/open-statement{}",
        query(&[("currency", currency.map(|c| c.to_string()))])
    ))
    .await
}

/// Cari sayfasının özeti: bakiye, borç/alacak, açık kalemler, son hareketler.
pub async fn party_summary(party_id: Uuid) -> Result<PartySummary, ApiError> {
    get(&format!("/api/v1/parties/{party_id}/summary")).await
}

pub async fn party_balances() -> Result<Vec<PartyBalance>, ApiError> {
    get("/api/v1/balances").await
}

// ---------------------------------------------------------------------------
// Çekler
// ---------------------------------------------------------------------------

fn cheque_status_text(status: ChequeStatus) -> &'static str {
    match status {
        ChequeStatus::Portfolio => "portfolio",
        ChequeStatus::Collected => "collected",
        ChequeStatus::Endorsed => "endorsed",
        ChequeStatus::Bounced => "bounced",
        ChequeStatus::Returned => "returned",
    }
}

pub async fn cheques(status: Option<ChequeStatus>) -> Result<Vec<Cheque>, ApiError> {
    get(&format!(
        "/api/v1/cheques{}",
        query(&[("status", status.map(|s| cheque_status_text(s).to_owned()))])
    ))
    .await
}

pub async fn collect_cheque(id: Uuid, request: &CollectCheque) -> Result<Cheque, ApiError> {
    post(&format!("/api/v1/cheques/{id}/collect"), request).await
}

pub async fn endorse_cheque(id: Uuid, request: &EndorseCheque) -> Result<Payment, ApiError> {
    post(&format!("/api/v1/cheques/{id}/endorse"), request).await
}

pub async fn bounce_cheque(id: Uuid, request: &BounceCheque) -> Result<Cheque, ApiError> {
    post(&format!("/api/v1/cheques/{id}/bounce"), request).await
}

// ---------------------------------------------------------------------------
// Kasa ve banka
// ---------------------------------------------------------------------------

pub async fn account_balances() -> Result<Vec<MoneyAccountBalance>, ApiError> {
    get("/api/v1/money-accounts/balances").await
}

pub async fn account_movements(
    id: Uuid,
    from: String,
    to: String,
) -> Result<MoneyAccountStatement, ApiError> {
    get(&format!(
        "/api/v1/money-accounts/{id}/movements{}",
        query(&[("from", Some(from)), ("to", Some(to))])
    ))
    .await
}

pub async fn transfers() -> Result<Vec<MoneyTransfer>, ApiError> {
    get("/api/v1/money-transfers").await
}

pub async fn save_transfer(
    id: Uuid,
    input: &MoneyTransferInput,
) -> Result<MoneyTransfer, ApiError> {
    put(&format!("/api/v1/money-transfers/{id}"), input).await
}

pub async fn cancel_transfer(id: Uuid, reason: String) -> Result<MoneyTransfer, ApiError> {
    post(
        &format!("/api/v1/money-transfers/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

pub async fn owner_movements() -> Result<Vec<OwnerMovement>, ApiError> {
    get("/api/v1/owner-movements").await
}

pub async fn save_owner_movement(
    id: Uuid,
    input: &OwnerMovementInput,
) -> Result<OwnerMovement, ApiError> {
    put(&format!("/api/v1/owner-movements/{id}"), input).await
}

pub async fn cancel_owner_movement(id: Uuid, reason: String) -> Result<OwnerMovement, ApiError> {
    post(
        &format!("/api/v1/owner-movements/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

// ---------------------------------------------------------------------------
// Giderler
// ---------------------------------------------------------------------------

pub async fn expense_categories() -> Result<Vec<ExpenseCategory>, ApiError> {
    get("/api/v1/expense-categories").await
}

pub async fn save_expense_category(
    id: Uuid,
    input: &ExpenseCategoryInput,
) -> Result<ExpenseCategory, ApiError> {
    put(&format!("/api/v1/expense-categories/{id}"), input).await
}

pub async fn expense_accounts() -> Result<Vec<AccountOption>, ApiError> {
    get("/api/v1/expense-accounts").await
}

/// Masraf fişi listesinin süzgeci; boş süzgeç bütün fişlerdir.
#[derive(Clone, Default)]
pub struct ExpenseFilter {
    pub from: String,
    pub to: String,
    pub category_id: Option<Uuid>,
    /// Yalnız personel maliyetine sayılan kategorilerin (primler) fişleri.
    pub premiums: bool,
    /// Yalnız bu personele bağlı fişler.
    pub employee_id: Option<Uuid>,
}

pub async fn expenses(filter: ExpenseFilter) -> Result<Vec<Expense>, ApiError> {
    get(&format!(
        "/api/v1/expenses{}",
        query(&[
            ("from", Some(filter.from)),
            ("to", Some(filter.to)),
            ("category_id", filter.category_id.map(|id| id.to_string())),
            ("personnel_cost", filter.premiums.then(|| "true".to_owned())),
            ("employee_id", filter.employee_id.map(|id| id.to_string())),
        ])
    ))
    .await
}

pub async fn expense(id: Uuid) -> Result<Expense, ApiError> {
    get(&format!("/api/v1/expenses/{id}")).await
}

/// Masraf fişini keser. `replaces`: düzeltme; o fiş iptal edilir, yerine bu fiş kesilir (tek
/// işlemde).
pub async fn save_expense(
    id: Uuid,
    input: &ExpenseInput,
    replaces: Option<Uuid>,
) -> Result<Expense, ApiError> {
    let url = match replaces {
        Some(old) => format!("/api/v1/expenses/{id}?replaces={old}"),
        None => format!("/api/v1/expenses/{id}"),
    };
    put(&url, input).await
}

pub async fn cancel_expense(id: Uuid, reason: String) -> Result<Expense, ApiError> {
    post(
        &format!("/api/v1/expenses/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

// ---------------------------------------------------------------------------
// Belge ekleri
// ---------------------------------------------------------------------------

pub async fn attachments(entity_type: &str, entity_id: Uuid) -> Result<Vec<Attachment>, ApiError> {
    get(&format!(
        "/api/v1/attachments{}",
        query(&[
            ("entity_type", Some(entity_type.to_owned())),
            ("entity_id", Some(entity_id.to_string())),
        ])
    ))
    .await
}

/// Dosyayı ham gövdeyle yükler.
pub async fn upload_attachment(
    id: Uuid,
    entity_type: &str,
    entity_id: Uuid,
    file: &web_sys::File,
) -> Result<Attachment, ApiError> {
    let url = format!(
        "/api/v1/attachments/{id}{}",
        query(&[
            ("entity_type", Some(entity_type.to_owned())),
            ("entity_id", Some(entity_id.to_string())),
            ("file_name", Some(file.name())),
        ])
    );
    let content_type = crate::money_ui::attachment_type(file);
    let request = Request::put(&url)
        .header("Content-Type", &content_type)
        .body(leptos::wasm_bindgen::JsValue::from(file.clone()))?;
    read(request.fetch().await?).await
}

// ---------------------------------------------------------------------------
// Personel ve maaş
// ---------------------------------------------------------------------------

pub async fn employees() -> Result<Vec<Employee>, ApiError> {
    get("/api/v1/employees").await
}

pub async fn save_employee(id: Uuid, input: &EmployeeInput) -> Result<Employee, ApiError> {
    put(&format!("/api/v1/employees/{id}"), input).await
}

pub async fn employee_statement(id: Uuid) -> Result<EmployeeStatement, ApiError> {
    get(&format!("/api/v1/employees/{id}/statement")).await
}

pub async fn accruals() -> Result<Vec<PayrollAccrual>, ApiError> {
    get("/api/v1/payroll/accruals").await
}

pub async fn save_accrual(
    id: Uuid,
    input: &PayrollAccrualInput,
) -> Result<PayrollAccrual, ApiError> {
    put(&format!("/api/v1/payroll/accruals/{id}"), input).await
}

pub async fn cancel_accrual(id: Uuid, reason: String) -> Result<PayrollAccrual, ApiError> {
    post(
        &format!("/api/v1/payroll/accruals/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

pub async fn salary_payments() -> Result<Vec<SalaryPayment>, ApiError> {
    get("/api/v1/payroll/payments").await
}

pub async fn save_salary_payment(
    id: Uuid,
    input: &SalaryPaymentInput,
) -> Result<SalaryPayment, ApiError> {
    put(&format!("/api/v1/payroll/payments/{id}"), input).await
}

pub async fn cancel_salary_payment(id: Uuid, reason: String) -> Result<SalaryPayment, ApiError> {
    post(
        &format!("/api/v1/payroll/payments/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}
