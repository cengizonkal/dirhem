//! API uçlarının testleri. Her test göçleri uygulanmış boş bir veritabanıyla başlar.

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use dirhem_api_types::{Environment, Health, HealthStatus, Problem, ProblemCode};
use dirhem_server::{AppState, app, app_with_web};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

async fn get(db: PgPool, uri: &str) -> (StatusCode, Vec<u8>) {
    let response = app(AppState::new(db))
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

#[sqlx::test(migrations = "../../migrations")]
async fn health_reports_ok_when_the_database_answers(db: PgPool) {
    let (status, body) = get(db, "/api/v1/health").await;

    assert_eq!(status, StatusCode::OK);
    let health: Health = serde_json::from_slice(&body).unwrap();
    assert_eq!(health.status, HealthStatus::Ok);
    assert_eq!(health.version, env!("CARGO_PKG_VERSION"));
    assert_eq!(health.environment, Environment::Live);
}

#[sqlx::test(migrations = "../../migrations")]
async fn health_says_when_this_is_the_test_environment(db: PgPool) {
    let response = app(AppState::new(db).with_environment(Environment::Test))
        .oneshot(Request::get("/api/v1/health").body(Body::empty()).unwrap())
        .await
        .unwrap();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    let health: Health = serde_json::from_slice(&body).unwrap();
    assert_eq!(health.environment, Environment::Test);
}

#[sqlx::test(migrations = "../../migrations")]
async fn health_reports_unavailable_when_the_database_is_gone(db: PgPool) {
    db.close().await;

    let (status, body) = get(db, "/api/v1/health").await;

    assert_eq!(status, StatusCode::SERVICE_UNAVAILABLE);
    let health: Health = serde_json::from_slice(&body).unwrap();
    assert_eq!(health.status, HealthStatus::DatabaseUnavailable);
}

#[sqlx::test(migrations = "../../migrations")]
async fn unknown_api_paths_are_reported_as_problems(db: PgPool) {
    let (status, body) = get(db, "/api/v1/yok").await;

    assert_eq!(status, StatusCode::NOT_FOUND);
    let problem: Problem = serde_json::from_slice(&body).unwrap();
    assert_eq!(problem.code, ProblemCode::NotFound);
}

/// İçinde `index.html` ve bir varlık dosyası olan geçici arayüz dizini.
struct WebDir(std::path::PathBuf);

impl WebDir {
    fn new() -> Self {
        let dir = std::env::temp_dir().join(format!("dirhem-web-test-{}", uuid::Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(
            dir.join("index.html"),
            "<!DOCTYPE html><title>Dirhem</title>",
        )
        .unwrap();
        std::fs::write(dir.join("app-abc123.js"), "console.log('dirhem')").unwrap();
        Self(dir)
    }
}

impl Drop for WebDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

async fn get_with_web(db: PgPool, web: &WebDir, uri: &str) -> (StatusCode, HeaderMap, String) {
    let response = app_with_web(AppState::new(db), &web.0)
        .oneshot(Request::get(uri).body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let headers = response.headers().clone();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, headers, String::from_utf8_lossy(&body).into_owned())
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_web_interface_is_served_next_to_the_api(db: PgPool) {
    let web = WebDir::new();

    let (status, headers, body) = get_with_web(db.clone(), &web, "/").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<title>Dirhem</title>"));
    assert_eq!(headers[header::CACHE_CONTROL], "no-cache");

    let (status, headers, body) = get_with_web(db.clone(), &web, "/app-abc123.js").await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(body, "console.log('dirhem')");
    assert!(
        headers[header::CONTENT_TYPE]
            .to_str()
            .unwrap()
            .contains("javascript")
    );

    // Tek sayfalık uygulama: dosya olmayan yol da arayüzü açar, sayfayı tarayıcı seçer.
    let (status, _, body) = get_with_web(db.clone(), &web, "/faturalar/123").await;
    assert_eq!(status, StatusCode::OK);
    assert!(body.contains("<title>Dirhem</title>"));

    // API yolları arayüze düşmez.
    let (status, _, body) = get_with_web(db.clone(), &web, "/api/v1/yok").await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    assert!(body.contains("not_found"));
    let (status, _, _) = get_with_web(db, &web, "/api/v1/auth/me").await;
    assert_eq!(status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn files_outside_the_web_directory_are_not_served(db: PgPool) {
    let web = WebDir::new();
    let secret = web.0.parent().unwrap().join("dirhem-web-test-gizli.txt");
    std::fs::write(&secret, "gizli").unwrap();

    let (_, _, body) = get_with_web(db, &web, "/../dirhem-web-test-gizli.txt").await;

    std::fs::remove_file(&secret).unwrap();
    assert!(!body.contains("gizli"));
}
