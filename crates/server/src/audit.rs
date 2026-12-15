//! Denetim izi: kim, ne zaman, neyi değiştirdi (PLAN.md ilke 13).
//!
//! Kayıt, değişikliğin kendisiyle aynı transaction içinde yazılır: değişiklik varsa izi de
//! vardır, iz varsa değişiklik de yapılmıştır. Tablo yalnızca ekleme kabul eder.

use std::net::IpAddr;

use axum::extract::{Query, State};
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{AuditEntry, AuditPage, CurrentUser, FieldChange, Permission};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::ApiError;
use crate::{AppState, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/v1/audit", get(list))
}

tokio::task_local! {
    /// İsteği gönderen cihazın adresi. Oturum katmanı (`auth::require_session`) her istek için
    /// kurar; `record` buradan okur, böylece uçların imzası değişmez.
    pub static CLIENT_IP: Option<IpAddr>;
}

pub(crate) fn client_ip() -> Option<IpAddr> {
    CLIENT_IP.try_with(|ip| *ip).ok().flatten()
}

pub struct Entry {
    /// `create`, `update`, `cancel` …
    pub action: &'static str,
    /// `product`, `party`, `sales_invoice` …
    pub entity_type: &'static str,
    /// Kaydın kimliği; tek satırlık ayarlar ve kurlar gibi kimliksiz kayıtlarda yok.
    pub entity_id: Option<Uuid>,
    /// Değişiklik geçmişi ekranında görünen cümle.
    pub summary: String,
    /// Değişen alanlar: `{"alan": [eski, yeni]}`.
    pub changes: Option<Value>,
}

pub async fn record(
    connection: &mut PgConnection,
    user: &CurrentUser,
    entry: Entry,
) -> Result<(), sqlx::Error> {
    sqlx::query(
        "INSERT INTO audit_log (user_id, action, entity_type, entity_id, summary, changes, ip)
         VALUES ($1, $2, $3, $4, $5, $6, $7::inet)",
    )
    .bind(user.id)
    .bind(entry.action)
    .bind(entry.entity_type)
    .bind(entry.entity_id)
    .bind(entry.summary)
    .bind(entry.changes)
    .bind(client_ip().map(|ip| ip.to_string()))
    .execute(connection)
    .await?;
    Ok(())
}

/// İzi yazılan kart.
pub struct Card<'a> {
    /// `product`, `party` …
    pub entity_type: &'static str,
    pub entity_id: Option<Uuid>,
    /// Cümlenin öznesi: "Ürün", "Cari".
    pub noun: &'a str,
    /// Kartın görünen adı: "100 MM DISH · DSH-100".
    pub label: &'a str,
}

/// Bir kartın eklenmesini ya da değiştirilmesini iz olarak yazar.
///
/// `old` yoksa kart yeni eklenmiştir. Varsa yalnızca değişen alanlar yazılır; hiçbir alan
/// değişmediyse iz de yazılmaz (aynı isteğin tekrarı geçmişi kirletmez).
pub async fn record_save<T: Serialize>(
    connection: &mut PgConnection,
    user: &CurrentUser,
    card: Card<'_>,
    old: Option<&T>,
    new: &T,
) -> Result<(), sqlx::Error> {
    let Card {
        entity_type,
        entity_id,
        noun,
        label,
    } = card;
    let entry = match old {
        None => Entry {
            action: "create",
            entity_type,
            entity_id,
            summary: format!("{noun} eklendi: {label}"),
            changes: None,
        },
        Some(old) => {
            let Some(changes) = diff(old, new) else {
                return Ok(());
            };
            Entry {
                action: "update",
                entity_type,
                entity_id,
                summary: format!("{noun} değiştirildi: {label}"),
                changes: Some(changes),
            }
        }
    };
    record(connection, user, entry).await
}

/// İki kaydın farkı: değişen her alan için `[eski, yeni]`. Fark yoksa `None`.
pub fn diff<T: Serialize>(old: &T, new: &T) -> Option<Value> {
    let (Ok(Value::Object(old)), Ok(Value::Object(new))) =
        (serde_json::to_value(old), serde_json::to_value(new))
    else {
        return None;
    };
    let mut changes = Map::new();
    for (field, new_value) in &new {
        let old_value = old.get(field).unwrap_or(&Value::Null);
        if old_value != new_value {
            changes.insert(
                field.clone(),
                Value::Array(vec![old_value.clone(), new_value.clone()]),
            );
        }
    }
    (!changes.is_empty()).then_some(Value::Object(changes))
}

