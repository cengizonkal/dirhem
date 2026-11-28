//! İlk kurulum: hiç kullanıcı yokken ilk yönetici tarayıcıdan açılır.
//!
//! Yeni kurulan cihazda kullanıcı yoktur. Giriş ekranı yerine ilk yöneticinin formu açılır;
//! komut satırı (`dirhem-server create-admin`) gerekmez. İlk kullanıcı açılınca bu uç kapanır:
//! sonraki her istek reddedilir. Cihaz ofis ağındadır; formu kurulumu yapan kişi doldurur.

use axum::extract::State;
use axum::http::HeaderMap;
use axum::routing::{get, post};
use axum::{Json, Router};
use axum_extra::extract::CookieJar;
use dirhem_api_types::{CurrentUser, FirstAdminInput, SetupStatus};

use crate::admin::{self, CreateAdminError};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, auth, input};

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/setup", get(status))
        .route("/api/v1/setup/admin", post(first_admin))
}

async fn status(State(state): State<AppState>) -> Result<Json<SetupStatus>, ApiError> {
    let has_users: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(&state.db)
        .await?;
    Ok(Json(SetupStatus {
        needs_admin: !has_users,
    }))
}

async fn first_admin(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    ApiJson(input): ApiJson<FirstAdminInput>,
) -> Result<(CookieJar, Json<CurrentUser>), ApiError> {
    let username = input.username.trim().to_ascii_lowercase();
    let display_name = input.display_name.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("display_name", &display_name, "Adınız", 100);
    if !admin::is_valid_username(&username) {
        errors.add(
            "username",
            "Kullanıcı adı 3–32 karakter olmalı: küçük harf (a–z), rakam, nokta, tire ya da alt \
             çizgi.",
        );
    }
    if input.password.chars().count() < admin::MIN_PASSWORD_LENGTH {
        errors.add(
            "password",
            format!(
                "Parola en az {} karakter olmalı.",
                admin::MIN_PASSWORD_LENGTH
            ),
        );
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    // Aynı anda iki istek gelirse ikincisi birincinin bitmesini bekler, sonra kullanıcıyı görür.
    sqlx::query("LOCK TABLE users IN SHARE ROW EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let has_users: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM users)")
        .fetch_one(&mut *tx)
        .await?;
    if has_users {
        return Err(ApiError::Conflict(
            "Dirhem'in yöneticisi zaten var. Giriş ekranından girin.".to_owned(),
        ));
    }
    let id = admin::create_user_in(
        &mut tx,
        &username,
        &display_name,
        &input.password,
        admin::ADMIN_ROLE,
    )
    .await
    .map_err(|error| match error {
        CreateAdminError::Database(error) => ApiError::from(error),
        CreateAdminError::Hash(error) => ApiError::internal(error),
        other => ApiError::BadRequest(other.to_string()),
    })?;
    let user = CurrentUser {
        id,
        username: username.clone(),
        display_name: display_name.clone(),
        role: admin::ADMIN_ROLE.to_owned(),
        permissions: Vec::new(),
    };
    audit::CLIENT_IP
        .scope(auth::client_ip(&headers), async {
            audit::record(
                &mut tx,
                &user,
                audit::Entry {
                    action: "create",
                    entity_type: "user",
                    entity_id: Some(id),
                    summary: format!("İlk yönetici açıldı: {display_name} ({username})"),
                    changes: None,
                },
            )
            .await
        })
        .await?;
    tx.commit().await?;

    let (jar, user) = auth::start_session(&state, jar, &headers, id).await?;
    Ok((jar, Json(user)))
}
