//! Üretim girişi (PLAN.md 6.7; Faz 3 3.5).
//!
//! Taslak kaydedilir, sonra kesinleşir: üretilen ürün yeni bir parti olarak stoğa girer
//! (`lots.source_type = 'production'`, hareket `production_in`). Malzeme seçildiyse o
//! partiler stoktan çıkar (`production_use`) ve maliyet onlardan hesaplanır; seçilmediyse
//! birim maliyet elle girilir. Fiş `domain::posting::Production`'dadır: malzemeli üretim
//! 153'ten 153'e aktarma, malzemesiz üretim 153 / `production.offset`.
//!
//! İptal neden ister: üretilen parti stoktan çıkar, malzemeler geri döner, fiş ters kayıtla
//! kapanır. Üretilen partiden satış ya da eşleme yapılmışsa iptal edilmez.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CancelDocument, CurrentUser, DocumentStatus, ManualCost, Permission, ProductionCostView,
    ProductionEntry, ProductionInput, ProductionMaterial, ProductionMaterialView,
};
use dirhem_domain::posting::{LotIssue, Post, Production, ProductionCost};
use dirhem_domain::{Quantity, UnitPrice, format};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::cash::{cancel_reason, check_period, currency_of, internal, status_of};
use crate::error::{ApiError, ApiJson};
use crate::stock::unit_cost_of;
use crate::{AppState, audit, input, ledger, rates};

/// Belge türü: fişin ve denetim izinin `source_type` / `entity_type` değeri.
const DOC: &str = "production";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/production", get(list))
        .route(
            "/api/v1/production/{id}",
            get(one).put(save).delete(delete_draft),
        )
        .route("/api/v1/production/{id}/post", post(post_entry))
        .route("/api/v1/production/{id}/cancel", post(cancel))
}

#[derive(sqlx::FromRow)]
struct HeaderRow {
    status: String,
    produced_on: Date,
    product_id: Uuid,
    product: String,
    quantity: i32,
    expiry_date: Option<Date>,
    lot_id: Option<Uuid>,
    lot_quantity: Option<i32>,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
    cost_currency: Option<String>,
    unit_cost_orig: Option<Decimal>,
    notes: Option<String>,
    cancel_reason: Option<String>,
    created_by: String,
}

/// Üretim girişini okur; `show_cost` değilse maliyet alanı boş döner.
async fn load(
    connection: &mut PgConnection,
    id: Uuid,
    show_cost: bool,
) -> Result<Option<ProductionEntry>, ApiError> {
    let header: Option<HeaderRow> = sqlx::query_as(
        "SELECT e.status, e.produced_on, e.product_id,
                p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code AS product,
                e.quantity, e.expiry_date, e.lot_id, b.quantity AS lot_quantity,
                e.unit_cost_try, e.unit_cost_eur, e.cost_currency, e.unit_cost_orig, e.notes,
                e.cancel_reason, u.display_name AS created_by
           FROM production_entries e
           JOIN products p ON p.id = e.product_id
           JOIN users u ON u.id = e.created_by
           LEFT JOIN lot_balances b ON b.lot_id = e.lot_id
          WHERE e.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(row) = header else {
        return Ok(None);
    };
    let materials: Vec<(Uuid, i32, String, Option<Date>)> = sqlx::query_as(
        "SELECT i.lot_id, i.quantity, p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                l.expiry_date
           FROM production_inputs i
           JOIN lots l ON l.id = i.lot_id
           JOIN products p ON p.id = l.product_id
          WHERE i.entry_id = $1
          ORDER BY p.name COLLATE \"tr-x-icu\", l.expiry_date NULLS LAST",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let manual = match (&row.cost_currency, row.unit_cost_orig) {
        (Some(currency), Some(unit_cost)) => Some(ManualCost {
            currency: currency_of(currency)?,
            unit_cost: unit_cost.normalize(),
        }),
        _ => None,
    };
    let count = |n: i32| u32::try_from(n).unwrap_or_default();
    Ok(Some(ProductionEntry {
        id,
        status: status_of(&row.status)?,
        produced_on: row.produced_on,
        product_id: row.product_id,
        product: row.product,
        quantity: count(row.quantity),
        expiry_date: row.expiry_date,
        notes: row.notes,
        materials: materials
            .into_iter()
            .map(
                |(lot_id, quantity, product, expiry)| ProductionMaterialView {
                    material: ProductionMaterial {
                        lot_id,
                        quantity: count(quantity),
                    },
                    product,
                    expiry_date: expiry,
                },
            )
            .collect(),
        manual: manual.is_some(),
        lot_id: row.lot_id,
        lot_quantity: row.lot_quantity.map(count),
        cost: show_cost.then(|| ProductionCostView {
            manual,
            unit_cost_try: row.unit_cost_try.normalize(),
            unit_cost_eur: row.unit_cost_eur.normalize(),
        }),
        cancel_reason: row.cancel_reason,
        created_by: row.created_by,
    }))
}

async fn one(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<ProductionEntry>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id, user.can(Permission::CostView))
        .await?
        .ok_or_else(crate::error::missing::production_entry)
        .map(Json)
}

/// Son üretim girişleri: taslaklar önce, sonra tarihe göre yeniden eskiye.
async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<ProductionEntry>>, ApiError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM production_entries
          ORDER BY status = 'draft' DESC, produced_on DESC, created_at DESC LIMIT 200",
    )
    .fetch_all(&state.db)
    .await?;
    let show_cost = user.can(Permission::CostView);
    let mut connection = state.db.acquire().await?;
    let mut entries = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(entry) = load(&mut connection, id, show_cost).await? {
            entries.push(entry);
        }
    }
    Ok(Json(entries))
}

