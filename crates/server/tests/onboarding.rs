//! İlk kurulum testleri: tarayıcıdan ilk yönetici, firma logosu ve giriş ekranının firma bilgisi.

use crate::common;

use std::io::Cursor;

use axum::http::{StatusCode, header};
use common::Client;
use dirhem_api_types::{Branding, CurrentUser, FirstAdminInput, Settings, SetupStatus};
use image::{DynamicImage, ImageFormat, Rgba, RgbaImage};
use sqlx::PgPool;

fn admin_input() -> FirstAdminInput {
    FirstAdminInput {
        display_name: " Ayşe Kaya ".to_owned(),
        username: " Ayse ".to_owned(),
        password: "uzun-bir-parola".to_owned(),
    }
}

fn png(width: u32, height: u32) -> Vec<u8> {
    let image = RgbaImage::from_pixel(width, height, Rgba([20, 60, 120, 255]));
    let mut out = Vec::new();
    DynamicImage::ImageRgba8(image)
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .unwrap();
    out
}

async fn needs_admin(db: &PgPool) -> bool {
    let status: SetupStatus = Client::anonymous(db).get("/api/v1/setup").await.json();
    status.needs_admin
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_first_admin_is_opened_once_from_the_browser(db: PgPool) {
    assert!(needs_admin(&db).await);
    let anonymous = Client::anonymous(&db);

    // Eksik bilgi: hiçbir şey yazılmaz.
    let reply = anonymous
        .post(
            "/api/v1/setup/admin",
            &FirstAdminInput {
                display_name: " ".to_owned(),
                username: "Ali Veli".to_owned(),
                password: "kisa".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut fields: Vec<String> = reply
        .problem()
        .errors
        .into_iter()
        .map(|e| e.field)
        .collect();
    fields.sort();
    assert_eq!(fields, ["display_name", "password", "username"]);
    assert!(needs_admin(&db).await);

    let reply = anonymous.post("/api/v1/setup/admin", &admin_input()).await;
    assert_eq!(reply.status, StatusCode::OK);
    let user: CurrentUser = reply.json();
    assert_eq!(user.username, "ayse");
    assert_eq!(user.display_name, "Ayşe Kaya");
    assert_eq!(user.role, "Yönetici");
    assert!(user.permissions.iter().any(|p| p == "settings.edit"));
    // Cevap oturumu da açar.
    let cookie = reply.headers[header::SET_COOKIE].to_str().unwrap();
    assert!(cookie.contains("HttpOnly"), "{cookie}");
    assert!(!needs_admin(&db).await);

    // Kapı kapandı: ikinci istek kimseyi açmaz.
    let again = anonymous
        .post(
            "/api/v1/setup/admin",
            &FirstAdminInput {
                username: "ikinci".to_owned(),
                ..admin_input()
            },
        )
        .await;
    assert_eq!(again.status, StatusCode::CONFLICT);
    let users: i64 = sqlx::query_scalar("SELECT count(*) FROM users")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(users, 1);

    assert!(
        Client::log_in(&db, "ayse", "uzun-bir-parola")
            .await
            .is_some()
    );
    let summary: String =
        sqlx::query_scalar("SELECT summary FROM audit_log WHERE entity_type = 'user'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(summary, "İlk yönetici açıldı: Ayşe Kaya (ayse)");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_install_with_users_has_no_first_admin_form(db: PgPool) {
    Client::signed_in(&db, "ali", "Çalışan").await;
    assert!(!needs_admin(&db).await);
    let reply = Client::anonymous(&db)
        .post("/api/v1/setup/admin", &admin_input())
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_logo_and_the_short_name_reach_the_login_screen(db: PgPool) {
    let anonymous = Client::anonymous(&db);
    let branding: Branding = anonymous.get("/api/v1/branding").await.json();
    assert_eq!(branding, Branding::default());

    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut settings: Settings = admin.get("/api/v1/settings").await.json();
    assert!(!settings.has_logo);
    settings.fields.legal_name = "Örnek Medikal Ticaret Ltd.".to_owned();
    settings.fields.email = Some(" ofis@ornek.com ".to_owned());
    admin.put("/api/v1/settings", &settings.fields).await;
    let branding: Branding = anonymous.get("/api/v1/branding").await.json();
    assert_eq!(branding.name.as_deref(), Some("Örnek Medikal Ticaret Ltd."));
    settings.fields.short_name = Some("Örnek Medikal".to_owned());
    let saved: Settings = admin.put("/api/v1/settings", &settings.fields).await.json();
    assert_eq!(saved.fields.email.as_deref(), Some("ofis@ornek.com"));
    let branding: Branding = anonymous.get("/api/v1/branding").await.json();
    assert_eq!(branding.name.as_deref(), Some("Örnek Medikal"));
    assert_eq!(branding.logo_url, None);

    // Büyük logo küçültülür ve PNG olarak saklanır.
    let reply = admin
        .put_bytes("/api/v1/settings/logo", "image/png", png(1600, 400))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let with_logo: Settings = reply.json();
    assert!(with_logo.has_logo);
    let branding: Branding = anonymous.get("/api/v1/branding").await.json();
    let url = branding.logo_url.unwrap();
    assert!(url.starts_with("/api/v1/branding/logo?v="), "{url}");
    let logo = anonymous.get(&url).await;
    assert_eq!(logo.status, StatusCode::OK);
    assert_eq!(logo.headers[header::CONTENT_TYPE], "image/png");
    let stored = image::load_from_memory_with_format(&logo.body, ImageFormat::Png).unwrap();
    assert_eq!((stored.width(), stored.height()), (800, 200));
    // Değişmeyen logo yeniden indirilmez.
    let etag = logo.headers[header::ETAG].to_str().unwrap().to_owned();
    let cached = anonymous.get_with(&url, "if-none-match", &etag).await;
    assert_eq!(cached.status, StatusCode::NOT_MODIFIED);

    // Yeni logo eskisinin yerini alır; adres de değişir.
    admin
        .put_bytes("/api/v1/settings/logo", "image/png", png(300, 300))
        .await;
    let branding: Branding = anonymous.get("/api/v1/branding").await.json();
    assert_ne!(branding.logo_url.as_deref(), Some(url.as_str()));

    let reply = admin
        .put_bytes(
            "/api/v1/settings/logo",
            "image/svg+xml",
            b"<svg xmlns='http://www.w3.org/2000/svg'/>".to_vec(),
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "logo");

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let reply = employee
        .put_bytes("/api/v1/settings/logo", "image/png", png(100, 100))
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(
        employee.delete("/api/v1/settings/logo").await.status,
        StatusCode::FORBIDDEN
    );

    let removed: Settings = admin.delete("/api/v1/settings/logo").await.json();
    assert!(!removed.has_logo);
    assert_eq!(
        anonymous.get("/api/v1/branding/logo").await.status,
        StatusCode::NOT_FOUND
    );
    let summaries: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_log WHERE summary LIKE 'Firma logosu%' ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        summaries,
        [
            "Firma logosu eklendi",
            "Firma logosu değiştirildi",
            "Firma logosu kaldırıldı"
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn new_settings_fields_are_checked(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut settings: Settings = admin.get("/api/v1/settings").await.json();
    settings.fields.legal_name = "Firma".to_owned();
    settings.fields.email = Some("ofis".to_owned());
    settings.fields.short_name = Some("x".repeat(41));
    settings.fields.invoice_prefix = "ŞK".to_owned();
    let reply = admin.put("/api/v1/settings", &settings.fields).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let mut fields: Vec<String> = reply
        .problem()
        .errors
        .into_iter()
        .map(|e| e.field)
        .collect();
    fields.sort();
    assert_eq!(fields, ["email", "invoice_prefix", "short_name"]);
}
