//! Yerel alış testleri: parti açılışı, fiş, iptal; alıştan satışa kâr (Faz 2 3.5).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    AllocationInput, CancelPurchaseInvoice, DocumentStatus, LastPurchasePrice, LotSource,
    LotSourceKind, LotStock, MoneyAccountInput, MoneyAccountKind, PaymentDirection, PaymentInput,
    PaymentMethod, PostSalesInvoice, PurchaseInvoice, PurchaseInvoiceInput, PurchaseInvoiceSummary,
    PurchaseLineInput, SalesInvoiceInput, SalesLineInput,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

struct World {
    admin: Client,
    supplier: Uuid,
    customer: Uuid,
    dish: Uuid,
}

async fn rate(db: &PgPool, date: &str, eur: Decimal) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ($1::date, 'EUR', 'buying', $2, 'tcmb')",
    )
    .bind(date)
    .bind(eur)
    .execute(db)
    .await
    .unwrap();
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let supplier = Uuid::now_v7();
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_supplier, is_customer, payment_term_days, created_by)
         VALUES ($1, 'Lab Tedarik', true, false, 30, $3), ($2, 'X Tüp Bebek', false, true, NULL, $3)",
    )
    .bind(supplier)
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let dish = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, 'DSH-100', '100 MM DISH', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', true, $2)",
    )
    .bind(dish)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    // Alış günü kuru 48, satış günü kuru 50.
    rate(db, "2026-11-20", dec!(48)).await;
    rate(db, "2026-11-24", dec!(50)).await;
    World {
        admin,
        supplier,
        customer,
        dish,
    }
}

fn purchase(world: &World, no: &str, quantity: u32, price: Decimal) -> PurchaseInvoiceInput {
    PurchaseInvoiceInput {
        supplier_id: world.supplier,
        supplier_invoice_no: no.to_owned(),
        invoice_date: day(20),
        due_date: None,
        received_on: None,
        currency: Currency::Eur,
        import_file_id: None,
        notes: None,
        prices_include_vat: false,
        lines: vec![PurchaseLineInput {
            id: Uuid::now_v7(),
            product_id: world.dish,
            quantity,
            unit_price: price,
            vat_percent: dec!(5),
            expiry_date: Some(Date::from_calendar_date(2028, Month::March, 1).unwrap()),
            lot_no: Some("L-1".to_owned()),
        }],
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/purchase-invoices/{id}")
}

async fn post_purchase(client: &Client, id: Uuid) -> common::Reply {
    client
        .post(&format!("{}/post", url(id)), &serde_json::json!({}))
        .await
}

async fn accounts(db: &PgPool, source: Uuid) -> Vec<(String, Decimal, Decimal, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try, l.amount_eur
           FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND e.reverses_id IS NULL ORDER BY l.line_no",
    )
    .bind(source)
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_local_purchase_opens_a_lot_and_posts_153_191_320(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(&url(id), &purchase(&world, "A-17", 10, dec!(60)))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let draft: PurchaseInvoice = reply.json();
    assert_eq!(draft.due_date, day(20) + time::Duration::days(30));
    assert_eq!(draft.gross_amount, dec!(630.00));

    let reply = post_purchase(&world.admin, id).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted: PurchaseInvoice = reply.json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(posted.gross_try, Some(dec!(30240.00)));
    let lot = posted.lines[0].lot_id.expect("parti açılmalı");
    assert_eq!(posted.lines[0].unit_cost, Some(dec!(60)));

    // 600 EUR mal (28.800 TL), 30 EUR KDV (1.440 TL), 630 EUR borç.
    assert_eq!(
        accounts(&db, id).await,
        [
            ("153".to_owned(), dec!(28800), dec!(0), dec!(600)),
            ("191".to_owned(), dec!(1440), dec!(0), dec!(30)),
            ("320".to_owned(), dec!(0), dec!(30240), dec!(630)),
        ]
    );
    let (quantity, cost_try, expiry, lot_no): (i32, Decimal, Option<Date>, Option<String>) =
        sqlx::query_as(
            "SELECT b.quantity, l.unit_cost_try, l.expiry_date, l.lot_no
               FROM lots l JOIN lot_balances b ON b.lot_id = l.id WHERE l.id = $1",
        )
        .bind(lot)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!((quantity, cost_try), (10, dec!(2880)));
    assert_eq!(
        expiry,
        Some(Date::from_calendar_date(2028, Month::March, 1).unwrap())
    );
    assert_eq!(lot_no.as_deref(), Some("L-1"));

    // Aynı tedarikçinin aynı numaralı faturası ikinci kez girilmez.
    let other = Uuid::now_v7();
    world
        .admin
        .put(&url(other), &purchase(&world, "A-17", 1, dec!(1)))
        .await;
    let reply = post_purchase(&world.admin, other).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "supplier_invoice_no");
}

