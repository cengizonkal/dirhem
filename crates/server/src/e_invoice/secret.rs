//! Maliye parolasının şifrelenmesi.
//!
//! Parola veritabanında ChaCha20-Poly1305 ile şifreli durur. Anahtar ayrı bir dizindeki
//! dosyadadır (`DIRHEM_SECRET_DIR`) ve gece yedeğine girmez: yedeği ele geçiren parolayı
//! okuyamaz. Yedek başka bir cihaza kurulursa parola yeniden yazılır.

use std::fs::{self, OpenOptions};
use std::io::{self, Write};
use std::os::unix::fs::OpenOptionsExt;
use std::path::Path;

use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{ChaCha20Poly1305, Key, Nonce};

const FILE: &str = "e-fatura.anahtar";
const NONCE_BYTES: usize = 12;

#[derive(Debug, thiserror::Error)]
pub enum SecretError {
    #[error("gizli anahtar dosyası açılamadı ({0}): {1}")]
    File(String, #[source] io::Error),
    #[error("gizli anahtar dosyası 32 bayt değil: {0}")]
    Length(String),
    #[error("parola bu cihazın anahtarıyla açılamadı")]
    Decrypt,
}

/// Anahtarı okur; yoksa oluşturur (yalnız servis kullanıcısı okuyabilir).
fn key(dir: &Path) -> Result<Key, SecretError> {
    let path = dir.join(FILE);
    let shown = path.display().to_string();
    match fs::read(&path) {
        Ok(bytes) => key_of(&bytes, shown),
        Err(error) if error.kind() == io::ErrorKind::NotFound => {
            let mut bytes = [0u8; 32];
            getrandom::fill(&mut bytes).expect("işletim sistemi rastgele sayı üretebilmeli");
            let written = fs::create_dir_all(dir).and_then(|()| {
                let mut file = OpenOptions::new()
                    .write(true)
                    .create_new(true)
                    .mode(0o600)
                    .open(&path)?;
                file.write_all(&bytes)?;
                file.sync_all()
            });
            match written {
                Ok(()) => key_of(&bytes, shown),
                // Aynı anda gelen başka bir istek oluşturdu.
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {
                    let bytes = fs::read(&path).map_err(|e| SecretError::File(shown.clone(), e))?;
                    key_of(&bytes, shown)
                }
                Err(error) => Err(SecretError::File(shown, error)),
            }
        }
        Err(error) => Err(SecretError::File(shown, error)),
    }
}

fn key_of(bytes: &[u8], shown: String) -> Result<Key, SecretError> {
    let bytes: [u8; 32] = bytes.try_into().map_err(|_| SecretError::Length(shown))?;
    Ok(Key::from(bytes))
}

/// Metni şifreler: tek kullanımlık sayı + şifreli metin. `context` şifreye bağlanır (ortamın
/// adı): bir ortamın parolası ötekinin satırına taşınamaz.
pub fn encrypt(dir: &Path, context: &str, plain: &str) -> Result<Vec<u8>, SecretError> {
    let mut nonce = [0u8; NONCE_BYTES];
    getrandom::fill(&mut nonce).expect("işletim sistemi rastgele sayı üretebilmeli");
    let sealed = ChaCha20Poly1305::new(&key(dir)?)
        .encrypt(
            &Nonce::from(nonce),
            Payload {
                msg: plain.as_bytes(),
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| SecretError::Decrypt)?;
    Ok([nonce.as_slice(), &sealed].concat())
}

pub fn decrypt(dir: &Path, context: &str, sealed: &[u8]) -> Result<String, SecretError> {
    let (nonce, text) = sealed
        .split_first_chunk::<NONCE_BYTES>()
        .ok_or(SecretError::Decrypt)?;
    let plain = ChaCha20Poly1305::new(&key(dir)?)
        .decrypt(
            &Nonce::from(*nonce),
            Payload {
                msg: text,
                aad: context.as_bytes(),
            },
        )
        .map_err(|_| SecretError::Decrypt)?;
    String::from_utf8(plain).map_err(|_| SecretError::Decrypt)
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn dir() -> std::path::PathBuf {
        std::env::temp_dir().join(format!("dirhem-gizli-{}", uuid::Uuid::now_v7()))
    }

    #[test]
    fn the_password_opens_only_with_the_same_key_and_context() {
        let (dir, other) = (dir(), dir());
        let sealed = encrypt(&dir, "test", "pârola 1").unwrap();
        assert!(!sealed.windows(6).any(|w| w == b"parola" || w == b"rola 1"));
        assert_eq!(decrypt(&dir, "test", &sealed).unwrap(), "pârola 1");
        assert!(matches!(
            decrypt(&dir, "production", &sealed),
            Err(SecretError::Decrypt)
        ));
        assert!(matches!(
            decrypt(&other, "test", &sealed),
            Err(SecretError::Decrypt)
        ));
        assert!(decrypt(&dir, "test", b"kisa").is_err());
        // Aynı parola her seferinde başka görünür.
        assert_ne!(sealed, encrypt(&dir, "test", "pârola 1").unwrap());
        let mode = fs::metadata(dir.join(FILE)).unwrap().permissions().mode();
        assert_eq!(mode & 0o777, 0o600);
        fs::remove_dir_all(dir).unwrap();
        fs::remove_dir_all(other).unwrap();
    }
}
