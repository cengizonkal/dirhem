//! Gider kategorileri ve masraf fişi (PLAN.md 6.9; Faz 2 3.9).
//!
//! Masraf fişi kaydedilince kesinleşir: gider hesabı (kategoriden) borç, 191 KDV borç, kasa/banka
//! (peşin) ya da tedarikçi 320 (veresiye) alacak. Belgenin fotoğrafı ya da PDF'i `attachments`
//! tablosuna `entity_type = 'expense'` ve masrafın kimliğiyle bağlanır.
//!
//! Kesinleşmiş fiş değişmez. Yanlış alan (tarih, tutar, kategori …) düzeltmeyle giderilir:
//! `PUT /api/v1/expenses/{yeni}?replaces={eski}` eski fişi iptal eder ve yerine yenisini keser;
//! ikisi tek işlemdedir.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    AccountOption, CancelDocument, CurrentUser, Expense, ExpenseCategory, ExpenseCategoryInput,
    ExpenseInput, Permission,
};
use dirhem_domain::format;
use dirhem_domain::posting::{AccountRef, Expense as ExpensePosting, PaidWith, Post};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::cash::{
    account, cancel_reason, check_period, currency_of, date_param, internal, money, status_of,
};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, rates};

const DOC: &str = "expense";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/expense-categories", get(categories))
        .route("/api/v1/expense-categories/{id}", put(save_category))
        .route("/api/v1/expense-accounts", get(expense_accounts))
        .route("/api/v1/expenses", get(list))
        .route("/api/v1/expenses/{id}", get(one).put(save))
        .route("/api/v1/expenses/{id}/cancel", post(cancel))
}

// ---------------------------------------------------------------------------
// Kategoriler
// ---------------------------------------------------------------------------

async fn categories(State(state): State<AppState>) -> Result<Json<Vec<ExpenseCategory>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        Uuid,
        bool,
        bool,
        Option<Decimal>,
        String,
        String,
    )> = sqlx::query_as(
        "SELECT c.id, c.name, c.account_id, c.is_active, c.personnel_cost, c.vat_percent, a.code,
                a.name
           FROM expense_categories c JOIN accounts a ON a.id = c.account_id
          ORDER BY c.is_active DESC, c.name COLLATE \"tr-x-icu\"",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(
                    id,
                    name,
                    account_id,
                    is_active,
                    personnel_cost,
                    vat_percent,
                    code,
                    account_name,
                )| {
                    ExpenseCategory {
                        id,
                        input: ExpenseCategoryInput {
                            name,
                            account_id,
                            is_active,
                            personnel_cost,
                            vat_percent: vat_percent.map(|p| p.normalize()),
                        },
                        account_code: code,
                        account_name,
                    }
                },
            )
            .collect(),
    ))
}

/// Gider kategorisine bağlanabilecek hesaplar: kayıt atılabilen gider hesapları ve maddi
/// duran varlık hesapları (25x; "Demirbaş alımı" kategorisi 255'e yazar, gider değildir).
/// Yansıtma hesapları (761, 771, 781) yalnızca yıl sonu aktarımında kullanılır, listede yoktur.
async fn expense_accounts(
    State(state): State<AppState>,
) -> Result<Json<Vec<AccountOption>>, ApiError> {
    let rows: Vec<(Uuid, String, String)> = sqlx::query_as(
        "SELECT id, code, name FROM accounts
          WHERE (kind = 'expense' OR (kind = 'asset' AND code LIKE '25%'))
            AND id NOT IN (SELECT reflection_account_id FROM cost_transfers)
            AND is_postable AND is_active ORDER BY code",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(id, code, name)| AccountOption { id, code, name })
            .collect(),
    ))
}