/// Tedarikçinin faturası birim fiyatları KDV dahil gösteriyor: 250 × 0,60 EUR (%5 dahil) =
/// 150,00 EUR. Genel toplam faturadakiyle aynıdır; KDV içinden çıkar, stok KDV hariç girer.
#[sqlx::test(migrations = "../../migrations")]
async fn vat_included_unit_prices_keep_the_total_on_the_invoice(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let mut input = purchase(&world, "2557", 250, dec!(0.60));
    input.prices_include_vat = true;
    let reply = world.admin.put(&url(id), &input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let draft: PurchaseInvoice = reply.json();
    assert!(draft.prices_include_vat);
    assert_eq!(
        (draft.net_amount, draft.vat_amount, draft.gross_amount),
        (dec!(142.86), dec!(7.14), dec!(150.00))
    );
    // Birim fiyat yazıldığı gibi (KDV dahil) saklanır.
    assert_eq!(draft.lines[0].input.unit_price, dec!(0.6));
    assert_eq!(
        (draft.lines[0].net_amount, draft.lines[0].vat_amount),
        (dec!(142.86), dec!(7.14))
    );

    // Aynı fiyat KDV hariç sayılsaydı toplam 157,50 olurdu; taslak iki biçim arasında değişir.
    input.prices_include_vat = false;
    let excluded: PurchaseInvoice = world.admin.put(&url(id), &input).await.json();
    assert!(!excluded.prices_include_vat);
    assert_eq!(excluded.gross_amount, dec!(157.50));
    input.prices_include_vat = true;
    world.admin.put(&url(id), &input).await;

    let reply = post_purchase(&world.admin, id).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted: PurchaseInvoice = reply.json();
    assert!(posted.prices_include_vat);
    assert_eq!(posted.gross_amount, dec!(150.00));
    assert_eq!(posted.open_amount, Some(dec!(150.00)));
    assert_eq!(posted.gross_try, Some(dec!(7200.00)));
    // Parti maliyeti KDV hariç: 142,86 / 250 = 0,5714.
    assert_eq!(posted.lines[0].unit_cost, Some(dec!(0.5714)));
    // Kur 48: 142,86 EUR mal (6.857,28 TL), 7,14 EUR KDV (342,72 TL), 150 EUR borç.
    assert_eq!(
        accounts(&db, id).await,
        [
            ("153".to_owned(), dec!(6857.28), dec!(0), dec!(142.86)),
            ("191".to_owned(), dec!(342.72), dec!(0), dec!(7.14)),
            ("320".to_owned(), dec!(0), dec!(7200), dec!(150)),
        ]
    );

    // Son alış fiyatı yazıldığı gibi gelir ve KDV dahil olduğunu söyler.
    let last = last_price(&world.admin, world.dish, None).await.unwrap();
    assert_eq!(
        (last.unit_price, last.prices_include_vat, last.vat_percent),
        (dec!(0.6), true, dec!(5))
    );
    assert_eq!(last.unit_price_as(false), dec!(0.5714));

    // Geçmişte biçim değişikliği okunur.
    let changes: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT changes FROM audit_log
          WHERE entity_id = $1 AND action = 'update' ORDER BY id",
    )
    .bind(id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        changes[0]["unit_prices"],
        serde_json::json!(["KDV dahil", "KDV hariç"])
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn expiry_is_required_where_it_is_tracked(db: PgPool) {
    let world = world(&db).await;
    let mut input = purchase(&world, "A-1", 1, dec!(1));
    input.lines[0].expiry_date = None;
    let reply = world.admin.put(&url(Uuid::now_v7()), &input).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(reply.problem().errors[0].message.contains("SKT"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn eur_profit_does_not_move_with_the_rate(db: PgPool) {
    let world = world(&db).await;
    let buy = Uuid::now_v7();
    world
        .admin
        .put(&url(buy), &purchase(&world, "A-9", 10, dec!(60)))
        .await;
    post_purchase(&world.admin, buy).await;

    // Kur 48'den 50'ye çıktı; 10 adet 100 EUR'dan satılıyor.
    let sale = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{sale}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(24),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.dish,
                    description: "100 MM DISH".to_owned(),
                    quantity: 10,
                    unit_price: dec!(100),
                    discount_percent: Decimal::ZERO,
                    vat_percent: dec!(5),
                    lots: Vec::new(),
                }],
            },
        )
        .await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{sale}/post"),
            &PostSalesInvoice {
                form_no: 1,
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);

    let (revenue_eur, cogs_eur, revenue_try, cogs_try): (Decimal, Decimal, Decimal, Decimal) =
        sqlx::query_as(
            "SELECT sum(l.amount_eur) FILTER (WHERE a.code = '600'),
                    sum(l.amount_eur) FILTER (WHERE a.code = '621'),
                    sum(l.credit_try) FILTER (WHERE a.code = '600'),
                    sum(l.debit_try) FILTER (WHERE a.code = '621')
               FROM journal_lines l JOIN accounts a ON a.id = l.account_id",
        )
        .fetch_one(&db)
        .await
        .unwrap();
    // EUR kârı 400; TL kârı kur artışını da içerir.
    assert_eq!(revenue_eur - cogs_eur, dec!(400));
    assert_eq!(revenue_try - cogs_try, dec!(21200));
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_untouched_purchase_can_be_cancelled_but_not_after_a_sale(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(&url(id), &purchase(&world, "A-3", 5, dec!(10)))
        .await;
    let posted: PurchaseInvoice = post_purchase(&world.admin, id).await.json();
    let lot = posted.lines[0].lot_id.unwrap();

    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(id)),
            &CancelPurchaseInvoice {
                reason: "yanlış tedarikçi".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        reply.json::<PurchaseInvoice>().status,
        DocumentStatus::Cancelled
    );
    let left: i32 = sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
        .bind(lot)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(left, 0);
    let open: Option<Decimal> = sqlx::query_scalar(
        "SELECT sum(debit_try - credit_try) FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          WHERE a.code = '320'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(open, Some(dec!(0)));

    // Satış yapılmış alış iptal edilmez.
    let second = Uuid::now_v7();
    world
        .admin
        .put(&url(second), &purchase(&world, "A-4", 5, dec!(10)))
        .await;
    post_purchase(&world.admin, second).await;
    let sale = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{sale}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(24),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.dish,
                    description: "100 MM DISH".to_owned(),
                    quantity: 1,
                    unit_price: dec!(20),
                    discount_percent: Decimal::ZERO,
                    vat_percent: dec!(5),
                    lots: Vec::new(),
                }],
            },
        )
        .await;
    world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{sale}/post"),
            &PostSalesInvoice {
                form_no: 1,
                pending: Vec::new(),
            },
        )
        .await;
    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(second)),
            &CancelPurchaseInvoice {
                reason: "deneme".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    // İleti yapılabileceği söyler; olmayan bir ekrana ("alış iadesi") yollamaz.
    let title = reply.problem().title;
    assert!(title.contains("100 MM DISH"), "{title}");
    assert!(title.contains("Önce o çıkışları geri alın"), "{title}");
    assert!(!title.contains("alış iadesi"), "{title}");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_partly_paid_purchase_shows_what_is_left(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(&url(id), &purchase(&world, "A-17", 10, dec!(60)))
        .await;
    // Taslakta ödeme durumu yok.
    let draft: PurchaseInvoice = world.admin.get(&url(id)).await.json();
    assert_eq!(draft.open_amount, None);
    let posted: PurchaseInvoice = post_purchase(&world.admin, id).await.json();
    assert_eq!(posted.open_amount, Some(dec!(630.00)));
    // Parti, kendisini açan alışı gösterir.
    let lots: Vec<LotStock> = world
        .admin
        .get(&format!("/api/v1/stock?product_id={}", world.dish))
        .await
        .json();
    assert_eq!(
        lots[0].source,
        Some(LotSource {
            kind: LotSourceKind::Purchase,
            id
        })
    );

    let bank = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/money-accounts/{bank}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "EUR hesabı".to_owned(),
                currency: Currency::Eur,
                iban: None,
                is_active: true,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let payment = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/payments/{payment}"),
            &PaymentInput {
                direction: PaymentDirection::Out,
                party_id: world.supplier,
                payment_date: day(24),
                method: PaymentMethod::Transfer,
                money_account_id: Some(bank),
                cheque: None,
                currency: Currency::Eur,
                amount: dec!(230),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: vec![AllocationInput {
                    id: None,
                    document_id: id,
                    settled_amount: dec!(230),
                }],
            },
        )
        .await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{payment}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // Alışın sayfası ve listedeki özeti kalanı aynı hesapla gösterir.
    let one: PurchaseInvoice = world.admin.get(&url(id)).await.json();
    assert_eq!(one.open_amount, Some(dec!(400.00)));
    let list: Vec<PurchaseInvoiceSummary> =
        world.admin.get("/api/v1/purchase-invoices").await.json();
    assert_eq!(list[0].id, id);
    assert_eq!(list[0].open_amount, Some(dec!(400.00)));
}

