//! Test yardımcıları: kullanıcı açıp giriş yapan ve istek gönderen küçük bir istemci.
#![allow(dead_code)]

pub mod ministry;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dirhem_api_types::{LoginRequest, Problem};
use dirhem_server::{AppState, admin, app};
use http_body_util::BodyExt;
use serde::Serialize;
use serde::de::DeserializeOwned;
use sqlx::PgPool;
use tower::ServiceExt;

pub const PASSWORD: &str = "doğru at pil zımba";

pub struct Client {
    db: PgPool,
    cookie: Option<String>,
    /// Caddy'nin eklediği `X-Forwarded-For` başlığı.
    forwarded_for: Option<String>,
    /// Sahte Maliye'ye bağlı sunucu durumu; e-Fatura testleri verir.
    state: Option<AppState>,
}

pub struct Reply {
    pub status: StatusCode,
    pub headers: axum::http::HeaderMap,
    pub body: Vec<u8>,
}

impl Reply {
    pub fn json<T: DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&self.body)))
    }

    pub fn problem(&self) -> Problem {
        let problem: Problem = self.json();
        assert_eq!(problem.status, self.status.as_u16());
        problem
    }
}

impl Client {
    /// Oturumu olmayan istemci.
    pub fn anonymous(db: &PgPool) -> Self {
        Self {
            db: db.clone(),
            cookie: None,
            forwarded_for: None,
            state: None,
        }
    }

    /// Verilen rolde bir kullanıcı açar ve giriş yapar. Roller: "Yönetici", "Çalışan".
    pub async fn signed_in(db: &PgPool, username: &str, role: &str) -> Self {
        admin::create_user(db, username, username, PASSWORD, role)
            .await
            .unwrap();
        let body = serde_json::to_vec(&LoginRequest {
            username: username.to_owned(),
            password: PASSWORD.to_owned(),
        })
        .unwrap();
        let response = app(AppState::new(db.clone()))
            .oneshot(
                Request::post("/api/v1/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::OK);
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        Self {
            db: db.clone(),
            cookie: Some(set_cookie.split(';').next().unwrap().to_owned()),
            forwarded_for: None,
            state: None,
        }
    }

    /// Var olan bir kullanıcıyla giriş yapar.
    pub async fn log_in(db: &PgPool, username: &str, password: &str) -> Option<Self> {
        let body = serde_json::to_vec(&LoginRequest {
            username: username.to_owned(),
            password: password.to_owned(),
        })
        .unwrap();
        let response = app(AppState::new(db.clone()))
            .oneshot(
                Request::post("/api/v1/auth/login")
                    .header(header::CONTENT_TYPE, "application/json")
                    .body(Body::from(body))
                    .unwrap(),
            )
            .await
            .unwrap();
        if response.status() != StatusCode::OK {
            return None;
        }
        let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
        Some(Self {
            db: db.clone(),
            cookie: Some(set_cookie.split(';').next().unwrap().to_owned()),
            forwarded_for: None,
            state: None,
        })
    }

    /// İstekler bu durumla çalışan sunucuya gider (sahte Maliye).
    pub fn with_state(mut self, state: AppState) -> Self {
        self.state = Some(state);
        self
    }

    /// Oturum çerezi (`ad=değer`); ham istek gönderen testler için.
    pub fn cookie(&self) -> &str {
        self.cookie.as_deref().unwrap_or_default()
    }

    /// İstekler bu adresten geliyormuş gibi gönderilir.
    pub fn via_address(mut self, address: &str) -> Self {
        self.forwarded_for = Some(address.to_owned());
        self
    }

    pub async fn get(&self, uri: &str) -> Reply {
        self.send(Request::get(uri), Body::empty()).await
    }

    pub async fn put<T: Serialize>(&self, uri: &str, body: &T) -> Reply {
        let request = Request::put(uri).header(header::CONTENT_TYPE, "application/json");
        self.send(request, Body::from(serde_json::to_vec(body).unwrap()))
            .await
    }

    pub async fn post<T: Serialize>(&self, uri: &str, body: &T) -> Reply {
        let request = Request::post(uri).header(header::CONTENT_TYPE, "application/json");
        self.send(request, Body::from(serde_json::to_vec(body).unwrap()))
            .await
    }

    /// Gövdesi ham bayt olan istek (dosya yükleme).
    pub async fn post_bytes(&self, uri: &str, body: Vec<u8>) -> Reply {
        let request = Request::post(uri).header(header::CONTENT_TYPE, "application/octet-stream");
        self.send(request, Body::from(body)).await
    }

    /// Gövdesi ham bayt olan PUT isteği.
    pub async fn put_bytes(&self, uri: &str, content_type: &str, body: Vec<u8>) -> Reply {
        let request = Request::put(uri).header(header::CONTENT_TYPE, content_type);
        self.send(request, Body::from(body)).await
    }

    /// Ek başlıklı GET isteği.
    pub async fn get_with(&self, uri: &str, name: &str, value: &str) -> Reply {
        self.send(Request::get(uri).header(name, value), Body::empty())
            .await
    }

    pub async fn delete(&self, uri: &str) -> Reply {
        self.send(Request::delete(uri), Body::empty()).await
    }

    async fn send(&self, mut request: axum::http::request::Builder, body: Body) -> Reply {
        if let Some(cookie) = &self.cookie {
            request = request.header(header::COOKIE, cookie);
        }
        if let Some(address) = &self.forwarded_for {
            request = request.header("x-forwarded-for", address);
        }
        let request = request.body(body).unwrap();
        let line = format!("{} {}", request.method(), request.uri());
        let started = std::time::Instant::now();
        let state = self
            .state
            .clone()
            .unwrap_or_else(|| AppState::new(self.db.clone()));
        let response = app(state).oneshot(request).await.unwrap();
        // Beklenmeyen hatanın ayrıntısı kullanıcıya gitmez; test başarısız olursa çıktıda görünsün.
        if let Some(failure) = response.extensions().get::<dirhem_server::error::Failure>() {
            eprintln!(
                "sunucu hatası {} ({line}, {} sn): {}",
                failure.reference,
                started.elapsed().as_secs(),
                failure.detail
            );
        }
        Reply {
            status: response.status(),
            headers: response.headers().clone(),
            body: response
                .into_body()
                .collect()
                .await
                .unwrap()
                .to_bytes()
                .to_vec(),
        }
    }
}

/// Kasaya işletme sahibinden para koyar (331 → kasa), 01.01.2026 tarihiyle. Kasa eksi bakiye
/// veremez; kasadan ödeme yapan testler önce kasayı böyle doldurur. O günün EUR kuru yoksa
/// (belge EUR karşılığını ister) 50 olarak eklenir.
pub async fn fund_till(
    db: &PgPool,
    client: &Client,
    till: uuid::Uuid,
    amount: rust_decimal::Decimal,
) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT '2026-01-01', 'EUR', k, 50, 'kktcmb' FROM unnest(ARRAY['buying', 'selling']) k
         ON CONFLICT DO NOTHING",
    )
    .execute(db)
    .await
    .unwrap();
    let reply = client
        .put(
            &format!("/api/v1/owner-movements/{}", uuid::Uuid::now_v7()),
            &dirhem_api_types::OwnerMovementInput {
                moved_on: time::Date::from_calendar_date(2026, time::Month::January, 1).unwrap(),
                direction: dirhem_api_types::OwnerMovementDirection::Deposit,
                money_account_id: till,
                amount,
                notes: None,
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
}
