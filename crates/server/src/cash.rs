//! Kasa ve banka işlemleri (PLAN.md 6.4; Faz 2 3.7): hesap dökümü ve bakiyeler, virman, döviz
//! bozdurma, işletme sahibinin kasadan aldığı ve koyduğu para.
//!
//! Bakiyeler yevmiyeden okunur: kasa/banka hesabının hesap planındaki alt hesabının satırları
//! (hesabın para birimindeki tutar `amount_orig`, TL `debit_try − credit_try`). Belgeler
//! kaydedilince kesinleşir; düzeltme iptal (ters fiş) ile yapılır.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelDocument, CurrentUser, DocumentStatus, MoneyAccountBalance, MoneyAccountKind,
    MoneyAccountStatement, MoneyMovement, MoneyTransfer, MoneyTransferInput, OwnerMovement,
    OwnerMovementDirection, OwnerMovementInput, Permission,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::posting::{
    AccountRef, CurrencyExchange, MoneyTransfer as TransferPosting, OwnerDirection,
    OwnerMovement as OwnerPosting, Post, RuleKey,
};
use dirhem_domain::{Currency, Money, format};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, rates, settings};

const TRANSFER: &str = "money_transfer";
const OWNER: &str = "owner_movement";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/money-accounts/balances", get(balances))
        .route("/api/v1/money-accounts/{id}/movements", get(movements))
        .route("/api/v1/money-transfers", get(list_transfers))
        .route(
            "/api/v1/money-transfers/{id}",
            get(one_transfer).put(save_transfer),
        )
        .route("/api/v1/money-transfers/{id}/cancel", post(cancel_transfer))
        .route("/api/v1/owner-movements", get(list_owner))
        .route(
            "/api/v1/owner-movements/{id}",
            get(one_owner).put(save_owner),
        )
        .route("/api/v1/owner-movements/{id}/cancel", post(cancel_owner))
}

pub(crate) fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

pub(crate) fn money(amount: Decimal, currency: Currency) -> Result<Money, ApiError> {
    Money::new(amount, currency).map_err(internal)
}

pub(crate) fn currency_of(text: &str) -> Result<Currency, ApiError> {
    text.parse()
        .map_err(|_| ApiError::internal(format!("geçersiz para birimi: {text}")))
}

pub(crate) fn status_of(text: &str) -> Result<DocumentStatus, ApiError> {
    match text {
        "draft" => Ok(DocumentStatus::Draft),
        "posted" => Ok(DocumentStatus::Posted),
        "cancelled" => Ok(DocumentStatus::Cancelled),
        other => Err(ApiError::internal(format!(
            "bilinmeyen belge durumu: {other}"
        ))),
    }
}

pub(crate) fn date_param(
    errors: &mut input::Errors,
    field: &str,
    text: Option<&str>,
) -> Option<Date> {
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

/// Kilitli döneme kayıt atılmaz (veritabanı da ayrıca denetler; burada açık bir mesaj için).
pub(crate) async fn check_period(db: &sqlx::PgPool, date: Date) -> Result<(), ApiError> {
    if let Some(lock) = settings::load(db).await?.period_lock_date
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

/// İptal nedeni zorunlu; `invoice.cancel` izni.
pub(crate) fn cancel_reason(
    user: &CurrentUser,
    request: &CancelDocument,
) -> Result<String, ApiError> {
    authz::require(user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "İptal nedeni", 500);
    errors.finish()?;
    Ok(reason)
}

// ---------------------------------------------------------------------------
// Hesaplar ve bakiyeler
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
pub(crate) struct AccountRow {
    pub id: Uuid,
    pub name: String,
    pub kind: String,
    pub currency: String,
    pub account_id: Uuid,
    pub account_code: String,
    pub is_active: bool,
}

pub(crate) async fn account(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<AccountRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT m.id, m.name, m.kind, m.currency, m.account_id, a.code AS account_code, m.is_active
           FROM money_accounts m JOIN accounts a ON a.id = m.account_id
          WHERE m.id = $1",
    )
    .bind(id)
    .fetch_optional(connection)
    .await?)
}

/// Hesabın verilen güne kadarki (dahil) bakiyesi: kendi para biriminde, TL ve EUR.
pub(crate) async fn balance_until(
    connection: &mut PgConnection,
    ledger_account: Uuid,
    until: Option<Date>,
) -> Result<(Decimal, Decimal, Decimal), ApiError> {
    Ok(sqlx::query_as(
        "SELECT coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END), 0),
                coalesce(sum(l.debit_try - l.credit_try), 0),
                coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END), 0)
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE l.account_id = $1 AND ($2::date IS NULL OR e.entry_date <= $2)",
    )
    .bind(ledger_account)
    .bind(until)
    .fetch_one(connection)
    .await?)
}

