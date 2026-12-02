//! "Bir ay" senaryosunun verisi (Faz 2 bölüm 5): açılıştan sayıma bir ayın işleri gerçek uçlarla
//! yapılır. `scenario.rs` sonuçları elle hesaplanan değerlerle karşılaştırır; rapor testleri aynı
//! veriyi kullanır.
//!
//!
//! Kurlar: 1–14 Kasım EUR 48, 15–24 Kasım 50, 25–30 Kasım 51.
//!
//! | Gün | İş | Beklenen |
//! |---|---|---|
//! | 1 | Açılış stoğu: A 10, B 20, C 4 (SKT 10.11); bedel 1.700 EUR, tipik fiyat A 100, B 25, C 50 | birim maliyet A 100, B 25, C 50 EUR; 153 = 81.600 TL |
//! | 1 | Banka açılışı 5.000 EUR | 102 = 240.000 TL |
//! | 3 | İthalat ön ödemesi 1.000 EUR (kur 48) | 159 = 48.000 TL |
//! | 16 | Mal girişi: 10 A × 100 EUR (kur 50) | 153 B 50.000, 159 A 48.000, 646 A 2.000 |
//! | 16 | Navlun 100 EUR, gümrükçüye borç | A2 birim maliyeti 110 EUR (5.500 TL) |
//! | 17 | K1'e 12 A × 150 EUR + %5 | FEFO: açılış 10 + A2 2; 600 90.000, 391 4.500; 621 48.000 + 11.000 |
//! | 18 | K1'e 5 B × 40 EUR; iptal; düzelterek 4 B | net: 600 8.000, 391 400, 621 4.800 |
//! | 20 | K2'ye 2 B × 1.500 TL + %16 | 600 3.000, 391 480, 621 2.400 |
//! | 22 | K1'den 1.000 EUR havale (kur 50) → ilk fatura | kur farkı yok |
//! | 25 | K1'den 890 EUR çek (kur 51) → ilk faturanın kalanı | 646 A 890 |
//! | 28 | Çek bankada tahsil (kur 51) | kur farkı yok |
//! | 26 | C'nin SKT'si geçti: 4 adet imha | 689 B 9.600 |
#![allow(dead_code)]

use dirhem_api_types::*;
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use serde::de::DeserializeOwned;
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

use super::common::{self, Client};

/// Senaryonun kurduğu kayıtlar.
pub struct OneMonth {
    pub admin: Client,
    /// EUR müşteri; ay sonunda 168 EUR açık.
    pub k1: Uuid,
    /// TL müşteri; ay sonunda 3.480 TL açık.
    pub k2: Uuid,
    pub supplier: Uuid,
    pub broker: Uuid,
    pub a: Uuid,
    pub b: Uuid,
    pub c: Uuid,
    pub bank: Uuid,
}

pub fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

async fn ok<T: DeserializeOwned>(reply: common::Reply) -> T {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

async fn party(db: &PgPool, name: &str, customer: bool, currency: &str) -> Uuid {
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, is_supplier, default_currency, created_by)
         VALUES ($1, $2, $3, NOT $3, $4, $5)",
    )
    .bind(id)
    .bind(name)
    .bind(customer)
    .bind(currency)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn product(db: &PgPool, code: &str, expiry: bool) -> Uuid {
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, $2, $2, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $3, $4)",
    )
    .bind(id)
    .bind(code)
    .bind(expiry)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    id
}

fn sale_line(product: Uuid, quantity: u32, price: Decimal, vat: Decimal) -> SalesLineInput {
    SalesLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        description: "Kalem".to_owned(),
        quantity,
        unit_price: price,
        discount_percent: Decimal::ZERO,
        vat_percent: vat,
        lots: Vec::new(),
    }
}

async fn sell(
    admin: &Client,
    customer: Uuid,
    date: Date,
    currency: Currency,
    lines: Vec<SalesLineInput>,
    form_no: u32,
) -> SalesInvoice {
    let id = Uuid::now_v7();
    let _: SalesInvoice = ok(admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: customer,
                invoice_date: date,
                due_date: None,
                currency,
                notes: None,
                lines,
            },
        )
        .await)
    .await;
    ok(admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no,
                pending: Vec::new(),
            },
        )
        .await)
    .await
}

