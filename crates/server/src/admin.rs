//! Komut satırından yapılan yönetim işleri.

use sqlx::{PgConnection, PgPool};
use uuid::Uuid;

use crate::auth::password;

/// Kurulumda verilen "Yönetici" rolünün adı (migrations/0009_seed.sql).
pub const ADMIN_ROLE: &str = "Yönetici";
pub const MIN_PASSWORD_LENGTH: usize = 10;

#[derive(Debug, thiserror::Error)]
pub enum CreateAdminError {
    #[error(
        "kullanıcı adı 3–32 karakter olmalı ve yalnızca küçük harf (a–z), rakam, nokta, tire ya da alt çizgi içermeli"
    )]
    InvalidUsername,
    #[error("parola en az {MIN_PASSWORD_LENGTH} karakter olmalı")]
    PasswordTooShort,
    #[error("görünen ad boş olamaz")]
    EmptyDisplayName,
    #[error("bu kullanıcı adı zaten var")]
    UsernameTaken,
    #[error("rol bulunamadı; önce `dirhem-server migrate` çalıştırın")]
    RoleMissing,
    #[error(transparent)]
    Hash(#[from] password::HashError),
    #[error(transparent)]
    Database(#[from] sqlx::Error),
}

/// Yönetici rolünde bir kullanıcı oluşturur. İlk kullanıcı böyle açılır;
/// diğer kullanıcıları yönetici arayüzden ekler.
pub async fn create_admin(
    db: &PgPool,
    username: &str,
    display_name: &str,
    password: &str,
) -> Result<Uuid, CreateAdminError> {
    create_user(db, username, display_name, password, ADMIN_ROLE).await
}

/// Verilen roldeki bir kullanıcıyı oluşturur.
pub async fn create_user(
    db: &PgPool,
    username: &str,
    display_name: &str,
    password: &str,
    role: &str,
) -> Result<Uuid, CreateAdminError> {
    let mut connection = db.acquire().await?;
    create_user_in(&mut connection, username, display_name, password, role).await
}

/// [`create_user`], verilen bağlantıda (transaction içinde de olabilir).
pub async fn create_user_in(
    connection: &mut PgConnection,
    username: &str,
    display_name: &str,
    password: &str,
    role: &str,
) -> Result<Uuid, CreateAdminError> {
    if !is_valid_username(username) {
        return Err(CreateAdminError::InvalidUsername);
    }
    let display_name = display_name.trim();
    if display_name.is_empty() {
        return Err(CreateAdminError::EmptyDisplayName);
    }
    if password.chars().count() < MIN_PASSWORD_LENGTH {
        return Err(CreateAdminError::PasswordTooShort);
    }

    let role_id: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name = $1")
        .bind(role)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or(CreateAdminError::RoleMissing)?;

    let password = password.to_owned();
    let password_hash = tokio::task::spawn_blocking(move || password::hash(&password))
        .await
        .expect("parola özeti görevi tamamlanmalı")?;

    let id = Uuid::now_v7();
    let result = sqlx::query(
        "INSERT INTO users (id, username, display_name, password_hash, role_id)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(id)
    .bind(username)
    .bind(display_name)
    .bind(password_hash)
    .bind(role_id)
    .execute(&mut *connection)
    .await;

    match result {
        Ok(_) => Ok(id),
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            Err(CreateAdminError::UsernameTaken)
        }
        Err(error) => Err(error.into()),
    }
}

/// Kullanıcı adları ASCII ile sınırlıdır: büyük/küçük harf karşılaştırması veritabanının
/// yerel ayarından bağımsız kalır (I/ı/İ/i karışmaz).
pub fn is_valid_username(username: &str) -> bool {
    (3..=32).contains(&username.len())
        && username
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || matches!(c, '.' | '-' | '_'))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn accepts_plain_lowercase_usernames() {
        for username in ["ali", "a.veli", "ofis-1", "calisan_2", "abc"] {
            assert!(is_valid_username(username), "{username}");
        }
    }

    #[test]
    fn rejects_other_usernames() {
        for username in [
            "",
            "ab",
            "Ali",
            "çalışan",
            "ali veli",
            "ali@ofis",
            &"a".repeat(33),
        ] {
            assert!(!is_valid_username(username), "{username}");
        }
    }
}