fn balance_view(
    row: &AccountRow,
    (balance, try_, eur): (Decimal, Decimal, Decimal),
) -> Result<MoneyAccountBalance, ApiError> {
    Ok(MoneyAccountBalance {
        id: row.id,
        name: row.name.clone(),
        kind: if row.kind == "cash" {
            MoneyAccountKind::Cash
        } else {
            MoneyAccountKind::Bank
        },
        currency: currency_of(&row.currency)?,
        account_code: row.account_code.clone(),
        is_active: row.is_active,
        balance,
        balance_try: try_,
        balance_eur: eur,
    })
}

async fn balances(
    State(state): State<AppState>,
) -> Result<Json<Vec<MoneyAccountBalance>>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let rows: Vec<AccountRow> = sqlx::query_as(
        "SELECT m.id, m.name, m.kind, m.currency, m.account_id, a.code AS account_code, m.is_active
           FROM money_accounts m JOIN accounts a ON a.id = m.account_id
          ORDER BY m.is_active DESC, m.kind DESC, m.currency, m.name COLLATE \"tr-x-icu\"",
    )
    .fetch_all(&mut *connection)
    .await?;
    let mut out = Vec::with_capacity(rows.len());
    for row in &rows {
        let totals = balance_until(&mut connection, row.account_id, None).await?;
        // Pasif ve bakiyesi sıfır hesaplar listelenmez.
        if !row.is_active && totals.0.is_zero() && totals.1.is_zero() {
            continue;
        }
        out.push(balance_view(row, totals)?);
    }
    Ok(Json(out))
}

#[derive(Deserialize)]
struct RangeQuery {
    from: Option<String>,
    to: Option<String>,
}

#[derive(sqlx::FromRow)]
struct MovementRow {
    entry_date: Date,
    entry_no: i32,
    description: String,
    source_type: String,
    source_id: Uuid,
    debit_try: Decimal,
    credit_try: Decimal,
    amount_orig: Decimal,
}

/// Hesap dökümü: devir, hareketler (tarih ve fiş sırasıyla), kapanış.
async fn movements(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<MoneyAccountStatement>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let mut connection = state.db.acquire().await?;
    let row = account(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::money_account)?;
    let (opening, opening_try, _) = match from {
        Some(from) => balance_until(&mut connection, row.account_id, from.previous_day()).await?,
        None => (Decimal::ZERO, Decimal::ZERO, Decimal::ZERO),
    };
    let lines: Vec<MovementRow> = sqlx::query_as(
        "SELECT e.entry_date, e.entry_no, e.description, e.source_type, e.source_id,
                l.debit_try, l.credit_try, l.amount_orig
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE l.account_id = $1
            AND ($2::date IS NULL OR e.entry_date >= $2)
            AND ($3::date IS NULL OR e.entry_date <= $3)
          ORDER BY e.entry_date, e.fiscal_year, e.entry_no, l.line_no",
    )
    .bind(row.account_id)
    .bind(from)
    .bind(to)
    .fetch_all(&mut *connection)
    .await?;
    let (mut balance, mut balance_try) = (opening, opening_try);
    let movements = lines
        .into_iter()
        .map(|line| {
            let incoming = line.debit_try > Decimal::ZERO;
            let (money_in, money_out) = if incoming {
                (line.amount_orig, Decimal::ZERO)
            } else {
                (Decimal::ZERO, line.amount_orig)
            };
            balance += money_in - money_out;
            balance_try += line.debit_try - line.credit_try;
            MoneyMovement {
                date: line.entry_date,
                entry_no: line.entry_no,
                description: line.description,
                source_type: line.source_type,
                source_id: line.source_id,
                money_in,
                money_out,
                balance,
                try_in: line.debit_try,
                try_out: line.credit_try,
                balance_try,
            }
        })
        .collect();
    let current = balance_until(&mut connection, row.account_id, None).await?;
    Ok(Json(MoneyAccountStatement {
        account: balance_view(&row, current)?,
        from,
        to,
        opening,
        opening_try,
        movements,
        closing: balance,
        closing_try: balance_try,
    }))
}

// ---------------------------------------------------------------------------
// Virman ve döviz bozdurma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct TransferRow {
    id: Uuid,
    status: String,
    transfer_date: Date,
    from_account_id: Uuid,
    from_account_name: String,
    from_currency: String,
    to_account_id: Uuid,
    to_account_name: String,
    to_currency: String,
    from_amount: Decimal,
    to_amount: Decimal,
    fx_difference_try: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
}