/// Ayın işlerini yapar: kurlar, kartlar, açılış, ithalat, satışlar, tahsilatlar, imha, sayım.
pub async fn build(db: &PgPool) -> OneMonth {
    let db = db.clone();
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    for (from, to, rate) in [
        ("2026-11-01", "2026-11-14", dec!(48)),
        ("2026-11-15", "2026-11-24", dec!(50)),
        ("2026-11-25", "2026-11-30", dec!(51)),
    ] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             SELECT d, 'EUR', 'buying', $3, 'tcmb' FROM generate_series($1::date, $2::date, '1 day') d",
        )
        .bind(from)
        .bind(to)
        .bind(rate)
        .execute(&db)
        .await
        .unwrap();
    }
    let k1 = party(&db, "K1 Tüp Bebek", true, "EUR").await;
    let k2 = party(&db, "K2 Hastane", true, "TRY").await;
    let supplier = party(&db, "Lab GmbH", false, "EUR").await;
    let broker = party(&db, "Gümrükçü", false, "EUR").await;
    let a = product(&db, "A", false).await;
    let b = product(&db, "B", false).await;
    let c = product(&db, "C", true).await;
    let bank = Uuid::now_v7();
    let _: MoneyAccount = ok(admin
        .put(
            &format!("/api/v1/money-accounts/{bank}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "Banka EUR".to_owned(),
                currency: Currency::Eur,
                iban: None,
                is_active: true,
            },
        )
        .await)
    .await;

    // 1. gün: açılış.
    let _: OpeningStatus = ok(admin
        .post(
            "/api/v1/opening/stock",
            &OpeningStockInput {
                id: Uuid::now_v7(),
                counted_on: day(1),
                total_cost_eur: dec!(1700),
                lines: vec![
                    OpeningStockLine {
                        product_id: a,
                        expiry_date: None,
                        quantity: 10,
                        typical_price: Some(dec!(100)),
                        unit_cost_eur: None,
                        cost_is_estimated: false,
                    },
                    OpeningStockLine {
                        product_id: b,
                        expiry_date: None,
                        quantity: 20,
                        typical_price: Some(dec!(25)),
                        unit_cost_eur: None,
                        cost_is_estimated: false,
                    },
                    OpeningStockLine {
                        product_id: c,
                        expiry_date: Some(day(10)),
                        quantity: 4,
                        typical_price: Some(dec!(50)),
                        unit_cost_eur: None,
                        cost_is_estimated: false,
                    },
                ],
            },
        )
        .await)
    .await;
    let _: OpeningStatus = ok(admin
        .post(
            "/api/v1/opening/money",
            &OpeningMoneyInput {
                id: Uuid::now_v7(),
                as_of: day(1),
                balances: vec![OpeningMoneyBalance {
                    money_account_id: bank,
                    amount: dec!(5000),
                }],
            },
        )
        .await)
    .await;

    // 3. gün: ithalat dosyası ve ön ödeme.
    let file = Uuid::now_v7();
    let _: ImportFile = ok(admin
        .put(
            &format!("/api/v1/import-files/{file}"),
            &ImportFileInput {
                supplier_id: supplier,
                opened_on: day(3),
                allocation_basis: AllocationBasis::Value,
                notes: None,
            },
        )
        .await)
    .await;
    let advance = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{advance}"),
            &PaymentInput {
                direction: PaymentDirection::Out,
                party_id: supplier,
                payment_date: day(3),
                method: PaymentMethod::Transfer,
                money_account_id: Some(bank),
                cheque: None,
                currency: Currency::Eur,
                amount: dec!(1000),
                conversion_rate: None,
                import_file_id: Some(file),
                notes: None,
                allocations: Vec::new(),
            },
        )
        .await)
    .await;
    let _: Payment = ok(admin
        .post(
            &format!("/api/v1/payments/{advance}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;

    // 16. gün: mal ve navlun.
    let bill = Uuid::now_v7();
    let _: PurchaseInvoice = ok(admin
        .put(
            &format!("/api/v1/purchase-invoices/{bill}"),
            &PurchaseInvoiceInput {
                supplier_id: supplier,
                supplier_invoice_no: "INV-77".to_owned(),
                invoice_date: day(16),
                due_date: None,
                received_on: None,
                currency: Currency::Eur,
                import_file_id: Some(file),
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: a,
                    quantity: 10,
                    unit_price: dec!(100),
                    vat_percent: Decimal::ZERO,
                    expiry_date: None,
                    lot_no: None,
                }],
            },
        )
        .await)
    .await;
    let _: ImportFile = ok(admin
        .post(
            &format!("/api/v1/import-files/{file}/receive"),
            &ReceiveImport {
                received_on: day(16),
            },
        )
        .await)
    .await;
    let received: ImportFile = ok(admin
        .put(
            &format!("/api/v1/import-files/{file}/costs/{}", Uuid::now_v7()),
            &ImportCostInput {
                kind: ImportCostKind::Freight,
                description: None,
                cost_date: day(16),
                payee_id: Some(broker),
                money_account_id: None,
                currency: Currency::Eur,
                amount: dec!(100),
                vat_amount: Decimal::ZERO,
            },
        )
        .await)
    .await;
    assert_eq!(received.lots[0].unit_cost, dec!(110));

    // 17–20. gün: satışlar, bir iptal ve yeniden kesme.
    let first = sell(
        &admin,
        k1,
        day(17),
        Currency::Eur,
        vec![sale_line(a, 12, dec!(150), dec!(5))],
        1,
    )
    .await;
    assert_eq!(first.gross_amount, dec!(1890.00));
    assert_eq!(first.lines[0].issued.len(), 2);
    let wrong = sell(
        &admin,
        k1,
        day(18),
        Currency::Eur,
        vec![sale_line(b, 5, dec!(40), dec!(5))],
        2,
    )
    .await;
    let _: SalesInvoice = ok(admin
        .post(
            &format!("/api/v1/sales-invoices/{}/cancel", wrong.id),
            &CancelSalesInvoice {
                reason: "yanlış adet".to_owned(),
            },
        )
        .await)
    .await;
    let fixed = sell(
        &admin,
        k1,
        day(18),
        Currency::Eur,
        vec![sale_line(b, 4, dec!(40), dec!(5))],
        3,
    )
    .await;
    assert_eq!(fixed.gross_amount, dec!(168.00));
    let _ = sell(
        &admin,
        k2,
        day(20),
        Currency::Try,
        vec![sale_line(b, 2, dec!(1500), dec!(16))],
        4,
    )
    .await;

    // 22. gün havale; 25. gün çek; 28. gün çek tahsili.
    let transfer = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{transfer}"),
            &PaymentInput {
                direction: PaymentDirection::In,
                party_id: k1,
                payment_date: day(22),
                method: PaymentMethod::Transfer,
                money_account_id: Some(bank),
                cheque: None,
                currency: Currency::Eur,
                amount: dec!(1000),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: vec![AllocationInput {
                    id: None,
                    document_id: first.id,
                    settled_amount: dec!(1000),
                }],
            },
        )
        .await)
    .await;
    let _: Payment = ok(admin
        .post(
            &format!("/api/v1/payments/{transfer}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;
    let by_cheque = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{by_cheque}"),
            &PaymentInput {
                direction: PaymentDirection::In,
                party_id: k1,
                payment_date: day(25),
                method: PaymentMethod::Cheque,
                money_account_id: None,
                cheque: Some(ChequeInput {
                    cheque_no: "000123".to_owned(),
                    bank_name: "İş Bankası".to_owned(),
                    drawer: None,
                    due_date: day(28),
                }),
                currency: Currency::Eur,
                amount: dec!(890),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: vec![AllocationInput {
                    id: None,
                    document_id: first.id,
                    settled_amount: dec!(890),
                }],
            },
        )
        .await)
    .await;
    let cheque_payment: Payment = ok(admin
        .post(
            &format!("/api/v1/payments/{by_cheque}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;
    let cheque = cheque_payment.cheque.expect("çek kartı").id;
    let reply = admin
        .post(
            &format!("/api/v1/cheques/{cheque}/collect"),
            &CollectCheque {
                date: day(28),
                money_account_id: bank,
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // 26. gün imha, 29. gün sayım.
    let lot_of = |product: Uuid| {
        let db = db.clone();
        async move {
            let id: Uuid = sqlx::query_scalar(
                "SELECT l.id FROM lots l WHERE l.product_id = $1 ORDER BY l.received_on LIMIT 1",
            )
            .bind(product)
            .fetch_one(&db)
            .await
            .unwrap();
            id
        }
    };
    let c_lot = lot_of(c).await;
    let disposal = Uuid::now_v7();
    let _: StockIssue = ok(admin
        .put(
            &format!("/api/v1/stock-issues/{disposal}"),
            &StockIssueInput {
                kind: IssueKind::Disposal,
                issued_on: day(26),
                recipient_id: None,
                notes: None,
                lines: vec![IssueLine {
                    lot_id: c_lot,
                    quantity: 4,
                }],
            },
        )
        .await)
    .await;
    let _: StockIssue = ok(admin
        .post(
            &format!("/api/v1/stock-issues/{disposal}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;
    let count = Uuid::now_v7();
    let started: StockCount = ok(admin
        .post(
            &format!("/api/v1/stock-counts/{count}/start"),
            &serde_json::json!({ "counted_on": "2026-11-29", "product_ids": [b] }),
        )
        .await)
    .await;
    assert_eq!(started.lines[0].expected_quantity, 14);
    let mut line = started.lines[0].input.clone();
    line.counted_quantity = 13;
    let _: StockCount = ok(admin
        .put(
            &format!("/api/v1/stock-counts/{count}"),
            &StockCountInput {
                counted_on: day(29),
                notes: None,
                lines: vec![line],
            },
        )
        .await)
    .await;
    let _: StockCount = ok(admin
        .post(
            &format!("/api/v1/stock-counts/{count}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;

    OneMonth {
        admin,
        k1,
        k2,
        supplier,
        broker,
        a,
        b,
        c,
        bank,
    }
}
