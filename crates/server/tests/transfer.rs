//! Aktarım dosyası testleri: şablon, örnek dosya ve denetim (docs/aktarim-dosyasi.md).
#![allow(clippy::type_complexity)]

use crate::common;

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
    assert_eq!(report.sheets.len(), 19);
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
        ("Açılış: kasa ve banka", (4, 0, 0, 0)),
        ("Açılış: açık kalemler", (4, 0, 0, 0)),
        ("Açılış: stok", (5, 0, 0, 0)),
        ("Açılış: çekler", (1, 0, 0, 0)),
        ("Açılış: krediler", (1, 0, 0, 0)),
        ("Açılış: diğer bakiyeler", (2, 0, 0, 0)),
        // Dördüncü fatura iptal: deftere girmez.
        ("Geçmiş satışlar", (3, 0, 0, 0)),
        ("Geçmiş giderler", (4, 0, 0, 0)),
        ("Geçmiş tahsilat ve ödemeler", (2, 0, 0, 0)),
        ("Geçmiş alışlar", (2, 0, 0, 0)),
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
    assert_eq!(count(&db, "legacy_purchases").await, 2);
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
    assert_eq!(
        codes, 13,
        "4 cari, 2 personel, 2 demirbaş, 1 kredi, 4 geçmiş gider"
    );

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
    // KDV düzeltmesi: toplam aynı, KDV hariç ve KDV değişir.
    corrected.past_invoices[0].net = Money(dec!(99.43));
    corrected.past_invoices[0].vat = Money(dec!(4.97));
    let report = import(&admin, template::workbook(&corrected).unwrap()).await;
    let found = sections(&report);
    assert_eq!(found["Ürünler"], (0, 1, 4, 0));
    assert_eq!(found["Cariler"], (0, 1, 3, 0));
    assert_eq!(found["Geçmiş faturalar"], (0, 2, 2, 0));
    for expected in [
        "Ürün KH-100: liste fiyatı 2,5 → 2,75",
        "Geçmiş fatura INV-2026-0090: KDV hariç 90 → 99,43 EUR",
        "Geçmiş fatura INV-2026-0098: KDV hariç 890 → 900 EUR, toplam 1.032,4 → 1.042,4 EUR",
    ] {
        assert!(
            report.changes.iter().any(|c| c == expected),
            "{expected}: {:?}",
            report.changes
        );
    }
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

