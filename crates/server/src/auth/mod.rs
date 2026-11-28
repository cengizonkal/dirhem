//! Giriş, çıkış ve oturum denetimi.

pub mod password;
pub mod session;

use std::net::IpAddr;

use axum::extract::{Request, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use axum_extra::extract::CookieJar;
use dirhem_api_types::{CurrentUser, LoginRequest};
use uuid::Uuid;

use crate::AppState;
use crate::error::{ApiError, ApiJson};

/// Art arda bu kadar hatalı denemeden sonra hesap kilitlenir.
pub const MAX_FAILED_LOGINS: i32 = 5;
/// Kilidin süresi, saniye.
pub const LOCKOUT_SECONDS: f64 = 15.0 * 60.0;

/// Oturum gerektirmeyen uçlar.
pub fn public_routes() -> Router<AppState> {
    Router::new().route("/api/v1/auth/login", post(login))
}

/// Oturum gerektiren uçlar; [`require_session`] katmanının arkasında durur.
pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/auth/me", get(me))
        .route("/api/v1/auth/logout", post(logout))
}

/// Oturumu olmayan isteği reddeder; olanın kullanıcısını isteğe ekler.
/// Arkasındaki uçlar kullanıcıyı `Extension<CurrentUser>` ile alır.
pub async fn require_session(
    State(state): State<AppState>,
    jar: CookieJar,
    mut request: Request,
    next: Next,
) -> Result<Response, ApiError> {
    let token = jar
        .get(session::cookie_name(state.environment))
        .ok_or(ApiError::Unauthenticated)?;
    let user = session::find_user(&state.db, token.value())
        .await?
        .ok_or(ApiError::Unauthenticated)?;
    request.extensions_mut().insert(user);
    let ip = client_ip(request.headers());
    Ok(crate::audit::CLIENT_IP.scope(ip, next.run(request)).await)
}

async fn login(
    State(state): State<AppState>,
    jar: CookieJar,
    headers: HeaderMap,
    ApiJson(request): ApiJson<LoginRequest>,
) -> Result<(CookieJar, Json<CurrentUser>), ApiError> {
    // Kullanıcı adları küçük ASCII harflerle saklanır (bkz. admin::create_admin).
    let username = request.username.trim().to_ascii_lowercase();

    let account: Option<(Uuid, String, bool, bool)> = sqlx::query_as(
        "SELECT id, password_hash, is_active, coalesce(locked_until > now(), false)
           FROM users
          WHERE lower(username) = $1",
    )
    .bind(&username)
    .fetch_optional(&state.db)
    .await?;

    let Some((user_id, password_hash, true, locked)) = account else {
        // Kullanıcı yok ya da pasif: yine de bir parola doğrulaması kadar bekletilir.
        let password = request.password;
        tokio::task::spawn_blocking(move || password::verify_against_nothing(&password))
            .await
            .map_err(ApiError::internal)?;
        return Err(ApiError::InvalidCredentials);
    };
    if locked {
        return Err(ApiError::AccountLocked);
    }

    let password = request.password;
    let matches = tokio::task::spawn_blocking(move || password::verify(&password, &password_hash))
        .await
        .map_err(ApiError::internal)?;

    if !matches {
        sqlx::query(
            "UPDATE users
                SET failed_logins = CASE WHEN failed_logins + 1 >= $2 THEN 0 ELSE failed_logins + 1 END,
                    locked_until = CASE WHEN failed_logins + 1 >= $2
                                        THEN now() + make_interval(secs => $3)
                                        ELSE locked_until END
              WHERE id = $1",
        )
        .bind(user_id)
        .bind(MAX_FAILED_LOGINS)
        .bind(LOCKOUT_SECONDS)
        .execute(&state.db)
        .await?;
        return Err(ApiError::InvalidCredentials);
    }

    sqlx::query("UPDATE users SET failed_logins = 0, locked_until = NULL WHERE id = $1")
        .bind(user_id)
        .execute(&state.db)
        .await?;

    let (jar, user) = start_session(&state, jar, &headers, user_id).await?;
    Ok((jar, Json(user)))
}

/// Kullanıcıya oturum açar: çerez ve oturumun kullanıcısı. Giriş ve ilk yönetici kullanır.
pub(crate) async fn start_session(
    state: &AppState,
    jar: CookieJar,
    headers: &HeaderMap,
    user_id: Uuid,
) -> Result<(CookieJar, CurrentUser), ApiError> {
    let user_agent = user_agent(headers);
    let token = session::create(
        &state.db,
        user_id,
        client_ip(headers),
        user_agent.as_deref(),
    )
    .await?;
    let user = session::find_user(&state.db, &token)
        .await?
        .ok_or_else(|| ApiError::internal("yeni açılan oturum bulunamadı"))?;
    Ok((jar.add(session::cookie(state.environment, token)), user))
}

async fn me(Extension(user): Extension<CurrentUser>) -> Json<CurrentUser> {
    Json(user)
}

async fn logout(
    State(state): State<AppState>,
    jar: CookieJar,
) -> Result<(CookieJar, StatusCode), ApiError> {
    if let Some(token) = jar.get(session::cookie_name(state.environment)) {
        session::revoke(&state.db, token.value()).await?;
    }
    Ok((
        jar.add(session::removal_cookie(state.environment)),
        StatusCode::NO_CONTENT,
    ))
}

/// Tarayıcının kendini tanıttığı metin; "hangi cihazdan" sorusu için saklanır.
/// ASCII dışı baytlar bozuk karakter olarak yazılır, uzun metin kısaltılır.
fn user_agent(headers: &HeaderMap) -> Option<String> {
    let value = headers.get(header::USER_AGENT)?;
    Some(
        String::from_utf8_lossy(value.as_bytes())
            .chars()
            .take(300)
            .collect(),
    )
}

/// İsteği gönderen cihazın adresi. Sunucu yalnızca Caddy'nin arkasında dinler;
/// gerçek adres `X-Forwarded-For` başlığının ilk değerindedir.
pub(crate) fn client_ip(headers: &HeaderMap) -> Option<IpAddr> {
    headers
        .get("x-forwarded-for")?
        .to_str()
        .ok()?
        .split(',')
        .next()?
        .trim()
        .parse()
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn headers(forwarded_for: &str) -> HeaderMap {
        let mut headers = HeaderMap::new();
        headers.insert("x-forwarded-for", forwarded_for.parse().unwrap());
        headers
    }

    #[test]
    fn client_ip_is_the_first_forwarded_address() {
        assert_eq!(
            client_ip(&headers("192.168.100.40, 127.0.0.1")),
            Some("192.168.100.40".parse().unwrap())
        );
        assert_eq!(
            client_ip(&headers("fe80::1")),
            Some("fe80::1".parse().unwrap())
        );
    }

    #[test]
    fn user_agent_is_kept_even_when_not_ascii_and_cut_when_long() {
        let mut headers = HeaderMap::new();
        assert_eq!(user_agent(&headers), None);

        headers.insert(header::USER_AGENT, "tarayıcı/1.0".parse().unwrap());
        assert_eq!(user_agent(&headers).as_deref(), Some("tarayıcı/1.0"));

        headers.insert(header::USER_AGENT, "x".repeat(1000).parse().unwrap());
        assert_eq!(user_agent(&headers).unwrap().len(), 300);
    }

    #[test]
    fn client_ip_is_absent_without_a_usable_header() {
        assert_eq!(client_ip(&HeaderMap::new()), None);
        assert_eq!(client_ip(&headers("adres-değil")), None);
    }
}
