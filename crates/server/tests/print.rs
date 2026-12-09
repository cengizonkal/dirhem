//! Baskı örneklerinin ve form düzeninin API testleri.

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dirhem_api_types::{LoginRequest, PrintSample, Problem, ProblemCode};
use dirhem_server::{AppState, admin, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

use common::Client;

const PASSWORD: &str = "doğru at pil zımba";

/// Bir kullanıcı açar, giriş yapar ve oturum çerezini döndürür.
async fn signed_in(db: &PgPool) -> String {
    admin::create_admin(db, "ali", "Ali Veli", PASSWORD)
        .await
        .unwrap();
    let body = serde_json::to_vec(&LoginRequest {
        username: "ali".to_owned(),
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
    let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    set_cookie.split(';').next().unwrap().to_owned()
}

async fn get(db: &PgPool, uri: &str, cookie: Option<&str>) -> (StatusCode, String, Vec<u8>) {
    let mut request = Request::get(uri);
    if let Some(cookie) = cookie {
        request = request.header(header::COOKIE, cookie);
    }
    let response = app(AppState::new(db.clone()))
        .oneshot(request.body(Body::empty()).unwrap())
        .await
        .unwrap();
    let status = response.status();
    let content_type = response
        .headers()
        .get(header::CONTENT_TYPE)
        .map(|v| v.to_str().unwrap().to_owned())
        .unwrap_or_default();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, content_type, body.to_vec())
}

#[sqlx::test(migrations = "../../migrations")]
async fn samples_are_listed_and_each_one_is_a_pdf(db: PgPool) {
    let cookie = signed_in(&db).await;

    let (status, _, body) = get(&db, "/api/v1/print/samples", Some(&cookie)).await;
    assert_eq!(status, StatusCode::OK);
    let samples: Vec<PrintSample> = serde_json::from_slice(&body).unwrap();
    assert_eq!(samples.len(), 4);
    assert_eq!(samples[0].name, "fatura-15-kalem");

    for sample in &samples {
        let uri = format!("/api/v1/print/samples/{}", sample.name);
        let (status, content_type, pdf) = get(&db, &uri, Some(&cookie)).await;
        assert_eq!(status, StatusCode::OK, "{uri}");
        assert_eq!(content_type, "application/pdf");
        assert!(pdf.starts_with(b"%PDF-"), "{uri}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_ruler_option_changes_the_pdf(db: PgPool) {
    let cookie = signed_in(&db).await;
    let uri = "/api/v1/print/samples/fatura-15-kalem";

    let (_, _, plain) = get(&db, uri, Some(&cookie)).await;
    let (status, _, ruled) = get(&db, &format!("{uri}?ruler=true"), Some(&cookie)).await;

    assert_eq!(status, StatusCode::OK);
    assert!(ruled.starts_with(b"%PDF-"));
    assert_ne!(plain, ruled);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_sample_is_not_found(db: PgPool) {
    let cookie = signed_in(&db).await;
    let (status, _, body) = get(&db, "/api/v1/print/samples/yok", Some(&cookie)).await;
    assert_eq!(status, StatusCode::NOT_FOUND);
    let problem: Problem = serde_json::from_slice(&body).unwrap();
    assert_eq!(problem.code, ProblemCode::NotFound);
}

#[sqlx::test(migrations = "../../migrations")]
async fn samples_need_a_session(db: PgPool) {
    for uri in [
        "/api/v1/print/samples",
        "/api/v1/print/samples/fatura-15-kalem",
    ] {
        let (status, _, _) = get(&db, uri, None).await;
        assert_eq!(status, StatusCode::UNAUTHORIZED, "{uri}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_form_layout_is_saved_checked_and_reset(db: PgPool) {
    use dirhem_api_types::InvoiceFormLayout;

    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let url = "/api/v1/print-layouts/invoice-form";
    let default: InvoiceFormLayout = admin.get(url).await.json();
    assert_eq!(default.first_top.to_string(), "27.5");

    let mut moved = default.clone();
    moved.first_top = 29.0;
    moved.second_top = 180.5;
    let reply = admin.put(url, &moved).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(admin.get(url).await.json::<InvoiceFormLayout>(), moved);
    // Örnekler kayıtlı düzenle basılır.
    let pdf = admin
        .get("/api/v1/print/samples/fatura-15-kalem?ruler=true")
        .await;
    assert_eq!(pdf.status, StatusCode::OK);

    let mut wrong = moved.clone();
    wrong.second_top = 10.0;
    wrong.columns[1] = 190.0;
    let problem = admin.put(url, &wrong).await.problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["second_top", "columns"]);

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.put(url, &moved).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(admin.delete(url).await.status, StatusCode::NO_CONTENT);
    assert_eq!(admin.get(url).await.json::<InvoiceFormLayout>(), default);
}
