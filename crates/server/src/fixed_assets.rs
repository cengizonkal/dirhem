//! Demirbaş listesi (PLAN.md 6.9; Faz 3 3.6).
//!
//! Demirbaş gider değil varlıktır; bu liste yalnızca kayıt tutar: muhasebe kaydı ve
//! amortisman yoktur (amortisman müşavirde kalır). Alımın kendisi masraf fişiyle girilir
//! ("Demirbaş alımı" kategorisi, hesabı 255 Demirbaşlar); kart o fişe bağlanabilir
//! (`expense_id`). Bedelin TL ve EUR karşılığı alış günü kuruyla hesaplanır. Belge eki
//! `attachments` tablosunda (`entity_type = 'fixed_asset'`). Yanlışlıkla ya da iki kez açılan
//! kart silinir (belge eki yoksa); elden çıkan demirbaşın kartı silinmez, tarihi yazılır.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, FixedAsset, FixedAssetExpense, FixedAssetInput, Permission};
use dirhem_domain::format;
use rust_decimal::Decimal;
use serde::Serialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::cash::{currency_of, internal, money};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, rates};

const ENTITY: &str = "fixed_asset";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/fixed-assets", get(list))
        .route("/api/v1/fixed-assets/expenses", get(expense_options))
        .route(
            "/api/v1/fixed-assets/{id}",
            get(one).put(save).delete(remove),
        )
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    acquired_on: Date,
    supplier_id: Option<Uuid>,
    supplier_name: Option<String>,
    document_no: Option<String>,
    expense_id: Option<Uuid>,
    expense_date: Option<Date>,
    expense_description: Option<String>,
    currency: String,
    cost: Decimal,
    cost_try: Decimal,
    cost_eur: Decimal,
    disposed_on: Option<Date>,
    notes: Option<String>,
    created_by: String,
}

macro_rules! select {
    () => {
        "SELECT f.id, f.name, f.acquired_on, f.supplier_id, s.name AS supplier_name, f.document_no,
                f.expense_id, e.expense_date, e.description AS expense_description, f.currency,
                f.cost, f.cost_try, f.cost_eur, f.disposed_on, f.notes,
                u.display_name AS created_by
           FROM fixed_assets f
           JOIN users u ON u.id = f.created_by
           LEFT JOIN parties s ON s.id = f.supplier_id
           LEFT JOIN expenses e ON e.id = f.expense_id"
    };
}

fn view(row: Row) -> Result<FixedAsset, ApiError> {
    Ok(FixedAsset {
        id: row.id,
        input: FixedAssetInput {
            name: row.name,
            acquired_on: row.acquired_on,
            supplier_id: row.supplier_id,
            document_no: row.document_no,
            expense_id: row.expense_id,
            currency: currency_of(&row.currency)?,
            cost: row.cost,
            disposed_on: row.disposed_on,
            notes: row.notes,
        },
        supplier_name: row.supplier_name,
        expense_label: match (row.expense_date, row.expense_description) {
            (Some(date), Some(description)) => {
                Some(format!("{} · {description}", format::date(date)))
            }
            _ => None,
        },
        cost_try: row.cost_try,
        cost_eur: row.cost_eur,
        created_by: row.created_by,
    })
}

async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<FixedAsset>, ApiError> {
    let row: Option<Row> = sqlx::query_as(concat!(select!(), " WHERE f.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(view).transpose()
}

/// Bütün demirbaşlar: elde olanlar önce, sonra alış tarihine göre yeniden eskiye.
async fn list(State(state): State<AppState>) -> Result<Json<Vec<FixedAsset>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select!(),
        " ORDER BY f.disposed_on IS NOT NULL, f.acquired_on DESC, f.created_at DESC"
    ))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(view)
        .collect::<Result<_, _>>()
        .map(Json)
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<FixedAsset>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::fixed_asset)
        .map(Json)
}

