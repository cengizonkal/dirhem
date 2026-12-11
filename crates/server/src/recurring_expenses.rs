//! Tekrarlayan giderler (PLAN.md 6.9; Faz 5 3.2): gider şablonu, dönemi gelen şablonun
//! hatırlatması ve tek adımda masraf fişi.
//!
//! Şablon masraf fişinin alanlarını (kategori, açıklama, tutar, KDV, ödeme şekli) ve takvimini
//! (aylık, üç aylık, yıllık; ayın günü; başlangıç ve isteğe bağlı bitiş) taşır. Dönemi gelen
//! şablon hatırlatmalarda görünür; "Fişi oluştur" o dönemin masraf fişini kesinleştirir (tutar
//! düzeltilebilir). Fiş şablonu ve dönemi taşır; bir dönem için tek geçerli fiş olur (göçteki
//! tekil dizin), iptal edilen fiş dönemi boşaltır.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, Expense, ExpenseInput, Permission, RecurringExpense, RecurringExpenseInput,
    RecurringExpenseLast, RecurringExpenseRun, Reminder, ReminderKind, ReminderRules,
};
use dirhem_domain::format;
use dirhem_domain::reminders::{Cadence, Frequency, Schedule, period_label};
use rust_decimal::{Decimal, RoundingStrategy};
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use crate::cash::{account, currency_of};
use crate::error::{ApiError, ApiJson};
use crate::reminders::{Candidate, days_between};
use crate::{AppState, audit, authz, expenses, input, payments};

/// Bu kadar günden eski dönemler hatırlatılmaz ve "sıradaki dönem" sayılmaz: geçmişe dönük
/// başlatılan şablon yıllarca geriye hatırlatma üretmesin.
pub const LOOKBACK_DAYS: i64 = 365;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/recurring-expenses", get(list))
        .route("/api/v1/recurring-expenses/{id}", get(one).put(save))
        .route("/api/v1/recurring-expenses/{id}/expense", post(run))
}

#[derive(sqlx::FromRow)]
struct TemplateRow {
    id: Uuid,
    category_id: Uuid,
    category_name: String,
    description: String,
    payee_id: Option<Uuid>,
    payee_name: Option<String>,
    money_account_id: Option<Uuid>,
    money_account_name: Option<String>,
    currency: String,
    net_amount: Decimal,
    vat_percent: Decimal,
    vat_amount: Option<Decimal>,
    vat_deductible: bool,
    frequency: String,
    day_of_month: i32,
    starts_on: Date,
    ends_on: Option<Date>,
    is_active: bool,
    notes: Option<String>,
}

macro_rules! template_select {
    () => {
        "SELECT r.id, r.category_id, c.name AS category_name, r.description, r.payee_id,
                p.name AS payee_name, r.money_account_id, m.name AS money_account_name,
                r.currency, r.net_amount, r.vat_percent, r.vat_amount, r.vat_deductible,
                r.frequency, r.day_of_month, r.starts_on, r.ends_on, r.is_active, r.notes
           FROM recurring_expenses r
           JOIN expense_categories c ON c.id = r.category_id
           LEFT JOIN parties p ON p.id = r.payee_id
           LEFT JOIN money_accounts m ON m.id = r.money_account_id"
    };
}

impl TemplateRow {
    fn input(&self) -> Result<RecurringExpenseInput, ApiError> {
        Ok(RecurringExpenseInput {
            category_id: self.category_id,
            description: self.description.clone(),
            payee_id: self.payee_id,
            money_account_id: self.money_account_id,
            currency: currency_of(&self.currency)?,
            net_amount: self.net_amount,
            vat_percent: self.vat_percent.normalize(),
            vat_amount: self.vat_amount,
            vat_deductible: self.vat_deductible,
            frequency: Frequency::from_db(&self.frequency).ok_or_else(|| {
                ApiError::internal(format!("bilinmeyen gider dönemi: {}", self.frequency))
            })?,
            day_of_month: u8::try_from(self.day_of_month)
                .map_err(|_| ApiError::internal("geçersiz ayın günü"))?,
            starts_on: self.starts_on,
            ends_on: self.ends_on,
            is_active: self.is_active,
            notes: self.notes.clone(),
        })
    }
}