async fn save_category(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<ExpenseCategoryInput>,
) -> Result<(StatusCode, Json<ExpenseCategory>), ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let name = input.name.trim().to_owned();
    let vat_percent = input.vat_percent.map(|p| p.normalize());
    let mut errors = input::Errors::default();
    errors.required("name", &name, "Kategori adı", 100);
    if let Some(percent) = vat_percent {
        errors.decimal("vat_percent", percent, "KDV oranı", 2, Decimal::from(101));
        if percent > Decimal::from(100) {
            errors.add("vat_percent", "KDV oranı en çok %100 olabilir.");
        }
    }
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    let valid: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM accounts WHERE id = $1 AND is_postable
                          AND (kind = 'expense' OR (kind = 'asset' AND code LIKE '25%'))
                          AND id NOT IN (SELECT reflection_account_id FROM cost_transfers))",
    )
    .bind(input.account_id)
    .fetch_one(&mut *tx)
    .await?;
    if !valid {
        return Err(ApiError::field(
            "account_id",
            "Kayıt atılabilen bir gider ya da duran varlık hesabı seçin.",
        ));
    }
    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM expense_categories WHERE lower(name) = lower($2) AND id <> $1)",
    )
    .bind(id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "\"{name}\" adında bir gider kategorisi var."
        )));
    }
    let old: Option<(String, Uuid, bool, bool, Option<Decimal>)> = sqlx::query_as(
        "SELECT name, account_id, is_active, personnel_cost, vat_percent FROM expense_categories
          WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO expense_categories (id, name, account_id, is_active, personnel_cost,
                                         vat_percent)
         VALUES ($1, $2, $3, $4, $5, $6)
         ON CONFLICT (id) DO UPDATE
            SET name = $2, account_id = $3, is_active = $4, personnel_cost = $5,
                vat_percent = $6",
    )
    .bind(id)
    .bind(&name)
    .bind(input.account_id)
    .bind(input.is_active)
    .bind(input.personnel_cost)
    .bind(vat_percent)
    .execute(&mut *tx)
    .await?;
    let new = ExpenseCategoryInput {
        name: name.clone(),
        vat_percent,
        ..input
    };
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "expense_category",
            entity_id: Some(id),
            noun: "Gider kategorisi",
            label: &name,
        },
        old.as_ref()
            .map(
                |(name, account_id, is_active, personnel_cost, vat_percent)| ExpenseCategoryInput {
                    name: name.clone(),
                    account_id: *account_id,
                    is_active: *is_active,
                    personnel_cost: *personnel_cost,
                    vat_percent: vat_percent.map(|p| p.normalize()),
                },
            )
            .as_ref(),
        &new,
    )
    .await?;
    let (code, account_name): (String, String) =
        sqlx::query_as("SELECT code, name FROM accounts WHERE id = $1")
            .bind(new.account_id)
            .fetch_one(&mut *tx)
            .await?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(ExpenseCategory {
            id,
            input: new,
            account_code: code,
            account_name,
        }),
    ))
}

// ---------------------------------------------------------------------------
// Masraf fişi
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ExpenseRow {
    id: Uuid,
    status: String,
    expense_date: Date,
    category_id: Uuid,
    category_name: String,
    description: String,
    document_no: Option<String>,
    payee_id: Option<Uuid>,
    payee_name: Option<String>,
    money_account_id: Option<Uuid>,
    money_account_name: Option<String>,
    employee_id: Option<Uuid>,
    employee_name: Option<String>,
    currency: String,
    net_amount: Decimal,
    vat_percent: Decimal,
    vat_amount: Decimal,
    vat_deductible: bool,
    gross_amount: Decimal,
    gross_try: Decimal,
    gross_eur: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
    attachment_count: i64,
    before_opening: bool,
}

