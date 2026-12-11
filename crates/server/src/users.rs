//! Kullanıcılar ve roller (PLAN.md 6.11). Yalnızca `user.manage` izni olan değiştirir.
//!
//! Kendini kilitleme yoktur: her değişiklikten sonra en az bir aktif kullanıcı
//! `user.manage` iznine sahip olmalıdır; yoksa değişiklik geri alınır.

use axum::extract::{Path, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, Permission, Role, RoleInput, UserInput, UserSummary};
use serde::Serialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::admin::{MIN_PASSWORD_LENGTH, is_valid_username};
use crate::auth::password;
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/users", get(list_users))
        .route("/api/v1/users/{id}", axum::routing::put(save_user))
        .route("/api/v1/roles", get(list_roles))
        .route("/api/v1/roles/{id}", axum::routing::put(save_role))
}

// ---------------------------------------------------------------------------
// Kullanıcılar
// ---------------------------------------------------------------------------

/// Kullanıcı listesi. Değişiklik geçmişini süzmek için `audit.view` izni olan da görür.
async fn list_users(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<UserSummary>>, ApiError> {
    if !user.can(Permission::AuditView) {
        authz::require(&user, Permission::UserManage)?;
    }
    let rows: Vec<UserRow> = sqlx::query_as(
        "WITH zone AS (
                 SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
             )
             SELECT u.id, u.username, u.display_name, u.role_id, r.name AS role, u.is_active,
                    coalesce(u.locked_until > now(), false) AS locked,
                    (SELECT to_char(max(s.last_seen_at) AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI')
                       FROM sessions s WHERE s.user_id = u.id) AS last_seen
               FROM users u
               JOIN roles r ON r.id = u.role_id
              CROSS JOIN zone
              ORDER BY u.is_active DESC, u.display_name COLLATE \"tr-x-icu\"",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| UserSummary {
                id: row.id,
                username: row.username,
                display_name: row.display_name,
                role_id: row.role_id,
                role: row.role,
                is_active: row.is_active,
                locked: row.locked,
                last_seen: row.last_seen,
            })
            .collect(),
    ))
}

#[derive(sqlx::FromRow)]
struct UserRow {
    id: Uuid,
    username: String,
    display_name: String,
    role_id: Uuid,
    role: String,
    is_active: bool,
    locked: bool,
    last_seen: Option<String>,
}

/// Denetim izine yazılan kullanıcı alanları. Parola hiçbir biçimde ize girmez.
#[derive(Serialize)]
struct AuditedUser<'a> {
    username: &'a str,
    display_name: &'a str,
    role: &'a str,
    is_active: bool,
}

