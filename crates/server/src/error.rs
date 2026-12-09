use axum::Json;
use axum::extract::rejection::JsonRejection;
use axum::http::{HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use dirhem_api_types::{FieldError, Problem, ProblemCode};

/// API'nin döndürdüğü hatalar. Hepsi `application/problem+json` olarak yazılır.
#[derive(Debug, thiserror::Error)]
pub enum ApiError {
    #[error("Oturum açılmamış ya da süresi dolmuş.")]
    Unauthenticated,
    /// Kullanıcının var olup olmadığı belli olmasın diye iki durum için tek mesaj.
    #[error("Kullanıcı adı ya da parola hatalı.")]
    InvalidCredentials,
    #[error("Çok fazla hatalı deneme yapıldı. Hesap geçici olarak kilitlendi.")]
    AccountLocked,
    #[error("İstek anlaşılamadı.")]
    BadRequest(String),
    #[error("Aranan şey bulunamadı.")]
    NotFound,
    #[error("Bu işlem için yetkiniz yok.")]
    Forbidden,
    #[error("Girilen bilgilerde düzeltilmesi gereken yerler var.")]
    Validation(Vec<FieldError>),
    /// Çakışmanın ne olduğunu söyleyen, kullanıcıya gösterilecek cümle.
    #[error("{0}")]
    Conflict(String),
    #[error("Sunucuda beklenmeyen bir hata oluştu.")]
    Internal(#[source] Box<dyn std::error::Error + Send + Sync>),
}

impl ApiError {
    pub fn internal(error: impl Into<Box<dyn std::error::Error + Send + Sync>>) -> Self {
        Self::Internal(error.into())
    }

    fn status(&self) -> StatusCode {
        match self {
            Self::Unauthenticated | Self::InvalidCredentials => StatusCode::UNAUTHORIZED,
            Self::AccountLocked => StatusCode::TOO_MANY_REQUESTS,
            Self::BadRequest(_) => StatusCode::BAD_REQUEST,
            Self::NotFound => StatusCode::NOT_FOUND,
            Self::Forbidden => StatusCode::FORBIDDEN,
            Self::Validation(_) => StatusCode::UNPROCESSABLE_ENTITY,
            Self::Conflict(_) => StatusCode::CONFLICT,
            Self::Internal(_) => StatusCode::INTERNAL_SERVER_ERROR,
        }
    }

    fn code(&self) -> ProblemCode {
        match self {
            Self::Unauthenticated => ProblemCode::Unauthenticated,
            Self::InvalidCredentials => ProblemCode::InvalidCredentials,
            Self::AccountLocked => ProblemCode::AccountLocked,
            Self::BadRequest(_) => ProblemCode::BadRequest,
            Self::NotFound => ProblemCode::NotFound,
            Self::Forbidden => ProblemCode::Forbidden,
            Self::Validation(_) => ProblemCode::Validation,
            Self::Conflict(_) => ProblemCode::Conflict,
            Self::Internal(_) => ProblemCode::Internal,
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let status = self.status();
        // İç hatanın ayrıntısı günlüğe yazılır, kullanıcıya gösterilmez.
        let detail = match &self {
            Self::BadRequest(detail) => Some(detail.clone()),
            Self::Internal(source) => {
                tracing::error!(error = %source, "istek işlenemedi");
                None
            }
            _ => None,
        };
        let title = self.to_string();
        let code = self.code();
        let errors = match self {
            Self::Validation(errors) => errors,
            _ => Vec::new(),
        };
        let problem = Problem {
            kind: "about:blank".to_owned(),
            title,
            status: status.as_u16(),
            code,
            detail,
            errors,
        };
        let mut response = (status, Json(problem)).into_response();
        response.headers_mut().insert(
            header::CONTENT_TYPE,
            HeaderValue::from_static("application/problem+json"),
        );
        response
    }
}

impl From<sqlx::Error> for ApiError {
    /// Veritabanının iş kuralı hataları (göçlerdeki `DH…` kodları ve eksi stok kısıtı)
    /// kullanıcıya gösterilecek çakışmaya çevrilir; geri kalanı beklenmeyen hatadır.
    fn from(error: sqlx::Error) -> Self {
        if let sqlx::Error::Database(db) = &error {
            let message = db.message();
            match db.code().as_deref() {
                // Kesinleşmiş kayıt değiştirilemez; dönem kilidi; kasa eksiye düşemez.
                Some("DH001" | "DH003" | "DH004") => return Self::Conflict(sentence(message)),
                // Eksi stok: lot_balances.quantity >= 0.
                Some("23514") if db.table() == Some("lot_balances") => {
                    return Self::Conflict(
                        "Partide yeterli stok yok; başka bir işlem aynı anda stoğu düşürmüş olabilir."
                            .to_owned(),
                    );
                }
                _ => {}
            }
        }
        Self::internal(error)
    }
}

/// Veritabanı mesajını cümleye çevirir: ilk harf büyük, sonda nokta.
fn sentence(message: &str) -> String {
    let mut chars = message.trim().chars();
    let mut text: String = match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    };
    if !text.ends_with('.') {
        text.push('.');
    }
    text
}

impl From<JsonRejection> for ApiError {
    fn from(rejection: JsonRejection) -> Self {
        Self::BadRequest(rejection.body_text())
    }
}

/// `axum::Json` gibi çalışır; gövde okunamazsa hata `problem+json` olarak döner.
#[derive(axum::extract::FromRequest)]
#[from_request(via(axum::Json), rejection(ApiError))]
pub struct ApiJson<T>(pub T);

impl ApiError {
    /// Tek alanlı doğrulama hatası.
    pub fn field(field: &str, message: &str) -> Self {
        Self::Validation(vec![FieldError {
            field: field.to_owned(),
            message: message.to_owned(),
        }])
    }
}
