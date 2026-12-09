//! Güncelleme sayfasının uçları: durum, "Şimdi denetle", paket yükleme.

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::Client;
use dirhem_api_types::{UpdateSource, UpdateState, UpdateStatus};
use dirhem_server::update::Paths;
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

/// Güncelleyicinin durum dizini ve sunucunun istek dizini, geçici bir yerde.
fn directories() -> Paths {
    let root = std::env::temp_dir().join(format!("dirhem-update-{}", Uuid::now_v7()));
    let paths = Paths {
        status_dir: root.join("durum"),
        request_dir: root.join("istek"),
    };
    std::fs::create_dir_all(&paths.status_dir).unwrap();
    std::fs::create_dir_all(&paths.request_dir).unwrap();
    paths
}

async fn send(
    db: &PgPool,
    paths: Option<&Paths>,
    cookie: &str,
    request: axum::http::request::Builder,
    body: Vec<u8>,
) -> (StatusCode, Vec<u8>) {
    let state = AppState::new(db.clone())
        .with_release(Some("20261125-121500".to_owned()))
        .with_update(paths.cloned());
    let response = app(state)
        .oneshot(
            request
                .header(header::COOKIE, cookie)
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

async fn status(db: &PgPool, paths: Option<&Paths>, cookie: &str) -> UpdateStatus {
    let (code, body) = send(
        db,
        paths,
        cookie,
        Request::get("/api/v1/system/update"),
        Vec::new(),
    )
    .await;
    assert_eq!(code, StatusCode::OK);
    serde_json::from_slice(&body).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn without_the_updater_only_the_version_is_known(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let status = status(&db, None, admin.cookie()).await;
    assert!(!status.available);
    assert_eq!(status.version.as_deref(), Some("20261125-121500"));
    assert_eq!(status.last_run, None);

    let (code, _) = send(
        &db,
        None,
        admin.cookie(),
        Request::post("/api/v1/system/update/check"),
        Vec::new(),
    )
    .await;
    assert_eq!(code, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn shows_what_the_updater_wrote(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let paths = directories();
    std::fs::write(
        paths.status_dir.join("durum"),
        "durum=kurulamadi\nzaman=25.11.2026 03:21\nepoch=1\nkaynak=github\nsurum=20261126-090000\n\
         mesaj=Yeni sürüm test ortamında açılmadı; canlıya dokunulmadı.\n",
    )
    .unwrap();
    std::fs::write(
        paths.status_dir.join("son-denetim"),
        format!(
            "zaman=25.11.2026 03:15\nepoch={}\n",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_secs()
        ),
    )
    .unwrap();
    std::fs::write(paths.status_dir.join("gunluk"), "== Paket doğrulanıyor\n").unwrap();

    let status = status(&db, Some(&paths), admin.cookie()).await;
    assert!(status.available);
    assert!(!status.busy);
    let run = status.last_run.unwrap();
    assert_eq!(run.state, UpdateState::InstallFailed);
    assert_eq!(run.source, UpdateSource::Github);
    assert_eq!(run.version.as_deref(), Some("20261126-090000"));
    assert_eq!(status.last_check_at.as_deref(), Some("25.11.2026 03:15"));
    assert!(status.warning.unwrap().contains("canlıya dokunulmadı"));
    assert_eq!(status.log.as_deref(), Some("== Paket doğrulanıyor"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn check_leaves_a_request_for_the_updater(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let paths = directories();
    let check = || {
        send(
            &db,
            Some(&paths),
            admin.cookie(),
            Request::post("/api/v1/system/update/check"),
            Vec::new(),
        )
    };
    let (code, body) = check().await;
    assert_eq!(code, StatusCode::ACCEPTED);
    let status: UpdateStatus = serde_json::from_slice(&body).unwrap();
    assert!(status.busy);
    assert_eq!(
        std::fs::read_to_string(paths.request_dir.join("istek")).unwrap(),
        "denetle"
    );
    // İstek işlenene kadar ikincisi kabul edilmez.
    let (code, _) = check().await;
    assert_eq!(code, StatusCode::CONFLICT);

    let summary: String =
        sqlx::query_scalar("SELECT summary FROM audit_log WHERE entity_type = 'system_update'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(summary, "Güncelleme denetimi istendi");
}

#[sqlx::test(migrations = "../../migrations")]
async fn upload_stores_the_package_and_asks_for_installation(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let paths = directories();
    let upload = |body: Vec<u8>| {
        send(
            &db,
            Some(&paths),
            admin.cookie(),
            Request::put("/api/v1/system/update/package"),
            body,
        )
    };

    // Boş ya da çok küçük dosya paket değildir; istek bırakılmaz.
    let (code, _) = upload(b"paket degil".to_vec()).await;
    assert_eq!(code, StatusCode::CONFLICT);
    assert!(!paths.request_dir.join("istek").exists());
    assert!(!paths.request_dir.join("paket.tar").exists());
    assert!(!paths.request_dir.join("paket.tar.partial").exists());

    let package = vec![7u8; 3 * 1024 * 1024];
    let (code, _) = upload(package.clone()).await;
    assert_eq!(code, StatusCode::ACCEPTED);
    assert_eq!(
        std::fs::read(paths.request_dir.join("paket.tar")).unwrap(),
        package
    );
    assert_eq!(
        std::fs::read_to_string(paths.request_dir.join("istek")).unwrap(),
        "dosya"
    );
    // Kurulum sürerken yeni paket kabul edilmez.
    let (code, _) = upload(package).await;
    assert_eq!(code, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_those_who_edit_settings_may_update(db: PgPool) {
    let worker = Client::signed_in(&db, "ayse", "Çalışan").await;
    let paths = directories();
    for request in [
        Request::get("/api/v1/system/update"),
        Request::post("/api/v1/system/update/check"),
        Request::put("/api/v1/system/update/package"),
    ] {
        let (code, _) = send(&db, Some(&paths), worker.cookie(), request, vec![0; 2048]).await;
        assert_eq!(code, StatusCode::FORBIDDEN);
    }
    assert!(!paths.request_dir.join("istek").exists());

    let anonymous = send(
        &db,
        Some(&paths),
        "",
        Request::get("/api/v1/system/update"),
        Vec::new(),
    )
    .await;
    assert_eq!(anonymous.0, StatusCode::UNAUTHORIZED);
}
