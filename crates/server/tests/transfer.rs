//! Aktarım dosyası testleri: şablon, örnek dosya ve denetim (docs/aktarim-dosyasi.md).
#![allow(clippy::type_complexity)]

mod common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{TransferCheck, TransferProblemLevel};
use dirhem_server::transfer::cells::Money;
use dirhem_server::transfer::{sample::sample, template};
use rust_decimal::dec;
use sqlx::PgPool;

async fn admin(db: &PgPool) -> Client {
    Client::signed_in(db, "ali", "Yönetici").await
}

async fn check(client: &Client, bytes: Vec<u8>) -> TransferCheck {
    let reply = client.post_bytes("/api/v1/transfer/check", bytes).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_template_and_the_sample_download_as_excel(db: PgPool) {
    let admin = admin(&db).await;
    for uri in ["/api/v1/transfer/template", "/api/v1/transfer/sample"] {
        let reply = admin.get(uri).await;
        assert_eq!(reply.status, StatusCode::OK, "{uri}");
        assert!(
            reply.body.starts_with(b"PK"),
            "{uri}: xlsx bir zip dosyasıdır"
        );
    }
    let blank = admin.get("/api/v1/transfer/template").await;
    let report = check(&admin, blank.body).await;
    assert!(report.sheets.is_empty());
    assert!(report.problems.is_empty(), "{:?}", report.problems);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sample_passes_the_check_on_an_empty_install(db: PgPool) {
    let admin = admin(&db).await;
    let bytes = admin.get("/api/v1/transfer/sample").await.body;
    let report = check(&admin, bytes).await;
    assert!(report.problems.is_empty(), "{:?}", report.problems);
    assert_eq!(report.transition_day.as_deref(), Some("01.12.2026"));
    assert_eq!(report.sheets.len(), 17);
    assert_eq!(report.sheets[0].sheet, "Ürünler");
    assert_eq!(report.sheets[0].rows, 5);
    // Kayıt yazılmadı.
    let products: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(products, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn problems_come_with_sheet_row_and_column(db: PgPool) {
    let admin = admin(&db).await;
    let mut transfer = sample();
    // Stok satırı bilinmeyen bir ürün; açık kalem bilinmeyen bir cari; eksi tutar.
    transfer.stock[0].product = "YOK-1".to_owned();
    transfer.open_items[2].party = "Kimse Ltd.".to_owned();
    transfer.open_items[3].amount = Money(dec!(-5));
    // Firma ayarlarındaki unvandan farklı unvan: uyarı.
    transfer.info.company = Some("Başka Firma".to_owned());
    sqlx::query(
        "INSERT INTO company_settings (legal_name) VALUES ('Örnek Ticaret Ltd.')
         ON CONFLICT (id) DO UPDATE SET legal_name = excluded.legal_name",
    )
    .execute(&db)
    .await
    .unwrap();
    let bytes = template::workbook(&transfer).unwrap();
    let report = check(&admin, bytes).await;
    let found: Vec<(
        TransferProblemLevel,
        Option<&str>,
        Option<u32>,
        Option<&str>,
    )> = report
        .problems
        .iter()
        .map(|p| (p.level, p.sheet.as_deref(), p.row, p.column.as_deref()))
        .collect();
    use TransferProblemLevel::{Error, Warning};
    assert_eq!(
        found,
        vec![
            (Error, Some("Açık kalemler"), Some(4), Some("Cari")),
            (Error, Some("Açık kalemler"), Some(5), Some("Kalan tutar")),
            (Error, Some("Stok"), Some(2), Some("Ürün kodu")),
            (Warning, Some("Bilgi"), None, None),
        ]
    );
    assert_eq!(report.errors(), 3);
    assert_eq!(report.problems[0].value.as_deref(), Some("Kimse Ltd."));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_that_is_not_excel_is_refused(db: PgPool) {
    let admin = admin(&db).await;
    let reply = admin
        .post_bytes("/api/v1/transfer/check", b"PGDMP".to_vec())
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let reply = admin.post_bytes("/api/v1/transfer/check", Vec::new()).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_settings_editors_use_the_transfer(db: PgPool) {
    let clerk = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert_eq!(
        clerk.get("/api/v1/transfer/template").await.status,
        StatusCode::FORBIDDEN
    );
    let bytes = template::workbook(&sample()).unwrap();
    assert_eq!(
        clerk
            .post_bytes("/api/v1/transfer/check", bytes)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}
