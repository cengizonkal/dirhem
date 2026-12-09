//! Açılış testleri: tahmini maliyetli açılış stoğu, açık kalemler, kasa, numara devri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    InvoiceSeriesInput, MoneyAccountInput, MoneyAccountKind, OpeningDirection, OpeningItemInput,
    OpeningItemsInput, OpeningKind, OpeningMoneyBalance, OpeningMoneyInput, OpeningStatus,
    OpeningStockInput, OpeningStockLine, OpeningStockPreview,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

async fn setup(db: &PgPool) -> (Client, Vec<Uuid>, Uuid) {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let mut products = Vec::new();
    for (code, list) in [("A", Some(dec!(100))), ("B", Some(dec!(50))), ("C", None)] {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO products (id, code, name, tax_rate_id, default_currency, list_price,
                                   expiry_tracked, created_by)
             VALUES ($1, $2, $2, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $3, false, $4)",
        )
        .bind(id)
        .bind(code)
        .bind(list)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
        products.push(id);
    }
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Klinik', true, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-24', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(db)
    .await
    .unwrap();
    (admin, products, customer)
}

fn stock(products: &[Uuid], id: Uuid) -> OpeningStockInput {
    OpeningStockInput {
        id,
        counted_on: day(24),
        total_cost_eur: dec!(20000),
        lines: vec![
            // A: 10 × 100 = 1.000, B: 30 × 50 = 1.500, C: 5 × 300 = 1.500 → 1/4, 3/8, 3/8.
            OpeningStockLine {
                product_id: products[0],
                expiry_date: None,
                quantity: 10,
                typical_price: None,
                unit_cost_eur: None,
                cost_is_estimated: false,
            },
            OpeningStockLine {
                product_id: products[1],
                expiry_date: None,
                quantity: 30,
                typical_price: None,
                unit_cost_eur: None,
                cost_is_estimated: false,
            },
            OpeningStockLine {
                product_id: products[2],
                expiry_date: None,
                quantity: 5,
                typical_price: Some(dec!(300)),
                unit_cost_eur: None,
                cost_is_estimated: false,
            },
        ],
    }
}

