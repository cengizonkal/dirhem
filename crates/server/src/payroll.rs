//! Personel kartı, aylık maaş tahakkuku, maaş ödemesi ve personel ekstresi (PLAN.md 6.8;
//! Faz 2 3.9). Bordro hesabı müşavirde kalır: tahakkuk net maaş + elle girilen ekler.
//!
//! Hepsi `payroll.manage` izni ister: maaşlar Çalışan rolünden ayrıdır. Tahakkuk gider (770; yıl
//! sonunda 632'ye yansıtılır) borç / personel 335 alacak; ödeme 335 borç / kasa-banka alacak. Ödeme `payments` tablosuna
//! (yön `out`, cari = personel) `MO-` numarasıyla yazılır; avans verilmez (PLAN.md 1).

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelDocument, CurrentUser, Employee, EmployeeInput, EmployeeStatement, EmployeeStatementLine,
    PayrollAccrual, PayrollAccrualInput, Permission, SalaryPayment, SalaryPaymentInput,
};
use dirhem_domain::posting::{
    AccountRef, Direction, PartyPayment, PayrollAccrual as AccrualPosting, Post, RuleKey,
};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::cash::{
    account, cancel_reason, check_period, currency_of, date_param, internal, money, status_of,
};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, rates};

const ACCRUAL: &str = "payroll_accrual";
/// Maaş ödemesi `payments` tablosundadır ama yevmiyesi ve geçmişi ayrı türle yazılır: hesap
/// dökümünde ve değişiklik geçmişinde cari ödemesinden ayrılır, personel sayfasına bağlanır.
const PAYMENT: &str = "salary_payment";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/employees", get(list_employees))
        .route(
            "/api/v1/employees/{id}",
            get(one_employee).put(save_employee),
        )
        .route("/api/v1/employees/{id}/statement", get(statement))
        .route("/api/v1/payroll/accruals", get(list_accruals))
        .route(
            "/api/v1/payroll/accruals/{id}",
            get(one_accrual).put(save_accrual),
        )
        .route("/api/v1/payroll/accruals/{id}/cancel", post(cancel_accrual))
        .route("/api/v1/payroll/payments", get(list_payments))
        .route(
            "/api/v1/payroll/payments/{id}",
            get(one_payment).put(save_payment),
        )
        .route("/api/v1/payroll/payments/{id}/cancel", post(cancel_payment))
}

/// 335 Personele Borçlar hesabı (`payroll.payable`).
async fn payable_account(connection: &mut PgConnection) -> Result<Uuid, ApiError> {
    sqlx::query_scalar("SELECT account_id FROM posting_rules WHERE rule_key = $1")
        .bind(RuleKey::PayrollPayable.as_str())
        .fetch_optional(connection)
        .await?
        .ok_or_else(|| ApiError::Conflict("\"payroll.payable\" hesabı tanımlı değil.".to_owned()))
}

/// Personelin 335'teki bakiyesi (artı: personele borç), TL; verilen güne kadar.
async fn employee_balance(
    connection: &mut PgConnection,
    employee: Uuid,
    until: Option<Date>,
) -> Result<Decimal, ApiError> {
    let account = payable_account(connection).await?;
    Ok(sqlx::query_scalar(
        "SELECT coalesce(sum(l.credit_try - l.debit_try), 0)
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE l.account_id = $1 AND l.party_id = $2
            AND ($3::date IS NULL OR e.entry_date <= $3)",
    )
    .bind(account)
    .bind(employee)
    .bind(until)
    .fetch_one(connection)
    .await?)
}

// ---------------------------------------------------------------------------
// Personel kartı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct EmployeeRow {
    id: Uuid,
    name: String,
    phone: Option<String>,
    iban: Option<String>,
    is_active: bool,
    national_id: Option<String>,
    job_title: Option<String>,
    hired_on: Option<Date>,
    net_salary: Decimal,
}

macro_rules! employee_select {
    () => {
        "SELECT p.id, p.name, p.phone, p.iban, p.is_active, d.national_id, d.job_title,
                d.hired_on, d.net_salary
           FROM parties p JOIN employee_details d ON d.party_id = p.id
          WHERE p.is_employee"
    };
}