macro_rules! expense_select {
    () => {
        "SELECT e.id, e.status, e.expense_date, e.category_id, c.name AS category_name,
                e.description, e.document_no, e.payee_id, p.name AS payee_name, e.money_account_id,
                m.name AS money_account_name, e.employee_id, w.name AS employee_name,
                e.currency, e.net_amount, e.vat_percent, e.vat_amount,
                e.vat_deductible, e.gross_amount, e.gross_try, e.gross_eur, e.notes, e.cancel_reason,
                e.before_opening,
                (SELECT count(*) FROM attachments a
                  WHERE a.entity_type = 'expense' AND a.entity_id = e.id) AS attachment_count
           FROM expenses e
           JOIN expense_categories c ON c.id = e.category_id
           LEFT JOIN parties p ON p.id = e.payee_id
           LEFT JOIN money_accounts m ON m.id = e.money_account_id
           LEFT JOIN parties w ON w.id = e.employee_id"
    };
}

fn view(row: ExpenseRow) -> Result<Expense, ApiError> {
    Ok(Expense {
        id: row.id,
        status: status_of(&row.status)?,
        input: ExpenseInput {
            expense_date: row.expense_date,
            category_id: row.category_id,
            description: row.description,
            document_no: row.document_no,
            payee_id: row.payee_id,
            money_account_id: row.money_account_id,
            currency: currency_of(&row.currency)?,
            net_amount: row.net_amount,
            vat_percent: row.vat_percent.normalize(),
            vat_amount: Some(row.vat_amount),
            vat_deductible: row.vat_deductible,
            notes: row.notes,
            employee_id: row.employee_id,
        },
        category_name: row.category_name,
        payee_name: row.payee_name,
        money_account_name: row.money_account_name,
        employee_name: row.employee_name,
        gross_amount: row.gross_amount,
        gross_try: row.gross_try,
        gross_eur: row.gross_eur,
        cancel_reason: row.cancel_reason,
        attachment_count: u32::try_from(row.attachment_count).unwrap_or(u32::MAX),
        before_opening: row.before_opening,
    })
}

