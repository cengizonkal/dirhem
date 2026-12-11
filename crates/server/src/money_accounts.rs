//! Kasa ve banka hesapları (PLAN.md 6.4).
//!
//! Her kasa/banka hesabı, hesap planında kendi alt hesabıyla eşlenir: "İş Bankası EUR" →
//! `102.01`. Alt hesap kart açılırken kendiliğinden oluşur; üst hesap (100, 102) o andan sonra
//! ana hesap olur ve ona doğrudan kayıt atılmaz. Üst hesaplar `posting_rules` tablosundaki
//! `money.cash` ve `money.bank` anahtarlarından bulunur.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, MoneyAccount, MoneyAccountInput, MoneyAccountKind, Permission,
};
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/money-accounts", get(list))
        .route("/api/v1/money-accounts/{id}", get(one).put(save))
}

macro_rules! select {
    () => {
        "SELECT m.id, m.kind, m.name, m.currency, m.iban, m.is_active, a.code AS account_code
           FROM money_accounts m JOIN accounts a ON a.id = m.account_id"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    kind: String,
    name: String,
    currency: String,
    iban: Option<String>,
    is_active: bool,
    account_code: String,
}

impl TryFrom<Row> for MoneyAccount {
    type Error = ApiError;

    fn try_from(row: Row) -> Result<Self, Self::Error> {
        let corrupt =
            |what: &str| ApiError::internal(format!("kasa/banka {}: geçersiz {what}", row.id));
        Ok(MoneyAccount {
            id: row.id,
            fields: MoneyAccountInput {
                kind: match row.kind.as_str() {
                    "cash" => MoneyAccountKind::Cash,
                    "bank" => MoneyAccountKind::Bank,
                    _ => return Err(corrupt("tür")),
                },
                currency: row.currency.parse().map_err(|_| corrupt("para birimi"))?,
                name: row.name,
                iban: row.iban,
                is_active: row.is_active,
            },
            account_code: row.account_code,
        })
    }
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    include_inactive: bool,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<MoneyAccount>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select!(),
        " WHERE $1 OR m.is_active
          ORDER BY m.kind DESC, m.currency, m.name COLLATE \"tr-x-icu\""
    ))
    .bind(query.include_inactive)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(MoneyAccount::try_from)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<MoneyAccount>, ApiError> {
    let row: Option<Row> = sqlx::query_as(concat!(select!(), " WHERE m.id = $1"))
        .bind(id)
        .fetch_optional(&state.db)
        .await?;
    row.ok_or_else(crate::error::missing::money_account)?
        .try_into()
        .map(Json)
}

async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<MoneyAccountInput>,
) -> Result<(StatusCode, Json<MoneyAccount>), ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let input = normalize(input);
    validate(&input)?;

    let mut tx = state.db.begin().await?;
    let existing: Option<Row> =
        sqlx::query_as(concat!(select!(), " WHERE m.id = $1 FOR UPDATE OF m"))
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?;
    let old = existing.map(MoneyAccount::try_from).transpose()?;

    if let Some(old) = &old
        && (old.fields.kind != input.kind || old.fields.currency != input.currency)
    {
        return Err(ApiError::field(
            if old.fields.kind == input.kind {
                "currency"
            } else {
                "kind"
            },
            "Hesap açıldıktan sonra türü ve para birimi değişmez; yeni bir hesap açın.",
        ));
    }
    if name_taken(&mut tx, id, &input.name).await? {
        return Err(ApiError::Conflict(format!(
            "\"{}\" adında bir kasa/banka hesabı zaten var.",
            input.name
        )));
    }

    let account_code = match &old {
        Some(old) => {
            sqlx::query(
                "UPDATE money_accounts SET name = $2, iban = $3, is_active = $4 WHERE id = $1",
            )
            .bind(id)
            .bind(&input.name)
            .bind(&input.iban)
            .bind(input.is_active)
            .execute(&mut *tx)
            .await?;
            // Hesap planındaki adı ve durumu kartla birlikte değişir.
            sqlx::query(
                "UPDATE accounts SET name = $2, is_active = $3
                  WHERE id = (SELECT account_id FROM money_accounts WHERE id = $1)",
            )
            .bind(id)
            .bind(&input.name)
            .bind(input.is_active)
            .execute(&mut *tx)
            .await?;
            old.account_code.clone()
        }
        None => {
            let (account_id, code) = open_ledger_account(&mut tx, &input).await?;
            sqlx::query(
                "INSERT INTO money_accounts (id, kind, name, currency, account_id, iban, is_active)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(id)
            .bind(kind_text(input.kind))
            .bind(&input.name)
            .bind(input.currency.code())
            .bind(account_id)
            .bind(&input.iban)
            .bind(input.is_active)
            .execute(&mut *tx)
            .await?;
            code
        }
    };

    let label = format!("{} ({})", input.name, account_code);
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "money_account",
            entity_id: Some(id),
            noun: "Kasa/banka hesabı",
            label: &label,
        },
        old.as_ref().map(|old| &old.fields),
        &input,
    )
    .await?;
    tx.commit().await?;

    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(MoneyAccount {
            id,
            fields: input,
            account_code,
        }),
    ))
}