async fn employee_view(
    connection: &mut PgConnection,
    row: EmployeeRow,
) -> Result<Employee, ApiError> {
    let balance_try = employee_balance(connection, row.id, None).await?;
    Ok(Employee {
        id: row.id,
        input: EmployeeInput {
            name: row.name,
            national_id: row.national_id,
            phone: row.phone,
            hired_on: row.hired_on,
            job_title: row.job_title,
            net_salary: row.net_salary,
            iban: row.iban,
            is_active: row.is_active,
        },
        balance_try,
    })
}

async fn load_employee(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<Employee>, ApiError> {
    let row: Option<EmployeeRow> = sqlx::query_as(concat!(employee_select!(), " AND p.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    match row {
        Some(row) => Ok(Some(employee_view(connection, row).await?)),
        None => Ok(None),
    }
}

async fn list_employees(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<Employee>>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut connection = state.db.acquire().await?;
    let rows: Vec<EmployeeRow> = sqlx::query_as(concat!(
        employee_select!(),
        " ORDER BY p.is_active DESC, p.name COLLATE \"tr-x-icu\""
    ))
    .fetch_all(&mut *connection)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in rows {
        out.push(employee_view(&mut connection, row).await?);
    }
    Ok(Json(out))
}

async fn one_employee(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Employee>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut connection = state.db.acquire().await?;
    load_employee(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::employee)
        .map(Json)
}

async fn save_employee(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<EmployeeInput>,
) -> Result<(StatusCode, Json<Employee>), ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut input = input;
    input.name = input.name.trim().to_owned();
    input.national_id = input::optional(input.national_id.take());
    input.phone = input::optional(input.phone.take());
    input.job_title = input::optional(input.job_title.take());
    input.iban = input::compact_upper(input.iban.take());
    input.net_salary = input.net_salary.normalize();
    let mut errors = input::Errors::default();
    errors.required("name", &input.name, "Ad soyad", 200);
    errors.max_len_opt(
        "national_id",
        input.national_id.as_ref(),
        "Kimlik numarası",
        20,
    );
    errors.max_len_opt("phone", input.phone.as_ref(), "Telefon", 50);
    errors.max_len_opt("job_title", input.job_title.as_ref(), "Görev", 100);
    errors.decimal(
        "net_salary",
        input.net_salary,
        "Net maaş",
        2,
        input::amount_limit(),
    );
    if let Some(iban) = &input.iban
        && !input::is_valid_iban(iban)
    {
        errors.add("iban", "IBAN geçersiz; harfleri ve rakamları kontrol edin.");
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let old = load_employee(&mut tx, id).await?;
    let party_exists: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1)")
            .bind(id)
            .fetch_one(&mut *tx)
            .await?;
    if party_exists {
        // Aynı kişi müşteri ya da tedarikçi olarak da kayıtlıysa o rolleri korunur.
        sqlx::query(
            "UPDATE parties SET name = $2, phone = $3, iban = $4, is_active = $5, is_employee = true
              WHERE id = $1",
        )
        .bind(id)
        .bind(&input.name)
        .bind(&input.phone)
        .bind(&input.iban)
        .bind(input.is_active)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "INSERT INTO parties (id, name, is_employee, phone, iban, default_currency, is_active,
                                  created_by)
             VALUES ($1, $2, true, $3, $4, 'TRY', $5, $6)",
        )
        .bind(id)
        .bind(&input.name)
        .bind(&input.phone)
        .bind(&input.iban)
        .bind(input.is_active)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }
    sqlx::query(
        "INSERT INTO employee_details (party_id, national_id, job_title, hired_on, net_salary)
         VALUES ($1, $2, $3, $4, $5)
         ON CONFLICT (party_id) DO UPDATE
            SET national_id = $2, job_title = $3, hired_on = $4, net_salary = $5",
    )
    .bind(id)
    .bind(&input.national_id)
    .bind(&input.job_title)
    .bind(input.hired_on)
    .bind(input.net_salary)
    .execute(&mut *tx)
    .await?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "employee",
            entity_id: Some(id),
            noun: "Personel",
            label: &input.name,
        },
        old.as_ref().map(|o| &o.input),
        &input,
    )
    .await?;
    let saved = load_employee(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::employee)?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

