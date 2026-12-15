//! KKTC e-Fatura (docs/e-fatura-plani.md).
//!
//! - `client`: Maliye'nin servisine bağlantı; `wire`: onların JSON tipleri.
//! - `secret`: Maliye parolasının şifrelenmesi; `account`: hesaplar ve ayar sayfası.
//! - `document`: satış faturasını Maliye'nin metnine çevirme, göndermeden önceki denetimler.
//! - `issue`: kesme, yeniden deneme, iptal ve deneme faturası.
//! - `pdf`: baskı ve resmî dosya (UBL).
//! - `incoming`: gelen faturalar ve programa kaydı.
//! - `jobs`: arka plan işi (yarım kalan gönderimler, pul, gelen faturalar).

/// Zaman damgasını firmanın saat diliminde `15.12.2026 14:05` yazar (SQL parçası).
macro_rules! local_time {
    ($column:literal) => {
        concat!(
            "to_char(",
            $column,
            " AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                     'DD.MM.YYYY HH24:MI')"
        )
    };
}

pub mod account;
pub mod client;
pub mod document;
pub mod incoming;
pub mod issue;
pub mod jobs;
pub mod pdf;
mod secret;
pub mod wire;

use std::sync::Arc;

use axum::Router;
use dirhem_api_types::{EInvoiceEnvironment, Permission, ProblemAction};
use uuid::Uuid;

use crate::AppState;

/// Sunucuda tek olan e-Fatura durumu.
pub struct EInvoice {
    pub client: Arc<client::Client>,
    /// Gönderme sırası: aynı anda tek fatura gönderilir. Reddedilen faturanın numarası böylece
    /// boşa gitmez; sıradaki fatura onu alır.
    pub turn: tokio::sync::Mutex<()>,
}

impl EInvoice {
    pub fn new(transport: Arc<dyn client::Transport>, base: Option<String>) -> Arc<Self> {
        Arc::new(Self {
            client: Arc::new(client::Client::new(transport, base)),
            turn: tokio::sync::Mutex::new(()),
        })
    }
}

pub fn protected_routes() -> Router<AppState> {
    account::routes()
        .merge(incoming::routes())
        .merge(issue::routes())
        .merge(pdf::routes())
}

/// Hata kutusundaki "e-Fatura ayarlarını aç" düğmesi.
pub fn settings_action() -> ProblemAction {
    ProblemAction::new("e-Fatura ayarlarını aç", "/e-fatura").needs(Permission::SettingsEdit)
}

/// Faturanın denetlenebileceği adres; karekoda da bu yazılır.
pub fn verify_url(environment: EInvoiceEnvironment, code: Uuid) -> String {
    let site = match environment {
        EInvoiceEnvironment::Production => "efatura",
        EInvoiceEnvironment::Test => "test-efatura",
    };
    format!("https://{site}.maliye.gov.ct.tr/dogrula/?code={code}")
}
