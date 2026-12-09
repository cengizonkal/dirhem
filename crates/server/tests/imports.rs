//! İthalat dosyası testleri: avans kapanışı, masraf dağıtımı, sonradan gelen masraf.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    AllocationBasis, DocumentStatus, ImportCostInput, ImportCostKind, ImportFile, ImportFileInput,
    ImportStatus, MoneyAccountInput, MoneyAccountKind, PostSalesInvoice, PurchaseInvoiceInput,
    PurchaseLineInput, ReceiveImport, SalesInvoiceInput, SalesLineInput,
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
    broker: Uuid,
    customer: Uuid,
    bank: Uuid,
    dish: Uuid,
    pipette: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let (supplier, broker, customer) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO parties (id, name, is_supplier, is_customer, created_by) VALUES
            ($1, 'Lab GmbH', true, false, $4),
            ($2, 'Gümrükçü', true, false, $4),
            ($3, 'X Tüp Bebek', false, true, $4)",
    )
    .bind(supplier)
    .bind(broker)
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let mut products = Vec::new();
    for code in ["DSH-100", "PIP-1"] {
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
             VALUES ($1, $2, $2, (SELECT id FROM tax_rates WHERE percent = 0), 'EUR', false, $3)",
        )
        .bind(id)
        .bind(code)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
        products.push(id);
    }
    // Avans günü kuru 48, fatura ve masraf günü 50.
    for (date, rate) in [("2026-11-10", dec!(48)), ("2026-11-20", dec!(50))] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ($1::date, 'EUR', 'buying', $2, 'tcmb')",
        )
        .bind(date)
        .bind(rate)
        .execute(db)
        .await
        .unwrap();
    }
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
    World {
        admin,
        supplier,
        broker,
        customer,
        bank,
        dish: products[0],
        pipette: products[1],
    }
}

/// Dosya açar; isteğe bağlı EUR avansı (ödeme günü kuru 48) veritabanına kesinleşmiş olarak yazar.
async fn file_with_advance(db: &PgPool, world: &World, advance: Option<Decimal>) -> Uuid {
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/import-files/{id}"),
            &ImportFileInput {
                supplier_id: world.supplier,
                opened_on: day(5),
                allocation_basis: AllocationBasis::Value,
                notes: None,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    if let Some(amount) = advance {
        let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
            .fetch_one(db)
            .await
            .unwrap();
        sqlx::query(
            "INSERT INTO payments (id, status, payment_no, direction, party_id, payment_date, method,
                                   money_account_id, import_file_id, currency, amount, rate_try,
                                   eur_rate_try, amount_try, amount_eur, created_by, posted_at, posted_by)
             VALUES ($1, 'posted', 'TD-1', 'out', $2, '2026-11-10', 'transfer', $3, $4, 'EUR', $5, 48,
                     48, $5 * 48, $5, $6, now(), $6)",
        )
        .bind(Uuid::now_v7())
        .bind(world.supplier)
        .bind(world.bank)
        .bind(id)
        .bind(amount)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
    }
    id
}

