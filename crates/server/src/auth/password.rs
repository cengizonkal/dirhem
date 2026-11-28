//! Parola özeti: Argon2id, her parola için rastgele tuz, PHC metni olarak saklanır.

use std::sync::LazyLock;

use argon2::Argon2;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};

#[derive(Debug, thiserror::Error)]
#[error("parola özeti üretilemedi: {0}")]
pub struct HashError(String);

/// Parolanın `users.password_hash` sütununa yazılacak özetini üretir.
pub fn hash(password: &str) -> Result<String, HashError> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|error| HashError(error.to_string()))
}

/// Parola kayıtlı özetle eşleşiyor mu. Bozuk özet eşleşmez sayılır.
pub fn verify(password: &str, stored_hash: &str) -> bool {
    PasswordHash::new(stored_hash).is_ok_and(|hash| {
        Argon2::default()
            .verify_password(password.as_bytes(), &hash)
            .is_ok()
    })
}

/// Var olmayan kullanıcı için de bir doğrulama yapılır; yoksa cevap süresinden
/// kullanıcının var olup olmadığı anlaşılır.
pub fn verify_against_nothing(password: &str) {
    static DUMMY: LazyLock<String> =
        LazyLock::new(|| hash("var-olmayan-kullanıcı").expect("sabit parola özetlenebilir"));
    let _ = verify(password, &DUMMY);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_password_matches_its_own_hash_only() {
        let stored = hash("doğru at pil zımba").unwrap();
        assert!(verify("doğru at pil zımba", &stored));
        assert!(!verify("doğru at pil zimba", &stored));
        assert!(!verify("", &stored));
    }

    #[test]
    fn hashes_are_salted_argon2id() {
        let first = hash("aynı parola").unwrap();
        let second = hash("aynı parola").unwrap();
        assert!(first.starts_with("$argon2id$"));
        assert_ne!(first, second, "aynı parola iki kez aynı özeti vermemeli");
    }

    #[test]
    fn a_corrupt_hash_never_matches() {
        assert!(!verify("parola", ""));
        assert!(!verify("parola", "parola"));
        assert!(!verify("parola", "$argon2id$bozuk"));
    }
}
