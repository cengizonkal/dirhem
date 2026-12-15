//! Dirhem API sunucusu.

pub mod admin;
pub mod attachments;
pub mod audit;
pub mod auth;
pub mod authz;
pub mod backup;
pub mod cash;
pub mod cheques;
pub mod config;
pub mod dashboard;
pub mod delivery;
pub mod e_invoice;
pub mod erase;
pub mod error;
pub mod expenses;
pub mod failures;
pub mod fixed_assets;
pub mod imports;
pub mod input;
pub mod ledger;
pub mod legacy;
pub mod loans;
pub mod logo;
pub mod migrations;
pub mod money_accounts;
pub mod month_end;
pub mod old_program;
pub mod open_statement;
pub mod opening;
pub mod parties;
pub mod payments;
pub mod payroll;
pub mod period_end;
pub mod prices;
pub mod print;
pub mod production;
pub mod products;
pub mod purchases;
pub mod quotes;
pub mod rates;
pub mod recurring_expenses;
pub mod reminders;
pub mod reports;
pub mod restore_check;
pub mod sales;
pub mod settings;
pub mod setup;
pub mod stock;
pub mod stock_ops;
pub mod transfer;
pub mod update;
pub mod users;
pub mod weekly;

use std::path::Path;

use axum::extract::State;
use axum::http::{HeaderValue, StatusCode, header};
use axum::routing::{any, get};
use axum::{Json, Router, middleware};
use tower_http::services::{ServeDir, ServeFile};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::error::ApiError;
use dirhem_api_types::{Environment, Health, HealthStatus};
use sqlx::PgPool;

#[derive(Clone)]
pub struct AppState {
    pub db: PgPool,
    pub environment: Environment,
    /// Belge eklerinin dizini.
    pub files_dir: std::path::PathBuf,
    /// Gece yedeklerinin dizini (haftalık özetteki "son yedek"); yoksa durum bilinmiyor.
    pub backup_dir: Option<std::path::PathBuf>,
    /// Çalışan sürüm (`update::running_release`); geliştirme makinesinde yok.
    pub release: Option<String>,
    /// Güncelleyiciyle paylaşılan dizinler; yoksa arayüzden güncelleme istenemez.
    pub update: Option<update::Paths>,
    /// Veritabanının adresi (`DATABASE_URL`): arayüzden yedek indirmek için `pg_dump`'a
    /// verilir. Yoksa yedek indirilemez.
    pub database_url: Option<String>,
    /// Maliye bağlantısı (`e_invoice`).
    pub e_invoice: std::sync::Arc<e_invoice::EInvoice>,
    /// Maliye parolasının anahtarı buradadır; yedeğe girmez.
    pub secret_dir: std::path::PathBuf,
}

impl AppState {
    /// Canlı ortam için durum.
    pub fn new(db: PgPool) -> Self {
        Self {
            db,
            environment: Environment::Live,
            files_dir: std::env::temp_dir().join("dirhem-files"),
            backup_dir: None,
            release: None,
            update: None,
            database_url: None,
            e_invoice: e_invoice::EInvoice::new(std::sync::Arc::new(e_invoice::client::Curl), None),
            secret_dir: std::env::temp_dir().join("dirhem-gizli"),
        }
    }

    pub fn with_e_invoice(mut self, e_invoice: std::sync::Arc<e_invoice::EInvoice>) -> Self {
        self.e_invoice = e_invoice;
        self
    }

    pub fn with_secret_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.secret_dir = dir;
        self
    }

    pub fn with_database_url(mut self, url: Option<String>) -> Self {
        self.database_url = url;
        self
    }

    pub fn with_release(mut self, release: Option<String>) -> Self {
        self.release = release;
        self
    }

    pub fn with_update(mut self, update: Option<update::Paths>) -> Self {
        self.update = update;
        self
    }

    pub fn with_files_dir(mut self, dir: std::path::PathBuf) -> Self {
        self.files_dir = dir;
        self
    }

    pub fn with_backup_dir(mut self, dir: Option<std::path::PathBuf>) -> Self {
        self.backup_dir = dir;
        self
    }

    pub fn with_environment(mut self, environment: Environment) -> Self {
        self.environment = environment;
        self
    }
}

