//! Stok sayımı (Faz 2 3.10) ve satış dışı çıkış: hediye ve imha (Faz 2 3.9).
//!
//! Sayım taslağı eldeki partilerden başlatılır; kullanıcı sayılan miktarı yazar. Kesinleşince
//! farklar parti bazında düzeltme hareketi olur ve fiş yazılır: noksan 197 / 153, fazla
//! 153 / 397. Sayımda kayıtta olmayan bir parti bulunursa yeni parti açılır (maliyeti girilir).

use std::collections::HashMap;

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, DocumentStatus, IssueKind, IssueLine, Permission, StockCount, StockCountInput,
    StockCountLine, StockCountLineInput, StockCountSummary, StockIssue, StockIssueInput,
    StockIssueLineView,
};
use dirhem_domain::posting::{AccountRef, CountDifference, LotIssue, Post, RuleKey, StockWriteOff};
use dirhem_domain::{Quantity, format};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::purchases::status_of;
use crate::stock::unit_cost_of;
use crate::{AppState, audit, authz, input, ledger, settings};

const COUNT: &str = "stock_count";
const ISSUE: &str = "stock_issue";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/stock-counts", get(list_counts))
        .route(
            "/api/v1/stock-counts/{id}",
            get(one_count).put(save_count).delete(delete_count),
        )
        .route("/api/v1/stock-counts/{id}/start", post(start_count))
        .route("/api/v1/stock-counts/{id}/post", post(post_count))
        .route("/api/v1/stock-issues", get(list_issues))
        .route("/api/v1/stock-issues/{id}", get(one_issue).put(save_issue))
        .route("/api/v1/stock-issues/{id}/post", post(post_issue))
        .route("/api/v1/stock-issues/{id}/cancel", post(cancel_issue))
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