fn schedule(input: &RecurringExpenseInput) -> Schedule {
    Schedule {
        frequency: input.frequency,
        day_of_month: input.day_of_month,
        starts_on: input.starts_on,
        ends_on: input.ends_on,
    }
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Şablonun KDV dahil tutarı (fişte düzeltilebilir).
fn gross(input: &RecurringExpenseInput) -> Decimal {
    let vat = input
        .vat_amount
        .unwrap_or_else(|| round2(input.net_amount * input.vat_percent / Decimal::ONE_HUNDRED));
    input.net_amount + vat
}

/// Şablonların fişi açılmış (iptal edilmemiş) dönemleri ve son fişleri.
async fn opened_periods(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, Vec<RecurringExpenseLast>>, ApiError> {
    let rows: Vec<(Uuid, Uuid, Date, Date, Decimal)> = sqlx::query_as(
        "SELECT recurring_expense_id, id, recurring_period, expense_date, gross_amount
           FROM expenses
          WHERE recurring_expense_id = ANY($1) AND status <> 'cancelled'
          ORDER BY recurring_period",
    )
    .bind(ids)
    .fetch_all(connection)
    .await?;
    let mut map: HashMap<Uuid, Vec<RecurringExpenseLast>> = HashMap::new();
    for (template, expense_id, period, expense_date, gross_amount) in rows {
        map.entry(template).or_default().push(RecurringExpenseLast {
            expense_id,
            period,
            expense_date,
            gross_amount,
        });
    }
    Ok(map)
}

/// Atlanan dönemler: dönemin son hatırlatma kaydı "atlandı".
async fn skipped_periods(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashSet<(Uuid, Date)>, ApiError> {
    let rows: Vec<(Uuid, Date, String)> = sqlx::query_as(
        "SELECT DISTINCT ON (source_id, item_date) source_id, item_date, action
           FROM reminder_log
          WHERE kind = $1 AND source_id = ANY($2)
          ORDER BY source_id, item_date, created_at DESC, id DESC",
    )
    .bind(ReminderKind::RecurringExpense.as_str())
    .bind(ids)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .filter(|(_, _, action)| action == "skipped")
        .map(|(id, period, _)| (id, period))
        .collect())
}

fn view(
    row: &TemplateRow,
    today: Date,
    opened: &[RecurringExpenseLast],
    skipped: &HashSet<(Uuid, Date)>,
) -> Result<RecurringExpense, ApiError> {
    let input = row.input()?;
    let from = today - Duration::days(LOOKBACK_DAYS);
    let next = schedule(&input)
        .occurrences(from, today + Duration::days(2 * LOOKBACK_DAYS))
        .into_iter()
        .find(|o| {
            !opened.iter().any(|e| e.period == o.period) && !skipped.contains(&(row.id, o.period))
        });
    Ok(RecurringExpense {
        id: row.id,
        category_name: row.category_name.clone(),
        payee_name: row.payee_name.clone(),
        money_account_name: row.money_account_name.clone(),
        next_period: next.map(|o| o.period),
        next_due: next.map(|o| o.due),
        last_expense: opened.iter().max_by_key(|e| e.period).cloned(),
        input,
    })
}

async fn load(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<RecurringExpense>, ApiError> {
    let row: Option<TemplateRow> = sqlx::query_as(concat!(template_select!(), " WHERE r.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    let Some(row) = row else {
        return Ok(None);
    };
    let today = payments::today(connection).await?;
    let opened = opened_periods(connection, &[id]).await?;
    let skipped = skipped_periods(connection, &[id]).await?;
    view(
        &row,
        today,
        opened.get(&id).map(Vec::as_slice).unwrap_or_default(),
        &skipped,
    )
    .map(Some)
}

async fn list(State(state): State<AppState>) -> Result<Json<Vec<RecurringExpense>>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let rows: Vec<TemplateRow> = sqlx::query_as(concat!(
        template_select!(),
        " ORDER BY r.is_active DESC, r.description COLLATE \"tr-x-icu\", r.id"
    ))
    .fetch_all(&mut *connection)
    .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let today = payments::today(&mut connection).await?;
    let opened = opened_periods(&mut connection, &ids).await?;
    let skipped = skipped_periods(&mut connection, &ids).await?;
    rows.iter()
        .map(|row| {
            view(
                row,
                today,
                opened.get(&row.id).map(Vec::as_slice).unwrap_or_default(),
                &skipped,
            )
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<RecurringExpense>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::recurring_expense)
        .map(Json)
}

/// Şablonu ekler ya da değiştirir (`card.write`). Değişiklik açılmış fişlere dokunmaz.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<RecurringExpenseInput>,
) -> Result<(StatusCode, Json<RecurringExpense>), ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let mut input = input;
    input.description = input.description.trim().to_owned();
    input.notes = input::optional(input.notes.take());
    input.net_amount = input.net_amount.normalize();
    input.vat_percent = input.vat_percent.normalize();
    input.vat_amount = input.vat_amount.map(|v| v.normalize());
    let mut errors = input::Errors::default();
    errors.required("description", &input.description, "Açıklama", 150);
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);
    errors.decimal(
        "net_amount",
        input.net_amount,
        "Tutar",
        2,
        input::amount_limit(),
    );
    if input.net_amount <= Decimal::ZERO && !errors.has("net_amount") {
        errors.add("net_amount", "Tutar sıfırdan büyük olmalı.");
    }
    errors.decimal(
        "vat_percent",
        input.vat_percent,
        "KDV oranı",
        2,
        Decimal::from(101),
    );
    if input.vat_percent > Decimal::ONE_HUNDRED {
        errors.add("vat_percent", "KDV oranı en çok %100 olabilir.");
    }
    if let Some(vat) = input.vat_amount {
        errors.decimal("vat_amount", vat, "KDV", 2, input::amount_limit());
    }
    if !(1..=31).contains(&input.day_of_month) {
        errors.add("day_of_month", "Ayın günü 1 ile 31 arasında olmalı.");
    }
    if input.ends_on.is_some_and(|end| end < input.starts_on) {
        errors.add("ends_on", "Bitiş başlangıçtan önce olamaz.");
    }
    if input.payee_id.is_some() == input.money_account_id.is_some() {
        errors.add(
            "money_account_id",
            "Peşinse ödenecek kasa/banka hesabını, veresiyeyse borçlanılacak tedarikçiyi seçin (yalnızca birini).",
        );
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let active_category: Option<bool> =
        sqlx::query_scalar("SELECT is_active FROM expense_categories WHERE id = $1")
            .bind(input.category_id)
            .fetch_optional(&mut *tx)
            .await?;
    if active_category != Some(true) {
        return Err(ApiError::field(
            "category_id",
            "Etkin bir gider kategorisi seçin.",
        ));
    }
    if let Some(payee) = input.payee_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1 AND is_supplier AND is_active)",
        )
        .bind(payee)
        .fetch_one(&mut *tx)
        .await?;
        if !ok {
            return Err(ApiError::field(
                "payee_id",
                "Veresiye giderde cari etkin bir tedarikçi olmalı.",
            ));
        }
    }
    if let Some(account_id) = input.money_account_id {
        let row = account(&mut tx, account_id)
            .await?
            .filter(|a| a.is_active)
            .ok_or_else(|| {
                ApiError::field("money_account_id", "Etkin bir kasa/banka hesabı seçin.")
            })?;
        if currency_of(&row.currency)? != input.currency {
            return Err(ApiError::field(
                "money_account_id",
                &format!(
                    "{} hesabı {}; giderin para birimiyle aynı hesabı seçin.",
                    row.name, row.currency
                ),
            ));
        }
    }
    let old: Option<TemplateRow> = sqlx::query_as(concat!(
        template_select!(),
        " WHERE r.id = $1 FOR UPDATE OF r"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let old = old.map(|row| row.input()).transpose()?;
    sqlx::query(
        "INSERT INTO recurring_expenses (id, category_id, description, payee_id, money_account_id,
                                        currency, net_amount, vat_percent, vat_amount,
                                        vat_deductible, frequency, day_of_month, starts_on,
                                        ends_on, is_active, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17)
         ON CONFLICT (id) DO UPDATE
            SET category_id = $2, description = $3, payee_id = $4, money_account_id = $5,
                currency = $6, net_amount = $7, vat_percent = $8, vat_amount = $9,
                vat_deductible = $10, frequency = $11, day_of_month = $12, starts_on = $13,
                ends_on = $14, is_active = $15, notes = $16",
    )
    .bind(id)
    .bind(input.category_id)
    .bind(&input.description)
    .bind(input.payee_id)
    .bind(input.money_account_id)
    .bind(input.currency.code())
    .bind(input.net_amount)
    .bind(input.vat_percent)
    .bind(input.vat_amount)
    .bind(input.vat_deductible)
    .bind(input.frequency.as_str())
    .bind(i32::from(input.day_of_month))
    .bind(input.starts_on)
    .bind(input.ends_on)
    .bind(input.is_active)
    .bind(&input.notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "recurring_expense",
            entity_id: Some(id),
            noun: "Tekrarlayan gider",
            label: &input.description,
        },
        old.as_ref(),
        &input,
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::recurring_expense)?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

