//! Hata mesajlarının yardımı: bulunamayan kaydın adı ve listesinin düğmesi, eksik iznin adı,
//! eksik kurda "Kuru gir" düğmesi, beklenmeyen hatanın kodu ve "Hata kayıtları".

use axum::body::Body;
use axum::http::{Request, StatusCode};
use axum::routing::get;
use axum::{Router, middleware};
use dirhem_api_types::{DateCheck, Permission, Problem, ProblemCode, ServerErrorRow};
use dirhem_server::error::ApiError;
use dirhem_server::{AppState, failures};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use crate::common::Client;

/// Beklenmeyen hata veren tek uçlu küçük bir sunucu; `failures::record` katmanıyla.
async fn fail(db: &PgPool, detail: &'static str) -> Problem {
    let state = AppState::new(db.clone());
    let app = Router::new()
        .route(
            "/api/v1/patla",
            get(move || async move { ApiError::internal(detail) }),
        )
        .layer(middleware::from_fn_with_state(
            state.clone(),
            failures::record,
        ))
        .with_state(state);
    let response = app
        .oneshot(
            Request::get("/api/v1/patla?ara=gizli")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::INTERNAL_SERVER_ERROR);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_missing_record_is_named_and_links_to_its_list(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;

    let reply = admin
        .get(&format!("/api/v1/sales-invoices/{}", Uuid::now_v7()))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::NotFound);
    assert_eq!(problem.title, "Fatura bulunamadı. Silinmiş olabilir.");
    assert_eq!(problem.actions.len(), 1);
    assert_eq!(problem.actions[0].label, "Satış faturalarını aç");
    assert_eq!(problem.actions[0].href, "/satis");

    // Tahsilat ve ödeme aynı uçtadır: iki listenin de düğmesi gelir.
    let reply = admin
        .get(&format!("/api/v1/payments/{}", Uuid::now_v7()))
        .await;
    let hrefs: Vec<String> = reply
        .problem()
        .actions
        .into_iter()
        .map(|action| action.href)
        .collect();
    assert_eq!(hrefs, ["/tahsilat", "/odemeler"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_refusal_names_the_missing_permission(db: PgPool) {
    let employee = Client::signed_in(&db, "veli", "Çalışan").await;

    let reply = employee.get("/api/v1/system/errors").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Forbidden);
    assert_eq!(
        problem.title,
        "Bu işlem için rolünüzde \"Firma ayarları\" izni gerekir. Yöneticinize sorun."
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_missing_rate_offers_the_rates_page(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;

    // Kur tablosu boş: hiçbir gün için EUR kuru yok.
    let reply = admin
        .get("/api/v1/rates/for?date=2026-11-24&currency=EUR")
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let problem = reply.problem();
    assert!(problem.title.contains("EUR kuru yok"), "{}", problem.title);
    assert_eq!(problem.actions.len(), 1);
    let action = &problem.actions[0];
    assert_eq!(action.label, "Kuru gir");
    assert_eq!(action.needs, Some(Permission::RateEdit));
    assert!(
        action.href.starts_with("/kurlar?tarih=2026-11-") && action.href.contains("&para=EUR&tur="),
        "{}",
        action.href
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unexpected_error_gets_a_code_and_a_record(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;

    let problem = fail(&db, "deneme: bağlantı koptu").await;
    assert_eq!(problem.code, ProblemCode::Internal);
    // Ayrıntı kullanıcıya gitmez; yalnız kod gider.
    assert!(!problem.title.contains("bağlantı koptu"));
    assert_eq!(problem.detail, None);
    let reference = problem.reference.expect("beklenmeyen hata kod taşır");
    assert_eq!(reference.len(), 6);

    let rows: Vec<ServerErrorRow> = admin.get("/api/v1/system/errors").await.json();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0].reference, reference);
    assert_eq!(rows[0].detail, "deneme: bağlantı koptu");
    // Yalnız yol yazılır; sorgu (arama metni) yazılmaz.
    assert_eq!(rows[0].request, "GET /api/v1/patla");
    assert_eq!(rows[0].version.as_deref(), Some(env!("CARGO_PKG_VERSION")));
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_newest_error_records_are_kept(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    sqlx::query(
        "INSERT INTO server_errors (id, reference, occurred_at, request, detail)
         SELECT gen_random_uuid(), 'ESKI' || n, now() - make_interval(mins => n), 'GET /x', 'eski'
           FROM generate_series(1, 205) n",
    )
    .execute(&db)
    .await
    .unwrap();

    let reference = fail(&db, "yeni hata").await.reference.unwrap();

    let rows: Vec<ServerErrorRow> = admin.get("/api/v1/system/errors").await.json();
    assert_eq!(rows.len(), 200);
    // En yenisi başta; en eskiler silinmiş.
    assert_eq!(rows[0].reference, reference);
    assert!(rows.iter().all(|row| row.reference != "ESKI205"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn other_errors_are_not_recorded(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;

    let reply = admin
        .get(&format!("/api/v1/products/{}", Uuid::now_v7()))
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    assert_eq!(reply.problem().reference, None);

    let rows: Vec<ServerErrorRow> = admin.get("/api/v1/system/errors").await.json();
    assert!(rows.is_empty());
}

/// Form, tarih seçilince sorar: kayıtta çıkacak hata önceden, aynı cümle ve düğmeyle gelir.
#[sqlx::test(migrations = "../../migrations")]
async fn the_date_check_warns_before_the_save(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let check = |uri: &'static str| {
        let admin = &admin;
        async move {
            let reply = admin.get(uri).await;
            assert_eq!(reply.status, StatusCode::OK, "{uri}");
            reply.json::<DateCheck>().warnings
        }
    };

    // Kur tablosu boş: her belge rapor için EUR kurunu ister; USD belge USD kurunu da ister.
    let warnings = check("/api/v1/date-check?date=2026-11-24&currency=TRY").await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].blocks);
    assert!(warnings[0].text.contains("EUR kuru yok"));
    assert_eq!(warnings[0].actions[0].label, "Kuru gir");
    let warnings = check("/api/v1/date-check?date=2026-11-24&currency=USD").await;
    assert_eq!(warnings.len(), 2);
    assert!(warnings[1].text.contains("USD kuru yok"));

    // Kur var, dönem açık: uyarı yok.
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', k, 50, 'kktcmb'
           FROM generate_series(date '2026-11-01', date '2026-11-30', '1 day') d,
                (VALUES ('buying'), ('selling')) AS kind(k)",
    )
    .execute(&db)
    .await
    .unwrap();
    assert!(
        check("/api/v1/date-check?date=2026-11-24&currency=EUR")
            .await
            .is_empty()
    );

    // Kur eski: kayıt yapılır, yalnız dikkat çekilir.
    let warnings = check("/api/v1/date-check?date=2027-03-01&currency=EUR").await;
    assert_eq!(warnings.len(), 1);
    assert!(!warnings[0].blocks);
    assert!(warnings[0].text.contains("30.11.2026 tarihli"));

    // Dönem kilitli: kilidin sayfasına düğme.
    sqlx::query(
        "INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('Firma', '2026-11-15')",
    )
    .execute(&db)
    .await
    .unwrap();
    let warnings = check("/api/v1/date-check?date=2026-11-10&currency=EUR").await;
    assert_eq!(warnings.len(), 1);
    assert!(warnings[0].blocks);
    assert!(warnings[0].text.starts_with("Dönem kilitli"));
    assert_eq!(warnings[0].actions[0].href, "/kdv");

    let reply = admin.get("/api/v1/date-check?date=24.11.2026").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}