async fn save_user(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<UserInput>,
) -> Result<(StatusCode, Json<UserSummary>), ApiError> {
    authz::require(&user, Permission::UserManage)?;
    let mut input = input;
    input.username = input.username.trim().to_lowercase();
    input.display_name = input.display_name.trim().to_owned();
    input.new_password = input.new_password.filter(|p| !p.is_empty());

    let mut tx = state.db.begin().await?;
    let old: Option<(String, String, String, bool)> = sqlx::query_as(
        "SELECT u.username, u.display_name, r.name, u.is_active
           FROM users u JOIN roles r ON r.id = u.role_id
          WHERE u.id = $1 FOR UPDATE OF u",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let role: Option<String> = sqlx::query_scalar("SELECT name FROM roles WHERE id = $1")
        .bind(input.role_id)
        .fetch_optional(&mut *tx)
        .await?;

    let mut errors = input::Errors::default();
    if !is_valid_username(&input.username) {
        errors.add(
            "username",
            "Kullanıcı adı 3–32 karakter olmalı: küçük harf (Türkçe harf olmadan), rakam, nokta, tire ya da alt çizgi.",
        );
    }
    errors.required("display_name", &input.display_name, "Görünen ad", 100);
    if role.is_none() {
        errors.add("role_id", "Bir rol seçin.");
    }
    match &input.new_password {
        None if old.is_none() => errors.add("new_password", "Yeni kullanıcıya parola verin."),
        Some(password) if password.chars().count() < MIN_PASSWORD_LENGTH => errors.add(
            "new_password",
            format!("Parola en az {MIN_PASSWORD_LENGTH} karakter olmalı."),
        ),
        _ => {}
    }
    if id == user.id && !input.is_active {
        errors.add("is_active", "Kendi hesabınızı pasife alamazsınız.");
    }
    errors.finish()?;
    let role = role.unwrap_or_default();

    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM users WHERE lower(username) = $2 AND id <> $1)",
    )
    .bind(id)
    .bind(&input.username)
    .fetch_one(&mut *tx)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "\"{}\" kullanıcı adı başka bir kullanıcıda.",
            input.username
        )));
    }

    let password_hash = match input.new_password.clone() {
        Some(password) => Some(
            tokio::task::spawn_blocking(move || password::hash(&password))
                .await
                .map_err(ApiError::internal)?
                .map_err(ApiError::internal)?,
        ),
        None => None,
    };

    if old.is_none() {
        sqlx::query(
            "INSERT INTO users (id, username, display_name, password_hash, role_id, is_active)
             VALUES ($1, $2, $3, $4, $5, $6)",
        )
        .bind(id)
        .bind(&input.username)
        .bind(&input.display_name)
        .bind(&password_hash)
        .bind(input.role_id)
        .bind(input.is_active)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE users SET username = $2, display_name = $3, role_id = $4, is_active = $5
              WHERE id = $1",
        )
        .bind(id)
        .bind(&input.username)
        .bind(&input.display_name)
        .bind(input.role_id)
        .bind(input.is_active)
        .execute(&mut *tx)
        .await?;
        if let Some(hash) = &password_hash {
            sqlx::query(
                "UPDATE users SET password_hash = $2, failed_logins = 0, locked_until = NULL
                  WHERE id = $1",
            )
            .bind(id)
            .bind(hash)
            .execute(&mut *tx)
            .await?;
        }
        // Parolası değişen ya da pasife alınan kullanıcının açık oturumları kapanır.
        // Kendi parolasını değiştiren yönetici oturumunu korur.
        if (password_hash.is_some() && id != user.id) || !input.is_active {
            sqlx::query(
                "UPDATE sessions SET revoked_at = now() WHERE user_id = $1 AND revoked_at IS NULL",
            )
            .bind(id)
            .execute(&mut *tx)
            .await?;
        }
    }
    ensure_an_admin_remains(&mut tx).await?;

    let label = format!("{} ({})", input.display_name, input.username);
    let audited = AuditedUser {
        username: &input.username,
        display_name: &input.display_name,
        role: &role,
        is_active: input.is_active,
    };
    let old_audited = old
        .as_ref()
        .map(|(username, display_name, role, is_active)| AuditedUser {
            username,
            display_name,
            role,
            is_active: *is_active,
        });
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "user",
            entity_id: Some(id),
            noun: "Kullanıcı",
            label: &label,
        },
        old_audited.as_ref(),
        &audited,
    )
    .await?;
    if old.is_some() && password_hash.is_some() {
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "password_reset",
                entity_type: "user",
                entity_id: Some(id),
                summary: format!("Parola sıfırlandı: {label}"),
                changes: None,
            },
        )
        .await?;
    }
    tx.commit().await?;

    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((
        status,
        Json(UserSummary {
            id,
            username: input.username,
            display_name: input.display_name,
            role_id: input.role_id,
            role,
            is_active: input.is_active,
            locked: false,
            last_seen: None,
        }),
    ))
}

/// Değişiklikten sonra kullanıcıları yönetebilen aktif biri kalmalı.
async fn ensure_an_admin_remains(connection: &mut PgConnection) -> Result<(), ApiError> {
    let admins: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM users u
           JOIN role_permissions p ON p.role_id = u.role_id AND p.permission = $1
          WHERE u.is_active",
    )
    .bind(Permission::UserManage.as_str())
    .fetch_one(connection)
    .await?;
    if admins == 0 {
        return Err(ApiError::Conflict(
            "Kullanıcıları yönetebilen en az bir aktif kullanıcı kalmalı.".to_owned(),
        ));
    }
    Ok(())
}