macro_rules! transfer_select {
    () => {
        "SELECT t.id, t.status, t.transfer_date, t.from_account_id, f.name AS from_account_name,
            f.currency AS from_currency, t.to_account_id, d.name AS to_account_name,
            d.currency AS to_currency, t.from_amount, t.to_amount, t.fx_difference_try, t.notes,
            t.cancel_reason
       FROM money_transfers t
       JOIN money_accounts f ON f.id = t.from_account_id
       JOIN money_accounts d ON d.id = t.to_account_id"
    };
}

fn transfer_view(row: TransferRow) -> Result<MoneyTransfer, ApiError> {
    Ok(MoneyTransfer {
        id: row.id,
        status: status_of(&row.status)?,
        transfer_date: row.transfer_date,
        from_account_id: row.from_account_id,
        from_account_name: row.from_account_name,
        from_currency: currency_of(&row.from_currency)?,
        to_account_id: row.to_account_id,
        to_account_name: row.to_account_name,
        to_currency: currency_of(&row.to_currency)?,
        from_amount: row.from_amount,
        to_amount: row.to_amount,
        fx_difference_try: row.fx_difference_try,
        notes: row.notes,
        cancel_reason: row.cancel_reason,
    })
}

async fn load_transfer(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<MoneyTransfer>, ApiError> {
    let row: Option<TransferRow> = sqlx::query_as(concat!(transfer_select!(), " WHERE t.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(transfer_view).transpose()
}

async fn one_transfer(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<MoneyTransfer>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load_transfer(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::money_transfer)
        .map(Json)
}

async fn list_transfers(
    State(state): State<AppState>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<Vec<MoneyTransfer>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let rows: Vec<TransferRow> = sqlx::query_as(concat!(
        transfer_select!(),
        " WHERE ($1::date IS NULL OR t.transfer_date >= $1)
            AND ($2::date IS NULL OR t.transfer_date <= $2)
          ORDER BY t.transfer_date DESC, t.created_at DESC LIMIT 500"
    ))
    .bind(from)
    .bind(to)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(transfer_view)
        .collect::<Result<_, _>>()
        .map(Json)
}

/// Virman (aynı para birimi) ya da döviz bozdurma (farklı para birimi). Kaydedilince kesinleşir.
async fn save_transfer(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<MoneyTransferInput>,
) -> Result<(StatusCode, Json<MoneyTransfer>), ApiError> {
    let notes = input::optional(input.notes.clone());
    let from_amount = input.from_amount.normalize();
    let mut errors = input::Errors::default();
    errors.decimal(
        "from_amount",
        from_amount,
        "Tutar",
        2,
        input::amount_limit(),
    );
    if from_amount <= Decimal::ZERO && !errors.has("from_amount") {
        errors.add("from_amount", "Tutar sıfırdan büyük olmalı.");
    }
    if input.from_account_id == input.to_account_id {
        errors.add("to_account_id", "Çıkan ve giren hesap aynı olamaz.");
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    if let Some(existing) = load_transfer(&mut tx, id).await? {
        // Aynı isteğin tekrarı: ikinci kayıt açılmaz.
        return Ok((StatusCode::OK, Json(existing)));
    }
    let from = account(&mut tx, input.from_account_id).await?;
    let to = account(&mut tx, input.to_account_id).await?;
    let (Some(from), Some(to)) = (from, to) else {
        return Err(ApiError::field("from_account_id", "Hesap bulunamadı."));
    };
    if !from.is_active || !to.is_active {
        return Err(ApiError::field(
            "from_account_id",
            "Pasif hesapla işlem yapılmaz.",
        ));
    }
    let from_currency = currency_of(&from.currency)?;
    let to_currency = currency_of(&to.currency)?;
    let exchange = from_currency != to_currency;
    let to_amount = match (exchange, input.to_amount.map(|a| a.normalize())) {
        (false, None) => from_amount,
        (false, Some(amount)) if amount == from_amount => from_amount,
        (false, Some(_)) => {
            return Err(ApiError::field(
                "to_amount",
                "Aynı para birimindeki hesaplar arasında giren tutar çıkanla aynıdır.",
            ));
        }
        (true, None) => {
            return Err(ApiError::field(
                "to_amount",
                "Döviz bozdurmada hesaba giren tutarı yazın.",
            ));
        }
        (true, Some(amount)) => {
            let mut errors = input::Errors::default();
            errors.decimal("to_amount", amount, "Giren tutar", 2, input::amount_limit());
            if amount <= Decimal::ZERO && !errors.has("to_amount") {
                errors.add("to_amount", "Giren tutar sıfırdan büyük olmalı.");
            }
            errors.finish()?;
            amount
        }
    };
    check_period(&state.db, input.transfer_date).await?;

    let entry = if exchange {
        // Satılan dövizin defter değeri: hesabın o güne kadarki bakiyesinden orantılı.
        sqlx::query("SELECT id FROM money_accounts WHERE id = $1 FOR UPDATE")
            .bind(from.id)
            .execute(&mut *tx)
            .await?;
        let (balance, balance_try, balance_eur) =
            balance_until(&mut tx, from.account_id, Some(input.transfer_date)).await?;
        if balance < from_amount {
            return Err(ApiError::field(
                "from_amount",
                &format!(
                    "{} hesabında {} {} var; bozdurulacak tutar bakiyeyi aşamaz.",
                    from.name,
                    format::decimal(balance.max(Decimal::ZERO), 2),
                    from_currency
                ),
            ));
        }
        let held = Amounts {
            original: money(balance, from_currency)?,
            try_amount: money(balance_try, Currency::Try)?,
            eur_amount: money(balance_eur, Currency::Eur)?,
        };
        let sold_money = money(from_amount, from_currency)?;
        let sold = if from_amount == balance {
            held
        } else {
            held.portion(sold_money).map_err(internal)?
        };
        let (doc_rates, _, _) =
            rates::document_rates(&state.db, input.transfer_date, to_currency).await?;
        CurrencyExchange {
            from_account_id: from.id,
            sold,
            to_account_id: to.id,
            received: money(to_amount, to_currency)?,
            rates: doc_rates,
        }
        .post()
        .map_err(internal)?
    } else {
        let (doc_rates, _, _) =
            rates::document_rates(&state.db, input.transfer_date, from_currency).await?;
        TransferPosting {
            from_account_id: from.id,
            to_account_id: to.id,
            amount: money(from_amount, from_currency)?,
            rates: doc_rates,
        }
        .post()
        .map_err(internal)?
    };
    // Kur farkı: 646 alacak artı, 656 borç eksi.
    let fx: Decimal = entry
        .lines()
        .iter()
        .map(|line| match line.account() {
            AccountRef::Rule(RuleKey::FxGain) => line.credit_try().amount(),
            AccountRef::Rule(RuleKey::FxLoss) => -line.debit_try().amount(),
            _ => Decimal::ZERO,
        })
        .sum();

    sqlx::query(
        "INSERT INTO money_transfers (id, transfer_date, from_account_id, to_account_id, from_amount,
                                      to_amount, fx_difference_try, notes, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(input.transfer_date)
    .bind(from.id)
    .bind(to.id)
    .bind(from_amount)
    .bind(to_amount)
    .bind(fx)
    .bind(&notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let description = if exchange {
        format!(
            "Döviz bozdurma: {} {} → {} {} ({} → {})",
            format::decimal(from_amount, 2),
            from_currency,
            format::decimal(to_amount, 2),
            to_currency,
            from.name,
            to.name
        )
    } else {
        format!(
            "Virman: {} {} ({} → {})",
            format::decimal(from_amount, 2),
            from_currency,
            from.name,
            to.name
        )
    };
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: input.transfer_date,
            description: &description,
            source_type: TRANSFER,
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
            entity_type: TRANSFER,
            entity_id: Some(id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load_transfer(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::money_transfer)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn cancel_transfer(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<MoneyTransfer>, ApiError> {
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM money_transfers WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let transfer = load_transfer(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::money_transfer)?;
    if status == "cancelled" {
        return Ok(Json(transfer));
    }
    check_period(&state.db, transfer.transfer_date).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        TRANSFER,
        id,
        &format!("İptal: virman/bozdurma · {reason}"),
    )
    .await?;
    sqlx::query(
        "UPDATE money_transfers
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
            entity_type: TRANSFER,
            entity_id: Some(id),
            summary: format!(
                "Virman/bozdurma iptal edildi: {} → {} · neden: {reason}",
                transfer.from_account_name, transfer.to_account_name
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_transfer(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::money_transfer)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}

// ---------------------------------------------------------------------------
// İşletme sahibi
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct OwnerRow {
    id: Uuid,
    status: String,
    moved_on: Date,
    direction: String,
    money_account_id: Uuid,
    money_account_name: String,
    currency: String,
    amount: Decimal,
    notes: Option<String>,
    cancel_reason: Option<String>,
}

macro_rules! owner_select {
    () => {
        "SELECT o.id, o.status, o.moved_on, o.direction, o.money_account_id,
            m.name AS money_account_name, m.currency, o.amount, o.notes, o.cancel_reason
       FROM owner_movements o JOIN money_accounts m ON m.id = o.money_account_id"
    };
}

fn owner_view(row: OwnerRow) -> Result<OwnerMovement, ApiError> {
    Ok(OwnerMovement {
        id: row.id,
        status: status_of(&row.status)?,
        input: OwnerMovementInput {
            moved_on: row.moved_on,
            direction: if row.direction == "deposit" {
                OwnerMovementDirection::Deposit
            } else {
                OwnerMovementDirection::Withdrawal
            },
            money_account_id: row.money_account_id,
            amount: row.amount,
            notes: row.notes,
        },
        money_account_name: row.money_account_name,
        currency: currency_of(&row.currency)?,
        cancel_reason: row.cancel_reason,
    })
}

async fn load_owner(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<OwnerMovement>, ApiError> {
    let row: Option<OwnerRow> = sqlx::query_as(concat!(owner_select!(), " WHERE o.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(owner_view).transpose()
}

async fn one_owner(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<OwnerMovement>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load_owner(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::owner_movement)
        .map(Json)
}

async fn list_owner(
    State(state): State<AppState>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<Vec<OwnerMovement>>, ApiError> {
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", query.from.as_deref());
    let to = date_param(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let rows: Vec<OwnerRow> = sqlx::query_as(concat!(
        owner_select!(),
        " WHERE ($1::date IS NULL OR o.moved_on >= $1) AND ($2::date IS NULL OR o.moved_on <= $2)
          ORDER BY o.moved_on DESC, o.created_at DESC LIMIT 500"
    ))
    .bind(from)
    .bind(to)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(owner_view)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn save_owner(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<OwnerMovementInput>,
) -> Result<(StatusCode, Json<OwnerMovement>), ApiError> {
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
    if let Some(existing) = load_owner(&mut tx, id).await? {
        return Ok((StatusCode::OK, Json(existing)));
    }
    let row = account(&mut tx, input.money_account_id)
        .await?
        .filter(|a| a.is_active)
        .ok_or_else(|| ApiError::field("money_account_id", "Etkin bir kasa/banka hesabı seçin."))?;
    check_period(&state.db, input.moved_on).await?;
    let currency = currency_of(&row.currency)?;
    let (doc_rates, _, _) = rates::document_rates(&state.db, input.moved_on, currency).await?;
    let entry = OwnerPosting {
        money_account_id: row.id,
        direction: match input.direction {
            OwnerMovementDirection::Withdrawal => OwnerDirection::Withdrawal,
            OwnerMovementDirection::Deposit => OwnerDirection::Deposit,
        },
        amount: money(amount, currency)?,
        rates: doc_rates,
    }
    .post()
    .map_err(internal)?;
    let direction = match input.direction {
        OwnerMovementDirection::Withdrawal => "withdrawal",
        OwnerMovementDirection::Deposit => "deposit",
    };
    sqlx::query(
        "INSERT INTO owner_movements (id, moved_on, direction, money_account_id, amount, notes,
                                      created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(input.moved_on)
    .bind(direction)
    .bind(row.id)
    .bind(amount)
    .bind(&notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let description = format!(
        "İşletme sahibi {}: {} {} ({})",
        match input.direction {
            OwnerMovementDirection::Withdrawal => "kasadan aldı",
            OwnerMovementDirection::Deposit => "kasaya koydu",
        },
        format::decimal(amount, 2),
        currency,
        row.name
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: input.moved_on,
            description: &description,
            source_type: OWNER,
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
            entity_type: OWNER,
            entity_id: Some(id),
            summary: description,
            changes: None,
        },
    )
    .await?;
    let saved = load_owner(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::owner_movement)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved)))
}

async fn cancel_owner(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<OwnerMovement>, ApiError> {
    let reason = cancel_reason(&user, &request)?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM owner_movements WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let movement = load_owner(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::owner_movement)?;
    if status == "cancelled" {
        return Ok(Json(movement));
    }
    check_period(&state.db, movement.input.moved_on).await?;
    ledger::reverse_source(
        &mut tx,
        &user,
        OWNER,
        id,
        &format!("İptal: işletme sahibi hareketi · {reason}"),
    )
    .await?;
    sqlx::query(
        "UPDATE owner_movements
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
            entity_type: OWNER,
            entity_id: Some(id),
            summary: format!("İşletme sahibi hareketi iptal edildi · neden: {reason}"),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_owner(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::owner_movement)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