/// Girdinin denetimi; temizlenmiş notu döndürür.
async fn validate(
    connection: &mut PgConnection,
    input: &ProductionInput,
) -> Result<Option<String>, ApiError> {
    let notes = input::optional(input.notes.clone());
    let mut errors = input::Errors::default();
    if input.quantity == 0 || Quantity::new(input.quantity).is_err() {
        errors.add("quantity", "Üretilen miktar artı tam sayı olmalı.");
    }
    let product: Option<(String, bool, bool)> =
        sqlx::query_as("SELECT kind, expiry_tracked, is_active FROM products WHERE id = $1")
            .bind(input.product_id)
            .fetch_optional(&mut *connection)
            .await?;
    match product {
        None => errors.add("product_id", "Ürün bulunamadı."),
        Some((kind, _, _)) if kind != "goods" => {
            errors.add("product_id", "Hizmet stok tutmaz; stoklu bir mal seçin.");
        }
        Some((_, _, false)) => errors.add("product_id", "Ürün pasif."),
        Some((_, true, _)) if input.expiry_date.is_none() => {
            errors.add("expiry_date", "Bu ürünün SKT'si izleniyor: SKT'yi girin.");
        }
        Some(_) => {}
    }
    let mut seen = HashSet::new();
    for (index, material) in input.materials.iter().enumerate() {
        let field = format!("materials[{index}]");
        if material.quantity == 0 || Quantity::new(material.quantity).is_err() {
            errors.add(&field, "Malzeme miktarı artı tam sayı olmalı.");
        }
        if !seen.insert(material.lot_id) {
            errors.add(&field, "Aynı parti iki kez seçilmiş.");
        }
    }
    let lot_ids: Vec<Uuid> = input.materials.iter().map(|m| m.lot_id).collect();
    let known: Vec<Uuid> = sqlx::query_scalar("SELECT id FROM lots WHERE id = ANY($1)")
        .bind(&lot_ids)
        .fetch_all(&mut *connection)
        .await?;
    if known.len() != seen.len() {
        errors.add("materials", "Seçilen partilerden biri bulunamadı.");
    }
    match (&input.manual_cost, input.materials.is_empty()) {
        (None, true) => errors.add(
            "manual_cost",
            "Malzeme seçilmediyse birim maliyeti girin (malzeme seçilirse maliyet onlardan hesaplanır).",
        ),
        (Some(_), false) => errors.add(
            "manual_cost",
            "Malzeme seçildiğinde maliyet partilerden hesaplanır; elle maliyet girilmez.",
        ),
        (Some(cost), true) => {
            if cost.unit_cost.is_sign_negative() && !cost.unit_cost.is_zero() {
                errors.add("manual_cost", "Birim maliyet eksi olamaz.");
            } else if UnitPrice::new(cost.unit_cost, cost.currency).is_err() {
                errors.add(
                    "manual_cost",
                    "Birim maliyet en çok dört ondalık basamak taşıyabilir.",
                );
            }
        }
        (None, false) => {}
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;
    Ok(notes)
}

/// Taslağı ekler ya da günceller. Kesinleşmiş giriş değişmez.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<ProductionInput>,
) -> Result<(StatusCode, Json<ProductionEntry>), ApiError> {
    let mut tx = state.db.begin().await?;
    let old = load(&mut tx, id, true).await?;
    if old
        .as_ref()
        .is_some_and(|o| o.status != DocumentStatus::Draft)
    {
        return Err(ApiError::Conflict(
            "Kesinleşmiş üretim girişi değişmez; iptal edip yenisini girin.".to_owned(),
        ));
    }
    let notes = validate(&mut tx, &input).await?;
    let (currency, unit_cost) = match input.manual_cost {
        Some(cost) => (Some(cost.currency.code()), Some(cost.unit_cost.normalize())),
        None => (None, None),
    };
    if old.is_none() {
        sqlx::query(
            "INSERT INTO production_entries (id, produced_on, product_id, quantity, expiry_date,
                                             unit_cost_try, unit_cost_eur, cost_currency,
                                             unit_cost_orig, notes, created_by)
             VALUES ($1, $2, $3, $4, $5, 0, 0, $6, $7, $8, $9)",
        )
        .bind(id)
        .bind(input.produced_on)
        .bind(input.product_id)
        .bind(input.quantity as i32)
        .bind(input.expiry_date)
        .bind(currency)
        .bind(unit_cost)
        .bind(&notes)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE production_entries
                SET produced_on = $2, product_id = $3, quantity = $4, expiry_date = $5,
                    cost_currency = $6, unit_cost_orig = $7, notes = $8
              WHERE id = $1",
        )
        .bind(id)
        .bind(input.produced_on)
        .bind(input.product_id)
        .bind(input.quantity as i32)
        .bind(input.expiry_date)
        .bind(currency)
        .bind(unit_cost)
        .bind(&notes)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM production_inputs WHERE entry_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for material in &input.materials {
        sqlx::query(
            "INSERT INTO production_inputs (entry_id, lot_id, quantity) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(material.lot_id)
        .bind(material.quantity as i32)
        .execute(&mut *tx)
        .await?;
    }
    let entry = load(&mut tx, id, true)
        .await?
        .ok_or_else(crate::error::missing::production_entry)?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: if old.is_none() { "create" } else { "update" },
            entity_type: DOC,
            entity_id: Some(id),
            summary: format!(
                "Üretim taslağı kaydedildi: {} · {} adet · {}",
                entry.product,
                entry.quantity,
                format::date(entry.produced_on)
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    let mut entry = entry;
    if !user.can(Permission::CostView) {
        entry.cost = None;
    }
    Ok((status, Json(entry)))
}

async fn delete_draft(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let Some(old) = load(&mut tx, id, false).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if old.status != DocumentStatus::Draft {
        return Err(ApiError::Conflict(
            "Kesinleşmiş üretim girişi silinmez; iptal edin.".to_owned(),
        ));
    }
    sqlx::query("DELETE FROM production_entries WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: DOC,
            entity_id: Some(id),
            summary: format!(
                "Üretim taslağı silindi: {} · {} adet",
                old.product, old.quantity
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(sqlx::FromRow)]
struct LotRow {
    id: Uuid,
    expiry_date: Option<Date>,
    quantity: i32,
    cost_currency: String,
    unit_cost_orig: Decimal,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
}

/// Partiler ve bakiyeleri; bakiyeler kilitlenir.
async fn lock_lots(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<HashMap<Uuid, LotRow>, ApiError> {
    let rows: Vec<LotRow> = sqlx::query_as(
        "SELECT l.id, l.expiry_date, b.quantity, l.cost_currency, l.unit_cost_orig,
                l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE l.id = ANY($1) ORDER BY l.id FOR UPDATE OF b",
    )
    .bind(ids)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

/// Stok hareketi: `quantity` girişte artı, çıkışta eksi.
#[allow(clippy::too_many_arguments)]
async fn movement(
    connection: &mut PgConnection,
    user: &CurrentUser,
    lot_id: Uuid,
    kind: &str,
    quantity: i32,
    (cost_try, cost_eur): (Decimal, Decimal),
    id: Uuid,
    date: Date,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(Uuid::now_v7())
    .bind(lot_id)
    .bind(kind)
    .bind(quantity)
    .bind(cost_try)
    .bind(cost_eur)
    .bind(DOC)
    .bind(id)
    .bind(date)
    .bind(user.id)
    .execute(connection)
    .await?;
    Ok(())
}

/// Kesinleştirir: malzemeler stoktan çıkar, üretilen parti açılır, fiş yazılır.
async fn post_entry(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<ProductionEntry>, ApiError> {
    let show_cost = user.can(Permission::CostView);
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM production_entries WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let entry = load(&mut tx, id, true)
        .await?
        .ok_or_else(crate::error::missing::production_entry)?;
    if status != "draft" {
        let mut entry = entry;
        if !show_cost {
            entry.cost = None;
        }
        return Ok(Json(entry));
    }
    check_period(&state.db, entry.produced_on).await?;
    let quantity = Quantity::new(entry.quantity).map_err(internal)?;
    let lot_ids: Vec<Uuid> = entry.materials.iter().map(|m| m.material.lot_id).collect();
    let current = lock_lots(&mut tx, &lot_ids).await?;
    let mut issues = Vec::with_capacity(entry.materials.len());
    for material in &entry.materials {
        let lot = current
            .get(&material.material.lot_id)
            .ok_or(ApiError::NotFound)?;
        let wanted = material.material.quantity;
        if lot.quantity < wanted as i32 {
            return Err(ApiError::Conflict(format!(
                "{}: partide {} adet var, {wanted} kullanılamaz.",
                material.product, lot.quantity
            )));
        }
        if lot
            .expiry_date
            .is_some_and(|expiry| expiry < entry.produced_on)
        {
            return Err(ApiError::Conflict(format!(
                "{}: SKT'si geçmiş malzeme üretimde kullanılmaz; imha olarak çıkarın.",
                material.product
            )));
        }
        issues.push(LotIssue {
            lot_id: lot.id,
            quantity: Quantity::new(wanted).map_err(internal)?,
            unit_cost: unit_cost_of(
                &lot.cost_currency,
                lot.unit_cost_orig,
                lot.unit_cost_try,
                lot.unit_cost_eur,
            )?,
        });
    }
    let cost = match entry.cost.as_ref().and_then(|c| c.manual) {
        Some(manual) => {
            let (doc_rates, _, _) =
                rates::document_rates(&state.db, entry.produced_on, manual.currency).await?;
            let total = UnitPrice::new(manual.unit_cost, manual.currency)
                .map_err(internal)?
                .total(quantity)
                .map_err(internal)?;
            ProductionCost::Manual(doc_rates.amounts(total).map_err(internal)?)
        }
        None => ProductionCost::Materials(issues.clone()),
    };
    let lot_id = Uuid::now_v7();
    let production = Production {
        lot_id,
        quantity,
        cost,
    };
    let unit = production.unit_cost().map_err(internal)?;
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, $3, 'production', $4, $5, $6, $7, $8, $9)",
    )
    .bind(lot_id)
    .bind(entry.product_id)
    .bind(entry.expiry_date)
    .bind(id)
    .bind(entry.produced_on)
    .bind(unit.original().currency().code())
    .bind(unit.original().amount())
    .bind(unit.try_cost().amount())
    .bind(unit.eur_cost().amount())
    .execute(&mut *tx)
    .await?;
    for issue in &issues {
        let lot = &current[&issue.lot_id];
        movement(
            &mut tx,
            &user,
            issue.lot_id,
            "production_use",
            -(issue.quantity.get() as i32),
            (lot.unit_cost_try, lot.unit_cost_eur),
            id,
            entry.produced_on,
        )
        .await?;
    }
    movement(
        &mut tx,
        &user,
        lot_id,
        "production_in",
        entry.quantity as i32,
        (unit.try_cost().amount(), unit.eur_cost().amount()),
        id,
        entry.produced_on,
    )
    .await?;
    // Maliyeti sıfır olan üretimin (ör. bedelsiz malzeme) fişi yoktur.
    let total = production.total_cost().map_err(internal)?;
    if !total.try_amount.is_zero() {
        let journal = production.post().map_err(internal)?;
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date: entry.produced_on,
                description: &format!(
                    "Üretim {} · {} · {} adet",
                    format::date(entry.produced_on),
                    entry.product,
                    entry.quantity
                ),
                source_type: DOC,
                source_id: id,
            },
            &journal,
        )
        .await?;
    }
    sqlx::query(
        "UPDATE production_entries
            SET status = 'posted', lot_id = $2, unit_cost_try = $3, unit_cost_eur = $4
          WHERE id = $1",
    )
    .bind(id)
    .bind(lot_id)
    .bind(unit.try_cost().amount())
    .bind(unit.eur_cost().amount())
    .execute(&mut *tx)
    .await?;
    let materials = if issues.is_empty() {
        "malzemesiz".to_owned()
    } else {
        format!("{} malzeme partisi", issues.len())
    };
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "post",
            entity_type: DOC,
            entity_id: Some(id),
            summary: format!(
                "Üretim kesinleşti: {} · {} adet · {materials}",
                entry.product, entry.quantity
            ),
            changes: None,
        },
    )
    .await?;
    let posted = load(&mut tx, id, show_cost)
        .await?
        .ok_or_else(crate::error::missing::production_entry)?;
    tx.commit().await?;
    Ok(Json(posted))
}