async fn opening_entries(db: &PgPool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM journal_entries WHERE source_type = 'opening'")
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn openings_are_written_from_the_file_and_compared_with_the_control_sheet(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    let bytes = template::workbook(&sample()).unwrap();
    let report = import(&admin, bytes.clone()).await;
    let found = sections(&report);
    assert_eq!(found["Açılış: kasa ve banka"], (4, 0, 0, 0));
    assert_eq!(found["Açılış: açık kalemler"], (4, 0, 0, 0));
    assert_eq!(found["Açılış: stok"], (5, 0, 0, 0));
    assert_eq!(found["Açılış: çekler"], (1, 0, 0, 0));
    assert_eq!(found["Açılış: krediler"], (1, 0, 0, 0));
    assert_eq!(found["Açılış: diğer bakiyeler"], (2, 0, 0, 0));
    assert_eq!(opening_entries(&db).await, 5);
    // Kontrol sayfasındaki toplamların hepsi tutar.
    assert_eq!(report.controls.len(), 7);
    assert!(
        report.controls.iter().all(|c| c.ok),
        "{:?}",
        report.controls
    );
    // Açık kalemler tahsilatla kapanabilir: carinin açık kalemleri.
    let items: Vec<(String, rust_decimal::Decimal, String)> = sqlx::query_as(
        "SELECT p.name, o.amount, o.currency FROM opening_items o JOIN parties p ON p.id = o.party_id
          WHERE o.source_id IS NOT NULL ORDER BY o.amount",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(items.len(), 4);
    assert_eq!(
        items[0],
        ("Deniz Otel Ltd.".to_owned(), dec!(639.60), "EUR".to_owned())
    );
    // Stok: partiler SKT, lot no ve maliyetle; maliyeti boş satır toplu bedelden pay aldı.
    let lots: Vec<(
        String,
        Option<String>,
        i32,
        rust_decimal::Decimal,
        bool,
        String,
    )> = sqlx::query_as(
        "SELECT p.code, l.lot_no, b.quantity, l.unit_cost_eur, l.cost_is_estimated, l.cost_currency
           FROM lots l JOIN products p ON p.id = l.product_id JOIN lot_balances b ON b.lot_id = l.id
          ORDER BY p.code, l.expiry_date",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(lots.len(), 5);
    assert_eq!(
        lots[0],
        (
            "A4-80".to_owned(),
            None,
            150,
            dec!(2.2),
            true,
            "EUR".to_owned()
        )
    );
    assert_eq!(lots[1].1.as_deref(), Some("L2405"));
    // 28 USD × 35 / 40 = 24,50 EUR (testin sabit kurları).
    assert_eq!(lots[4].0, "TN-12");
    assert_eq!(
        (lots[4].3, lots[4].4, lots[4].5.as_str()),
        (dec!(24.5), true, "USD")
    );
    // Mizan dengede: karşı hesap açılış hesabı.
    let unbalanced: rust_decimal::Decimal =
        sqlx::query_scalar("SELECT coalesce(sum(debit_try - credit_try), 0) FROM journal_lines")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(unbalanced, dec!(0));

    // Aynı dosya: açılışlar değişmez, yeni fiş yazılmaz.
    let again = import(&admin, bytes).await;
    assert_eq!(sections(&again)["Açılış: stok"], (0, 0, 5, 0));
    assert_eq!(sections(&again)["Açılış: açık kalemler"], (0, 0, 4, 0));
    assert_eq!(sections(&again)["Açılış: krediler"], (0, 0, 1, 0));
    assert_eq!(opening_entries(&db).await, 5);
    assert!(again.controls.iter().all(|c| c.ok), "{:?}", again.controls);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_changed_opening_is_replaced_until_it_is_used(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    import(&admin, template::workbook(&sample()).unwrap()).await;

    // Sayım düzeldi: KH-100 240 değil 250 adet. Açılış ters kayıtla kapanır, yenisi yazılır.
    let mut corrected = sample();
    corrected.stock[0].quantity = 250;
    let report = import(&admin, template::workbook(&corrected).unwrap()).await;
    assert_eq!(sections(&report)["Açılış: stok"], (0, 5, 0, 0));
    assert_eq!(
        opening_entries(&db).await,
        7,
        "5 + ters kayıt + yeni açılış"
    );
    let pieces: i64 = sqlx::query_scalar(
        "SELECT sum(b.quantity) FROM lot_balances b JOIN lots l ON l.id = b.lot_id
           JOIN products p ON p.id = l.product_id WHERE p.code = 'KH-100'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(pieces, 250);
    let stock_value: rust_decimal::Decimal = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = '153'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    // 250 × 1,40 + 60 × 2,10 + 40 × 2,25 + 330 + 8 × 24,50 = 1.092 EUR × 40.
    assert_eq!(stock_value, dec!(43680));

    // Partiden mal çıktı: açılış artık dosyayla değişmez, hiçbir şey yazılmaz.
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, moved_on, created_by)
         SELECT gen_random_uuid(), l.id, 'giveaway', -1, l.unit_cost_try, l.unit_cost_eur,
                'stock_issue', gen_random_uuid(), '2026-12-02', (SELECT id FROM users LIMIT 1)
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
           JOIN products p ON p.id = l.product_id
          WHERE p.code = 'KH-100' AND b.quantity > 0",
    )
    .execute(&db)
    .await
    .unwrap();
    corrected.stock[0].quantity = 260;
    let bytes = template::workbook(&corrected).unwrap();
    let preview = check(&admin, bytes.clone()).await;
    assert_eq!(preview.errors(), 1);
    assert!(
        preview.problems[0].message.contains("mal çıktı"),
        "{:?}",
        preview.problems
    );
    let reply = admin.post_bytes("/api/v1/transfer/import", bytes).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(opening_entries(&db).await, 7);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_open_item_corrected_in_dirhem_keeps_the_file_from_replacing_the_opening(db: PgPool) {
    use dirhem_api_types::{OpeningItemDetail, OpeningItemEdit};

    rates(&db).await;
    let admin = admin(&db).await;
    import(&admin, template::workbook(&sample()).unwrap()).await;
    let entries = opening_entries(&db).await;
    let (id,): (uuid::Uuid,) =
        sqlx::query_as("SELECT id FROM opening_items WHERE amount = 639.60 AND currency = 'EUR'")
            .fetch_one(&db)
            .await
            .unwrap();
    let item: OpeningItemDetail = admin
        .get(&format!("/api/v1/opening/items/{id}"))
        .await
        .json();
    // Tutar Dirhem'de düzeltildi: 639,60 → 600 EUR.
    let reply = admin
        .put(
            &format!("/api/v1/opening/items/{id}"),
            &OpeningItemEdit {
                doc_no: item.doc_no.clone(),
                doc_date: item.doc_date,
                due_date: item.due_date,
                currency: item.currency,
                amount: dec!(600),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // Aynı dosya: sayfa değişmedi, açılışa dokunulmaz.
    let again = import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(sections(&again)["Açılış: açık kalemler"], (0, 0, 4, 0));

    // Dosyada açık kalemler değişti: eski açılış geri alınamaz, düzeltme Dirhem'de yapılır.
    let mut changed = sample();
    changed.open_items[0].amount.0 -= dec!(1);
    let bytes = template::workbook(&changed).unwrap();
    let preview = check(&admin, bytes.clone()).await;
    assert_eq!(preview.errors(), 1, "{:?}", preview.problems);
    assert!(
        preview
            .problems
            .iter()
            .any(|p| p.message.contains("düzeltildi ya da silindi")),
        "{:?}",
        preview.problems
    );
    let reply = admin
        .post_bytes("/api/v1/transfer/import", bytes.clone())
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(opening_entries(&db).await, entries);

    // Silinen kalem de aynı kuralı işletir (düzeltme fişinin kalemi artık yoktur).
    let (other,): (uuid::Uuid,) =
        sqlx::query_as("SELECT id FROM opening_items WHERE id <> $1 ORDER BY amount LIMIT 1")
            .bind(id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        admin
            .delete(&format!("/api/v1/opening/items/{other}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // İlk düzeltme geri alınsa da (600 → 639,60) silinen kalem açılışı korur.
    let reply = admin
        .put(
            &format!("/api/v1/opening/items/{id}"),
            &OpeningItemEdit {
                doc_no: item.doc_no,
                doc_date: item.doc_date,
                due_date: item.due_date,
                currency: item.currency,
                amount: dec!(639.60),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let preview = check(&admin, bytes).await;
    assert_eq!(preview.errors(), 1);
    let unbalanced: rust_decimal::Decimal =
        sqlx::query_scalar("SELECT coalesce(sum(debit_try - credit_try), 0) FROM journal_lines")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(unbalanced, dec!(0));
}

#[sqlx::test(migrations = "../../migrations")]
async fn cheques_loans_and_other_balances_open_and_keep_working(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    import(&admin, template::workbook(&sample()).unwrap()).await;

    // Hesap bakiyeleri (TL): çek 101, kredi anaparası, 191 ve 360.
    let balance = |code: &'static str| {
        let db = db.clone();
        async move {
            let found: Option<rust_decimal::Decimal> = sqlx::query_scalar(
                "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
                   JOIN accounts a ON a.id = l.account_id WHERE a.code = $1",
            )
            .bind(code)
            .fetch_one(&db)
            .await
            .unwrap();
            found.unwrap_or_default()
        }
    };
    assert_eq!(balance("101").await, dec!(10000));
    assert_eq!(balance("191").await, dec!(3250));
    assert_eq!(balance("360").await, dec!(-4100));
    let loan_account: String = sqlx::query_scalar(
        "SELECT a.code FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          WHERE r.rule_key = 'loan.principal'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let principal: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = $1",
    )
    .bind(&loan_account)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(principal, Some(dec!(-480000)), "12.000 EUR × 40");

    // Kredi ekranı krediyi kalan anapara ve üç taksitle gösterir.
    let loan_id: uuid::Uuid = sqlx::query_scalar("SELECT id FROM loans")
        .fetch_one(&db)
        .await
        .unwrap();
    let loan: dirhem_api_types::Loan = admin.get(&format!("/api/v1/loans/{loan_id}")).await.json();
    assert!(loan.disbursement.is_some());
    assert_eq!(loan.installments.len(), 3);
    assert_eq!(loan.remaining_principal, dec!(12000));

    // Portföydeki çek bankada tahsil edilir.
    let (cheque_id, bank_id): (uuid::Uuid, uuid::Uuid) = sqlx::query_as(
        "SELECT c.id, m.id FROM cheques c, money_accounts m WHERE m.name = 'Örnek Bank TL'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let reply = admin
        .post(
            &format!("/api/v1/cheques/{cheque_id}/collect"),
            &serde_json::json!({ "date": "2027-01-15", "money_account_id": bank_id }),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(balance("101").await, dec!(0));

    // Kredi değişti (ödeme yok): eski kullandırım iptal edilir, kredi kartı aynı kalır.
    let mut corrected = sample();
    corrected.loans[0].interest_rate = Some(dirhem_server::transfer::cells::Percent(dec!(7)));
    let report = import(&admin, template::workbook(&corrected).unwrap()).await;
    assert_eq!(sections(&report)["Açılış: krediler"], (0, 1, 0, 0));
    assert_eq!(count(&db, "loans").await, 1);
    let posted: i64 =
        sqlx::query_scalar("SELECT count(*) FROM loan_disbursements WHERE status = 'posted'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(posted, 1);
    let principal: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = $1",
    )
    .bind(&loan_account)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(principal, Some(dec!(-480000)));
    // Tahsil edilen çek: çek sayfası aynı kaldığı için açılış değişmez, hata yok.
    assert_eq!(sections(&report)["Açılış: çekler"], (0, 0, 1, 0));
}

async fn account_balance(db: &PgPool, code: &str) -> rust_decimal::Decimal {
    let found: Option<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = $1",
    )
    .bind(code)
    .fetch_one(db)
    .await
    .unwrap();
    found.unwrap_or_default()
}

#[sqlx::test(migrations = "../../migrations")]
async fn past_sales_and_expenses_go_into_the_books_with_their_dates(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    let report = import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(sections(&report)["Geçmiş satışlar"], (3, 0, 0, 0));
    assert_eq!(sections(&report)["Geçmiş giderler"], (4, 0, 0, 0));
    // Satış KDV hariç: (890 + 810) EUR × 40 + 15.000 TL.
    assert_eq!(account_balance(&db, "600").await, dec!(-83000));
    // Maliyet kalemin birim maliyetinden: (200 × 1,40 + 100 × 2,20 + 150 × 2,10) EUR × 40;
    // hizmetin maliyeti yok.
    assert_eq!(account_balance(&db, "621").await, dec!(32600));
    let (expenses, salaries): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM expenses WHERE before_opening AND status = 'posted'),
                (SELECT count(*) FROM payroll_accruals WHERE before_opening AND status = 'posted')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((expenses, salaries), (3, 1));
    // Mizan dengede.
    let total: rust_decimal::Decimal =
        sqlx::query_scalar("SELECT coalesce(sum(debit_try - credit_try), 0) FROM journal_lines")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(total, dec!(0));

    // Aynı dosya: hiçbir şey eklenmez.
    let again = import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(sections(&again)["Geçmiş satışlar"], (0, 0, 3, 0));
    assert_eq!(sections(&again)["Geçmiş giderler"], (0, 0, 4, 0));

    // Kira değişti, elektrik silindi: eskileri iptal edilir, yeni kira yazılır. Geçmiş
    // satışlar artık deftere yazılmasın: yazılmış fişler geri alınır.
    let mut corrected = sample();
    corrected.past_expenses[0].amount = Money(dec!(26000));
    corrected.past_expenses.remove(1);
    corrected.info.post_past_sales = Some(false);
    let report = import(&admin, template::workbook(&corrected).unwrap()).await;
    assert_eq!(sections(&report)["Geçmiş giderler"], (1, 2, 2, 0));
    assert_eq!(sections(&report)["Geçmiş satışlar"], (0, 3, 0, 0));
    assert_eq!(account_balance(&db, "600").await, dec!(0));
    assert_eq!(account_balance(&db, "621").await, dec!(0));
    let rent: Vec<rust_decimal::Decimal> = sqlx::query_scalar(
        "SELECT net_amount FROM expenses WHERE before_opening AND status = 'posted'
          ORDER BY net_amount",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(rent, vec![dec!(9800), dec!(26000)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_statement_shows_the_history_before_the_transition(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    import(&admin, template::workbook(&sample()).unwrap()).await;
    let party: uuid::Uuid =
        sqlx::query_scalar("SELECT id FROM parties WHERE name = 'Deniz Otel Ltd.'")
            .fetch_one(&db)
            .await
            .unwrap();
    let statement: dirhem_api_types::Statement = admin
        .get(&format!("/api/v1/parties/{party}/statement?currency=EUR"))
        .await
        .json();
    // İptal edilen fatura yok; iki fatura ve bir tahsilat; toplam açık kalemlere eşit.
    let history: Vec<(&str, rust_decimal::Decimal, rust_decimal::Decimal)> = statement
        .history
        .iter()
        .map(|line| (line.source_type.as_str(), line.debit, line.credit))
        .collect();
    assert_eq!(
        history,
        vec![
            ("legacy_invoice", dec!(1032.40), dec!(0)),
            ("legacy_invoice", dec!(939.60), dec!(0)),
            ("legacy_payment", dec!(0), dec!(300)),
        ]
    );
    assert_eq!(statement.history.last().unwrap().balance, dec!(1672));
    // Ekstrenin bakiyesi açılış kalemleridir; geçmiş bakiyeye girmez.
    assert_eq!(statement.closing_balance, dec!(1672));

    // Aynı dosya: arşiv satırı çoğalmaz.
    let again = import(&admin, template::workbook(&sample()).unwrap()).await;
    assert_eq!(
        sections(&again)["Geçmiş tahsilat ve ödemeler"],
        (0, 0, 2, 0)
    );
    assert_eq!(count(&db, "legacy_payments").await, 2);

    // Tahsilat eksik yazıldı: denetim farkı uyarır, satır değişti, eskisi silinir.
    let mut short = sample();
    short.past_payments[0].amount = Money(dec!(200));
    let report = import(&admin, template::workbook(&short).unwrap()).await;
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.message.contains("Fark 100,00")),
        "{:?}",
        report.problems
    );
    assert_eq!(
        sections(&report)["Geçmiş tahsilat ve ödemeler"],
        (1, 1, 1, 0)
    );
    assert_eq!(count(&db, "legacy_payments").await, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn past_purchases_are_an_archive_shown_in_the_purchase_list(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    let mut file = sample();
    // Dirhem'de olmayan tedarikçi: alış unvanla girer (uyarı).
    file.past_purchases[1].party = "Yerel Ecza Deposu".to_owned();
    let report = import(&admin, template::workbook(&file).unwrap()).await;
    assert!(
        report
            .problems
            .iter()
            .any(|p| p.message.contains("Tedarikçi bulunamadı")),
        "{:?}",
        report.problems
    );
    let list: Vec<dirhem_api_types::LegacyPurchase> =
        admin.get("/api/v1/legacy-purchases").await.json();
    let rows: Vec<(&str, Option<&str>, rust_decimal::Decimal, bool)> = list
        .iter()
        .map(|p| {
            (
                p.supplier_name.as_str(),
                p.doc_no.as_deref(),
                p.gross_amount,
                p.supplier_id.is_some(),
            )
        })
        .collect();
    // Yeniden eskiye.
    assert_eq!(
        rows,
        vec![
            ("Yerel Ecza Deposu", Some("ES-2026-118"), dec!(2400), false),
            ("Örnek Kağıt A.Ş.", Some("A-4411"), dec!(13920), true),
        ]
    );
    let found: Vec<dirhem_api_types::LegacyPurchase> =
        admin.get("/api/v1/legacy-purchases?q=a-4411").await.json();
    assert_eq!(found.len(), 1);
    // Arşiv deftere ve stoğa yazmaz.
    let entries: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_entries WHERE source_type LIKE '%purchase%'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(entries, 0);

    // Aynı dosya: değişmez. Tutarı düzeltilen satır yenisiyle değişir.
    let again = import(&admin, template::workbook(&file).unwrap()).await;
    assert_eq!(sections(&again)["Geçmiş alışlar"], (0, 0, 2, 0));
    file.past_purchases[0].net = Money(dec!(12500));
    file.past_purchases[0].vat = Some(Money(dec!(2000)));
    file.past_purchases[0].gross = None;
    let fixed = import(&admin, template::workbook(&file).unwrap()).await;
    assert_eq!(sections(&fixed)["Geçmiş alışlar"], (1, 1, 1, 0));
    assert_eq!(count(&db, "legacy_purchases").await, 2);

    // Toplam tutmazsa hata: hiçbir şey yazılmaz.
    file.past_purchases[0].gross = Some(Money(dec!(1)));
    let checked = check(&admin, template::workbook(&file).unwrap()).await;
    assert!(
        checked.problems.iter().any(|p| {
            p.sheet.as_deref() == Some("Geçmiş alışlar") && p.message.contains("Toplam")
        }),
        "{:?}",
        checked.problems
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_export_is_the_same_file_and_loads_only_into_an_empty_install(db: PgPool) {
    rates(&db).await;
    let admin = admin(&db).await;
    import(&admin, template::workbook(&sample()).unwrap()).await;
    let reply = admin.get("/api/v1/transfer/export").await;
    assert_eq!(reply.status, StatusCode::OK);
    let (exported, problems) = dirhem_server::transfer::read::read(&reply.body).unwrap();
    assert!(problems.list_is_empty(), "okunamayan hücre yok");
    assert_eq!(exported.products.len(), 5);
    assert_eq!(exported.parties.len(), 4);
    assert_eq!(exported.employees.len(), 2);
    assert_eq!(exported.open_items.len(), 4);
    assert_eq!(exported.stock.len(), 5);
    assert_eq!(exported.cheques.len(), 1);
    assert_eq!(exported.loans.len(), 1);
    assert_eq!(exported.installments.len(), 3);
    assert_eq!(exported.fixed_assets.len(), 2);
    assert_eq!(exported.customer_prices.len(), 2);
    assert_eq!(exported.past_invoices.len(), 4);
    assert_eq!(exported.past_payments.len(), 2);
    assert_eq!(exported.past_purchases.len(), 2);
    // Kasa ve banka bugünkü bakiyesiyle; öteki bilanço hesapları müşavirin bakiyeleriyle.
    let balances: Vec<(String, Option<rust_decimal::Decimal>)> = exported
        .money_accounts
        .iter()
        .map(|a| (a.name.clone(), a.opening_balance.map(|m| m.0)))
        .collect();
    assert!(balances.contains(&("Örnek Bank TL".to_owned(), Some(dec!(-1250)))));
    let other: Vec<(
        String,
        Option<rust_decimal::Decimal>,
        Option<rust_decimal::Decimal>,
    )> = exported
        .other_balances
        .iter()
        .map(|b| {
            (
                b.account.clone(),
                b.debit.map(|m| m.0),
                b.credit.map(|m| m.0),
            )
        })
        .collect();
    assert_eq!(
        other,
        vec![
            ("191".to_owned(), Some(dec!(3250)), None),
            ("360".to_owned(), None, Some(dec!(4100))),
        ]
    );
    // Kontrol sayfası dosyanın kendi toplamlarıdır.
    let control = |item: &str, currency: &str| {
        exported
            .controls
            .iter()
            .find(|c| c.item.label() == item && c.currency.code() == currency)
            .map(|c| c.amount.0)
    };
    assert_eq!(control("Alacak toplamı", "EUR"), Some(dec!(1672)));
    assert_eq!(control("Kredi kalan anaparası", "EUR"), Some(dec!(12000)));

    // Boş bir kurulumda (kart ve kayıt yok) dosya hatasızdır.
    let mut empty = dirhem_server::transfer::known(&db).await.unwrap();
    empty.products.clear();
    empty.parties.clear();
    empty.money_accounts.clear();
    empty.has_records = false;
    let mut found = dirhem_server::transfer::problems::Problems::default();
    dirhem_server::transfer::validate::validate(&exported, &empty, &mut found);
    let errors: Vec<_> = found
        .sorted(&[])
        .into_iter()
        .filter(|p| p.level == TransferProblemLevel::Error)
        .collect();
    assert!(errors.is_empty(), "{errors:?}");
    // Kayıtları olan kurulum dışa aktarımı yüklemez: bakiyeler iki kez yazılırdı.
    let reply = admin
        .post_bytes("/api/v1/transfer/import", reply.body.clone())
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}