#[derive(Deserialize)]
struct RangeQuery {
    from: Option<String>,
    to: Option<String>,
}

/// Personel ekstresi: 335'teki tahakkuklar ve ödemeler, devir bakiyeli.
async fn statement(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<EmployeeStatement>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let mut connection = state.db.acquire().await?;
    let employee = load_employee(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::employee)?;
    let opening = match from.and_then(|d| d.previous_day()) {
        Some(day) => employee_balance(&mut connection, id, Some(day)).await?,
        None => Decimal::ZERO,
    };
    let account = payable_account(&mut connection).await?;
    let rows: Vec<(Date, String, String, Uuid, Decimal, Decimal)> = sqlx::query_as(
        "SELECT e.entry_date, e.description, e.source_type, e.source_id, l.credit_try, l.debit_try
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE l.account_id = $1 AND l.party_id = $2
            AND ($3::date IS NULL OR e.entry_date >= $3)
            AND ($4::date IS NULL OR e.entry_date <= $4)
          ORDER BY e.entry_date, e.fiscal_year, e.entry_no, l.line_no",
    )
    .bind(account)
    .bind(id)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *connection)
    .await?;
    let mut balance = opening;
    let lines = rows
        .into_iter()
        .map(
            |(date, description, source_type, source_id, accrued, paid)| {
                balance += accrued - paid;
                EmployeeStatementLine {
                    date,
                    description,
                    source_type,
                    source_id,
                    accrued,
                    paid,
                    balance,
                }
            },
        )
        .collect();
    Ok(Json(EmployeeStatement {
        employee_id: id,
        employee_name: employee.input.name,
        opening,
        lines,
        closing: balance,
    }))
}

// ---------------------------------------------------------------------------
// Maaş tahakkuku
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct AccrualRow {
    id: Uuid,
    status: String,
    employee_id: Uuid,
    employee_name: String,
    period: Date,
    net_salary: Decimal,
    extras: Decimal,
    currency: String,
    notes: Option<String>,
    cancel_reason: Option<String>,
    before_opening: bool,
}

macro_rules! accrual_select {
    () => {
        "SELECT a.id, a.status, a.employee_id, p.name AS employee_name, a.period, a.net_salary,
                a.extras, a.currency, a.notes, a.cancel_reason, a.before_opening
           FROM payroll_accruals a JOIN parties p ON p.id = a.employee_id"
    };
}

fn accrual_view(row: AccrualRow) -> Result<PayrollAccrual, ApiError> {
    Ok(PayrollAccrual {
        id: row.id,
        status: status_of(&row.status)?,
        employee_id: row.employee_id,
        employee_name: row.employee_name,
        period: row.period,
        net_salary: row.net_salary,
        extras: row.extras,
        currency: currency_of(&row.currency)?,
        notes: row.notes,
        cancel_reason: row.cancel_reason,
        before_opening: row.before_opening,
    })
}