/// Kartın denetim izindeki hali: kimlikler yerine adlar.
#[derive(Serialize)]
struct AuditView {
    name: String,
    acquired_on: Date,
    supplier: Option<String>,
    document_no: Option<String>,
    expense: Option<String>,
    currency: String,
    cost: Decimal,
    disposed_on: Option<Date>,
    notes: Option<String>,
}

impl From<&FixedAsset> for AuditView {
    fn from(asset: &FixedAsset) -> Self {
        Self {
            name: asset.input.name.clone(),
            acquired_on: asset.input.acquired_on,
            supplier: asset.supplier_name.clone(),
            document_no: asset.input.document_no.clone(),
            expense: asset.expense_label.clone(),
            currency: asset.input.currency.code().to_owned(),
            cost: asset.input.cost.normalize(),
            disposed_on: asset.input.disposed_on,
            notes: asset.input.notes.clone(),
        }
    }
}

/// Kartı ekler ya da değiştirir. Aynı kimlikle tekrar gelen istek ikinci kart açmaz.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<FixedAssetInput>,
) -> Result<(StatusCode, Json<FixedAsset>), ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let mut input = input;
    input.name = input.name.trim().to_owned();
    input.document_no = input::optional(input.document_no.take());
    input.notes = input::optional(input.notes.take());
    input.cost = input.cost.normalize();
    let mut errors = input::Errors::default();
    errors.required("name", &input.name, "Demirbaşın adı", 200);
    errors.max_len_opt(
        "document_no",
        input.document_no.as_ref(),
        "Belge numarası",
        50,
    );
    errors.max_len_opt("notes", input.notes.as_ref(), "Not", 1000);
    errors.decimal("cost", input.cost, "Bedel", 2, input::amount_limit());
    if input.cost <= Decimal::ZERO && !errors.has("cost") {
        errors.add("cost", "Bedel sıfırdan büyük olmalı.");
    }
    if input
        .disposed_on
        .is_some_and(|disposed| disposed < input.acquired_on)
    {
        errors.add(
            "disposed_on",
            "Elden çıkarma tarihi alış tarihinden önce olamaz.",
        );
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    if let Some(supplier) = input.supplier_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1 AND is_supplier)",
        )
        .bind(supplier)
        .fetch_one(&mut *tx)
        .await?;
        if !ok {
            return Err(ApiError::field("supplier_id", "Bir tedarikçi seçin."));
        }
    }
    if let Some(expense) = input.expense_id {
        let status: Option<String> =
            sqlx::query_scalar("SELECT status FROM expenses WHERE id = $1")
                .bind(expense)
                .fetch_optional(&mut *tx)
                .await?;
        match status.as_deref() {
            Some("posted") => {}
            Some(_) => {
                return Err(ApiError::field(
                    "expense_id",
                    "İptal edilmiş masraf fişine bağlanmaz.",
                ));
            }
            None => return Err(ApiError::field("expense_id", "Masraf fişi bulunamadı.")),
        }
    }
    let old = load(&mut tx, id).await?;
    // Bedelin karşılıkları alış günü kuruyla; kur yoksa açık bir hata.
    let (doc_rates, _, _) =
        rates::document_rates(&state.db, input.acquired_on, input.currency).await?;
    let amounts = doc_rates
        .amounts(money(input.cost, input.currency)?)
        .map_err(internal)?;
    sqlx::query(
        "INSERT INTO fixed_assets (id, name, acquired_on, supplier_id, document_no, expense_id,
                                   currency, cost, cost_try, cost_eur, disposed_on, notes,
                                   created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13)
         ON CONFLICT (id) DO UPDATE
            SET name = $2, acquired_on = $3, supplier_id = $4, document_no = $5,
                expense_id = $6, currency = $7, cost = $8, cost_try = $9, cost_eur = $10,
                disposed_on = $11, notes = $12",
    )
    .bind(id)
    .bind(&input.name)
    .bind(input.acquired_on)
    .bind(input.supplier_id)
    .bind(&input.document_no)
    .bind(input.expense_id)
    .bind(input.currency.code())
    .bind(input.cost)
    .bind(amounts.try_amount.amount())
    .bind(amounts.eur_amount.amount())
    .bind(input.disposed_on)
    .bind(&input.notes)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let asset = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::fixed_asset)?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: ENTITY,
            entity_id: Some(id),
            noun: "Demirbaş",
            label: &asset.input.name,
        },
        old.as_ref().map(AuditView::from).as_ref(),
        &AuditView::from(&asset),
    )
    .await?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(asset)))
}