/// İptal: üretilen parti stoktan çıkar, malzemeler geri döner, fiş ters kayıtla kapanır.
async fn cancel(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelDocument>,
) -> Result<Json<ProductionEntry>, ApiError> {
    let reason = cancel_reason(&user, &request)?;
    let show_cost = user.can(Permission::CostView);
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM production_entries WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let entry = load(&mut tx, id, show_cost)
        .await?
        .ok_or_else(crate::error::missing::production_entry)?;
    match status.as_str() {
        "cancelled" => return Ok(Json(entry)),
        "draft" => {
            return Err(ApiError::Conflict(
                "Taslak iptal edilmez; silin.".to_owned(),
            ));
        }
        _ => {}
    }
    check_period(&state.db, entry.produced_on).await?;
    let produced = entry
        .lot_id
        .ok_or_else(|| internal("kesinleşmiş üretimin partisi yok"))?;
    let mut ids: Vec<Uuid> = entry.materials.iter().map(|m| m.material.lot_id).collect();
    ids.push(produced);
    let current = lock_lots(&mut tx, &ids).await?;
    let lot = current.get(&produced).ok_or(ApiError::NotFound)?;
    if lot.quantity < entry.quantity as i32 {
        return Err(ApiError::Conflict(format!(
            "Üretilen partiden {} adet çıkmış (satış, eşleme ya da sayım); bu üretim iptal edilemez. Önce o işlemleri geri alın.",
            entry.quantity as i32 - lot.quantity
        )));
    }
    movement(
        &mut tx,
        &user,
        produced,
        "production_in",
        -(entry.quantity as i32),
        (lot.unit_cost_try, lot.unit_cost_eur),
        id,
        entry.produced_on,
    )
    .await?;
    for material in &entry.materials {
        let lot = current
            .get(&material.material.lot_id)
            .ok_or(ApiError::NotFound)?;
        movement(
            &mut tx,
            &user,
            lot.id,
            "production_use",
            material.material.quantity as i32,
            (lot.unit_cost_try, lot.unit_cost_eur),
            id,
            entry.produced_on,
        )
        .await?;
    }
    ledger::reverse_source(
        &mut tx,
        &user,
        DOC,
        id,
        &format!("İptal: üretim {} · {reason}", entry.product),
    )
    .await?;
    sqlx::query(
        "UPDATE production_entries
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
            entity_type: DOC,
            entity_id: Some(id),
            summary: format!(
                "Üretim iptal edildi: {} · {} adet · neden: {reason}",
                entry.product, entry.quantity
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load(&mut tx, id, show_cost)
        .await?
        .ok_or_else(crate::error::missing::production_entry)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