fn kind_text(kind: MoneyAccountKind) -> &'static str {
    match kind {
        MoneyAccountKind::Cash => "cash",
        MoneyAccountKind::Bank => "bank",
    }
}

async fn name_taken(connection: &mut PgConnection, id: Uuid, name: &str) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM money_accounts WHERE lower(name) = lower($2) AND id <> $1)",
    )
    .bind(id)
    .bind(name)
    .fetch_one(connection)
    .await?)
}

/// Hesap planında kasa ya da banka üst hesabının altına sıradaki alt hesabı açar:
/// `102` altında `102.01`, `102.02` … Üst hesap ana hesap olur.
pub(crate) async fn open_ledger_account(
    connection: &mut PgConnection,
    input: &MoneyAccountInput,
) -> Result<(Uuid, String), ApiError> {
    let rule = match input.kind {
        MoneyAccountKind::Cash => "money.cash",
        MoneyAccountKind::Bank => "money.bank",
    };
    let (parent_id, parent_code): (Uuid, String) = sqlx::query_as(
        "SELECT a.id, a.code FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          WHERE r.rule_key = $1 FOR UPDATE OF a",
    )
    .bind(rule)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or_else(|| ApiError::internal(format!("hesap eşlemesi yok: {rule}")))?;

    // Alt hesap numaraları "üst.NN" biçimindedir; sıradaki numara en büyüğün bir fazlası.
    let children: Vec<String> =
        sqlx::query_scalar("SELECT code FROM accounts WHERE parent_id = $1")
            .bind(parent_id)
            .fetch_all(&mut *connection)
            .await?;
    let next = children
        .iter()
        .filter_map(|code| {
            code.strip_prefix(&format!("{parent_code}."))?
                .parse::<u32>()
                .ok()
        })
        .max()
        .unwrap_or(0)
        + 1;
    let code = format!("{parent_code}.{next:02}");

    let account_id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO accounts (id, code, name, kind, parent_id, is_postable, requires_party, is_active)
         VALUES ($1, $2, $3, 'asset', $4, true, false, $5)",
    )
    .bind(account_id)
    .bind(&code)
    .bind(&input.name)
    .bind(parent_id)
    .bind(input.is_active)
    .execute(&mut *connection)
    .await?;
    sqlx::query("UPDATE accounts SET is_postable = false WHERE id = $1")
        .bind(parent_id)
        .execute(&mut *connection)
        .await?;
    Ok((account_id, code))
}

fn normalize(mut input: MoneyAccountInput) -> MoneyAccountInput {
    input.name = input.name.trim().to_owned();
    input.iban = match input.kind {
        MoneyAccountKind::Bank => input::compact_upper(input.iban),
        MoneyAccountKind::Cash => None,
    };
    input
}

fn validate(input: &MoneyAccountInput) -> Result<(), ApiError> {
    let mut errors = input::Errors::default();
    errors.required("name", &input.name, "Hesap adı", 100);
    if let Some(iban) = &input.iban
        && !input::is_valid_iban(iban)
    {
        errors.add("iban", "IBAN geçersiz; harfleri ve rakamları kontrol edin.");
    }
    errors.finish()
}