#[derive(Deserialize)]
struct ListQuery {
    entity_type: Option<String>,
    entity_id: Option<Uuid>,
    user_id: Option<Uuid>,
    action: Option<String>,
    /// `YYYY-MM-DD`, firmanın saat dilimine göre; dahil.
    from: Option<String>,
    /// `YYYY-MM-DD`, dahil.
    to: Option<String>,
    /// Bu kimlikten eski kayıtlar (sayfalama).
    before: Option<i64>,
    limit: Option<u32>,
}

#[derive(sqlx::FromRow)]
struct Row {
    id: i64,
    at: String,
    user_name: Option<String>,
    action: String,
    entity_type: String,
    entity_id: Option<Uuid>,
    summary: String,
    reason: Option<String>,
    changes: Option<Value>,
}

/// Değişiklik geçmişi. Bir kartın kendi geçmişini (`entity_type` + `entity_id`) oturumu açık
/// herkes görür; genel akış `audit.view` izni ister.
async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<ListQuery>,
) -> Result<Json<AuditPage>, ApiError> {
    let single_card = query.entity_type.is_some() && query.entity_id.is_some();
    if !single_card {
        authz::require(&user, Permission::AuditView)?;
    }
    let mut errors = input::Errors::default();
    let from = parse_date(&mut errors, "from", query.from.as_deref());
    let to = parse_date(&mut errors, "to", query.to.as_deref());
    errors.finish()?;
    let limit = i64::from(query.limit.unwrap_or(50).clamp(1, 200));

    let rows: Vec<Row> = sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
         )
         SELECT a.id,
                to_char(a.occurred_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI') AS at,
                u.display_name AS user_name,
                a.action, a.entity_type, a.entity_id, a.summary, a.reason, a.changes
           FROM audit_log a
           CROSS JOIN zone
           LEFT JOIN users u ON u.id = a.user_id
          WHERE ($1::text IS NULL OR a.entity_type = $1)
            AND ($2::uuid IS NULL OR a.entity_id = $2)
            AND ($3::uuid IS NULL OR a.user_id = $3)
            AND ($4::text IS NULL OR a.action = $4)
            AND ($5::date IS NULL OR a.occurred_at >= $5::timestamp AT TIME ZONE zone.tz)
            AND ($6::date IS NULL OR a.occurred_at < ($6 + 1)::timestamp AT TIME ZONE zone.tz)
            AND ($7::bigint IS NULL OR a.id < $7)
          ORDER BY a.id DESC
          LIMIT $8",
    )
    .bind(&query.entity_type)
    .bind(query.entity_id)
    .bind(query.user_id)
    .bind(&query.action)
    .bind(from)
    .bind(to)
    .bind(query.before)
    .bind(limit + 1)
    .fetch_all(&state.db)
    .await?;

    let more = rows.len() as i64 > limit;
    let entries: Vec<AuditEntry> = rows
        .into_iter()
        .take(limit as usize)
        .map(|row| AuditEntry {
            id: row.id,
            at: row.at,
            user: row.user_name,
            action: row.action,
            entity_type: row.entity_type,
            entity_id: row.entity_id,
            summary: row.summary,
            reason: row.reason,
            changes: field_changes(row.changes),
        })
        .collect();
    let next_before = more.then(|| entries.last().map(|e| e.id)).flatten();
    Ok(Json(AuditPage {
        entries,
        next_before,
    }))
}

/// `{"alan": [eski, yeni]}` → alan sırasıyla liste.
fn field_changes(changes: Option<Value>) -> Vec<FieldChange> {
    let Some(Value::Object(map)) = changes else {
        return Vec::new();
    };
    map.into_iter()
        .map(|(field, pair)| {
            let (old, new) = match pair {
                Value::Array(mut pair) if pair.len() == 2 => {
                    let new = pair.pop().unwrap_or(Value::Null);
                    (pair.pop().unwrap_or(Value::Null), new)
                }
                other => (Value::Null, other),
            };
            FieldChange { field, old, new }
        })
        .collect()
}

fn parse_date(errors: &mut input::Errors, field: &str, text: Option<&str>) -> Option<Date> {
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

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn diff_lists_only_the_fields_that_changed() {
        let old = json!({"name": "LAM", "brand": null, "is_active": true});
        let new = json!({"name": "LAM 76×26", "brand": "Marka", "is_active": true});
        assert_eq!(
            diff(&old, &new),
            Some(json!({"name": ["LAM", "LAM 76×26"], "brand": [null, "Marka"]}))
        );
    }

    #[test]
    fn diff_of_identical_records_is_nothing() {
        let record = json!({"name": "LAM", "is_active": true});
        assert_eq!(diff(&record, &record), None);
    }
}