/// Şablonun bir döneminin masraf fişini açar ve kesinleştirir. Aynı fiş kimliğiyle tekrar gelen
/// istek ikinci fiş açmaz; dönemin başka bir geçerli fişi varsa reddedilir.
async fn run(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<RecurringExpenseRun>,
) -> Result<(StatusCode, Json<Expense>), ApiError> {
    let mut tx = state.db.begin().await?;
    // Aynı dönem için aynı anda iki fiş açılmasın: şablon kilitlenir.
    let found: Option<Uuid> =
        sqlx::query_scalar("SELECT id FROM recurring_expenses WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    if found.is_none() {
        return Err(crate::error::missing::recurring_expense());
    }
    let row: TemplateRow = sqlx::query_as(concat!(template_select!(), " WHERE r.id = $1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    let template = row.input()?;
    if schedule(&template).occurrence(request.period).is_none() {
        return Err(ApiError::field(
            "period",
            "Bu dönem şablonun dönemlerinden biri değil.",
        ));
    }
    let existing: Option<(Uuid, Date, Decimal, String)> = sqlx::query_as(
        "SELECT id, expense_date, gross_amount, currency FROM expenses
          WHERE recurring_expense_id = $1 AND recurring_period = $2 AND status <> 'cancelled'",
    )
    .bind(id)
    .bind(request.period)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((expense_id, date, amount, currency)) = existing
        && expense_id != request.expense_id
    {
        return Err(ApiError::guided(
            format!(
                "{} döneminin masraf fişi zaten açılmış: {} · {} {currency}.",
                period_label(template.frequency, request.period),
                format::date(date),
                format::decimal(amount, 2)
            ),
            [dirhem_api_types::ProblemAction::new(
                "Masraf fişini aç",
                format!("/giderler/{expense_id}"),
            )],
        ));
    }
    let input = ExpenseInput {
        expense_date: request.expense_date,
        category_id: template.category_id,
        description: format!(
            "{} · {}",
            template.description,
            period_label(template.frequency, request.period)
        ),
        document_no: request.document_no,
        payee_id: template.payee_id,
        money_account_id: template.money_account_id,
        currency: template.currency,
        net_amount: request.net_amount,
        vat_percent: request.vat_percent,
        vat_amount: request.vat_amount,
        vat_deductible: template.vat_deductible,
        notes: request.notes,
        employee_id: None,
    };
    let (created, expense) = expenses::create(
        &state.db,
        &mut tx,
        &user,
        request.expense_id,
        input,
        Some(expenses::Recurring {
            template_id: id,
            period: request.period,
        }),
    )
    .await?;
    tx.commit().await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(expense)))
}