async fn invoice(world: &World, file: Uuid, no: &str, lines: Vec<(Uuid, u32, Decimal)>) -> Uuid {
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/purchase-invoices/{id}"),
            &PurchaseInvoiceInput {
                supplier_id: world.supplier,
                supplier_invoice_no: no.to_owned(),
                invoice_date: day(20),
                due_date: None,
                received_on: None,
                currency: Currency::Eur,
                import_file_id: Some(file),
                notes: None,
                prices_include_vat: false,
                lines: lines
                    .into_iter()
                    .map(|(product, quantity, price)| PurchaseLineInput {
                        id: Uuid::now_v7(),
                        product_id: product,
                        quantity,
                        unit_price: price,
                        vat_percent: Decimal::ZERO,
                        expiry_date: None,
                        lot_no: None,
                    })
                    .collect(),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    id
}

async fn receive(world: &World, file: Uuid) -> ImportFile {
    let reply = world
        .admin
        .post(
            &format!("/api/v1/import-files/{file}/receive"),
            &ReceiveImport {
                received_on: day(22),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

fn freight(world: &World, amount: Decimal) -> ImportCostInput {
    ImportCostInput {
        kind: ImportCostKind::Freight,
        description: None,
        cost_date: day(20),
        payee_id: Some(world.broker),
        money_account_id: None,
        currency: Currency::Eur,
        amount,
        vat_amount: Decimal::ZERO,
    }
}

async fn entry(db: &PgPool, source: Uuid) -> Vec<(String, Decimal, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try
           FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 ORDER BY e.entry_no, l.line_no",
    )
    .bind(source)
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_prepaid_import_closes_the_advance_with_an_fx_difference(db: PgPool) {
    let world = world(&db).await;
    let file = file_with_advance(&db, &world, Some(dec!(1000))).await;
    // 1.200 EUR fatura, 1.000 EUR avans: avans kapanır, 200 EUR tedarikçiye borç.
    let bill = invoice(&world, file, "INV-1", vec![(world.dish, 12, dec!(100))]).await;

    let received = receive(&world, file).await;
    assert_eq!(received.status, ImportStatus::Received);
    assert_eq!(received.file_no, "IMP-2026-0001");
    assert_eq!(received.invoices[0].status, DocumentStatus::Posted);
    assert_eq!(received.advances[0].used, dec!(1000));
    assert_eq!(received.lots.len(), 1);
    assert_eq!(received.lots[0].unit_cost, dec!(100));

    let mut lines = entry(&db, bill).await;
    lines.sort();
    assert_eq!(
        lines,
        [
            ("153".to_owned(), dec!(60000), dec!(0)),
            ("159".to_owned(), dec!(0), dec!(48000)),
            ("320".to_owned(), dec!(0), dec!(10000)),
            ("646".to_owned(), dec!(0), dec!(2000)),
        ]
    );
    // Tekrar eden istek ikinci giriş yapmaz.
    let again = receive(&world, file).await;
    assert_eq!(again.lots.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn costs_are_spread_by_value_and_raise_the_unit_cost(db: PgPool) {
    let world = world(&db).await;
    let file = file_with_advance(&db, &world, None).await;
    // Değerler 2.000 ve 1.000 EUR: 300 EUR navlun 200 + 100 olarak dağılır.
    invoice(
        &world,
        file,
        "INV-2",
        vec![(world.dish, 20, dec!(100)), (world.pipette, 100, dec!(10))],
    )
    .await;
    // Mal gelmeden girilen masraf taslak kalır.
    let cost = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/import-files/{file}/costs/{cost}"),
            &freight(&world, dec!(300)),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(
        reply.json::<ImportFile>().costs[0].status,
        DocumentStatus::Draft
    );

    let received = receive(&world, file).await;
    assert_eq!(received.costs[0].status, DocumentStatus::Posted);
    let costs: Vec<_> = received
        .lots
        .iter()
        .map(|l| (l.unit_cost, l.unit_cost_try))
        .collect();
    // Tabak: 100 + 200/20 = 110 EUR; pipet: 10 + 100/100 = 11 EUR.
    assert_eq!(costs, [(dec!(110), dec!(5500)), (dec!(11), dec!(550))]);
    let mut lines = entry(&db, cost).await;
    lines.sort();
    assert_eq!(
        lines,
        [
            ("153".to_owned(), dec!(5000), dec!(0)),
            ("153".to_owned(), dec!(10000), dec!(0)),
            ("320".to_owned(), dec!(0), dec!(15000)),
        ]
    );

    // Mal geldi, masraf tamam: dosya kapanır.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/import-files/{file}/close"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.json::<ImportFile>().status, ImportStatus::Closed);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_late_cost_splits_between_stock_and_cost_of_sales(db: PgPool) {
    let world = world(&db).await;
    let file = file_with_advance(&db, &world, None).await;
    invoice(&world, file, "INV-3", vec![(world.dish, 10, dec!(100))]).await;
    let received = receive(&world, file).await;
    let lot = received.lots[0].lot_id;

    // 4 adet satıldı.
    let sale = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{sale}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(22),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.dish,
                    description: "DSH".to_owned(),
                    quantity: 4,
                    unit_price: dec!(150),
                    discount_percent: Decimal::ZERO,
                    vat_percent: Decimal::ZERO,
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
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // Sonra 100 EUR navlun geliyor: 40'ı satılmış 4 adede (621), 60'ı eldeki 6 adede (153).
    let cost = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/import-files/{file}/costs/{cost}"),
            &freight(&world, dec!(100)),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let file_view: ImportFile = reply.json();
    assert_eq!(file_view.costs[0].status, DocumentStatus::Posted);
    assert_eq!(file_view.lots[0].unit_cost, dec!(110));

    let (stock, cogs): (Decimal, Decimal) = sqlx::query_as(
        "SELECT coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE a.code = '153' AND l.lot_id = $1), 0),
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE a.code = '621'), 0)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id",
    )
    .bind(lot)
    .fetch_one(&db)
    .await
    .unwrap();
    // Parti: 6 adet × 5.500 TL; satılan maliyet: 4 × 5.000 + 2.000 navlun payı.
    assert_eq!(stock, dec!(33000));
    assert_eq!(cogs, dec!(22000));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_cost_is_paid_only_from_an_active_account_in_its_currency(db: PgPool) {
    let world = world(&db).await;
    let file = file_with_advance(&db, &world, None).await;
    let paid_from = |account: Uuid, currency: Currency| ImportCostInput {
        kind: ImportCostKind::Customs,
        description: None,
        cost_date: day(20),
        payee_id: None,
        money_account_id: Some(account),
        currency,
        amount: dec!(3500),
        vat_amount: dec!(175),
    };
    let field_of = |reply: &common::Reply| {
        assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
        reply
            .problem()
            .errors
            .iter()
            .map(|e| e.field.clone())
            .collect::<Vec<_>>()
    };

    // 3.500 TL'lik gümrük masrafı EUR hesabından ödenmez.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/import-files/{file}/costs/{}", Uuid::now_v7()),
            &paid_from(world.bank, Currency::Try),
        )
        .await;
    assert_eq!(field_of(&reply), ["money_account_id"]);

    // Kullanımdan kalkmış hesaptan da ödenmez.
    world
        .admin
        .put(
            &format!("/api/v1/money-accounts/{}", world.bank),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "Banka EUR".to_owned(),
                currency: Currency::Eur,
                iban: None,
                is_active: false,
            },
        )
        .await;
    let reply = world
        .admin
        .put(
            &format!("/api/v1/import-files/{file}/costs/{}", Uuid::now_v7()),
            &paid_from(world.bank, Currency::Eur),
        )
        .await;
    assert_eq!(field_of(&reply), ["money_account_id"]);
    let costs: i64 = sqlx::query_scalar("SELECT count(*) FROM import_costs")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(costs, 0);
}