async fn load_accrual(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<PayrollAccrual>, ApiError> {
    let row: Option<AccrualRow> = sqlx::query_as(concat!(accrual_select!(), " WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(accrual_view).transpose()
}

/// Ayın son günü: tahakkukun yevmiye tarihi.
pub(crate) fn month_end(period: Date) -> Date {
    let next = if period.month() == time::Month::December {
        Date::from_calendar_date(period.year() + 1, time::Month::January, 1)
    } else {
        Date::from_calendar_date(period.year(), period.month().next(), 1)
    };
    next.map(|d| d - Duration::days(1)).unwrap_or(period)
}

pub(crate) fn month_label(period: Date) -> String {
    const MONTHS: [&str; 12] = [
        "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
        "Kasım", "Aralık",
    ];
    format!(
        "{} {}",
        MONTHS[u8::from(period.month()) as usize - 1],
        period.year()
    )
}

#[derive(Deserialize)]
struct AccrualQuery {
    employee_id: Option<Uuid>,
    period: Option<String>,
}

async fn list_accruals(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<AccrualQuery>,
) -> Result<Json<Vec<PayrollAccrual>>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut errors = input::Errors::default();
    let period = date_param(&mut errors, "period", query.period.as_deref());
    errors.finish()?;
    let rows: Vec<AccrualRow> = sqlx::query_as(concat!(
        accrual_select!(),
        " WHERE ($1::uuid IS NULL OR a.employee_id = $1) AND ($2::date IS NULL OR a.period = $2)
          ORDER BY a.period DESC, p.name COLLATE \"tr-x-icu\" LIMIT 500"
    ))
    .bind(query.employee_id)
    .bind(period)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(accrual_view)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one_accrual(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<PayrollAccrual>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut connection = state.db.acquire().await?;
    load_accrual(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::payroll_accrual)
        .map(Json)
}

async fn save_accrual(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<PayrollAccrualInput>,
) -> Result<(StatusCode, Json<PayrollAccrual>), ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let notes = input::optional(input.notes.clone());
    let extras = input.extras.normalize();
    let mut errors = input::Errors::default();
    if input.period.day() != 1 {
        errors.add("period", "Dönem ayın ilk günü olmalı (ör. 2026-11-01).");
    }
    errors.decimal("extras", extras, "Ekler", 2, input::amount_limit());
    if let Some(net) = input.net_salary {
        errors.decimal(
            "net_salary",
            net.normalize(),
            "Net maaş",
            2,
            input::amount_limit(),
        );
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    if let Some(existing) = load_accrual(&mut tx, id).await? {
        return Ok((StatusCode::OK, Json(existing)));
    }
    let employee = load_employee(&mut tx, input.employee_id)
        .await?
        .filter(|e| e.input.is_active)
        .ok_or_else(|| ApiError::field("employee_id", "Etkin bir personel seçin."))?;
    let net = input
        .net_salary
        .map(|n| n.normalize())
        .unwrap_or(employee.input.net_salary);
    let total = net + extras;
    if total <= Decimal::ZERO {
        return Err(ApiError::field(
            "net_salary",
            "Maaş tutarı sıfırdan büyük olmalı.",
        ));
    }
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM payroll_accruals
                         WHERE employee_id = $1 AND period = $2 AND status = 'posted')",
    )
    .bind(input.employee_id)
    .bind(input.period)
    .fetch_one(&mut *tx)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "{} için {} maaşı zaten yazılmış; düzeltmek için önce iptal edin.",
            employee.input.name,
            month_label(input.period)
        )));
    }
    let date = month_end(input.period);
    check_period(&state.db, date).await?;
    let (doc_rates, _, _) = rates::document_rates(&state.db, date, Currency::Try).await?;
    let entry = AccrualPosting {
        employee_id: input.employee_id,
        expense_account: AccountRef::Rule(RuleKey::PayrollExpense),
        rates: doc_rates,
        amount: money(total, Currency::Try)?,
    }
    .post()
    .map_err(internal)?;
    sqlx::query(
        "INSERT INTO payroll_accruals (id, employee_id, period, net_salary, extras, currency, notes,
                                       created_by)
         VALUES ($1, $2, $3, $4, $5, 'TRY', $6, $7)",
    )
    .bind(id)
    .bind(input.employee_id)
    .bind(input.period)
    .bind(net)
    .bind(extras)
    .bind(&notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let description = format!(
        "{} maaşı · {} · {} TL",
        month_label(input.period),
        employee.input.name,
        format::decimal(total, 2)
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date,
            description: &description,
            source_type: ACCRUAL,
            source_id: id,
        },
        &entry,
    )
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "post",
            entity_type: ACCRUAL,
            entity_id: Some(id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load_accrual(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payroll_accrual)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn cancel_accrual(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<PayrollAccrual>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM payroll_accruals WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let accrual = load_accrual(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payroll_accrual)?;
    if status == "cancelled" {
        return Ok(Json(accrual));
    }
    check_period(&state.db, month_end(accrual.period)).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        ACCRUAL,
        id,
        &format!(
            "İptal: {} maaşı · {} · {reason}",
            month_label(accrual.period),
            accrual.employee_name
        ),
    )
    .await?;
    sqlx::query(
        "UPDATE payroll_accruals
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
            entity_type: ACCRUAL,
            entity_id: Some(id),
            summary: format!(
                "Yazılan maaş iptal edildi: {} · {} · neden: {reason}",
                month_label(accrual.period),
                accrual.employee_name
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_accrual(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::payroll_accrual)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}

// ---------------------------------------------------------------------------
// Maaş ödemesi
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct PaymentRow {
    id: Uuid,
    status: String,
    payment_no: String,
    party_id: Uuid,
    employee_name: String,
    payment_date: Date,
    money_account_id: Uuid,
    money_account_name: String,
    currency: String,
    amount: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
}

macro_rules! payment_select {
    () => {
        "SELECT y.id, y.status, y.payment_no, y.party_id, p.name AS employee_name, y.payment_date,
                y.money_account_id, m.name AS money_account_name, y.currency, y.amount, y.notes,
                y.cancel_reason
           FROM payments y
           JOIN parties p ON p.id = y.party_id
           JOIN money_accounts m ON m.id = y.money_account_id
          WHERE p.is_employee AND y.direction = 'out' AND y.payment_no LIKE 'MO-%'"
    };
}

fn payment_view(row: PaymentRow) -> Result<SalaryPayment, ApiError> {
    Ok(SalaryPayment {
        id: row.id,
        status: status_of(&row.status)?,
        payment_no: row.payment_no,
        input: SalaryPaymentInput {
            employee_id: row.party_id,
            payment_date: row.payment_date,
            money_account_id: row.money_account_id,
            amount: row.amount,
            notes: row.notes,
        },
        employee_name: row.employee_name,
        money_account_name: row.money_account_name,
        currency: currency_of(&row.currency)?,
        cancel_reason: row.cancel_reason,
    })
}

async fn load_payment(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<SalaryPayment>, ApiError> {
    let row: Option<PaymentRow> = sqlx::query_as(concat!(payment_select!(), " AND y.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(payment_view).transpose()
}

#[derive(Deserialize)]
struct PaymentQuery {
    employee_id: Option<Uuid>,
}

async fn list_payments(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<PaymentQuery>,
) -> Result<Json<Vec<SalaryPayment>>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let rows: Vec<PaymentRow> = sqlx::query_as(concat!(
        payment_select!(),
        " AND ($1::uuid IS NULL OR y.party_id = $1)
          ORDER BY y.payment_date DESC, y.payment_no DESC LIMIT 500"
    ))
    .bind(query.employee_id)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(payment_view)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<SalaryPayment>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let mut connection = state.db.acquire().await?;
    load_payment(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::salary_payment)
        .map(Json)
}

#[derive(Serialize)]
struct AuditedPayment<'a> {
    employee: &'a str,
    amount: Decimal,
    account: &'a str,
}

async fn save_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<SalaryPaymentInput>,
) -> Result<(StatusCode, Json<SalaryPayment>), ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let notes = input::optional(input.notes.clone());
    let amount = input.amount.normalize();
    let mut errors = input::Errors::default();
    errors.decimal("amount", amount, "Tutar", 2, input::amount_limit());
    if amount <= Decimal::ZERO && !errors.has("amount") {
        errors.add("amount", "Tutar sıfırdan büyük olmalı.");
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let exists: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM payments WHERE id = $1)")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if exists {
        // Aynı isteğin tekrarı; başka türden bir ödemenin kimliğiyse çakışma.
        return match load_payment(&mut tx, id).await? {
            Some(existing) => Ok((StatusCode::OK, Json(existing))),
            None => Err(ApiError::Conflict(
                "Bu kimlik başka bir ödemede.".to_owned(),
            )),
        };
    }
    let employee = load_employee(&mut tx, input.employee_id)
        .await?
        .ok_or_else(|| ApiError::field("employee_id", "Personel bulunamadı."))?;
    let money_account = account(&mut tx, input.money_account_id)
        .await?
        .filter(|a| a.is_active)
        .ok_or_else(|| ApiError::field("money_account_id", "Etkin bir kasa/banka hesabı seçin."))?;
    if currency_of(&money_account.currency)? != Currency::Try {
        return Err(ApiError::field(
            "money_account_id",
            "Maaş TL ödenir; TL kasa ya da banka hesabı seçin.",
        ));
    }
    check_period(&state.db, input.payment_date).await?;
    // Avans verilmez: ödeme, personele borçlu olunan tutarı aşamaz.
    sqlx::query("SELECT id FROM parties WHERE id = $1 FOR UPDATE")
        .bind(input.employee_id)
        .execute(&mut *tx)
        .await?;
    let owed = employee_balance(&mut tx, input.employee_id, None).await?;
    if amount > owed {
        return Err(ApiError::field(
            "amount",
            &format!(
                "{} personeline ödenecek {} TL var; fazlası ödenmez (maaş avansı yok).",
                employee.input.name,
                format::decimal(owed.max(Decimal::ZERO), 2)
            ),
        ));
    }
    let (doc_rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, input.payment_date, Currency::Try).await?;
    let entry = PartyPayment {
        direction: Direction::Out,
        party_id: input.employee_id,
        party_account: RuleKey::PayrollPayable,
        money_account_id: money_account.id,
        amount: money(amount, Currency::Try)?,
        rates: doc_rates,
        settlements: Vec::new(),
        conversion: None,
    }
    .post()
    .map_err(internal)?;
    let paid = doc_rates
        .amounts(money(amount, Currency::Try)?)
        .map_err(internal)?;
    let year = input.payment_date.year();
    let (prefix, number) = ledger::next_number(&mut tx, "salary_payment", year, "MO").await?;
    let payment_no = format!("{prefix}-{year}-{number:04}");
    sqlx::query(
        "INSERT INTO payments (id, status, payment_no, direction, party_id, payment_date, method,
                               money_account_id, currency, amount, rate_try, eur_rate_try,
                               amount_try, amount_eur, notes, created_by, posted_at, posted_by)
         VALUES ($1, 'posted', $2, 'out', $3, $4, $5, $6, 'TRY', $7, $8, $9, $10, $11, $12, $13,
                 now(), $13)",
    )
    .bind(id)
    .bind(&payment_no)
    .bind(input.employee_id)
    .bind(input.payment_date)
    .bind(if money_account.kind == "cash" {
        "cash"
    } else {
        "transfer"
    })
    .bind(money_account.id)
    .bind(amount)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(paid.try_amount.amount())
    .bind(paid.eur_amount.amount())
    .bind(&notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let description = format!(
        "Maaş ödemesi {payment_no} · {} · {} TL",
        employee.input.name,
        format::decimal(amount, 2)
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: input.payment_date,
            description: &description,
            source_type: PAYMENT,
            source_id: id,
        },
        &entry,
    )
    .await?;
    audit::record_save::<AuditedPayment>(
        &mut tx,
        &user,
        audit::Card {
            entity_type: PAYMENT,
            entity_id: Some(id),
            noun: "Maaş ödemesi",
            label: &format!("{payment_no} · {}", employee.input.name),
        },
        None,
        &AuditedPayment {
            employee: &employee.input.name,
            amount,
            account: &money_account.name,
        },
    )
    .await?;
    let saved = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::salary_payment)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn cancel_payment(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<SalaryPayment>, ApiError> {
    authz::require(&user, Permission::PayrollManage)?;
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let payment = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::salary_payment)?;
    let status: String = sqlx::query_scalar("SELECT status FROM payments WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    if status == "cancelled" {
        return Ok(Json(payment));
    }
    check_period(&state.db, payment.input.payment_date).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        PAYMENT,
        id,
        &format!("İptal: maaş ödemesi {} · {reason}", payment.payment_no),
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
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "cancel",
            entity_type: PAYMENT,
            entity_id: Some(id),
            summary: format!(
                "Maaş ödemesi iptal edildi: {} · {} · neden: {reason}",
                payment.payment_no, payment.employee_name
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_payment(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::salary_payment)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
