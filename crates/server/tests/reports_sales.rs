//! Satış raporları (Faz 4 3.2): ciro (ay, müşteri, ürün, marka, belge para birimi), müşteri
//! yoğunlaşması, en çok satan ürünler. Değerler "bir ay" senaryosundan elle hesaplandı:
//!
//! | Fatura | Gün, kur | Müşteri | Kalem | EUR | TL |
//! |---|---|---|---|---:|---:|
//! | 1 | 17, 50 | K1 (EUR) | 12 A × 150 EUR | 1.800 | 90.000 |
//! | 2 | 18, 50 | K1 (EUR) | 5 B × 40 EUR, iptal | – | – |
//! | 3 | 18, 50 | K1 (EUR) | 4 B × 40 EUR | 160 | 8.000 |
//! | 4 | 20, 50 | K2 (TL) | 2 B × 1.500 TL | 60 | 3.000 |
//!
//! Toplam 2.020 EUR = 101.000 TL; A 12 adet 1.800 EUR, B 6 adet 220 EUR.

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    Cell, PostSalesInvoice, ReportTable, SalesInvoice, SalesInvoiceInput, SalesLineInput,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use uuid::Uuid;

const NOVEMBER: &str = "from=2026-11-01&to=2026-11-30";

async fn report(client: &Client, key: &str, query: &str) -> ReportTable {
    let reply = client.get(&format!("/api/v1/reports/{key}?{query}")).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{key}: {}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Ana satırların (alt satır ve ara toplam hariç) bir sütunu.
fn numbers(table: &ReportTable, column: usize) -> Vec<Decimal> {
    table
        .rows
        .iter()
        .filter(|r| r.level == 0 && !r.emphasis)
        .filter_map(|r| r.cells.get(column).and_then(Cell::number))
        .collect()
}

fn labels(table: &ReportTable, column: usize) -> Vec<String> {
    table
        .rows
        .iter()
        .filter(|r| r.level == 0 && !r.emphasis)
        .filter_map(|r| r.cells.get(column).and_then(Cell::label).map(str::to_owned))
        .collect()
}

fn total(table: &ReportTable, column: usize) -> Option<Decimal> {
    table.totals.as_ref().and_then(|t| t[column].number())
}

async fn brands(world: &one_month::OneMonth, db: &PgPool) {
    for (product, brand) in [(world.a, "Vitrolife"), (world.b, "Cook")] {
        sqlx::query("UPDATE products SET brand = $2 WHERE id = $1")
            .bind(product)
            .bind(brand)
            .execute(db)
            .await
            .unwrap();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn turnover_by_month_product_brand_and_currency(db: PgPool) {
    let world = one_month::build(&db).await;
    brands(&world, &db).await;
    let admin = &world.admin;

    // Aylık: iptal edilen fatura ne tutarda ne fatura sayısında.
    let month = report(admin, "turnover", NOVEMBER).await;
    assert_eq!(labels(&month, 0), ["Kasım 2026"]);
    assert_eq!(numbers(&month, 1), [dec!(3)]);
    assert_eq!(numbers(&month, 2), [dec!(2020.00)]);

    // Kabul: ay cirosu = kesinleşmiş ve iptal edilmemiş faturaların toplamı, para birimi bazında.
    let posted: Vec<(String, i64, Decimal)> = sqlx::query_as(
        "SELECT currency, count(*), sum(net_amount) FROM sales_invoices
          WHERE status = 'posted' AND invoice_date BETWEEN '2026-11-01' AND '2026-11-30'
          GROUP BY currency ORDER BY currency",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        posted,
        [
            ("EUR".to_owned(), 2, dec!(1960.00)),
            ("TRY".to_owned(), 1, dec!(3000.00))
        ]
    );
    let currency = report(admin, "turnover", &format!("{NOVEMBER}&by=currency")).await;
    assert_eq!(labels(&currency, 0), ["EUR", "TRY"]);
    assert_eq!(numbers(&currency, 1), [dec!(2), dec!(1)]);
    assert_eq!(numbers(&currency, 2), [dec!(1960.00), dec!(3000.00)]);
    assert_eq!(numbers(&currency, 3), [dec!(1960.00), dec!(60.00)]);
    assert_eq!(total(&currency, 3), Some(dec!(2020.00)));
    assert_eq!(total(&currency, 2), None, "farklı para birimleri toplanmaz");
    let currency_try = report(
        admin,
        "turnover",
        &format!("{NOVEMBER}&by=currency&currency=TRY"),
    )
    .await;
    assert_eq!(numbers(&currency_try, 3), [dec!(98000.00), dec!(3000.00)]);
    assert_eq!(total(&currency_try, 3), Some(dec!(101000.00)));

    // Ürün: Ürün | Marka | Fatura | Adet | Ciro | Pay.
    let product = report(admin, "turnover", &format!("{NOVEMBER}&by=product")).await;
    assert_eq!(labels(&product, 0), ["A · A", "B · B"]);
    assert!(
        matches!(&product.rows[0].cells[0], Cell::Link { href, .. } if *href == format!("/urunler/{}", world.a))
    );
    assert_eq!(labels(&product, 1), ["Vitrolife", "Cook"]);
    assert_eq!(numbers(&product, 2), [dec!(1), dec!(2)]);
    assert_eq!(numbers(&product, 3), [dec!(12), dec!(6)]);
    assert_eq!(numbers(&product, 4), [dec!(1800.00), dec!(220.00)]);
    assert_eq!(numbers(&product, 5), [dec!(89.1), dec!(10.9)]);
    // Toplam satırı faturaları bir kez sayar (3), adetleri toplar (18).
    assert_eq!(total(&product, 2), Some(dec!(3)));
    assert_eq!(total(&product, 3), Some(dec!(18)));
    assert_eq!(total(&product, 4), Some(dec!(2020.00)));
    let product_try = report(
        admin,
        "turnover",
        &format!("{NOVEMBER}&by=product&currency=TRY"),
    )
    .await;
    assert_eq!(numbers(&product_try, 4), [dec!(90000.00), dec!(11000.00)]);
    assert_eq!(total(&product_try, 4), Some(dec!(101000.00)));

    // Marka ve marka süzgeci (büyük/küçük harf fark etmez).
    let brand = report(admin, "turnover", &format!("{NOVEMBER}&by=brand")).await;
    assert_eq!(labels(&brand, 0), ["Vitrolife", "Cook"]);
    assert_eq!(numbers(&brand, 3), [dec!(1800.00), dec!(220.00)]);
    let cook = report(admin, "turnover", &format!("{NOVEMBER}&brand=cook")).await;
    assert_eq!(numbers(&cook, 2), [dec!(220.00)]);
    assert_eq!(numbers(&cook, 1), [dec!(2)]);
    assert!(cook.subtitle.ends_with("Marka: cook"), "{}", cook.subtitle);

    // Ürün ve müşteri süzgeci birlikte: K1'e B = 4 × 40.
    let k1_b = report(
        admin,
        "turnover",
        &format!(
            "{NOVEMBER}&by=customer&customer_id={}&product_id={}",
            world.k1, world.b
        ),
    )
    .await;
    assert_eq!(labels(&k1_b, 0), ["K1 Tüp Bebek"]);
    assert_eq!(numbers(&k1_b, 2), [dec!(160.00)]);
    assert_eq!(
        k1_b.subtitle,
        "01.11.2026 – 30.11.2026 · EUR · Müşteri: K1 Tüp Bebek · Ürün: B · B"
    );

    // Dönem dışı: iptal günü (18) yalnızca düzeltilmiş fatura.
    let day18 = report(admin, "turnover", "from=2026-11-18&to=2026-11-18").await;
    assert_eq!(numbers(&day18, 1), [dec!(1)]);
    assert_eq!(numbers(&day18, 2), [dec!(160.00)]);

    for by in ["month", "customer", "product", "brand", "currency"] {
        let file = admin
            .get(&format!("/api/v1/reports/turnover/xlsx?{NOVEMBER}&by={by}"))
            .await;
        assert_eq!(file.status, StatusCode::OK, "{by}");
        assert!(file.body.starts_with(b"PK"), "{by}");
    }
}

async fn sell(admin: &Client, customer: Uuid, lines: Vec<SalesLineInput>, form_no: u32) -> Uuid {
    let id = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: customer,
                invoice_date: one_month::day(26),
                due_date: None,
                currency: Currency::Try,
                notes: None,
                lines,
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no,
                pending: Vec::new(),
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let _: SalesInvoice = reply.json();
    id
}

fn line(product: Uuid, price: Decimal) -> SalesLineInput {
    SalesLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        description: "Kalem".to_owned(),
        quantity: 1,
        unit_price: price,
        discount_percent: Decimal::ZERO,
        vat_percent: dec!(16),
        lots: Vec::new(),
    }
}

/// Kalem dağıtımı: 26. gün (kur 51) K2'ye 10 TL'lik iki kalem. Fatura 20 TL → 600 = 0,39 EUR
/// (20 / 51 = 0,392). Kalemi ayrı ayrı çevirmek 0,20 + 0,20 = 0,40 ederdi; dağıtım 0,20 + 0,19
/// verir ve toplam faturanın defterdeki tutarına eşit kalır.
#[sqlx::test(migrations = "../../migrations")]
async fn line_amounts_add_up_to_the_ledger_amount_of_the_invoice(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;
    let invoice = sell(
        admin,
        world.k2,
        vec![line(world.a, dec!(10)), line(world.b, dec!(10))],
        10,
    )
    .await;
    let ledger: Decimal = sqlx::query_scalar(
        "SELECT sum(l.amount_eur) FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND a.code = '600'",
    )
    .bind(invoice)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(ledger, dec!(0.39));
    let day26 = "from=2026-11-26&to=2026-11-26";
    let product = report(admin, "turnover", &format!("{day26}&by=product")).await;
    assert_eq!(labels(&product, 0), ["A · A", "B · B"]);
    assert_eq!(numbers(&product, 4), [dec!(0.20), dec!(0.19)]);
    assert_eq!(total(&product, 4), Some(ledger));
    let month = report(admin, "turnover", day26).await;
    assert_eq!(numbers(&month, 2), [ledger]);
    // TL'de kalem tutarları aynen.
    let product_try = report(
        admin,
        "turnover",
        &format!("{day26}&by=product&currency=TRY"),
    )
    .await;
    assert_eq!(numbers(&product_try, 4), [dec!(10.00), dec!(10.00)]);

    // Ayın toplamı yine 600 hesabıyla aynı: 2.020 + 0,39 EUR.
    let november = report(admin, "turnover", &format!("{NOVEMBER}&by=brand")).await;
    assert_eq!(total(&november, 3), Some(dec!(2020.39)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn customer_concentration_and_best_sellers(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    // Yoğunlaşma: Sıra | Müşteri | Fatura | Ciro | Pay | Birikimli pay.
    let share = report(admin, "customer-concentration", NOVEMBER).await;
    assert_eq!(share.title, "Müşteri yoğunlaşması · İlk 10");
    assert_eq!(numbers(&share, 0), [dec!(1), dec!(2)]);
    assert_eq!(labels(&share, 1), ["K1 Tüp Bebek", "K2 Hastane"]);
    assert_eq!(numbers(&share, 2), [dec!(2), dec!(1)]);
    assert_eq!(numbers(&share, 3), [dec!(1960.00), dec!(60.00)]);
    assert_eq!(numbers(&share, 4), [dec!(97.0), dec!(3.0)]);
    assert_eq!(numbers(&share, 5), [dec!(97.0), dec!(100.0)]);
    assert_eq!(total(&share, 3), Some(dec!(2020.00)));
    assert!(
        share
            .notes
            .iter()
            .any(|n| n == "Cironun payı: ilk 1 müşteri %97,0, ilk 2 müşteri %100,0."),
        "{:?}",
        share.notes
    );
    let share_try = report(
        admin,
        "customer-concentration",
        &format!("{NOVEMBER}&currency=TRY&by=all"),
    )
    .await;
    assert_eq!(numbers(&share_try, 3), [dec!(98000.00), dec!(3000.00)]);
    assert_eq!(numbers(&share_try, 4), [dec!(97.0), dec!(3.0)]);

    // En çok satanlar: Sıra | Ürün | Marka | Adet | Fatura | Ciro | Pay.
    let best = report(admin, "top-products", NOVEMBER).await;
    assert_eq!(labels(&best, 1), ["A · A", "B · B"]);
    assert_eq!(labels(&best, 2), ["Markasız", "Markasız"]);
    assert_eq!(numbers(&best, 3), [dec!(12), dec!(6)]);
    assert_eq!(numbers(&best, 4), [dec!(1), dec!(2)]);
    assert_eq!(numbers(&best, 5), [dec!(1800.00), dec!(220.00)]);
    assert_eq!(total(&best, 3), Some(dec!(18)));
    assert_eq!(total(&best, 5), Some(dec!(2020.00)));
    // Adede göre sıra; K2 süzgeciyle yalnızca B (2 adet, 3.000 TL = 60 EUR).
    let k2 = report(
        admin,
        "top-products",
        &format!("{NOVEMBER}&by=quantity&customer_id={}", world.k2),
    )
    .await;
    assert_eq!(labels(&k2, 1), ["B · B"]);
    assert_eq!(numbers(&k2, 3), [dec!(2)]);
    assert_eq!(numbers(&k2, 5), [dec!(60.00)]);

    for key in ["customer-concentration", "top-products"] {
        let file = admin
            .get(&format!("/api/v1/reports/{key}/xlsx?{NOVEMBER}"))
            .await;
        assert_eq!(file.status, StatusCode::OK, "{key}");
        assert!(file.body.starts_with(b"PK"), "{key}");
    }

    // Satış raporları maliyet içermez: çalışan da açar.
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    for key in ["turnover", "customer-concentration", "top-products"] {
        assert_eq!(
            employee
                .get(&format!("/api/v1/reports/{key}?{NOVEMBER}"))
                .await
                .status,
            StatusCode::OK,
            "{key}"
        );
    }
}