async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<Expense>, ApiError> {
    let row: Option<ExpenseRow> = sqlx::query_as(concat!(expense_select!(), " WHERE e.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(view).transpose()
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Expense>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::expense)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    from: Option<String>,
    to: Option<String>,
    category_id: Option<Uuid>,
    /// Yalnız personel maliyetine sayılan kategorilerin (primler) fişleri.
    personnel_cost: Option<bool>,
    /// Yalnız bu personele bağlı fişler (personelin sayfasındaki "Primler").
    employee_id: Option<Uuid>,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Expense>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let rows: Vec<ExpenseRow> = sqlx::query_as(concat!(
        expense_select!(),
        " WHERE ($1::date IS NULL OR e.expense_date >= $1)
            AND ($2::date IS NULL OR e.expense_date <= $2)
            AND ($3::uuid IS NULL OR e.category_id = $3)
            AND ($4::bool IS NULL OR c.personnel_cost = $4)
            AND ($5::uuid IS NULL OR e.employee_id = $5)
          ORDER BY e.expense_date DESC, e.created_at DESC LIMIT 500"
    ))
    .bind(from)
    .bind(to)
    .bind(query.category_id)
    .bind(query.personnel_cost)
    .bind(query.employee_id)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(view)
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct SaveQuery {
    /// Düzeltme: bu fiş iptal edilir, yerine gövdedeki fiş kesilir.
    replaces: Option<Uuid>,
}

/// Masraf fişini kaydeder ve kesinleştirir. Aynı kimlikle tekrar gelen istek ikinci fiş açmaz.
/// `?replaces=` ile kesinleşmiş bir fişin düzeltilmişi kesilir ([`correct`]).
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    Query(query): Query<SaveQuery>,
    ApiJson(input): ApiJson<ExpenseInput>,
) -> Result<(StatusCode, Json<Expense>), ApiError> {
    let mut tx = state.db.begin().await?;
    let (created, saved) = match query.replaces {
        Some(old) => correct(&state.db, &mut tx, &user, old, id, input).await?,
        None => create(&state.db, &mut tx, &user, id, input, None).await?,
    };
    tx.commit().await?;
    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

/// Tekrarlayan gider şablonundan açılan fişin şablonu ve dönemi (`recurring_expenses.rs`).
#[derive(Debug, Clone, Copy)]
pub struct Recurring {
    pub template_id: Uuid,
    /// Dönemin ilk günü.
    pub period: Date,
}

/// Masraf fişini denetler, kesinleştirir ve `tx` içinde yazar (işlemi çağıran kapatır). Aynı
/// kimlikle fiş varsa onu döndürür (`false`); yeni fişte `true`.
pub async fn create(
    db: &sqlx::PgPool,
    tx: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
    input: ExpenseInput,
    recurring: Option<Recurring>,
) -> Result<(bool, Expense), ApiError> {
    let mut input = input;
    input.description = input.description.trim().to_owned();
    input.document_no = input::optional(input.document_no.take());
    input.notes = input::optional(input.notes.take());
    let net = input.net_amount.normalize();
    let percent = input.vat_percent.normalize();
    let mut errors = input::Errors::default();
    errors.required("description", &input.description, "Açıklama", 200);
    errors.max_len_opt(
        "document_no",
        input.document_no.as_ref(),
        "Belge numarası",
        50,
    );
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);
    errors.decimal("net_amount", net, "Tutar", 2, input::amount_limit());
    if net <= Decimal::ZERO && !errors.has("net_amount") {
        errors.add("net_amount", "Tutar sıfırdan büyük olmalı.");
    }
    errors.decimal("vat_percent", percent, "KDV oranı", 2, Decimal::from(101));
    if percent > Decimal::from(100) {
        errors.add("vat_percent", "KDV oranı en çok %100 olabilir.");
    }
    // KDV: belgedeki tutar ya da net × oran.
    let vat = match input.vat_amount.map(|v| v.normalize()) {
        Some(vat) => {
            errors.decimal("vat_amount", vat, "KDV", 2, input::amount_limit());
            vat
        }
        None => (net * percent / Decimal::from(100))
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero),
    };
    if input.payee_id.is_some() == input.money_account_id.is_some() {
        errors.add(
            "money_account_id",
            "Peşinse ödendiği kasa/banka hesabını, veresiyeyse borçlanılan cariyi seçin (yalnızca birini).",
        );
    }
    errors.finish()?;

    if let Some(existing) = load(tx, id).await? {
        return Ok((false, existing));
    }
    let category: Option<(String, Uuid, bool, bool)> = sqlx::query_as(
        "SELECT name, account_id, is_active, personnel_cost FROM expense_categories WHERE id = $1",
    )
    .bind(input.category_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((category_name, expense_account, true, personnel_cost)) = category else {
        return Err(ApiError::field(
            "category_id",
            "Etkin bir gider kategorisi seçin.",
        ));
    };
    // Personel yalnız prim fişine (personel maliyetine sayılan kategori) bağlanır.
    if let Some(employee) = input.employee_id {
        let known: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1 AND is_employee)",
        )
        .bind(employee)
        .fetch_one(&mut *tx)
        .await?;
        if !known {
            return Err(ApiError::field("employee_id", "Personel bulunamadı."));
        }
        if !personnel_cost {
            return Err(ApiError::field(
                "employee_id",
                "Personel yalnız prim fişinde seçilir. Kategoriyi değiştirin ya da personeli boş bırakın.",
            ));
        }
    }
    let paid_with = match (input.payee_id, input.money_account_id) {
        (Some(payee), _) => {
            let ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1 AND is_supplier AND is_active)",
            )
            .bind(payee)
            .fetch_one(&mut *tx)
            .await?;
            if !ok {
                return Err(ApiError::field(
                    "payee_id",
                    "Veresiye masrafta cari etkin bir tedarikçi olmalı.",
                ));
            }
            PaidWith::Supplier(payee)
        }
        (None, Some(account_id)) => {
            let row = account(tx, account_id)
                .await?
                .filter(|a| a.is_active)
                .ok_or_else(|| {
                    ApiError::field("money_account_id", "Etkin bir kasa/banka hesabı seçin.")
                })?;
            if currency_of(&row.currency)? != input.currency {
                return Err(ApiError::field(
                    "money_account_id",
                    &format!(
                        "{} hesabı {}; masrafın para birimiyle aynı hesaptan ödeyin.",
                        row.name, row.currency
                    ),
                ));
            }
            PaidWith::MoneyAccount(account_id)
        }
        (None, None) => unreachable!("yukarıda denetlendi"),
    };
    check_period(db, input.expense_date).await?;
    let (doc_rates, rate_try, eur_rate_try) =
        rates::document_rates(db, input.expense_date, input.currency).await?;
    let entry = ExpensePosting {
        expense_account: AccountRef::Account(expense_account),
        rates: doc_rates,
        net: money(net, input.currency)?,
        vat: money(vat, input.currency)?,
        vat_deductible: input.vat_deductible,
        paid_with,
    }
    .post()
    .map_err(internal)?;
    let gross = net + vat;
    let gross_amounts = entry
        .lines()
        .iter()
        .find(|l| l.credit_try().amount() > Decimal::ZERO)
        .map(|l| l.amounts())
        .ok_or_else(|| ApiError::internal("masraf fişinde alacak satırı yok"))?;

    sqlx::query(
        "INSERT INTO expenses (id, status, expense_date, category_id, description, document_no,
                               payee_id, money_account_id, currency, net_amount, vat_percent,
                               vat_amount, gross_amount, rate_try, eur_rate_try, gross_try, gross_eur,
                               vat_deductible, notes, created_by, recurring_expense_id,
                               recurring_period, employee_id)
         VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16,
                 $17, $18, $19, $20, $21, $22)",
    )
    .bind(id)
    .bind(input.expense_date)
    .bind(input.category_id)
    .bind(&input.description)
    .bind(&input.document_no)
    .bind(input.payee_id)
    .bind(input.money_account_id)
    .bind(input.currency.code())
    .bind(net)
    .bind(percent)
    .bind(vat)
    .bind(gross)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(gross_amounts.try_amount.amount())
    .bind(gross_amounts.eur_amount.amount())
    .bind(input.vat_deductible)
    .bind(&input.notes)
    .bind(user.id)
    .bind(recurring.map(|r| r.template_id))
    .bind(recurring.map(|r| r.period))
    .bind(input.employee_id)
    .execute(&mut *tx)
    .await?;
    let description = format!(
        "Masraf ({category_name}): {} · {} {}",
        input.description,
        format::decimal(gross, 2),
        input.currency
    );
    ledger::write(
        tx,
        user,
        ledger::Header {
            date: input.expense_date,
            description: &description,
            source_type: DOC,
            source_id: id,
        },
        &entry,
    )
    .await?;
    audit::record(
        tx,
        user,
        audit::Entry {
            action: "post",
            entity_type: DOC,
            entity_id: Some(id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load(tx, id)
        .await?
        .ok_or_else(crate::error::missing::expense)?;
    Ok((true, saved))
}

/// Kesinleşmiş fişin düzeltilmesi: eski fiş iptal edilir (ters kayıt), yerine `id` ile yenisi
/// kesilir. Çağıranın işlemi içindedir: yeni fiş kesilemezse eski fiş de iptal olmaz. Belge
/// ekleri, demirbaş kartının ve gelen e-Fatura'nın bağı, tekrarlayan giderin dönemi yeni fişe geçer. İptal izni ister.
/// Aynı istek tekrar gelirse yeni fiş döner; eski fişe yeniden dokunulmaz.
async fn correct(
    db: &sqlx::PgPool,
    tx: &mut PgConnection,
    user: &CurrentUser,
    old_id: Uuid,
    id: Uuid,
    input: ExpenseInput,
) -> Result<(bool, Expense), ApiError> {
    authz::require(user, Permission::InvoiceCancel)?;
    if let Some(existing) = load(tx, id).await? {
        return Ok((false, existing));
    }
    let row: Option<(String, Option<Uuid>, Option<Date>)> = sqlx::query_as(
        "SELECT status, recurring_expense_id, recurring_period
           FROM expenses WHERE id = $1 FOR UPDATE",
    )
    .bind(old_id)
    .fetch_optional(&mut *tx)
    .await?;
    let Some((status, template, period)) = row else {
        return Err(ApiError::NotFound);
    };
    let old = load(tx, old_id)
        .await?
        .ok_or_else(crate::error::missing::expense)?;
    if status != "posted" {
        return Err(ApiError::Conflict(
            "Bu masraf fişi iptal edilmiş; düzeltilemez. Yeni bir fiş kesin.".to_owned(),
        ));
    }
    if old.before_opening {
        return Err(ApiError::Conflict(
            "Geçiş öncesi masraf düzeltilemez: ödemesi açılış bakiyelerindedir.".to_owned(),
        ));
    }
    let reason = format!(
        "Düzeltildi: yerine {} tarihli yeni fiş kesildi",
        format::date(input.expense_date)
    );
    cancel_posted(db, tx, user, &old, &reason).await?;
    let recurring = template.zip(period).map(|(template_id, period)| Recurring {
        template_id,
        period,
    });
    create(db, tx, user, id, input, recurring).await?;
    sqlx::query(
        "UPDATE attachments SET entity_id = $2 WHERE entity_type = 'expense' AND entity_id = $1",
    )
    .bind(old_id)
    .bind(id)
    .execute(&mut *tx)
    .await?;
    sqlx::query("UPDATE incoming_e_invoice_expenses SET expense_id = $2 WHERE expense_id = $1")
        .bind(old_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    sqlx::query("UPDATE fixed_assets SET expense_id = $2 WHERE expense_id = $1")
        .bind(old_id)
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        tx,
        user,
        audit::Entry {
            action: "update",
            entity_type: DOC,
            entity_id: Some(id),
            summary: format!(
                "Düzeltme: {} tarihli, {} {} tutarlı fişin yerine kesildi",
                format::date(old.input.expense_date),
                format::decimal(old.gross_amount, 2),
                old.input.currency
            ),
            changes: None,
        },
    )
    .await?;
    let corrected = load(tx, id)
        .await?
        .ok_or_else(crate::error::missing::expense)?;
    Ok((true, corrected))
}

/// Kesinleşmiş fişi iptal eder: ters kayıt, durum ve iz. Fişin satırı çağıranın işleminde
/// kilitlenmiş olmalıdır.
async fn cancel_posted(
    db: &sqlx::PgPool,
    tx: &mut PgConnection,
    user: &CurrentUser,
    expense: &Expense,
    reason: &str,
) -> Result<(), ApiError> {
    check_period(db, expense.input.expense_date).await?;
    ledger::reverse_source(
        tx,
        user,
        DOC,
        expense.id,
        &format!("İptal: masraf {} · {reason}", expense.input.description),
    )
    .await?;
    sqlx::query(
        "UPDATE expenses
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(expense.id)
    .bind(user.id)
    .bind(reason)
    .execute(&mut *tx)
    .await?;
    audit::record(
        tx,
        user,
        audit::Entry {
            action: "cancel",
            entity_type: DOC,
            entity_id: Some(expense.id),
            summary: format!(
                "Masraf iptal edildi: {} · neden: {reason}",
                expense.input.description
            ),
            changes: None,
        },
    )
    .await?;
    Ok(())
}

async fn cancel(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<Expense>, ApiError> {
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let status: String = sqlx::query_scalar("SELECT status FROM expenses WHERE id = $1 FOR UPDATE")
        .bind(id)
        .fetch_optional(&mut *tx)
        .await?
        .ok_or(ApiError::NotFound)?;
    let expense = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::expense)?;
    if status == "cancelled" {
        return Ok(Json(expense));
    }
    cancel_posted(&state.db, &mut tx, &user, &expense, &reason).await?;
    let cancelled = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::expense)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