/// Dönem kilidi denetimi.
async fn check_lock(db: &sqlx::PgPool, date: Date) -> Result<(), ApiError> {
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

#[derive(sqlx::FromRow, Clone)]
struct LotRow {
    id: Uuid,
    product_id: Uuid,
    expiry_date: Option<Date>,
    quantity: i32,
    cost_currency: String,
    unit_cost_orig: Decimal,
    unit_cost_try: Decimal,
    unit_cost_eur: Decimal,
}

/// Partiler ve bakiyeleri; `lock` ise bakiyeler kilitlenir.
async fn lots(
    connection: &mut PgConnection,
    ids: &[Uuid],
    lock: bool,
) -> Result<HashMap<Uuid, LotRow>, ApiError> {
    let sql = if lock {
        "SELECT l.id, l.product_id, l.expiry_date, b.quantity, l.cost_currency, l.unit_cost_orig,
                l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE l.id = ANY($1) ORDER BY l.id FOR UPDATE OF b"
    } else {
        "SELECT l.id, l.product_id, l.expiry_date, b.quantity, l.cost_currency, l.unit_cost_orig,
                l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id WHERE l.id = ANY($1)"
    };
    let rows: Vec<LotRow> = sqlx::query_as(sql).bind(ids).fetch_all(connection).await?;
    Ok(rows.into_iter().map(|row| (row.id, row)).collect())
}

fn issue_of(lot: &LotRow, quantity: u32) -> Result<LotIssue, ApiError> {
    Ok(LotIssue {
        lot_id: lot.id,
        quantity: Quantity::new(quantity).map_err(internal)?,
        unit_cost: unit_cost_of(
            &lot.cost_currency,
            lot.unit_cost_orig,
            lot.unit_cost_try,
            lot.unit_cost_eur,
        )?,
    })
}

async fn movement(
    connection: &mut PgConnection,
    user: &CurrentUser,
    lot: &LotRow,
    kind: &str,
    quantity: i32,
    source: (&str, Uuid),
    date: Date,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(Uuid::now_v7())
    .bind(lot.id)
    .bind(kind)
    .bind(quantity)
    .bind(lot.unit_cost_try)
    .bind(lot.unit_cost_eur)
    .bind(source.0)
    .bind(source.1)
    .bind(date)
    .bind(user.id)
    .execute(connection)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Sayım
// ---------------------------------------------------------------------------

async fn load_count(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<StockCount>, ApiError> {
    let header: Option<(String, Date, Option<String>)> = sqlx::query_as(
        "SELECT status, counted_on, notes FROM stock_counts WHERE id = $1 AND kind = 'periodic'",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((status, counted_on, notes)) = header else {
        return Ok(None);
    };
    #[allow(clippy::type_complexity)]
    let lines: Vec<(
        Uuid,
        Uuid,
        Option<Uuid>,
        Option<Date>,
        i32,
        i32,
        Option<Decimal>,
        Option<Decimal>,
        String,
        Option<i32>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT c.id, c.product_id, c.lot_id, coalesce(c.expiry_date, lo.expiry_date),
                    c.expected_quantity, c.counted_quantity, c.unit_cost_try, c.unit_cost_eur,
                    p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                    b.quantity, lo.lot_no
               FROM stock_count_lines c
               JOIN products p ON p.id = c.product_id
               LEFT JOIN lots lo ON lo.id = c.lot_id
               LEFT JOIN lot_balances b ON b.lot_id = c.lot_id
              WHERE c.count_id = $1
              ORDER BY p.name COLLATE \"tr-x-icu\", lo.expiry_date NULLS LAST",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let status = status_of(&status)?;
    let count = |n: i32| u32::try_from(n).unwrap_or_default();
    Ok(Some(StockCount {
        id,
        status,
        counted_on,
        notes,
        lines: lines
            .into_iter()
            .map(
                |(
                    line_id,
                    product_id,
                    lot_id,
                    expiry,
                    expected,
                    counted,
                    cost_try,
                    cost_eur,
                    product,
                    balance,
                    lot_no,
                )| {
                    StockCountLine {
                        input: StockCountLineInput {
                            id: line_id,
                            product_id,
                            lot_id,
                            expiry_date: expiry,
                            counted_quantity: count(counted),
                            unit_cost_try: cost_try.map(|c| c.normalize()),
                            unit_cost_eur: cost_eur.map(|c| c.normalize()),
                        },
                        product,
                        lot_no,
                        // Taslakta beklenen bugünkü bakiyedir; kesinleşince sayım anındaki.
                        expected_quantity: if status == DocumentStatus::Draft {
                            count(balance.unwrap_or(0))
                        } else {
                            count(expected)
                        },
                    }
                },
            )
            .collect(),
    }))
}

async fn one_count(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<StockCount>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load_count(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)
        .map(Json)
}

async fn list_counts(
    State(state): State<AppState>,
) -> Result<Json<Vec<StockCountSummary>>, ApiError> {
    let rows: Vec<(Uuid, String, Date, i64, i64)> = sqlx::query_as(
        "SELECT s.id, s.status, s.counted_on,
                (SELECT count(*) FROM stock_count_lines c WHERE c.count_id = s.id),
                (SELECT count(*) FROM stock_count_lines c WHERE c.count_id = s.id
                    AND c.counted_quantity <> c.expected_quantity)
           FROM stock_counts s WHERE s.kind = 'periodic'
          ORDER BY s.status = 'draft' DESC, s.counted_on DESC LIMIT 200",
    )
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|(id, status, counted_on, lines, differences)| {
            Ok(StockCountSummary {
                id,
                status: status_of(&status)?,
                counted_on,
                line_count: u32::try_from(lines).unwrap_or_default(),
                difference_count: u32::try_from(differences).unwrap_or_default(),
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct StartCount {
    counted_on: Date,
    /// Yalnızca bu ürünler (raf başında kısmi sayım); boşsa eldeki bütün partiler.
    #[serde(default)]
    product_ids: Vec<Uuid>,
}

/// Sayım taslağını eldeki partilerden başlatır: her parti bir satır, sayılan = kayıttaki.
async fn start_count(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<StartCount>,
) -> Result<(StatusCode, Json<StockCount>), ApiError> {
    let mut tx = state.db.begin().await?;
    if let Some(existing) = load_count(&mut tx, id).await? {
        return Ok((StatusCode::OK, Json(existing)));
    }
    sqlx::query(
        "INSERT INTO stock_counts (id, kind, counted_on, created_by) VALUES ($1, 'periodic', $2, $3)",
    )
    .bind(id)
    .bind(request.counted_on)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let rows: Vec<(Uuid, Uuid, Option<Date>, i32)> = sqlx::query_as(
        "SELECT l.id, l.product_id, l.expiry_date, b.quantity
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
           JOIN products p ON p.id = l.product_id
          WHERE b.quantity > 0 AND (cardinality($1::uuid[]) = 0 OR l.product_id = ANY($1))
          ORDER BY p.name COLLATE \"tr-x-icu\", l.expiry_date NULLS LAST",
    )
    .bind(&request.product_ids)
    .fetch_all(&mut *tx)
    .await?;
    for (lot_id, product_id, expiry, quantity) in rows {
        sqlx::query(
            "INSERT INTO stock_count_lines (id, count_id, product_id, lot_id, expiry_date,
                                            expected_quantity, counted_quantity)
             VALUES ($1, $2, $3, $4, $5, $6, $6)",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(product_id)
        .bind(lot_id)
        .bind(expiry)
        .bind(quantity)
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "create",
            entity_type: COUNT,
            entity_id: Some(id),
            summary: format!("Sayım başlatıldı: {}", format::date(request.counted_on)),
            changes: None,
        },
    )
    .await?;
    let count = load_count(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(count)))
}

async fn save_count(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<StockCountInput>,
) -> Result<Json<StockCount>, ApiError> {
    let notes = input::optional(input.notes.clone());
    let mut tx = state.db.begin().await?;
    let old = load_count(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)?;
    if old.status != DocumentStatus::Draft {
        return Err(ApiError::Conflict("Kesinleşmiş sayım değişmez.".to_owned()));
    }
    let lot_ids: Vec<Uuid> = input.lines.iter().filter_map(|l| l.lot_id).collect();
    let known = lots(&mut tx, &lot_ids, false).await?;
    let mut errors = input::Errors::default();
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        match line.lot_id {
            Some(lot)
                if known
                    .get(&lot)
                    .is_none_or(|l| l.product_id != line.product_id) =>
            {
                errors.add(&field, "Parti bu ürüne ait değil.");
            }
            None if line.counted_quantity > 0
                && (line.unit_cost_try.is_none() || line.unit_cost_eur.is_none()) =>
            {
                errors.add(
                    &field,
                    "Sayımda bulunan yeni partinin TL ve EUR birim maliyetini girin.",
                );
            }
            _ => {}
        }
    }
    errors.finish()?;
    sqlx::query("UPDATE stock_counts SET counted_on = $2, notes = $3 WHERE id = $1")
        .bind(id)
        .bind(input.counted_on)
        .bind(&notes)
        .execute(&mut *tx)
        .await?;
    sqlx::query("DELETE FROM stock_count_lines WHERE count_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    for line in &input.lines {
        let expected = line
            .lot_id
            .and_then(|lot| known.get(&lot))
            .map_or(0, |l| l.quantity);
        sqlx::query(
            "INSERT INTO stock_count_lines (id, count_id, product_id, lot_id, expiry_date,
                                            expected_quantity, counted_quantity, unit_cost_try,
                                            unit_cost_eur)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
        )
        .bind(line.id)
        .bind(id)
        .bind(line.product_id)
        .bind(line.lot_id)
        .bind(line.expiry_date)
        .bind(expected)
        .bind(line.counted_quantity as i32)
        .bind(line.unit_cost_try)
        .bind(line.unit_cost_eur)
        .execute(&mut *tx)
        .await?;
    }
    let count = load_count(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)?;
    let differences = count
        .lines
        .iter()
        .filter(|l| l.input.counted_quantity != l.expected_quantity)
        .count();
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: COUNT,
            entity_id: Some(id),
            summary: format!(
                "Sayım taslağı kaydedildi: {} · {} satır, {differences} farklı",
                format::date(count.counted_on),
                count.lines.len()
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(count))
}

async fn delete_count(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let Some(old) = load_count(&mut tx, id).await? else {
        return Ok(StatusCode::NO_CONTENT);
    };
    if old.status != DocumentStatus::Draft {
        return Err(ApiError::Conflict("Kesinleşmiş sayım silinmez.".to_owned()));
    }
    sqlx::query("DELETE FROM stock_counts WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: COUNT,
            entity_id: Some(id),
            summary: format!("Taslak sayım silindi: {}", format::date(old.counted_on)),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sayımı kesinleştirir: farklar parti bazında düzeltme hareketi ve 197 / 397 fişi olur.
async fn post_count(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<StockCount>, ApiError> {
    let mut tx = state.db.begin().await?;
    let status: String = sqlx::query_scalar(
        "SELECT status FROM stock_counts WHERE id = $1 AND kind = 'periodic' FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?
    .ok_or(ApiError::NotFound)?;
    let count = load_count(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)?;
    if status != "draft" {
        return Ok(Json(count));
    }
    check_lock(&state.db, count.counted_on).await?;
    let lot_ids: Vec<Uuid> = count.lines.iter().filter_map(|l| l.input.lot_id).collect();
    let current = lots(&mut tx, &lot_ids, true).await?;

    let mut shortages = Vec::new();
    let mut surpluses = Vec::new();
    let mut differences = 0;
    for line in &count.lines {
        let counted = line.input.counted_quantity;
        match line.input.lot_id {
            Some(lot_id) => {
                let lot = current.get(&lot_id).ok_or(ApiError::NotFound)?;
                let on_hand = u32::try_from(lot.quantity).unwrap_or_default();
                // Beklenen, kesinleşme anındaki bakiyedir: sayımdan sonraki satışlar da
                // düşülmüş olur.
                sqlx::query("UPDATE stock_count_lines SET expected_quantity = $2 WHERE id = $1")
                    .bind(line.input.id)
                    .bind(lot.quantity)
                    .execute(&mut *tx)
                    .await?;
                if counted == on_hand {
                    continue;
                }
                differences += 1;
                let delta = counted as i32 - lot.quantity;
                movement(
                    &mut tx,
                    &user,
                    lot,
                    "count_adjust",
                    delta,
                    (COUNT, id),
                    count.counted_on,
                )
                .await?;
                let issue = issue_of(lot, delta.unsigned_abs())?;
                if delta < 0 {
                    shortages.push(issue);
                } else {
                    surpluses.push(issue);
                }
            }
            None if counted > 0 => {
                differences += 1;
                // Sayımda bulunan yeni parti: girilen maliyetle açılır.
                let cost_try = line.input.unit_cost_try.unwrap_or_default();
                let cost_eur = line.input.unit_cost_eur.unwrap_or_default();
                let lot_id = Uuid::now_v7();
                sqlx::query(
                    "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                                       cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur,
                                       cost_is_estimated)
                     VALUES ($1, $2, $3, 'count', $4, $5, 'EUR', $6, $7, $6, true)",
                )
                .bind(lot_id)
                .bind(line.input.product_id)
                .bind(line.input.expiry_date)
                .bind(id)
                .bind(count.counted_on)
                .bind(cost_eur)
                .bind(cost_try)
                .execute(&mut *tx)
                .await?;
                sqlx::query("UPDATE stock_count_lines SET lot_id = $2 WHERE id = $1")
                    .bind(line.input.id)
                    .bind(lot_id)
                    .execute(&mut *tx)
                    .await?;
                let lot = LotRow {
                    id: lot_id,
                    product_id: line.input.product_id,
                    expiry_date: line.input.expiry_date,
                    quantity: 0,
                    cost_currency: "EUR".to_owned(),
                    unit_cost_orig: cost_eur,
                    unit_cost_try: cost_try,
                    unit_cost_eur: cost_eur,
                };
                movement(
                    &mut tx,
                    &user,
                    &lot,
                    "count_adjust",
                    counted as i32,
                    (COUNT, id),
                    count.counted_on,
                )
                .await?;
                surpluses.push(issue_of(&lot, counted)?);
            }
            None => {}
        }
    }
    if !shortages.is_empty() || !surpluses.is_empty() {
        let entry = CountDifference {
            shortages,
            surpluses,
        }
        .post()
        .map_err(internal)?;
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date: count.counted_on,
                description: &format!("Sayım farkı {}", format::date(count.counted_on)),
                source_type: COUNT,
                source_id: id,
            },
            &entry,
        )
        .await?;
    }
    sqlx::query("UPDATE stock_counts SET status = 'posted', posted_at = now(), posted_by = $2 WHERE id = $1")
        .bind(id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "post",
            entity_type: COUNT,
            entity_id: Some(id),
            summary: format!(
                "Sayım kesinleşti: {} · {} satır, {differences} farklı",
                format::date(count.counted_on),
                count.lines.len()
            ),
            changes: None,
        },
    )
    .await?;
    let posted = load_count(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_count)?;
    tx.commit().await?;
    Ok(Json(posted))
}

// ---------------------------------------------------------------------------
// Hediye ve imha
// ---------------------------------------------------------------------------

async fn load_issue(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Option<StockIssue>, ApiError> {
    #[allow(clippy::type_complexity)]
    let header: Option<(
        String,
        String,
        Date,
        Option<Uuid>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT s.status, s.kind, s.issued_on, s.recipient_id, p.name, s.notes, s.cancel_reason
               FROM stock_issues s LEFT JOIN parties p ON p.id = s.recipient_id WHERE s.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some((status, kind, issued_on, recipient_id, recipient_name, notes, cancel_reason)) =
        header
    else {
        return Ok(None);
    };
    let lines: Vec<(Uuid, i32, String, Option<Date>)> = sqlx::query_as(
        "SELECT l.lot_id, l.quantity, p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                lo.expiry_date
           FROM stock_issue_lines l JOIN lots lo ON lo.id = l.lot_id
           JOIN products p ON p.id = lo.product_id
          WHERE l.issue_id = $1 ORDER BY p.name COLLATE \"tr-x-icu\"",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    Ok(Some(StockIssue {
        id,
        status: status_of(&status)?,
        kind: if kind == "giveaway" {
            IssueKind::Giveaway
        } else {
            IssueKind::Disposal
        },
        issued_on,
        recipient_id,
        recipient_name,
        notes,
        cancel_reason,
        lines: lines
            .into_iter()
            .map(|(lot_id, quantity, product, expiry)| StockIssueLineView {
                line: IssueLine {
                    lot_id,
                    quantity: u32::try_from(quantity).unwrap_or_default(),
                },
                product,
                expiry_date: expiry,
            })
            .collect(),
    }))
}

/// Son çıkışlar (taslaklar önce).
async fn list_issues(State(state): State<AppState>) -> Result<Json<Vec<StockIssue>>, ApiError> {
    let ids: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM stock_issues ORDER BY status = 'draft' DESC, issued_on DESC, created_at DESC
          LIMIT 200",
    )
    .fetch_all(&state.db)
    .await?;
    let mut connection = state.db.acquire().await?;
    let mut issues = Vec::with_capacity(ids.len());
    for id in ids {
        if let Some(issue) = load_issue(&mut connection, id).await? {
            issues.push(issue);
        }
    }
    Ok(Json(issues))
}

async fn one_issue(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<StockIssue>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load_issue(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)
        .map(Json)
}

async fn save_issue(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<StockIssueInput>,
) -> Result<(StatusCode, Json<StockIssue>), ApiError> {
    let notes = input::optional(input.notes.clone());
    let mut tx = state.db.begin().await?;
    let old = load_issue(&mut tx, id).await?;
    if old
        .as_ref()
        .is_some_and(|o| o.status != DocumentStatus::Draft)
    {
        return Err(ApiError::Conflict(
            "Kesinleşmiş çıkış değişmez; iptal edin.".to_owned(),
        ));
    }
    let mut errors = input::Errors::default();
    if input.lines.is_empty() {
        errors.add("lines", "En az bir parti seçin.");
    }
    if input.kind == IssueKind::Giveaway && input.recipient_id.is_none() {
        errors.add("recipient_id", "Hediyenin kime verildiğini seçin.");
    }
    errors.max_len_opt("notes", notes.as_ref(), "Not", 500);
    errors.finish()?;
    if old.is_none() {
        sqlx::query(
            "INSERT INTO stock_issues (id, kind, issued_on, recipient_id, notes, created_by)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(match input.kind {
            IssueKind::Giveaway => "giveaway",
            IssueKind::Disposal => "disposal",
        })
        .bind(input.issued_on)
        .bind(input.recipient_id)
        .bind(&notes)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE stock_issues SET kind = $2, issued_on = $3, recipient_id = $4, notes = $5 WHERE id = $1",
        )
        .bind(id)
        .bind(match input.kind {
            IssueKind::Giveaway => "giveaway",
            IssueKind::Disposal => "disposal",
        })
        .bind(input.issued_on)
        .bind(input.recipient_id)
        .bind(&notes)
        .execute(&mut *tx)
        .await?;
        sqlx::query("DELETE FROM stock_issue_lines WHERE issue_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for line in &input.lines {
        sqlx::query(
            "INSERT INTO stock_issue_lines (issue_id, lot_id, quantity) VALUES ($1, $2, $3)",
        )
        .bind(id)
        .bind(line.lot_id)
        .bind(line.quantity as i32)
        .execute(&mut *tx)
        .await?;
    }
    let issue = load_issue(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(issue)))
}

fn kind_label(kind: IssueKind) -> &'static str {
    match kind {
        IssueKind::Giveaway => "Hediye",
        IssueKind::Disposal => "İmha",
    }
}

async fn post_issue(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<StockIssue>, ApiError> {
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM stock_issues WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let issue = load_issue(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)?;
    if status != "draft" {
        return Ok(Json(issue));
    }
    check_lock(&state.db, issue.issued_on).await?;
    let ids: Vec<Uuid> = issue.lines.iter().map(|l| l.line.lot_id).collect();
    let current = lots(&mut tx, &ids, true).await?;
    let mut issues = Vec::new();
    for line in &issue.lines {
        let lot = current.get(&line.line.lot_id).ok_or(ApiError::NotFound)?;
        if lot.quantity < line.line.quantity as i32 {
            return Err(ApiError::Conflict(format!(
                "{}: partide {} adet var, {} çıkarılamaz.",
                line.product, lot.quantity, line.line.quantity
            )));
        }
        if issue.kind == IssueKind::Giveaway
            && lot
                .expiry_date
                .is_some_and(|expiry| expiry < issue.issued_on)
        {
            return Err(ApiError::Conflict(format!(
                "{}: SKT'si geçmiş mal hediye edilmez; imha olarak çıkarın.",
                line.product
            )));
        }
        movement(
            &mut tx,
            &user,
            lot,
            match issue.kind {
                IssueKind::Giveaway => "giveaway",
                IssueKind::Disposal => "disposal",
            },
            -(line.line.quantity as i32),
            (ISSUE, id),
            issue.issued_on,
        )
        .await?;
        issues.push(issue_of(lot, line.line.quantity)?);
    }
    let entry = StockWriteOff {
        expense_account: AccountRef::Rule(match issue.kind {
            IssueKind::Giveaway => RuleKey::StockGiveaway,
            IssueKind::Disposal => RuleKey::StockDisposal,
        }),
        issues,
    }
    .post()
    .map_err(internal)?;
    let description = format!(
        "{} {}{}",
        kind_label(issue.kind),
        format::date(issue.issued_on),
        issue
            .recipient_name
            .as_ref()
            .map(|n| format!(" · {n}"))
            .unwrap_or_default()
    );
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: issue.issued_on,
            description: &description,
            source_type: ISSUE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    sqlx::query("UPDATE stock_issues SET status = 'posted' WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "post",
            entity_type: ISSUE,
            entity_id: Some(id),
            summary: format!("Stoktan çıkış: {description} · {} parti", issue.lines.len()),
            changes: None,
        },
    )
    .await?;
    let posted = load_issue(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)?;
    tx.commit().await?;
    Ok(Json(posted))
}

#[derive(Deserialize)]
struct CancelRequest {
    reason: String,
}

async fn cancel_issue(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CancelRequest>,
) -> Result<Json<StockIssue>, ApiError> {
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "İptal nedeni", 500);
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM stock_issues WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    let issue = load_issue(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)?;
    match status.as_str() {
        "cancelled" => return Ok(Json(issue)),
        "draft" => return Err(ApiError::Conflict("Taslak iptal edilmez.".to_owned())),
        _ => {}
    }
    check_lock(&state.db, issue.issued_on).await?;
    let ids: Vec<Uuid> = issue.lines.iter().map(|l| l.line.lot_id).collect();
    let current = lots(&mut tx, &ids, true).await?;
    for line in &issue.lines {
        let lot = current.get(&line.line.lot_id).ok_or(ApiError::NotFound)?;
        // Aynı tür, artı miktarla: çıkışın geri alınması.
        movement(
            &mut tx,
            &user,
            lot,
            match issue.kind {
                IssueKind::Giveaway => "giveaway",
                IssueKind::Disposal => "disposal",
            },
            line.line.quantity as i32,
            (ISSUE, id),
            issue.issued_on,
        )
        .await?;
    }
    ledger::reverse_source(
        &mut tx,
        &user,
        ISSUE,
        id,
        &format!("İptal: {} · {reason}", kind_label(issue.kind)),
    )
    .await?;
    sqlx::query(
        "UPDATE stock_issues SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2,
                cancel_reason = $3 WHERE id = $1",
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
            entity_type: ISSUE,
            entity_id: Some(id),
            summary: format!(
                "Stoktan çıkış iptal edildi: {} · neden: {reason}",
                kind_label(issue.kind)
            ),
            changes: None,
        },
    )
    .await?;
    let cancelled = load_issue(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::stock_issue)?;
    tx.commit().await?;
    Ok(Json(cancelled))
}
