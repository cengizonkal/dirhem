//! Belge eki testleri.

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use dirhem_api_types::Attachment;
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

/// Ham gövdeyle yükleme; ortak istemci JSON gönderdiği için burada ayrı.
async fn upload(
    db: &PgPool,
    files: &std::path::Path,
    cookie: &str,
    id: Uuid,
    query: &str,
    content_type: &str,
    body: &[u8],
) -> (StatusCode, Vec<u8>) {
    let response = app(AppState::new(db.clone()).with_files_dir(files.to_owned()))
        .oneshot(
            Request::put(format!("/api/v1/attachments/{id}?{query}"))
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, content_type)
                .body(Body::from(body.to_vec()))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    (
        status,
        response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    )
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_photo_is_stored_once_listed_and_downloaded(db: PgPool) {
    let client = common::Client::signed_in(&db, "ali", "Yönetici").await;
    let cookie = client.cookie().to_owned();
    let files = std::env::temp_dir().join(format!("dirhem-test-files-{}", Uuid::now_v7()));
    let entity = Uuid::now_v7();
    let query =
        format!("entity_type=purchase_invoice&entity_id={entity}&file_name=fatura%20%C3%B6n.jpg");
    let photo = b"\xff\xd8\xff\xe0 sahte jpeg";

    let id = Uuid::now_v7();
    let (status, body) = upload(&db, &files, &cookie, id, &query, "image/jpeg", photo).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let saved: Attachment = serde_json::from_slice(&body).unwrap();
    assert_eq!(saved.file_name, "fatura ön.jpg");
    assert_eq!(saved.size_bytes, photo.len() as u64);
    // Tekrar eden yükleme ikinci kayıt açmaz; aynı içerik diske bir kez yazılır.
    let (status, _) = upload(&db, &files, &cookie, id, &query, "image/jpeg", photo).await;
    assert_eq!(status, StatusCode::OK);
    upload(
        &db,
        &files,
        &cookie,
        Uuid::now_v7(),
        &query,
        "image/jpeg",
        photo,
    )
    .await;
    let stored: usize = std::fs::read_dir(&files)
        .unwrap()
        .map(|d| std::fs::read_dir(d.unwrap().path()).unwrap().count())
        .sum();
    assert_eq!(stored, 1);

    let list: Vec<Attachment> = client
        .get(&format!(
            "/api/v1/attachments?entity_type=purchase_invoice&entity_id={entity}"
        ))
        .await
        .json();
    assert_eq!(list.len(), 2);

    let response = app(AppState::new(db.clone()).with_files_dir(files.clone()))
        .oneshot(
            Request::get(format!("/api/v1/attachments/{id}/file"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(&bytes[..], photo);

    // Yalnızca PDF ve fotoğraf; bilinmeyen kayıt türüne ek yok.
    let (status, _) = upload(
        &db,
        &files,
        &cookie,
        Uuid::now_v7(),
        &query,
        "text/html",
        b"<b>",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let bad = format!("entity_type=users&entity_id={entity}&file_name=a.pdf");
    let (status, _) = upload(
        &db,
        &files,
        &cookie,
        Uuid::now_v7(),
        &bad,
        "application/pdf",
        b"%PDF",
    )
    .await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    std::fs::remove_dir_all(&files).ok();
}

/// Büyük fotoğraf küçültülüp JPEG olarak saklanır; adı, türü ve boyu buna göre yazılır.
#[sqlx::test(migrations = "../../migrations")]
async fn a_large_photo_is_stored_shrunk(db: PgPool) {
    use image::ImageEncoder;

    let client = common::Client::signed_in(&db, "ali", "Yönetici").await;
    let cookie = client.cookie().to_owned();
    let files = std::env::temp_dir().join(format!("dirhem-test-files-{}", Uuid::now_v7()));
    let entity = Uuid::now_v7();
    let query = format!("entity_type=expense&entity_id={entity}&file_name=fis.png");
    // Fotoğrafa benzer: renk geçişi üstünde hafif gürültü.
    let picture = image::RgbImage::from_fn(2400, 1600, |x, y| {
        let noise = (x.wrapping_mul(31) ^ y.wrapping_mul(17)) % 16;
        let v = u8::try_from((x / 12 + y / 9 + noise) % 256).unwrap();
        image::Rgb([v, v / 2, 255 - v])
    });
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png)
        .write_image(&picture, 2400, 1600, image::ExtendedColorType::Rgb8)
        .unwrap();

    let id = Uuid::now_v7();
    let (status, body) = upload(&db, &files, &cookie, id, &query, "image/png", &png).await;
    assert_eq!(
        status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&body)
    );
    let saved: Attachment = serde_json::from_slice(&body).unwrap();
    assert_eq!(saved.file_name, "fis.jpg");
    assert_eq!(saved.content_type, "image/jpeg");
    assert!(saved.size_bytes < png.len() as u64);

    let response = app(AppState::new(db.clone()).with_files_dir(files.clone()))
        .oneshot(
            Request::get(format!("/api/v1/attachments/{id}/file"))
                .header(header::COOKIE, &cookie)
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.headers()[header::CONTENT_TYPE], "image/jpeg");
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    assert_eq!(bytes.len() as u64, saved.size_bytes);
    let stored = image::load_from_memory_with_format(&bytes, image::ImageFormat::Jpeg).unwrap();
    assert_eq!((stored.width(), stored.height()), (2000, 1333));

    let history: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_log WHERE entity_id = $1 AND action = 'attach'",
    )
    .bind(entity)
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(history[0].contains("küçültüldü"), "{history:?}");
    std::fs::remove_dir_all(&files).ok();
}
