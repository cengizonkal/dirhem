use std::net::SocketAddr;
use std::path::PathBuf;

use dirhem_api_types::Environment;

/// Sunucunun ortam değişkenlerinden okunan ayarları.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Config {
    pub database_url: String,
    pub bind: SocketAddr,
    /// Arayüzün derlenmiş dosyaları (`trunk build` çıktısı). Boşsa yalnızca API sunulur.
    pub web_dir: Option<PathBuf>,
    /// Canlı mı, test mi. Oturum çerezinin adı ve arayüzdeki uyarı buna göre değişir.
    pub environment: Environment,
    /// Belge eklerinin (fatura fotoğrafı, PDF) saklandığı dizin.
    pub files_dir: PathBuf,
    /// Gece yedeklerinin dizini (`DIRHEM_BACKUP_DIR`, Pi'de `/var/backups/dirhem`). Haftalık
    /// özet en yeni yedeğin zamanını buradan okur; tanımlı değilse "bilinmiyor".
    pub backup_dir: Option<PathBuf>,
    /// Güncelleyiciyle paylaşılan dizinler (`DIRHEM_UPDATE_DIR`, `DIRHEM_UPDATE_REQUEST_DIR`;
    /// Pi'de `deploy/pi/setup.sh` yazar). İkisi de tanımlı değilse güncelleme sayfası yalnızca
    /// sürümü gösterir.
    pub update: Option<crate::update::Paths>,
    /// Maliye parolasının anahtarının dizini (`DIRHEM_SECRET_DIR`, Pi'de `/var/lib/dirhem/gizli`).
    /// Belge eklerinden ayrıdır: gece yedeğine girmez.
    pub secret_dir: PathBuf,
    /// Sahte Maliye'nin adresi (`DIRHEM_E_INVOICE_URL`); yalnız uçtan uca testler verir.
    pub e_invoice_url: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConfigError {
    #[error("{0} ortam değişkeni tanımlı değil")]
    Missing(&'static str),
    #[error("DIRHEM_BIND geçerli bir adres değil: {0:?} (örnek: 127.0.0.1:8080)")]
    InvalidBind(String),
    #[error("DIRHEM_ENV \"live\" ya da \"test\" olmalı: {0:?}")]
    InvalidEnvironment(String),
}

const DEFAULT_BIND: &str = "127.0.0.1:8080";

impl Config {
    pub fn from_env() -> Result<Self, ConfigError> {
        Self::from_lookup(|key| std::env::var(key).ok())
    }

    /// Değişkenleri verilen fonksiyondan okur; testlerde ortamı değiştirmeden denemek için.
    pub fn from_lookup(lookup: impl Fn(&str) -> Option<String>) -> Result<Self, ConfigError> {
        let database_url = lookup("DATABASE_URL")
            .filter(|url| !url.trim().is_empty())
            .ok_or(ConfigError::Missing("DATABASE_URL"))?;
        let bind = lookup("DIRHEM_BIND").unwrap_or_else(|| DEFAULT_BIND.to_owned());
        let bind = bind
            .parse()
            .map_err(|_| ConfigError::InvalidBind(bind.clone()))?;
        let web_dir = lookup("DIRHEM_WEB_DIR")
            .filter(|dir| !dir.trim().is_empty())
            .map(PathBuf::from);
        let environment = match lookup("DIRHEM_ENV").as_deref() {
            None | Some("live") => Environment::Live,
            Some("test") => Environment::Test,
            Some(other) => return Err(ConfigError::InvalidEnvironment(other.to_owned())),
        };
        let files_dir = lookup("DIRHEM_FILES_DIR")
            .filter(|dir| !dir.trim().is_empty())
            .map_or_else(|| PathBuf::from("files"), PathBuf::from);
        let backup_dir = lookup("DIRHEM_BACKUP_DIR")
            .filter(|dir| !dir.trim().is_empty())
            .map(PathBuf::from);
        let directory = |key| {
            lookup(key)
                .filter(|dir| !dir.trim().is_empty())
                .map(PathBuf::from)
        };
        let update = match (
            directory("DIRHEM_UPDATE_DIR"),
            directory("DIRHEM_UPDATE_REQUEST_DIR"),
        ) {
            (Some(status_dir), Some(request_dir)) => Some(crate::update::Paths {
                status_dir,
                request_dir,
            }),
            _ => None,
        };
        let secret_dir = directory("DIRHEM_SECRET_DIR").unwrap_or_else(|| PathBuf::from("gizli"));
        let e_invoice_url = lookup("DIRHEM_E_INVOICE_URL").filter(|url| !url.trim().is_empty());
        Ok(Self {
            database_url,
            bind,
            web_dir,
            environment,
            files_dir,
            backup_dir,
            update,
            secret_dir,
            e_invoice_url,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lookup<'a>(vars: &'a [(&'a str, &'a str)]) -> impl Fn(&str) -> Option<String> + 'a {
        move |key| {
            vars.iter()
                .find(|(name, _)| *name == key)
                .map(|(_, value)| (*value).to_owned())
        }
    }

    #[test]
    fn bind_defaults_to_localhost() {
        let config = Config::from_lookup(lookup(&[("DATABASE_URL", "postgres://x")])).unwrap();
        assert_eq!(config.database_url, "postgres://x");
        assert_eq!(config.bind, "127.0.0.1:8080".parse().unwrap());
        assert_eq!(config.web_dir, None);
        assert_eq!(config.environment, Environment::Live);
    }

    #[test]
    fn reads_the_environment() {
        let with_env = |value| {
            Config::from_lookup(lookup(&[
                ("DATABASE_URL", "postgres://x"),
                ("DIRHEM_ENV", value),
            ]))
        };
        assert_eq!(with_env("test").unwrap().environment, Environment::Test);
        assert_eq!(with_env("live").unwrap().environment, Environment::Live);
        assert_eq!(
            with_env("canlı"),
            Err(ConfigError::InvalidEnvironment("canlı".to_owned()))
        );
    }

    #[test]
    fn reads_the_web_directory() {
        let config = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("DIRHEM_WEB_DIR", "/opt/dirhem/current/web"),
        ]))
        .unwrap();
        assert_eq!(config.web_dir, Some("/opt/dirhem/current/web".into()));
    }

    #[test]
    fn reads_the_backup_directory() {
        let config = Config::from_lookup(lookup(&[("DATABASE_URL", "postgres://x")])).unwrap();
        assert_eq!(config.backup_dir, None);
        let config = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("DIRHEM_BACKUP_DIR", "/var/backups/dirhem"),
        ]))
        .unwrap();
        assert_eq!(config.backup_dir, Some("/var/backups/dirhem".into()));
    }

    #[test]
    fn update_needs_both_directories() {
        let config = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("DIRHEM_UPDATE_DIR", "/var/lib/dirhem-guncelleme"),
        ]))
        .unwrap();
        assert_eq!(config.update, None);
        let config = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("DIRHEM_UPDATE_DIR", "/var/lib/dirhem-guncelleme"),
            ("DIRHEM_UPDATE_REQUEST_DIR", "/var/lib/dirhem/guncelleme"),
        ]))
        .unwrap();
        assert_eq!(
            config.update,
            Some(crate::update::Paths {
                status_dir: "/var/lib/dirhem-guncelleme".into(),
                request_dir: "/var/lib/dirhem/guncelleme".into(),
            })
        );
    }

    #[test]
    fn reads_bind_address() {
        let config = Config::from_lookup(lookup(&[
            ("DATABASE_URL", "postgres://x"),
            ("DIRHEM_BIND", "0.0.0.0:9000"),
        ]))
        .unwrap();
        assert_eq!(config.bind, "0.0.0.0:9000".parse().unwrap());
    }

    #[test]
    fn database_url_is_required() {
        assert_eq!(
            Config::from_lookup(lookup(&[])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
        assert_eq!(
            Config::from_lookup(lookup(&[("DATABASE_URL", "  ")])),
            Err(ConfigError::Missing("DATABASE_URL"))
        );
    }

    #[test]
    fn rejects_a_malformed_bind_address() {
        assert_eq!(
            Config::from_lookup(lookup(&[
                ("DATABASE_URL", "postgres://x"),
                ("DIRHEM_BIND", "localhost")
            ])),
            Err(ConfigError::InvalidBind("localhost".to_owned()))
        );
    }
}