/// Firmanın saat dilimiyle bugün (açılışın yazıldığı gün).
async fn today(db: &PgPool) -> Date {
    sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn account_totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id GROUP BY a.code ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn opening_stock_spreads_the_bulk_cost_and_marks_it_estimated(db: PgPool) {
    let (admin, products, _) = setup(&db).await;
    let id = Uuid::now_v7();
    let preview: OpeningStockPreview = admin
        .post("/api/v1/opening/stock/preview", &stock(&products, id))
        .await
        .json();
    let shares: Vec<_> = preview
        .lines
        .iter()
        .map(|l| (l.share_eur, l.unit_cost_eur))
        .collect();
    assert_eq!(
        shares,
        [
            (dec!(5000), dec!(500)),
            (dec!(7500), dec!(250)),
            (dec!(7500), dec!(1500))
        ]
    );
    assert_eq!(preview.total_try, dec!(1000000.00));

    // C'nin tipik fiyatı yoksa açık hata.
    let mut missing = stock(&products, id);
    missing.lines[2].typical_price = None;
    let reply = admin.post("/api/v1/opening/stock", &missing).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Bütün sorunlar tek cevapta: her satırın sorunları kendi cümlesinde, toplam bedel ayrıca.
    // Eski programdan gelen 91 satırda 58 sorun vardı; sayfa yalnız ilkini gösterince kullanıcı
    // birini düzeltip ötekini arıyordu.
    sqlx::query("UPDATE products SET expiry_tracked = true WHERE code IN ('A', 'C')")
        .execute(&db)
        .await
        .unwrap();
    let mut broken = stock(&products, id);
    broken.total_cost_eur = Decimal::ZERO;
    broken.lines[1].quantity = 0;
    broken.lines[2].typical_price = None;
    let reply = admin.post("/api/v1/opening/stock/preview", &broken).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem: serde_json::Value = serde_json::from_slice(&reply.body).unwrap();
    let errors: Vec<(&str, &str)> = problem["errors"]
        .as_array()
        .unwrap()
        .iter()
        .map(|e| (e["field"].as_str().unwrap(), e["message"].as_str().unwrap()))
        .collect();
    assert_eq!(
        errors,
        [
            ("lines[0]", "A · A: SKT takip ediliyor; SKT'yi girin."),
            ("lines[1]", "B · B: Miktar sıfırdan büyük olmalı."),
            (
                "lines[2]",
                "C · C: SKT takip ediliyor; SKT'yi girin. Birim maliyeti ya da tipik satış \
                 fiyatını (EUR) girin; ürünün EUR liste fiyatı yok."
            ),
            (
                "total_cost_eur",
                "Birim maliyeti girilmeyen satırlar var: toplu alımın bedelini (EUR) yazın."
            ),
        ]
    );
    sqlx::query("UPDATE products SET expiry_tracked = false")
        .execute(&db)
        .await
        .unwrap();

    let reply = admin
        .post("/api/v1/opening/stock", &stock(&products, id))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    // Tekrar eden istek ikinci açılış yapmaz.
    let status: OpeningStatus = admin
        .post("/api/v1/opening/stock", &stock(&products, id))
        .await
        .json();
    assert_eq!(status.entries.len(), 1);
    assert_eq!(status.entries[0].total_try, dec!(1000000.00));
    // Durum açılışın türünü, yazıldığı günü ve yazanı da söyler (sayfa "bu adım yapıldı" der).
    assert_eq!(status.entries[0].kind, OpeningKind::Stock);
    assert_eq!(status.entries[0].date, day(24));
    assert_eq!(status.entries[0].created_on, today(&db).await);
    assert_eq!(status.entries[0].created_by, "ali");
    assert_eq!(status.series_set_on, None);

    let lots: Vec<(i32, Decimal, Decimal, bool)> = sqlx::query_as(
        "SELECT b.quantity, l.unit_cost_eur, l.unit_cost_try, l.cost_is_estimated
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id JOIN products p ON p.id = l.product_id
          ORDER BY p.code",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        lots,
        [
            (10, dec!(500), dec!(25000), true),
            (30, dec!(250), dec!(12500), true),
            (5, dec!(1500), dec!(75000), true),
        ]
    );
    assert_eq!(
        account_totals(&db).await,
        [
            ("153".to_owned(), dec!(1000000)),
            ("500".to_owned(), dec!(-1000000))
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn open_items_money_and_the_invoice_series(db: PgPool) {
    let (admin, _, customer) = setup(&db).await;
    let bank = Uuid::now_v7();
    admin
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
        .await;
    let items = OpeningItemsInput {
        id: Uuid::now_v7(),
        as_of: day(24),
        items: vec![OpeningItemInput {
            id: Uuid::now_v7(),
            party_id: customer,
            direction: OpeningDirection::Receivable,
            doc_no: Some("KM-2026-00230".to_owned()),
            doc_date: day(1),
            due_date: day(30),
            currency: Currency::Eur,
            amount: dec!(4200),
        }],
    };
    let reply = admin.post("/api/v1/opening/items", &items).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = admin
        .post(
            "/api/v1/opening/money",
            &OpeningMoneyInput {
                id: Uuid::now_v7(),
                as_of: day(24),
                balances: vec![OpeningMoneyBalance {
                    money_account_id: bank,
                    amount: dec!(1000),
                }],
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        account_totals(&db).await,
        [
            ("102.01".to_owned(), dec!(50000)),
            ("120".to_owned(), dec!(210000)),
            ("500".to_owned(), dec!(-260000)),
        ]
    );
    // Müşterinin EUR bakiyesi 4.200.
    let balance: Decimal = sqlx::query_scalar(
        "SELECT balance FROM party_balances WHERE party_id = $1 AND currency = 'EUR'",
    )
    .bind(customer)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(balance, dec!(4200));
    // Ekstre PDF olarak da iner.
    let pdf = admin
        .get(&format!(
            "/api/v1/parties/{customer}/statement.pdf?currency=EUR"
        ))
        .await;
    assert_eq!(
        pdf.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&pdf.body)
    );
    assert!(pdf.body.starts_with(b"%PDF"));

    // Her açılış türüyle listelenir; numara henüz devralınmadı.
    let status: OpeningStatus = admin.get("/api/v1/opening").await.json();
    let kinds: Vec<OpeningKind> = status.entries.iter().map(|e| e.kind).collect();
    assert_eq!(kinds, [OpeningKind::Items, OpeningKind::Money]);
    assert_eq!(status.series_set_on, None);

    let status: OpeningStatus = admin
        .put(
            "/api/v1/opening/series",
            &InvoiceSeriesInput {
                year: 2026,
                last_number: 235,
            },
        )
        .await
        .json();
    assert_eq!(status.last_invoice_number, 235);
    assert_eq!(status.series_set_on, Some(today(&db).await));
    // Numara küçültülemez.
    let status: OpeningStatus = admin
        .put(
            "/api/v1/opening/series",
            &InvoiceSeriesInput {
                year: 2026,
                last_number: 10,
            },
        )
        .await
        .json();
    assert_eq!(status.last_invoice_number, 235);

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.get("/api/v1/opening").await.status,
        StatusCode::FORBIDDEN
    );
}

/// Aynı adım yeni bir istek kimliğiyle ikinci kez gönderilirse ikinci bir açılış yazılır
/// (bakiye iki katına çıkar). Sunucu bunu engellemez: açık kalemler ve stok birkaç seferde
/// girilebilir. Sayfa, durumdaki aynı türden açılışı görüp göndermeden önce uyarır.
#[sqlx::test(migrations = "../../migrations")]
async fn a_second_submission_is_a_second_opening_and_the_status_shows_both(db: PgPool) {
    let (admin, _, _) = setup(&db).await;
    let bank = Uuid::now_v7();
    admin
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
        .await;
    let money = |id: Uuid| OpeningMoneyInput {
        id,
        as_of: day(24),
        balances: vec![OpeningMoneyBalance {
            money_account_id: bank,
            amount: dec!(1000),
        }],
    };
    let first = Uuid::now_v7();
    let status: OpeningStatus = admin
        .post("/api/v1/opening/money", &money(first))
        .await
        .json();
    assert_eq!(status.entries.len(), 1);
    // Aynı kimlik: yeni açılış yok.
    let status: OpeningStatus = admin
        .post("/api/v1/opening/money", &money(first))
        .await
        .json();
    assert_eq!(status.entries.len(), 1);
    // Yeni kimlik: ikinci açılış.
    let second = Uuid::now_v7();
    let status: OpeningStatus = admin
        .post("/api/v1/opening/money", &money(second))
        .await
        .json();
    let seen: Vec<(Uuid, OpeningKind, Decimal)> = status
        .entries
        .iter()
        .map(|e| (e.id, e.kind, e.total_try))
        .collect();
    assert_eq!(
        seen,
        [
            (first, OpeningKind::Money, dec!(50000)),
            (second, OpeningKind::Money, dec!(50000)),
        ]
    );
    assert_eq!(
        account_totals(&db).await,
        [
            ("102.01".to_owned(), dec!(100000)),
            ("500".to_owned(), dec!(-100000)),
        ]
    );
}
