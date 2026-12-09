//! Yedek sayfasının uçları: gece yedeğinin durumu ve veritabanının o anki yedeğinin indirilmesi.
//! İndirme gerçek `pg_dump`'ı çalıştırır (geliştirme makinesinde kurulu).

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::Client;
use dirhem_api_types::BackupStatus;
use dirhem_server::old_program::archive;
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

/// Testin geçici veritabanının adresi: `DATABASE_URL`'deki sunucu ve parola, bu testin
/// veritabanı.
fn test_url(db: &PgPool) -> String {
    let base = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let (server, _) = base.rsplit_once('/').expect("adreste veritabanı adı yok");
    let name = db
        .connect_options()
        .get_database()
        .expect("veritabanı adı")
        .to_owned();
    format!("{server}/{name}")
}

struct Reply {
    status: StatusCode,
    disposition: Option<String>,
    body: Vec<u8>,
}

async fn get(db: &PgPool, url: Option<String>, cookie: &str, path: &str) -> Reply {
    let state = AppState::new(db.clone()).with_database_url(url);
    let response = app(state)
        .oneshot(
            Request::get(path)
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let disposition = response
        .headers()
        .get(header::CONTENT_DISPOSITION)
        .map(|value| value.to_str().unwrap().to_owned());
    let body = response.into_body().collect().await.unwrap().to_bytes();
    Reply {
        status,
        disposition,
        body: body.to_vec(),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_manager_downloads_a_restorable_backup(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let reply = get(
        &db,
        Some(test_url(&db)),
        admin.cookie(),
        "/api/v1/system/backup/download",
    )
    .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let disposition = reply.disposition.unwrap();
    assert!(
        disposition.starts_with("attachment; filename=\"dirhem-")
            && disposition.ends_with(".dump\""),
        "{disposition}"
    );
    // pg_restore'un okuduğu biçim: tablolar ve satırları yedekte.
    let dump = archive::read(&reply.body).unwrap();
    assert!(dump.tables.contains_key("journal_entries"));
    let users = &dump.tables["users"];
    let username = users.column("username").unwrap();
    assert!(
        users
            .rows
            .iter()
            .any(|row| row[username].as_deref() == Some("ali"))
    );

    let logged: (String, String) =
        sqlx::query_as("SELECT action, summary FROM audit_log WHERE entity_type = 'backup'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(logged.0, "download");
    assert!(
        logged.1.starts_with("Veritabanı yedeği indirildi: dirhem-"),
        "{}",
        logged.1
    );

    let status = get(&db, None, admin.cookie(), "/api/v1/system/backup").await;
    assert_eq!(status.status, StatusCode::OK);
    let _: BackupStatus = serde_json::from_slice(&status.body).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_the_manager_downloads_and_only_with_a_database_address(db: PgPool) {
    let clerk = Client::signed_in(&db, "ayse", "Çalışan").await;
    let reply = get(
        &db,
        Some(test_url(&db)),
        clerk.cookie(),
        "/api/v1/system/backup/download",
    )
    .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(
        get(&db, None, clerk.cookie(), "/api/v1/system/backup")
            .await
            .status,
        StatusCode::FORBIDDEN
    );

    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let reply = get(&db, None, admin.cookie(), "/api/v1/system/backup/download").await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let none: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE entity_type = 'backup'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(none, 0);
}