/// Hatırlatma kaynağı: etkin şablonların fişi açılmamış dönemleri. Dönem, giderin gününden
/// `recurring_days_before` gün önce görünür ve fişi açılana ya da atlanana kadar kalır.
pub async fn reminders(
    connection: &mut PgConnection,
    date: Date,
    rules: &ReminderRules,
) -> Result<Vec<Candidate>, ApiError> {
    let rows: Vec<TemplateRow> = sqlx::query_as(concat!(template_select!(), " WHERE r.is_active"))
        .fetch_all(&mut *connection)
        .await?;
    let ids: Vec<Uuid> = rows.iter().map(|r| r.id).collect();
    let opened = opened_periods(connection, &ids).await?;
    let before = Duration::days(i64::from(rules.recurring_days_before));
    let mut found = Vec::new();
    for row in &rows {
        let input = row.input()?;
        let done = opened.get(&row.id).map(Vec::as_slice).unwrap_or_default();
        for occurrence in
            schedule(&input).occurrences(date - Duration::days(LOOKBACK_DAYS), date + before)
        {
            if done.iter().any(|e| e.period == occurrence.period) {
                continue;
            }
            found.push(Candidate {
                cadence: Cadence::Once {
                    from: occurrence.due - before,
                },
                reminder: Reminder {
                    kind: ReminderKind::RecurringExpense,
                    source_id: row.id,
                    item_date: occurrence.period,
                    due_date: occurrence.due,
                    days_left: days_between(date, occurrence.due),
                    title: format!(
                        "{} · {}",
                        input.description,
                        period_label(input.frequency, occurrence.period)
                    ),
                    document_kind: None,
                    document_no: None,
                    document_date: None,
                    party_id: input.payee_id,
                    party_name: row.payee_name.clone(),
                    phone: None,
                    currency: input.currency,
                    amount: gross(&input),
                    period: Some(occurrence.period),
                    last: None,
                },
            });
        }
    }
    Ok(found)
}