/// Sağlık ucu ve giriş dışındaki her uç oturum ister.
pub fn app(state: AppState) -> Router {
    let protected = auth::protected_routes()
        .merge(print::protected_routes())
        .merge(payments::protected_routes())
        .merge(open_statement::protected_routes())
        .merge(cheques::protected_routes())
        .merge(products::protected_routes())
        .merge(audit::protected_routes())
        .merge(parties::protected_routes())
        .merge(money_accounts::protected_routes())
        .merge(users::protected_routes())
        .merge(settings::protected_routes())
        .merge(logo::protected_routes())
        .merge(rates::protected_routes())
        .merge(stock::protected_routes())
        .merge(sales::protected_routes())
        .merge(quotes::protected_routes())
        .merge(delivery::protected_routes())
        .merge(e_invoice::protected_routes())
        .merge(prices::protected_routes())
        .merge(purchases::protected_routes())
        .merge(imports::protected_routes())
        .merge(cash::protected_routes())
        .merge(expenses::protected_routes())
        .merge(payroll::protected_routes())
        .merge(stock_ops::protected_routes())
        .merge(opening::protected_routes())
        .merge(reports::protected_routes())
        .merge(dashboard::protected_routes())
        .merge(month_end::protected_routes())
        .merge(period_end::protected_routes())
        .merge(legacy::protected_routes())
        .merge(attachments::protected_routes())
        .merge(production::protected_routes())
        .merge(fixed_assets::protected_routes())
        .merge(weekly::protected_routes())
        .merge(loans::protected_routes())
        .merge(reminders::protected_routes())
        .merge(recurring_expenses::protected_routes())
        .merge(update::protected_routes())
        .merge(backup::protected_routes())
        .merge(erase::protected_routes())
        .merge(old_program::protected_routes())
        .merge(transfer::protected_routes())
        .merge(failures::protected_routes())
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));

    Router::new()
        .route("/api/v1/health", get(health))
        .merge(auth::public_routes())
        .merge(setup::public_routes())
        .merge(logo::public_routes())
        .merge(protected)
        // Bilinmeyen API yolu arayüze düşmez; hata olarak cevaplanır.
        .route("/api/{*path}", any(|| async { ApiError::NotFound }))
        // Beklenmeyen hatalar "Hata kayıtları"na yazılır (`failures.rs`).
        .layer(middleware::from_fn_with_state(
            state.clone(),
            failures::record,
        ))
        .with_state(state)
}

/// API ile birlikte arayüzün dosyalarını da sunar.
///
/// Arayüz tek sayfalık bir uygulamadır: dosya olmayan her yol `index.html` ile cevaplanır,
/// sayfayı tarayıcıdaki yönlendirici seçer. Dosya adları içerik özetli olduğu için tarayıcı
/// her açılışta sunucuya sorar (`no-cache`); değişmeyen dosya yeniden indirilmez.
pub fn app_with_web(state: AppState, web_dir: &Path) -> Router {
    let files = ServeDir::new(web_dir).fallback(ServeFile::new(web_dir.join("index.html")));
    app(state).fallback_service(
        tower::ServiceBuilder::new()
            .layer(SetResponseHeaderLayer::if_not_present(
                header::CACHE_CONTROL,
                HeaderValue::from_static("no-cache"),
            ))
            .service(files),
    )
}

async fn health(State(state): State<AppState>) -> (StatusCode, Json<Health>) {
    let database_ok = sqlx::query("SELECT 1").execute(&state.db).await.is_ok();
    let (code, status) = if database_ok {
        (StatusCode::OK, HealthStatus::Ok)
    } else {
        (
            StatusCode::SERVICE_UNAVAILABLE,
            HealthStatus::DatabaseUnavailable,
        )
    };
    let body = Health {
        status,
        // Pi'de sürüm dizininin adı: güncelleyici, cevap verenin yeni sürüm olduğunu buradan anlar.
        version: state
            .release
            .clone()
            .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned()),
        // deploy/paket.sh derlerken verir.
        commit: option_env!("DIRHEM_COMMIT").map(str::to_owned),
        environment: state.environment,
    };
    (code, Json(body))
}
