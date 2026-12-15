//! Oturumlar: çerezde rastgele bir anahtar, veritabanında o anahtarın özeti.

use std::net::IpAddr;
use std::time::Duration;

use axum_extra::extract::cookie::{Cookie, SameSite};
use dirhem_api_types::{CurrentUser, Environment};
use sha2::{Digest, Sha256};
use sqlx::PgPool;
use uuid::Uuid;

/// Oturum çerezinin adı. Canlı ve test ortamı aynı adreste farklı portta durur; çerezler
/// porta göre ayrılmadığı için adları farklıdır, yoksa biri ötekinin oturumunu ezerdi.
pub const fn cookie_name(environment: Environment) -> &'static str {
    match environment {
        Environment::Live => "dirhem_session",
        Environment::Test => "dirhem_test_session",
    }
}

/// Bu süre boyunca hiç kullanılmayan oturum düşer.
pub const IDLE_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);
/// Kullanılsa da oturum bu süreden uzun yaşamaz; yeniden giriş gerekir.
pub const MAX_LIFETIME: Duration = Duration::from_secs(30 * 24 * 60 * 60);

/// Yeni oturum açar ve çereze yazılacak anahtarı döndürür.
pub async fn create(
    db: &PgPool,
    user_id: Uuid,
    ip: Option<IpAddr>,
    user_agent: Option<&str>,
) -> Result<String, sqlx::Error> {
    let token = new_token();
    sqlx::query(
        "INSERT INTO sessions (id, token_hash, user_id, expires_at, ip, user_agent)
         VALUES ($1, $2, $3, now() + make_interval(secs => $4), $5::inet, $6)",
    )
    .bind(Uuid::now_v7())
    .bind(hash_token(&token).as_slice())
    .bind(user_id)
    .bind(MAX_LIFETIME.as_secs_f64())
    .bind(ip.map(|ip| ip.to_string()))
    .bind(user_agent)
    .execute(db)
    .await?;
    Ok(token)
}

/// Anahtar geçerli bir oturuma aitse kullanıcısını döndürür ve oturumu "kullanıldı" olarak işaretler.
///
/// Oturum şu durumlarda geçersizdir: kapatılmış, süresi dolmuş, uzun süre kullanılmamış
/// ya da kullanıcısı pasife alınmış.
pub async fn find_user(db: &PgPool, token: &str) -> Result<Option<CurrentUser>, sqlx::Error> {
    let row: Option<(Uuid, String, String, String, Vec<String>)> = sqlx::query_as(
        "UPDATE sessions s
            SET last_seen_at = now()
           FROM users u
           JOIN roles r ON r.id = u.role_id
          WHERE s.token_hash = $1
            AND u.id = s.user_id
            AND u.is_active
            AND s.revoked_at IS NULL
            AND s.expires_at > now()
            AND s.last_seen_at > now() - make_interval(secs => $2)
      RETURNING u.id, u.username, u.display_name, r.name,
                ARRAY(SELECT permission FROM role_permissions WHERE role_id = r.id ORDER BY permission)",
    )
    .bind(hash_token(token).as_slice())
    .bind(IDLE_TIMEOUT.as_secs_f64())
    .fetch_optional(db)
    .await?;

    Ok(row.map(
        |(id, username, display_name, role, permissions)| CurrentUser {
            id,
            username,
            display_name,
            role,
            permissions,
        },
    ))
}

/// Kullanıcı, izinleriyle; arka plan işi faturayı kesen kullanıcının adına tamamlar.
pub async fn user_by_id(db: &PgPool, id: Uuid) -> Result<Option<CurrentUser>, sqlx::Error> {
    let row: Option<(Uuid, String, String, String, Vec<String>)> = sqlx::query_as(
        "SELECT u.id, u.username, u.display_name, r.name,
                ARRAY(SELECT permission FROM role_permissions WHERE role_id = r.id ORDER BY permission)
           FROM users u JOIN roles r ON r.id = u.role_id
          WHERE u.id = $1",
    )
    .bind(id)
    .fetch_optional(db)
    .await?;
    Ok(row.map(
        |(id, username, display_name, role, permissions)| CurrentUser {
            id,
            username,
            display_name,
            role,
            permissions,
        },
    ))
}

/// Oturumu kapatır. Bilinmeyen anahtar sessizce yok sayılır.
pub async fn revoke(db: &PgPool, token: &str) -> Result<(), sqlx::Error> {
    sqlx::query(
        "UPDATE sessions SET revoked_at = now() WHERE token_hash = $1 AND revoked_at IS NULL",
    )
    .bind(hash_token(token).as_slice())
    .execute(db)
    .await?;
    Ok(())
}

/// Oturum çerezi: betikler okuyamaz, yalnızca HTTPS ile ve yalnızca kendi sitemizden gönderilir.
pub fn cookie(environment: Environment, token: String) -> Cookie<'static> {
    Cookie::build((cookie_name(environment), token))
        .path("/")
        .http_only(true)
        .secure(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::seconds(MAX_LIFETIME.as_secs() as i64))
        .build()
}

/// Tarayıcıdaki oturum çerezini silen çerez.
pub fn removal_cookie(environment: Environment) -> Cookie<'static> {
    Cookie::build((cookie_name(environment), ""))
        .path("/")
        .http_only(true)
        .secure(true)
        .same_site(SameSite::Strict)
        .max_age(time::Duration::ZERO)
        .build()
}

/// 256 bit rastgele anahtar, onaltılık yazımla.
fn new_token() -> String {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).expect("işletim sistemi rastgele sayı üretebilmeli");
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn hash_token(token: &str) -> [u8; 32] {
    Sha256::digest(token.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tokens_are_64_hex_characters_and_differ() {
        let first = new_token();
        let second = new_token();
        assert_eq!(first.len(), 64);
        assert!(first.chars().all(|c| c.is_ascii_hexdigit()));
        assert_ne!(first, second);
    }

    #[test]
    fn the_cookie_is_locked_down() {
        let cookie = cookie(Environment::Live, "anahtar".to_owned()).to_string();
        assert!(cookie.starts_with("dirhem_session=anahtar;"));
        for attribute in [
            "HttpOnly",
            "Secure",
            "SameSite=Strict",
            "Path=/",
            "Max-Age=2592000",
        ] {
            assert!(cookie.contains(attribute), "{attribute} eksik: {cookie}");
        }
    }

    #[test]
    fn the_removal_cookie_expires_immediately() {
        let cookie = removal_cookie(Environment::Live).to_string();
        assert!(cookie.starts_with("dirhem_session=;"));
        assert!(cookie.contains("Max-Age=0"));
    }

    #[test]
    fn live_and_test_use_different_cookies() {
        let live = cookie(Environment::Live, "a".to_owned()).to_string();
        let test = cookie(Environment::Test, "a".to_owned()).to_string();
        assert!(live.starts_with("dirhem_session=a;"));
        assert!(test.starts_with("dirhem_test_session=a;"));
        assert!(
            removal_cookie(Environment::Test)
                .to_string()
                .starts_with("dirhem_test_session=;")
        );
    }

    #[test]
    fn the_stored_hash_is_not_the_token() {
        let token = new_token();
        let hash = hash_token(&token);
        assert_eq!(hash, hash_token(&token));
        assert_ne!(hash.as_slice(), token.as_bytes());
    }
}