/// Ürünün son alış fiyatı (`/api/v1/purchase-invoices/last-price`).
async fn last_price(
    client: &Client,
    product: Uuid,
    supplier: Option<Uuid>,
) -> Option<LastPurchasePrice> {
    let query = match supplier {
        Some(supplier) => format!("product_id={product}&supplier_id={supplier}"),
        None => format!("product_id={product}"),
    };
    client
        .get(&format!("/api/v1/purchase-invoices/last-price?{query}"))
        .await
        .json()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_last_purchase_price_prefers_the_same_supplier(db: PgPool) {
    let world = world(&db).await;
    // Hiç alınmamış ürün: öneri yok. Taslak alış sayılmaz.
    world
        .admin
        .put(
            &url(Uuid::now_v7()),
            &purchase(&world, "TASLAK", 1, dec!(99)),
        )
        .await;
    assert_eq!(last_price(&world.admin, world.dish, None).await, None);

    let first = Uuid::now_v7();
    world
        .admin
        .put(&url(first), &purchase(&world, "A-1", 10, dec!(3.10)))
        .await;
    post_purchase(&world.admin, first).await;
    // Başka bir tedarikçiden daha sonra, başka fiyatla.
    let other: Uuid = sqlx::query_scalar(
        "INSERT INTO parties (id, name, is_supplier, created_by)
         VALUES ($1, 'Örnek Medikal', true, (SELECT id FROM users LIMIT 1)) RETURNING id",
    )
    .bind(Uuid::now_v7())
    .fetch_one(&db)
    .await
    .unwrap();
    let second = Uuid::now_v7();
    let mut input = purchase(&world, "B-1", 5, dec!(3.40));
    input.supplier_id = other;
    input.invoice_date = day(22);
    world.admin.put(&url(second), &input).await;
    let reply = post_purchase(&world.admin, second).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    let same = last_price(&world.admin, world.dish, Some(world.supplier))
        .await
        .unwrap();
    assert_eq!(
        (
            same.unit_price,
            same.invoice_id,
            same.supplier_name.as_str()
        ),
        (dec!(3.1), first, "Lab Tedarik")
    );
    let any = last_price(&world.admin, world.dish, None).await.unwrap();
    assert_eq!((any.unit_price, any.invoice_id), (dec!(3.4), second));
    assert_eq!(any.invoice_date, day(22));
    // Bu tedarikçiden hiç alınmadıysa başkasının son alışı.
    let fallback = last_price(&world.admin, world.dish, Some(world.customer))
        .await
        .unwrap();
    assert_eq!(fallback.invoice_id, second);
}
