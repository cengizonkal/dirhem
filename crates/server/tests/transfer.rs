//! Aktarım dosyası testleri: şablon, örnek dosya ve denetim (docs/aktarim-dosyasi.md).
#![allow(clippy::type_complexity)]

mod common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{TransferProblemLevel, TransferReport};
use dirhem_server::transfer::cells::Money;
use dirhem_server::transfer::{sample::sample, template};
use rust_decimal::dec;
use sqlx::PgPool;

async fn admin(db: &PgPool) -> Client {
    Client::signed_in(db, "ali", "Yönetici").await
}

async fn check(client: &Client, bytes: Vec<u8>) -> TransferReport {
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
    assert_eq!(report.sheets.len(), 18);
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

/// Başlık → (eklenen, değişen, değişmeyen, atlanan).
fn sections(report: &TransferReport) -> std::collections::BTreeMap<&str, (u32, u32, u32, u32)> {
    report
        .sections
        .iter()
        .map(|s| {
            (
                s.title.as_str(),
                (s.added, s.updated, s.unchanged, s.skipped),
            )
        })
        .collect()
}

async fn count(db: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(db)
        .await
        .unwrap()
}

async fn import(client: &Client, bytes: Vec<u8>) -> TransferReport {
    let reply = client.post_bytes("/api/v1/transfer/import", bytes).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Örnek dosyada kur gereken tarihler için sabit kurlar.
async fn rates(db: &PgPool) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, c, k, CASE c WHEN 'EUR' THEN 40 ELSE 35 END, 'tcmb'
           FROM generate_series('2025-01-01'::date, '2026-12-31'::date, '1 day') d,
                unnest(ARRAY['EUR', 'USD']) c, unnest(ARRAY['buying', 'selling']) k
         ON CONFLICT DO NOTHING",
    )
    .execute(db)
    .await
    .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_sample_is_written_once_and_a_second_upload_changes_nothing(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    let bytes = template::workbook(&sample()).unwrap();

    // Ön izleme yazılacakları söyler, yazmaz.
    let preview = check(&admin, bytes.clone()).await;
    assert!(!preview.applied);
    let expected = std::collections::BTreeMap::from([
        ("Ürünler", (5, 0, 0, 0)),
        ("Cariler", (4, 0, 0, 0)),
        ("Personel", (2, 0, 0, 0)),
        ("Kasa ve banka hesapları", (4, 0, 0, 0)),
        ("Demirbaşlar", (2, 0, 0, 0)),
        ("Müşteri fiyatları", (2, 0, 0, 0)),
        ("Geçmiş faturalar", (4, 0, 0, 0)),
        // Dirhem'de bu günlerin kuru var: dosyadaki kurlar kullanılmaz.
        ("Kurlar", (0, 0, 8, 0)),
    ]);
    assert_eq!(sections(&preview), expected);
    assert_eq!(preview.next_invoice_no.as_deref(), Some("KM-2026-00121"));
    assert_eq!(preview.next_form_no, Some(341));
    assert_eq!(count(&db, "products").await, 0);

    let written = import(&admin, bytes.clone()).await;
    assert!(written.applied);
    assert_eq!(sections(&written), expected);
    assert_eq!(count(&db, "products").await, 5);
    assert_eq!(count(&db, "parties").await, 6);
    assert_eq!(count(&db, "money_accounts").await, 4);
    assert_eq!(count(&db, "fixed_assets").await, 2);
    assert_eq!(count(&db, "customer_prices").await, 2);
    assert_eq!(count(&db, "legacy_invoices").await, 4);
    assert_eq!(count(&db, "legacy_invoice_lines").await, 5);
    // Kart ayrıntıları.
    let (tracked, kind, per_box): (bool, String, Option<i32>) = sqlx::query_as(
        "SELECT expiry_tracked, kind, units_per_box FROM products WHERE code = 'DZ-500'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((tracked, kind.as_str(), per_box), (true, "goods", Some(20)));
    let salary: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT d.net_salary FROM employee_details d JOIN parties p ON p.id = d.party_id
          WHERE p.name = 'Ayşe Yılmaz' AND p.is_employee",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(salary, dec!(35000));
    let (cost_try, cost_eur): (rust_decimal::Decimal, rust_decimal::Decimal) = sqlx::query_as(
        "SELECT cost_try, cost_eur FROM fixed_assets WHERE name = 'Dizüstü bilgisayar'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((cost_try, cost_eur), (dec!(36000), dec!(900)));
    let (customer, cancelled): (Option<uuid::Uuid>, bool) = sqlx::query_as(
        "SELECT customer_id, is_cancelled FROM legacy_invoices WHERE legacy_no = 'INV-2026-0090'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(customer.is_some());
    assert!(cancelled);
    let cost: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT unit_cost FROM legacy_invoice_lines WHERE product_name = 'Kağıt havlu'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(cost, Some(dec!(1.4)));
    let codes: i64 = count(&db, "import_links").await;
    assert_eq!(codes, 8, "4 cari, 2 personel, 2 demirbaş kodu");

    // Aynı dosya ikinci kez: hiçbir şey değişmez.
    let again = import(&admin, bytes).await;
    for section in &again.sections {
        assert_eq!(
            (section.added, section.updated),
            (0, 0),
            "{} değişti: {:?}",
            section.title,
            again.changes
        );
    }
    assert!(again.changes.is_empty(), "{:?}", again.changes);
    assert_eq!(count(&db, "parties").await, 6);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_corrected_file_changes_only_what_differs(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    // Dirhem'de aynı unvanla açılmış cari: dosyadaki koda bağlanır, boş alanları dolar.
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, phone, created_by)
         SELECT gen_random_uuid(), 'DENİZ OTEL LTD.', true, '111', id FROM users LIMIT 1",
    )
    .execute(&db)
    .await
    .unwrap();
    import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(count(&db, "parties").await, 6);

    let mut corrected = sample();
    corrected.products[0].list_price = Some(dirhem_server::transfer::cells::Price(dec!(2.75)));
    corrected.products[1].brand = None; // boş hücre silmez
    corrected.parties[0].name = "Deniz Otel Turizm Ltd.".to_owned();
    corrected.past_invoices[1].net = Money(dec!(900));
    corrected.past_invoices[1].gross = Some(Money(dec!(1042.40)));
    let report = import(&admin, template::workbook(&corrected).unwrap()).await;
    let found = sections(&report);
    assert_eq!(found["Ürünler"], (0, 1, 4, 0));
    assert_eq!(found["Cariler"], (0, 1, 3, 0));
    assert_eq!(found["Geçmiş faturalar"], (0, 1, 3, 0));
    assert!(
        report
            .changes
            .iter()
            .any(|c| c == "Ürün KH-100: liste fiyatı 2,5 → 2,75"),
        "{:?}",
        report.changes
    );
    // Cari koduyla bulundu: unvanı değişti, yeni cari açılmadı.
    assert_eq!(count(&db, "parties").await, 6);
    let phone: Option<String> =
        sqlx::query_scalar("SELECT phone FROM parties WHERE name = 'Deniz Otel Turizm Ltd.'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(phone.as_deref(), Some("0392 000 00 01"));
    let net: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT net_amount FROM legacy_invoices WHERE legacy_no = 'INV-2026-0098'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(net, Some(dec!(900)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_file_with_errors_writes_nothing(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    let mut transfer = sample();
    transfer.stock[0].product = "YOK-1".to_owned();
    let bytes = template::workbook(&transfer).unwrap();
    let preview = check(&admin, bytes.clone()).await;
    assert_eq!(preview.errors(), 1);
    assert!(preview.sections.is_empty());
    let reply = admin.post_bytes("/api/v1/transfer/import", bytes).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(count(&db, "products").await, 0);
    assert_eq!(count(&db, "parties").await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn rates_come_from_the_file_when_dirhem_has_none(db: PgPool) {
    let admin = admin(&db).await;
    let report = import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(sections(&report)["Kurlar"], (8, 0, 0, 0));
    assert_eq!(sections(&report)["Demirbaşlar"], (2, 0, 0, 0));
    let (cost_try, cost_eur): (rust_decimal::Decimal, rust_decimal::Decimal) = sqlx::query_as(
        "SELECT cost_try, cost_eur FROM fixed_assets WHERE name = 'Dizüstü bilgisayar'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((cost_try, cost_eur), (dec!(35190), dec!(900)));
    let manual: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM exchange_rates WHERE source = 'manual' AND rate_kind = 'selling'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(manual, 8);
}