/// Kartı siler. Kart muhasebe kaydı yazmadığı için başka bir kayıt değişmez. Belge eki olan
/// kart silinmez: ekler silinemez, kartsız kalırlardı. Olmayan kart için de başarı döner
/// (aynı isteğin tekrarı).
async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let mut tx = state.db.begin().await?;
    let Some(asset) = load(&mut tx, id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    let attached: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM attachments WHERE entity_type = $1 AND entity_id = $2)",
    )
    .bind(ENTITY)
    .bind(id)
    .fetch_one(&mut *tx)
    .await?;
    if attached {
        return Err(ApiError::Conflict(
            "Bu kartın belge eki var. Belge eki olan kart silinmez.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM fixed_assets WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let cost = format!(
        "{} {}",
        format::decimal(asset.input.cost, 2),
        asset.input.currency.code()
    );
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: ENTITY,
            entity_id: Some(id),
            summary: format!(
                "Demirbaş silindi: {}, {}, {cost}",
                asset.input.name,
                format::date(asset.input.acquired_on)
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(sqlx::FromRow)]
struct ExpenseRow {
    id: Uuid,
    expense_date: Date,
    description: String,
    category_name: String,
    document_no: Option<String>,
    payee_id: Option<Uuid>,
    payee_name: Option<String>,
    currency: String,
    asset_amount: Decimal,
    asset_category: bool,
    linked_assets: i64,
}

/// Karta bağlanabilecek masraf fişleri (kesinleşmiş): hesabı duran varlık olan kategorinin
/// ("Demirbaş alımı", 255) fişleri önce, sonra diğerleri; tarihe göre yeniden eskiye.
async fn expense_options(
    State(state): State<AppState>,
) -> Result<Json<Vec<FixedAssetExpense>>, ApiError> {
    let rows: Vec<ExpenseRow> = sqlx::query_as(
        "SELECT e.id, e.expense_date, e.description, c.name AS category_name, e.document_no,
                e.payee_id, p.name AS payee_name, e.currency,
                CASE WHEN e.vat_deductible THEN e.net_amount ELSE e.gross_amount END AS asset_amount,
                a.kind = 'asset' AS asset_category,
                (SELECT count(*) FROM fixed_assets f WHERE f.expense_id = e.id) AS linked_assets
           FROM expenses e
           JOIN expense_categories c ON c.id = e.category_id
           JOIN accounts a ON a.id = c.account_id
           LEFT JOIN parties p ON p.id = e.payee_id
          WHERE e.status = 'posted'
          ORDER BY a.kind = 'asset' DESC, e.expense_date DESC, e.created_at DESC
          LIMIT 300",
    )
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|row| {
            Ok(FixedAssetExpense {
                expense_id: row.id,
                expense_date: row.expense_date,
                description: row.description,
                category_name: row.category_name,
                document_no: row.document_no,
                payee_id: row.payee_id,
                payee_name: row.payee_name,
                currency: currency_of(&row.currency)?,
                asset_amount: row.asset_amount,
                asset_category: row.asset_category,
                linked_assets: u32::try_from(row.linked_assets).unwrap_or_default(),
            })
        })
        .collect::<Result<_, ApiError>>()
        .map(Json)
}