// ---------------------------------------------------------------------------
// Roller
// ---------------------------------------------------------------------------

async fn list_roles(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<Role>>, ApiError> {
    authz::require(&user, Permission::UserManage)?;
    load_roles(&mut *state.db.acquire().await?, None)
        .await
        .map(Json)
}

async fn load_roles(
    connection: &mut PgConnection,
    only: Option<Uuid>,
) -> Result<Vec<Role>, ApiError> {
    let rows: Vec<(Uuid, String, bool, Vec<String>, i64)> = sqlx::query_as(
        "SELECT r.id, r.name, r.is_system,
                ARRAY(SELECT permission FROM role_permissions WHERE role_id = r.id),
                (SELECT count(*) FROM users u WHERE u.role_id = r.id AND u.is_active)
           FROM roles r
          WHERE $1::uuid IS NULL OR r.id = $1
          ORDER BY r.is_system DESC, r.name COLLATE \"tr-x-icu\"",
    )
    .bind(only)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(id, name, is_system, granted, user_count)| Role {
            id,
            name,
            is_system,
            // Kodun tanımadığı (eski ya da ileride eklenecek) izin adları gösterilmez.
            permissions: Permission::ALL
                .into_iter()
                .filter(|p| granted.iter().any(|g| g == p.as_str()))
                .collect(),
            user_count: u32::try_from(user_count).unwrap_or(u32::MAX),
        })
        .collect())
}

/// Denetim izine yazılan rol alanları.
#[derive(Serialize)]
struct AuditedRole<'a> {
    name: &'a str,
    permissions: Vec<&'static str>,
}

async fn save_role(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<RoleInput>,
) -> Result<(StatusCode, Json<Role>), ApiError> {
    authz::require(&user, Permission::UserManage)?;
    let name = input.name.trim().to_owned();
    // İzinler katalog sırasıyla ve tekrarsız saklanır.
    let permissions: Vec<Permission> = Permission::ALL
        .into_iter()
        .filter(|p| input.permissions.contains(p))
        .collect();

    let mut tx = state.db.begin().await?;
    let old = load_roles(&mut tx, Some(id)).await?.pop();
    let mut errors = input::Errors::default();
    errors.required("name", &name, "Rol adı", 50);
    if let Some(old) = &old
        && old.is_system
        && old.name != name
    {
        errors.add("name", "Hazır rollerin adı değiştirilemez.");
    }
    errors.finish()?;

    let taken: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM roles WHERE lower(name) = lower($2) AND id <> $1)",
    )
    .bind(id)
    .bind(&name)
    .fetch_one(&mut *tx)
    .await?;
    if taken {
        return Err(ApiError::Conflict(format!(
            "\"{name}\" adında bir rol var."
        )));
    }

    if old.is_none() {
        sqlx::query("INSERT INTO roles (id, name) VALUES ($1, $2)")
            .bind(id)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
    } else {
        sqlx::query("UPDATE roles SET name = $2 WHERE id = $1")
            .bind(id)
            .bind(&name)
            .execute(&mut *tx)
            .await?;
    }
    sqlx::query("DELETE FROM role_permissions WHERE role_id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let codes: Vec<&str> = permissions.iter().map(|p| p.as_str()).collect();
    sqlx::query("INSERT INTO role_permissions (role_id, permission) SELECT $1, unnest($2::text[])")
        .bind(id)
        .bind(&codes)
        .execute(&mut *tx)
        .await?;
    ensure_an_admin_remains(&mut tx).await?;

    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "role",
            entity_id: Some(id),
            noun: "Rol",
            label: &name,
        },
        old.as_ref()
            .map(|old| AuditedRole {
                name: &old.name,
                permissions: old.permissions.iter().map(|p| p.as_str()).collect(),
            })
            .as_ref(),
        &AuditedRole {
            name: &name,
            permissions: codes.clone(),
        },
    )
    .await?;
    let saved = load_roles(&mut tx, Some(id))
        .await?
        .pop()
        .ok_or_else(crate::error::missing::user)?;
    tx.commit().await?;

    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}
