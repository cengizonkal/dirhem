//! Tahsilat, tediye, eşleştirme, çek, açık kalemler, ekstre ve bakiye testleri (Faz 2 3.6).

use crate::common;

use std::collections::HashMap;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    AllocationInput, BounceCheque, CancelPayment, Cheque, ChequeInput, ChequeStatus, CollectCheque,
    DocumentStatus, EndorseCheque, MatchPayment, MoneyAccount, MoneyAccountInput, MoneyAccountKind,
    OpenItem, PartyBalance, PartySummary, Payment, PaymentDirection, PaymentInput, PaymentMethod,
    PostSalesInvoice, ProblemCode, PurchaseInvoice, PurchaseInvoiceInput, PurchaseLineInput,
    SalesInvoice, SalesInvoiceInput, SalesInvoiceSummary, SalesLineInput, Statement,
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
    customer: Uuid,
    supplier: Uuid,
    service: Uuid,
    goods: Uuid,
    bank_eur: Uuid,
    bank_try: Uuid,
}

async fn user_id(db: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users ORDER BY created_at LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn money_account(
    client: &Client,
    kind: MoneyAccountKind,
    name: &str,
    currency: Currency,
) -> Uuid {
    let id = Uuid::now_v7();
    let reply = client
        .put(
            &format!("/api/v1/money-accounts/{id}"),
            &MoneyAccountInput {
                kind,
                name: name.to_owned(),
                currency,
                iban: None,
                is_active: true,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    reply.json::<MoneyAccount>().id
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user = user_id(db).await;
    let customer = Uuid::now_v7();
    let supplier = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, is_supplier, payment_term_days, created_by)
         VALUES ($1, 'X Tüp Bebek', true, false, 30, $3), ($2, 'Lab Tedarik', false, true, 30, $3)",
    )
    .bind(customer)
    .bind(supplier)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let service = Uuid::now_v7();
    let goods = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, 'SRV-1', 'Hizmet', 'service', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', false, $3),
                ($2, 'DSH-1', 'Dish', 'goods', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', false, $3)",
    )
    .bind(service)
    .bind(goods)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    for (date, rate) in [
        ("2026-11-20", dec!(48)),
        ("2026-11-24", dec!(50)),
        ("2026-11-25", dec!(51)),
        ("2026-11-26", dec!(49)),
    ] {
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
    let bank_eur = money_account(&admin, MoneyAccountKind::Bank, "Banka EUR", Currency::Eur).await;
    let bank_try = money_account(&admin, MoneyAccountKind::Bank, "Banka TL", Currency::Try).await;
    World {
        admin,
        customer,
        supplier,
        service,
        goods,
        bank_eur,
        bank_try,
    }
}

/// 24.11'de (kur 50) 1.000 EUR + %5 KDV = 1.050 EUR satış faturası.
async fn invoice(world: &World, form_no: u32) -> Uuid {
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(24),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.service,
                    description: "Hizmet".to_owned(),
                    quantity: 1,
                    unit_price: dec!(1000),
                    discount_percent: Decimal::ZERO,
                    vat_percent: dec!(5),
                    lots: Vec::new(),
                }],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let posted = world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no,
                pending: Vec::new(),
            },
        )
        .await;
    assert_eq!(posted.status, StatusCode::OK);
    assert_eq!(
        posted.json::<SalesInvoice>().gross_try,
        Some(dec!(52500.00))
    );
    id
}

/// 20.11'de (kur 48) 600 EUR + %5 KDV = 630 EUR alış.
async fn purchase(world: &World, no: &str) -> Uuid {
    let id = Uuid::now_v7();
    world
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
                import_file_id: None,
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.goods,
                    quantity: 10,
                    unit_price: dec!(60),
                    vat_percent: dec!(5),
                    expiry_date: None,
                    lot_no: None,
                }],
            },
        )
        .await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/purchase-invoices/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        reply.json::<PurchaseInvoice>().gross_try,
        Some(dec!(30240.00))
    );
    id
}

fn transfer(
    world: &World,
    direction: PaymentDirection,
    date: Date,
    amount: Decimal,
) -> PaymentInput {
    PaymentInput {
        direction,
        party_id: match direction {
            PaymentDirection::In => world.customer,
            PaymentDirection::Out => world.supplier,
        },
        payment_date: date,
        method: PaymentMethod::Transfer,
        money_account_id: Some(world.bank_eur),
        cheque: None,
        currency: Currency::Eur,
        amount,
        conversion_rate: None,
        import_file_id: None,
        notes: None,
        allocations: Vec::new(),
    }
}

fn allocate(document: Uuid, amount: Decimal) -> AllocationInput {
    AllocationInput {
        id: None,
        document_id: document,
        settled_amount: amount,
    }
}

async fn save_and_post(client: &Client, input: &PaymentInput) -> (Uuid, common::Reply) {
    let id = Uuid::now_v7();
    let reply = client.put(&format!("/api/v1/payments/{id}"), input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted = client
        .post(
            &format!("/api/v1/payments/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    (id, posted)
}

/// Satış faturasının ödenmemiş kısmı: faturanın kendisinde ve satış listesindeki özetinde.
async fn invoice_open(world: &World, invoice: Uuid) -> (Option<Decimal>, Option<Decimal>) {
    let one: SalesInvoice = world
        .admin
        .get(&format!("/api/v1/sales-invoices/{invoice}"))
        .await
        .json();
    let list: Vec<SalesInvoiceSummary> = world.admin.get("/api/v1/sales-invoices").await.json();
    let summary = list.iter().find(|i| i.id == invoice).unwrap();
    (one.open_amount, summary.open_amount)
}

/// Bir kaynağın (ters çevrilmemiş) fişlerinin satırları: hesap kodu, borç, alacak.
async fn lines(db: &PgPool, source: Uuid) -> Vec<(String, Decimal, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try
           FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND e.reverses_id IS NULL
          ORDER BY e.entry_no, l.line_no",
    )
    .bind(source)
    .fetch_all(db)
    .await
    .unwrap()
}

/// Bir hesabın (kodu bu önekle başlayan) TL bakiyesi, borç − alacak.
async fn account_balance(db: &PgPool, prefix: &str) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(l.debit_try - l.credit_try), 0)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          WHERE a.code LIKE $1 || '%'",
    )
    .bind(prefix)
    .fetch_one(db)
    .await
    .unwrap()
}

async fn open_items(client: &Client, query: &str) -> Vec<OpenItem> {
    client
        .get(&format!("/api/v1/open-items?{query}"))
        .await
        .json()
}

async fn party_eur_balance(db: &PgPool, party: Uuid) -> Decimal {
    sqlx::query_scalar(
        "SELECT coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END), 0)
           FROM journal_lines l WHERE l.party_id = $1 AND l.currency = 'EUR'",
    )
    .bind(party)
    .fetch_one(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_plan_collection_books_the_exchange_gain(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(1050));
    input.allocations = vec![allocate(invoice, dec!(1050))];
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    assert_eq!(payment.status, DocumentStatus::Posted);
    assert_eq!(payment.payment_no.as_deref(), Some("TH-2026-00001"));
    assert_eq!(payment.amount_try, Some(dec!(53550.00)));
    assert_eq!(payment.unapplied, Decimal::ZERO);
    assert_eq!(payment.allocations[0].fx_difference_try, dec!(1050.00));

    // PLAN.md 4.2: 102 B 53.550, 120 A 52.500, 646 A 1.050.
    assert_eq!(
        lines(&db, id).await,
        [
            ("102.01".to_owned(), dec!(53550), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(52500)),
            ("646".to_owned(), dec!(0), dec!(1050)),
        ]
    );
    assert_eq!(party_eur_balance(&db, world.customer).await, Decimal::ZERO);
    assert!(
        open_items(&world.admin, "direction=receivable")
            .await
            .is_empty()
    );

    // Tekrar eden kesinleştirme ikinci fiş yazmaz.
    let again = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(again.status, StatusCode::OK);
    assert_eq!(lines(&db, id).await.len(), 3);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_lower_rate_books_the_exchange_loss(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(26), dec!(1050));
    input.allocations = vec![allocate(invoice, dec!(1050))];
    let (id, _) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        lines(&db, id).await,
        [
            ("102.01".to_owned(), dec!(51450), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(52500)),
            ("656".to_owned(), dec!(1050), dec!(0)),
        ]
    );
    assert_eq!(account_balance(&db, "120").await, Decimal::ZERO);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_partial_payment_leaves_the_rest_open_and_on_the_statement(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(500));
    input.allocations = vec![allocate(invoice, dec!(500))];
    save_and_post(&world.admin, &input).await;

    let open = open_items(&world.admin, "direction=receivable").await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].document_id, invoice);
    assert_eq!(open[0].open_amount, dec!(550.00));
    // Faturanın sayfası ve satış listesi kalanı aynı hesapla gösterir.
    assert_eq!(
        invoice_open(&world, invoice).await,
        (Some(dec!(550.00)), Some(dec!(550.00)))
    );
    assert_eq!(open[0].gross_amount, dec!(1050.00));
    assert_eq!(open[0].due_date, day(24) + time::Duration::days(30));
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        open[0].overdue_days as i64,
        (today - open[0].due_date).whole_days()
    );
    let due_soon = open_items(&world.admin, "direction=receivable&due_before=2026-12-01").await;
    assert!(due_soon.is_empty());
    let due_later = open_items(&world.admin, "direction=receivable&due_before=2026-12-24").await;
    assert_eq!(due_later.len(), 1);

    // Kalanın tamamı kapanınca kuruş kalmaz.
    let mut rest = transfer(&world, PaymentDirection::In, day(26), dec!(550));
    rest.allocations = vec![allocate(invoice, dec!(550))];
    save_and_post(&world.admin, &rest).await;
    assert!(
        open_items(&world.admin, "direction=receivable")
            .await
            .is_empty()
    );
    assert_eq!(account_balance(&db, "120").await, Decimal::ZERO);
    assert_eq!(
        invoice_open(&world, invoice).await,
        (Some(dec!(0.00)), Some(dec!(0.00)))
    );

    let statement: Statement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/statement?currency=EUR&from=2026-11-25",
            world.customer
        ))
        .await
        .json();
    // Devir: fatura (1.050 borç).
    assert_eq!(statement.opening_balance, dec!(1050.00));
    let movements: Vec<_> = statement
        .lines
        .iter()
        .map(|l| (l.debit, l.credit, l.balance))
        .collect();
    assert_eq!(
        movements,
        [
            (dec!(0), dec!(500.00), dec!(550.00)),
            (dec!(0), dec!(550.00), dec!(0.00)),
        ]
    );
    assert_eq!(statement.closing_balance, dec!(0.00));
}

#[sqlx::test(migrations = "../../migrations")]
async fn cancelling_a_payment_reopens_the_invoice_and_zeroes_the_accounts(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(1050));
    input.allocations = vec![allocate(invoice, dec!(1050))];
    let (id, _) = save_and_post(&world.admin, &input).await;
    assert_eq!(invoice_open(&world, invoice).await.0, Some(dec!(0.00)));

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let reply = employee
        .post(
            &format!("/api/v1/payments/{id}/cancel"),
            &CancelPayment {
                reason: "yanlış müşteri".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);

    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/cancel"),
            &CancelPayment {
                reason: "yanlış müşteri".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let cancelled: Payment = reply.json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert!(cancelled.allocations.iter().all(|a| a.voided));
    assert_eq!(account_balance(&db, "102").await, Decimal::ZERO);
    assert_eq!(account_balance(&db, "646").await, Decimal::ZERO);
    assert_eq!(party_eur_balance(&db, world.customer).await, dec!(1050.00));
    let open = open_items(&world.admin, "direction=receivable").await;
    assert_eq!(open[0].open_amount, dec!(1050.00));
    assert_eq!(invoice_open(&world, invoice).await.0, Some(dec!(1050.00)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_payment_matched_later_and_unmatched_moves_the_exchange_difference(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    // Önce eşlenmeden (avans): 25.11, kur 51.
    let (id, reply) = save_and_post(
        &world.admin,
        &transfer(&world, PaymentDirection::In, day(25), dec!(1050)),
    )
    .await;
    assert_eq!(reply.json::<Payment>().unapplied, dec!(1050));
    assert_eq!(account_balance(&db, "646").await, Decimal::ZERO);

    let allocation_id = Uuid::now_v7();
    let request = MatchPayment {
        allocations: vec![AllocationInput {
            id: Some(allocation_id),
            document_id: invoice,
            settled_amount: dec!(1050),
        }],
    };
    let reply = world
        .admin
        .post(&format!("/api/v1/payments/{id}/allocations"), &request)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(reply.json::<Payment>().unapplied, Decimal::ZERO);
    // Tekrar eden istek ikinci eşleştirme açmaz.
    let again: Payment = world
        .admin
        .post(&format!("/api/v1/payments/{id}/allocations"), &request)
        .await
        .json();
    assert_eq!(again.allocations.len(), 1);
    assert_eq!(
        lines(&db, allocation_id).await,
        [
            ("120".to_owned(), dec!(53550), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(52500)),
            ("646".to_owned(), dec!(0), dec!(1050)),
        ]
    );
    assert_eq!(account_balance(&db, "646").await, dec!(-1050));
    assert!(
        open_items(&world.admin, "direction=receivable")
            .await
            .is_empty()
    );

    let reply = world
        .admin
        .post(
            &format!("/api/v1/payment-allocations/{allocation_id}/void"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let payment: Payment = reply.json();
    assert_eq!(payment.unapplied, dec!(1050));
    assert!(payment.allocations[0].voided);
    assert_eq!(account_balance(&db, "646").await, Decimal::ZERO);
    assert_eq!(
        open_items(&world.admin, "direction=receivable").await[0].open_amount,
        dec!(1050.00)
    );
    // Avans duruyor: müşterinin EUR bakiyesi 1.050 borç − 1.050 alacak = 0.
    assert_eq!(party_eur_balance(&db, world.customer).await, Decimal::ZERO);

    // Eşleştirme ve geri alınması cari bakiyesini değiştirmez: ekstrede yalnız fatura ve
    // tahsilat görünür.
    let statement: Statement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/statement?currency=EUR",
            world.customer
        ))
        .await
        .json();
    let rows: Vec<_> = statement
        .lines
        .iter()
        .map(|l| (l.source_type.as_str(), l.debit, l.credit, l.balance))
        .collect();
    assert_eq!(
        rows,
        [
            ("sales_invoice", dec!(1050), dec!(0), dec!(1050)),
            ("payment", dec!(0), dec!(1050), dec!(0)),
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_eur_invoice_paid_in_lira_uses_the_written_conversion_rate(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(53550));
    input.currency = Currency::Try;
    input.money_account_id = Some(world.bank_try);
    input.allocations = vec![allocate(invoice, dec!(1050))];
    // Çevirme kuru yazılmadan kapatılamaz.
    let reply = world
        .admin
        .put(&format!("/api/v1/payments/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "conversion_rate");

    input.conversion_rate = Some(dec!(51));
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    assert_eq!(payment.allocations[0].paid_amount, dec!(53550.00));
    assert_eq!(
        lines(&db, id).await,
        [
            ("102.02".to_owned(), dec!(53550), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(52500)),
            ("646".to_owned(), dec!(0), dec!(1050)),
        ]
    );
    // Müşterinin EUR bakiyesi EUR olarak kapandı.
    assert_eq!(party_eur_balance(&db, world.customer).await, Decimal::ZERO);
    // TL tahsilat EUR faturayı fatura para birimindeki karşılığıyla kapattı.
    assert_eq!(
        invoice_open(&world, invoice).await,
        (Some(dec!(0.00)), Some(dec!(0.00)))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_supplier_payment_closes_the_purchase_with_an_exchange_loss(db: PgPool) {
    let world = world(&db).await;
    let purchase = purchase(&world, "A-1").await;
    assert_eq!(open_items(&world.admin, "direction=payable").await.len(), 1);
    let mut input = transfer(&world, PaymentDirection::Out, day(25), dec!(630));
    input.allocations = vec![allocate(purchase, dec!(630))];
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        reply.json::<Payment>().payment_no.as_deref(),
        Some("TD-2026-00001")
    );
    // 630 EUR alışta 48'den 30.240 TL; 51'den 32.130 TL ödendi: 1.890 TL kur farkı zararı.
    assert_eq!(
        lines(&db, id).await,
        [
            ("320".to_owned(), dec!(30240), dec!(0)),
            ("102.01".to_owned(), dec!(0), dec!(32130)),
            ("656".to_owned(), dec!(1890), dec!(0)),
        ]
    );
    assert!(
        open_items(&world.admin, "direction=payable")
            .await
            .is_empty()
    );
    assert_eq!(account_balance(&db, "320").await, Decimal::ZERO);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_cheque_is_collected_at_the_collection_day_rate(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(24), dec!(1050));
    input.method = PaymentMethod::Cheque;
    input.money_account_id = None;
    input.cheque = Some(ChequeInput {
        cheque_no: "123456".to_owned(),
        bank_name: "İş Bankası".to_owned(),
        drawer: None,
        due_date: day(30),
    });
    input.allocations = vec![allocate(invoice, dec!(1050))];
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    let cheque = payment.cheque.unwrap();
    assert_eq!(cheque.status, ChequeStatus::Portfolio);
    assert_eq!(cheque.value_try, Some(dec!(52500.00)));
    // Çek alınınca müşterinin borcu kapanır; kur farkı yok.
    assert_eq!(
        lines(&db, id).await,
        [
            ("101".to_owned(), dec!(52500), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(52500)),
        ]
    );
    let portfolio: Vec<Cheque> = world
        .admin
        .get("/api/v1/cheques?status=portfolio")
        .await
        .json();
    assert_eq!(portfolio.len(), 1);

    let reply = world
        .admin
        .post(
            &format!("/api/v1/cheques/{}/collect", cheque.id),
            &CollectCheque {
                date: day(25),
                money_account_id: world.bank_eur,
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(reply.json::<Cheque>().status, ChequeStatus::Collected);
    assert_eq!(
        lines(&db, cheque.id).await,
        [
            ("102.01".to_owned(), dec!(53550), dec!(0)),
            ("101".to_owned(), dec!(0), dec!(52500)),
            ("646".to_owned(), dec!(0), dec!(1050)),
        ]
    );
    // Tahsil edilmiş çekin tahsilatı iptal edilmez.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/cancel"),
            &CancelPayment {
                reason: "deneme".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_bounced_cheque_reopens_the_customer_debt(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut input = transfer(&world, PaymentDirection::In, day(24), dec!(1050));
    input.method = PaymentMethod::Cheque;
    input.money_account_id = None;
    input.cheque = Some(ChequeInput {
        cheque_no: "777".to_owned(),
        bank_name: "Garanti".to_owned(),
        drawer: Some("Başka Firma".to_owned()),
        due_date: day(30),
    });
    input.allocations = vec![allocate(invoice, dec!(1050))];
    let (id, _) = save_and_post(&world.admin, &input).await;
    let cheque: Payment = world
        .admin
        .get(&format!("/api/v1/payments/{id}"))
        .await
        .json();
    let cheque_id = cheque.cheque.unwrap().id;
    assert!(
        open_items(&world.admin, "direction=receivable")
            .await
            .is_empty()
    );

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let bounce = BounceCheque {
        date: day(30),
        returned: false,
        reason: "karşılıksız".to_owned(),
    };
    assert_eq!(
        employee
            .post(&format!("/api/v1/cheques/{cheque_id}/bounce"), &bounce)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let reply = world
        .admin
        .post(&format!("/api/v1/cheques/{cheque_id}/bounce"), &bounce)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(reply.json::<Cheque>().status, ChequeStatus::Bounced);
    // Borç geri açıldı: fatura yine açık, müşteri 1.050 EUR borçlu, 101 boş.
    let open = open_items(&world.admin, "direction=receivable").await;
    assert_eq!(open[0].open_amount, dec!(1050.00));
    assert_eq!(party_eur_balance(&db, world.customer).await, dec!(1050.00));
    assert_eq!(account_balance(&db, "101").await, Decimal::ZERO);
    let payment: Payment = world
        .admin
        .get(&format!("/api/v1/payments/{id}"))
        .await
        .json();
    assert_eq!(payment.status, DocumentStatus::Cancelled);
    // Bakiye listesi borcu gösterir; EUR karşılığı bugünün kuruyla (kur yoksa boş).
    let balances: Vec<PartyBalance> = world.admin.get("/api/v1/balances").await.json();
    let row = balances
        .iter()
        .find(|b| b.party_id == world.customer)
        .unwrap();
    assert_eq!(row.balances[0].currency, Currency::Eur);
    assert_eq!(row.balances[0].amount, dec!(1050.00));
    // Cariler sayfası borcu en eski açık faturanın tarihine göre sıralar.
    assert_eq!(row.oldest_receivable, Some(day(24)));
    assert_eq!(row.oldest_payable, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_endorsed_cheque_pays_the_supplier_and_returns_to_the_portfolio_when_cancelled(
    db: PgPool,
) {
    let world = world(&db).await;
    let purchase = purchase(&world, "A-7").await;
    // Müşteriden eşlenmemiş 630 EUR'luk çek (24.11, kur 50: değer 31.500 TL).
    let mut input = transfer(&world, PaymentDirection::In, day(24), dec!(630));
    input.method = PaymentMethod::Cheque;
    input.money_account_id = None;
    input.cheque = Some(ChequeInput {
        cheque_no: "42".to_owned(),
        bank_name: "Ziraat".to_owned(),
        drawer: None,
        due_date: day(30),
    });
    let (receipt, _) = save_and_post(&world.admin, &input).await;
    let cheque_id = world
        .admin
        .get(&format!("/api/v1/payments/{receipt}"))
        .await
        .json::<Payment>()
        .cheque
        .unwrap()
        .id;

    let endorsement = Uuid::now_v7();
    let request = EndorseCheque {
        payment_id: endorsement,
        date: day(25),
        supplier_id: world.supplier,
        conversion_rate: None,
        allocations: vec![allocate(purchase, dec!(630))],
    };
    let reply = world
        .admin
        .post(&format!("/api/v1/cheques/{cheque_id}/endorse"), &request)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    assert_eq!(payment.direction, PaymentDirection::Out);
    assert_eq!(
        payment.cheque.as_ref().unwrap().status,
        ChequeStatus::Endorsed
    );
    // 320 alışın defter değeriyle (30.240) kapanır, 101 çekin değeriyle (31.500) çıkar.
    assert_eq!(
        lines(&db, endorsement).await,
        [
            ("320".to_owned(), dec!(30240), dec!(0)),
            ("101".to_owned(), dec!(0), dec!(31500)),
            ("656".to_owned(), dec!(1260), dec!(0)),
        ]
    );
    assert!(
        open_items(&world.admin, "direction=payable")
            .await
            .is_empty()
    );
    // Tekrar eden istek.
    let again = world
        .admin
        .post(&format!("/api/v1/cheques/{cheque_id}/endorse"), &request)
        .await;
    assert_eq!(again.status, StatusCode::OK);

    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{endorsement}/cancel"),
            &CancelPayment {
                reason: "tedarikçi kabul etmedi".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let cheque: Cheque = world
        .admin
        .get(&format!("/api/v1/cheques/{cheque_id}"))
        .await
        .json();
    assert_eq!(cheque.status, ChequeStatus::Portfolio);
    assert_eq!(cheque.endorsed_to_id, None);
    assert_eq!(open_items(&world.admin, "direction=payable").await.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_import_advance_goes_to_159_and_marks_the_file_paid(db: PgPool) {
    let world = world(&db).await;
    let user = user_id(&db).await;
    let file = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO import_files (id, file_no, supplier_id, opened_on, created_by)
         VALUES ($1, 'IMP-2026-0001', $2, '2026-11-20', $3)",
    )
    .bind(file)
    .bind(world.supplier)
    .bind(user)
    .execute(&db)
    .await
    .unwrap();
    let mut input = transfer(&world, PaymentDirection::Out, day(25), dec!(1000));
    input.import_file_id = Some(file);
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    assert_eq!(
        (payment.amount_try, payment.amount_eur),
        (Some(dec!(51000.00)), Some(dec!(1000.00)))
    );
    assert_eq!(
        lines(&db, id).await,
        [
            ("159".to_owned(), dec!(51000), dec!(0)),
            ("102.01".to_owned(), dec!(0), dec!(51000)),
        ]
    );
    let status = |db: PgPool| async move {
        sqlx::query_scalar::<_, String>("SELECT status FROM import_files WHERE id = $1")
            .bind(file)
            .fetch_one(&db)
            .await
            .unwrap()
    };
    assert_eq!(status(db.clone()).await, "paid");

    // Mal girişi yapılmış dosyanın avansı iptal edilmez.
    sqlx::query("UPDATE import_files SET status = 'received' WHERE id = $1")
        .bind(file)
        .execute(&db)
        .await
        .unwrap();
    let cancel = CancelPayment {
        reason: "yanlış dosya".to_owned(),
    };
    let reply = world
        .admin
        .post(&format!("/api/v1/payments/{id}/cancel"), &cancel)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    sqlx::query("UPDATE import_files SET status = 'paid' WHERE id = $1")
        .bind(file)
        .execute(&db)
        .await
        .unwrap();
    let reply = world
        .admin
        .post(&format!("/api/v1/payments/{id}/cancel"), &cancel)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(status(db.clone()).await, "open");
    assert_eq!(account_balance(&db, "159").await, Decimal::ZERO);
}

#[sqlx::test(migrations = "../../migrations")]
async fn input_is_checked_and_a_locked_period_takes_nothing(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;

    // Açık tutardan fazlası, ödemeyi aşan eşleme, yanlış para birimli hesap.
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(100));
    input.allocations = vec![allocate(invoice, dec!(2000))];
    input.money_account_id = Some(world.bank_try);
    let reply = world
        .admin
        .put(&format!("/api/v1/payments/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Validation);
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert!(fields.contains(&"money_account_id"), "{fields:?}");
    assert!(fields.contains(&"allocations[0]"), "{fields:?}");

    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(100));
    input.allocations = vec![allocate(invoice, dec!(200))];
    let reply = world
        .admin
        .put(&format!("/api/v1/payments/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.problem().errors[0].field, "allocations");

    // Tedarikçiden tahsilat yapılmaz.
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(100));
    input.party_id = world.supplier;
    let reply = world
        .admin
        .put(&format!("/api/v1/payments/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.problem().errors[0].field, "party_id");

    // Kilitli dönem: taslak kalır, kesinleşmez.
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/payments/{id}"),
            &transfer(&world, PaymentDirection::In, day(25), dec!(100)),
        )
        .await;
    sqlx::query(
        "INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('F', '2026-11-30')",
    )
    .execute(&db)
    .await
    .unwrap();
    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
    let count: i64 =
        sqlx::query_scalar("SELECT count(*) FROM journal_entries WHERE source_type = 'payment'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(count, 0);

    // Taslak silinir, ikinci silme de başarılı.
    assert_eq!(
        world
            .admin
            .delete(&format!("/api/v1/payments/{id}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        world
            .admin
            .delete(&format!("/api/v1/payments/{id}"))
            .await
            .status,
        StatusCode::NO_CONTENT
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn opening_items_are_open_and_close_with_an_exchange_difference(db: PgPool) {
    use dirhem_api_types::{DocumentKind, OpeningDirection, OpeningItemInput, OpeningItemsInput};

    let world = world(&db).await;
    // Geçiş günü (24.11, kur 50): müşteriden 4.200 EUR alacak, tedarikçiye 1.000 EUR borç.
    let receivable = Uuid::now_v7();
    let payable = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            "/api/v1/opening/items",
            &OpeningItemsInput {
                id: Uuid::now_v7(),
                as_of: day(24),
                items: vec![
                    OpeningItemInput {
                        id: receivable,
                        party_id: world.customer,
                        direction: OpeningDirection::Receivable,
                        doc_no: Some("GEC-0042".to_owned()),
                        doc_date: Date::from_calendar_date(2026, Month::October, 15).unwrap(),
                        due_date: day(15),
                        currency: Currency::Eur,
                        amount: dec!(4200),
                    },
                    OpeningItemInput {
                        id: payable,
                        party_id: world.supplier,
                        direction: OpeningDirection::Payable,
                        doc_no: None,
                        doc_date: day(10),
                        due_date: day(30),
                        currency: Currency::Eur,
                        amount: dec!(1000),
                    },
                ],
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    let open = open_items(&world.admin, "direction=receivable").await;
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].document_kind, DocumentKind::Opening);
    assert_eq!(open[0].document_no, "GEC-0042");
    assert_eq!(open[0].open_amount, dec!(4200));
    let open = open_items(&world.admin, "direction=payable").await;
    assert_eq!(
        (open[0].document_kind, open[0].document_no.as_str()),
        (DocumentKind::Opening, "Açılış")
    );

    // 25.11, kur 51: 4.200 EUR tahsilat; açılışta 210.000 TL, gelen 214.200 TL → 646 A 4.200.
    let mut input = transfer(&world, PaymentDirection::In, day(25), dec!(4200));
    input.allocations = vec![allocate(receivable, dec!(4200))];
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let payment: Payment = reply.json();
    assert_eq!(payment.allocations[0].document_kind, DocumentKind::Opening);
    assert_eq!(payment.allocations[0].document_no, "GEC-0042");
    assert_eq!(
        lines(&db, id).await,
        [
            ("102.01".to_owned(), dec!(214200), dec!(0)),
            ("120".to_owned(), dec!(0), dec!(210000)),
            ("646".to_owned(), dec!(0), dec!(4200)),
        ]
    );
    assert_eq!(party_eur_balance(&db, world.customer).await, Decimal::ZERO);
    assert_eq!(account_balance(&db, "120").await, Decimal::ZERO);
    assert!(
        open_items(&world.admin, "direction=receivable")
            .await
            .is_empty()
    );

    // Ekstre: açılış kalemi bir kez, eski belge numarasıyla; tahsilat kapatır.
    let statement: Statement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/statement?currency=EUR",
            world.customer
        ))
        .await
        .json();
    let rows: Vec<_> = statement
        .lines
        .iter()
        .map(|l| (l.source_type.as_str(), l.debit, l.credit))
        .collect();
    assert_eq!(
        rows,
        [
            ("opening_item", dec!(4200.00), dec!(0)),
            ("payment", dec!(0), dec!(4200.00))
        ]
    );
    // Satır kalemin sayfasını açar.
    assert_eq!(statement.lines[0].source_id, receivable);
    assert!(
        statement.lines[0]
            .description
            .starts_with("Açılış kalemi GEC-0042"),
        "{}",
        statement.lines[0].description
    );
    assert_eq!(statement.closing_balance, dec!(0.00));

    // Açılış borcu 26.11'de (kur 49) ödenir: 50.000 TL'lik borç 49.000 TL'ye kapanır → 646.
    let mut input = transfer(&world, PaymentDirection::Out, day(26), dec!(1000));
    input.allocations = vec![allocate(payable, dec!(1000))];
    let (id, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        lines(&db, id).await,
        [
            ("320".to_owned(), dec!(50000), dec!(0)),
            ("102.01".to_owned(), dec!(0), dec!(49000)),
            ("646".to_owned(), dec!(0), dec!(1000)),
        ]
    );
    assert!(
        open_items(&world.admin, "direction=payable")
            .await
            .is_empty()
    );

    // Ödeme iptal edilince açılış kalemi yeniden açılır.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{id}/cancel"),
            &CancelPayment {
                reason: "yanlış hesap".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        open_items(&world.admin, "direction=payable").await[0].open_amount,
        dec!(1000)
    );
}

/// Basılı ekstre açıklama yerine belgenin numarasını, vadesini ve kaç gündür ödenmediğini
/// yazar: satırlar bu bilgiyi taşır.
#[sqlx::test(migrations = "../../migrations")]
async fn statement_lines_carry_the_document_number_the_due_date_and_the_waiting_days(db: PgPool) {
    use dirhem_api_types::{OpeningDirection, OpeningItemInput, OpeningItemsInput};

    let world = world(&db).await;
    let october = Date::from_calendar_date(2026, Month::October, 27).unwrap();
    let item = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            "/api/v1/opening/items",
            &OpeningItemsInput {
                id: Uuid::now_v7(),
                as_of: day(24),
                items: vec![OpeningItemInput {
                    id: item,
                    party_id: world.customer,
                    direction: OpeningDirection::Receivable,
                    doc_no: Some("GEC-0217".to_owned()),
                    doc_date: october,
                    due_date: october,
                    currency: Currency::Eur,
                    amount: dec!(2000),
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
    // 24.11 tarihli 1.050 EUR fatura; 500'ü tahsil edilir, 550'si açık kalır.
    let invoice = invoice(&world, 1).await;
    let mut part = transfer(&world, PaymentDirection::In, day(25), dec!(500));
    part.allocations = vec![allocate(invoice, dec!(500))];
    save_and_post(&world.admin, &part).await;
    // Yanlış girilen tahsilat iptal edilir: ekstrede iki satırdır, ikincisi ters kayıttır.
    let wrong = transfer(&world, PaymentDirection::In, day(26), dec!(70));
    let (wrong, _) = save_and_post(&world.admin, &wrong).await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/payments/{wrong}/cancel"),
            &CancelPayment {
                reason: "yanlış cari".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);

    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    let days = |from: Date| Some((today - from).whole_days() as i32);
    let statement = async || -> Statement {
        world
            .admin
            .get(&format!(
                "/api/v1/parties/{}/statement?currency=EUR",
                world.customer
            ))
            .await
            .json()
    };
    let found = statement().await;
    let line = |source: &str, id: Uuid, reversal: bool| {
        found
            .lines
            .iter()
            .find(|l| l.source_type == source && l.source_id == id && l.reversal == reversal)
            .unwrap_or_else(|| panic!("{source} satırı yok: {:?}", found.lines))
    };
    // Açılış kalemi: eski faturanın numarası, tarihi ve vadesi; ödenmediği için bekleme.
    let opening = line("opening_item", item, false);
    assert_eq!(opening.date, day(24));
    assert_eq!(opening.document_no.as_deref(), Some("GEC-0217"));
    assert_eq!(opening.document_date, Some(october));
    assert_eq!(opening.due_date, Some(october));
    assert_eq!(opening.waiting_days, days(october));
    // Kısmen ödenen fatura hâlâ açıktır.
    let sale = line("sales_invoice", invoice, false);
    assert!(sale.document_no.is_some());
    assert_eq!(sale.document_date, Some(day(24)));
    assert_eq!(sale.due_date, Some(day(24) + time::Duration::days(30)));
    assert_eq!(sale.waiting_days, days(day(24)));
    // Tahsilat: numarası var; vadesi ve beklemesi yok. İptali ters kayıttır.
    let collected = line("payment", wrong, false);
    assert!(collected.document_no.is_some());
    assert_eq!((collected.due_date, collected.waiting_days), (None, None));
    assert_eq!(collected.credit, dec!(70.00));
    let cancelled = line("payment", wrong, true);
    assert_eq!(cancelled.debit, dec!(70.00));
    assert_eq!(cancelled.document_no, collected.document_no);

    // Fatura tamamen kapanınca beklemesi kalmaz; açılış kalemi açık kalır.
    let mut rest = transfer(&world, PaymentDirection::In, day(26), dec!(550));
    rest.allocations = vec![allocate(invoice, dec!(550))];
    save_and_post(&world.admin, &rest).await;
    let found = statement().await;
    let waiting = |source: &str| {
        found
            .lines
            .iter()
            .find(|l| l.source_type == source)
            .unwrap()
            .waiting_days
    };
    assert_eq!(waiting("sales_invoice"), None);
    assert_eq!(waiting("opening_item"), days(october));
    assert_eq!(found.closing_balance, dec!(2000));

    // Müşteri faturayı matbu numarasıyla bilir; ekstrenin ve hesap bildirisinin PDF'i onu basar.
    // Faturada kendi matbu numarası, açılış kaleminde aynı numaralı eski faturanınki. Eski
    // fatura başka carininse kalemin numarası değişmez.
    let numbers = async || {
        let mut connection = db.acquire().await.unwrap();
        dirhem_server::payments::form_numbers(&mut connection, world.customer)
            .await
            .unwrap()
    };
    assert_eq!(numbers().await, HashMap::from([(invoice, "1".to_owned())]));
    sqlx::query(
        "INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id, customer_name,
                                      invoice_date, currency, gross_amount)
         VALUES ($1, 'GEC-0217', 218, $2, 'X Tüp Bebek', $3, 'EUR', 2000)",
    )
    .bind(Uuid::now_v7())
    .bind(world.customer)
    .bind(october)
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(
        numbers().await,
        HashMap::from([(invoice, "1".to_owned()), (item, "218".to_owned())])
    );
    for path in ["statement.pdf", "open-statement.pdf"] {
        let pdf = world
            .admin
            .get(&format!("/api/v1/parties/{}/{path}", world.customer))
            .await;
        assert_eq!(pdf.status, StatusCode::OK);
        assert!(pdf.body.starts_with(b"%PDF"));
    }
    sqlx::query("UPDATE legacy_invoices SET customer_id = $1")
        .bind(world.supplier)
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(numbers().await, HashMap::from([(invoice, "1".to_owned())]));
}

/// Tedarikçiye geçiş günü (24.11, kur 50) üç açılış borcu: 510,40 TRY (aslında EUR), 300 TRY,
/// 100 EUR. Kalemlerin kimlikleri bu sırayla döner.
async fn supplier_openings(world: &World) -> [Uuid; 3] {
    use dirhem_api_types::{OpeningDirection, OpeningItemInput, OpeningItemsInput};

    let ids = [Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7()];
    let item = |id, no: &str, doc_day, currency, amount| OpeningItemInput {
        id,
        party_id: world.supplier,
        direction: OpeningDirection::Payable,
        doc_no: Some(no.to_owned()),
        doc_date: day(doc_day),
        due_date: day(doc_day),
        currency,
        amount,
    };
    let reply = world
        .admin
        .post(
            "/api/v1/opening/items",
            &OpeningItemsInput {
                id: Uuid::now_v7(),
                as_of: day(24),
                items: vec![
                    item(ids[0], "TD-1019", 19, Currency::Try, dec!(510.40)),
                    item(ids[1], "TD-1021", 21, Currency::Try, dec!(300)),
                    item(ids[2], "TD-1005", 5, Currency::Eur, dec!(100)),
                ],
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    ids
}

/// Tedarikçinin ekstreleri: para birimi → (kaynak türü, açıklamanın başı, borç, alacak).
async fn supplier_statements(
    world: &World,
) -> Vec<(Currency, Vec<(String, String, Decimal, Decimal)>)> {
    let statements: Vec<Statement> = world
        .admin
        .get(&format!("/api/v1/parties/{}/statements", world.supplier))
        .await
        .json();
    statements
        .into_iter()
        .map(|statement| {
            (
                statement.currency,
                statement
                    .lines
                    .into_iter()
                    .map(|line| {
                        let head = line
                            .description
                            .split(" · ")
                            .next()
                            .unwrap_or_default()
                            .to_owned();
                        (line.source_type, head, line.debit, line.credit)
                    })
                    .collect(),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_corrected_opening_item_moves_to_its_currency_and_the_statement_shows_it_once(
    db: PgPool,
) {
    use dirhem_api_types::{OpeningItemDetail, OpeningItemEdit};

    let world = world(&db).await;
    let [wrong, lira, euro] = supplier_openings(&world).await;
    // 320: 510,40 + 300 + 100 × 50 = 5.810,40 TL alacak.
    assert_eq!(account_balance(&db, "320").await, dec!(-5810.40));

    let detail: OpeningItemDetail = world
        .admin
        .get(&format!("/api/v1/opening/items/{wrong}"))
        .await
        .json();
    assert_eq!(
        (detail.currency, detail.amount, detail.open_amount),
        (Currency::Try, dec!(510.40), dec!(510.40))
    );
    assert_eq!(detail.opened_on, Some(day(24)));
    assert_eq!(detail.party_id, world.supplier);
    assert!(detail.payments.is_empty());

    // Para birimi yanlış yazılmış: 510,40 EUR.
    let edit = OpeningItemEdit {
        doc_no: Some("TD-1019".to_owned()),
        doc_date: day(19),
        due_date: day(19),
        currency: Currency::Eur,
        amount: dec!(510.40),
    };
    let reply = world
        .admin
        .put(&format!("/api/v1/opening/items/{wrong}"), &edit)
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let detail: OpeningItemDetail = reply.json();
    assert_eq!(
        (detail.currency, detail.amount, detail.open_amount),
        (Currency::Eur, dec!(510.40), dec!(510.40))
    );
    // Düzeltme fişi açılış günü tarihli: 320 TL satırı kapanır, EUR satırı günün kuruyla (50)
    // açılır, fark açılış hesabına gider.
    assert_eq!(
        lines(&db, wrong).await,
        [
            ("320".to_owned(), dec!(510.40), dec!(0)),
            ("320".to_owned(), dec!(0), dec!(25520.00)),
            ("500".to_owned(), dec!(25009.60), dec!(0)),
        ]
    );
    let entry_date: Date =
        sqlx::query_scalar("SELECT entry_date FROM journal_entries WHERE source_id = $1")
            .bind(wrong)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(entry_date, day(24));
    // 300 TL + 610,40 EUR × 50.
    assert_eq!(account_balance(&db, "320").await, dec!(-30820.00));
    assert_eq!(account_balance(&db, "500").await, dec!(30820.00));

    // Ekstre: TL'de yalnız 300; EUR'da iki kalem. Eski satır ve geri alma satırı görünmez.
    let credit = |head: &str, amount| ("opening_item".to_owned(), head.to_owned(), dec!(0), amount);
    assert_eq!(
        supplier_statements(&world).await,
        [
            (
                Currency::Eur,
                vec![
                    credit("Açılış kalemi TD-1005", dec!(100.00)),
                    credit("Açılış kalemi TD-1019", dec!(510.40)),
                ]
            ),
            (
                Currency::Try,
                vec![credit("Açılış kalemi TD-1021", dec!(300.00))]
            ),
        ]
    );
    let summary: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", world.supplier))
        .await
        .json();
    let accounts: Vec<_> = summary
        .accounts
        .iter()
        .map(|a| (a.currency, a.balance, a.payable_open))
        .collect();
    assert_eq!(
        accounts,
        [
            (Currency::Eur, dec!(-610.40), dec!(610.40)),
            (Currency::Try, dec!(-300.00), dec!(300.00)),
        ]
    );
    // Son işlemler kalemin sayfasını açar.
    let recent: Vec<_> = summary
        .recent
        .iter()
        .map(|m| (m.source_type.as_str(), m.source_id))
        .collect();
    assert!(recent.contains(&("opening_item", wrong)), "{recent:?}");
    assert_eq!(recent.len(), 3);

    // Kalem EUR olarak, açılış günü değeriyle kapanır: 26.11 (kur 49) → 646 A 510,40.
    let mut input = transfer(&world, PaymentDirection::Out, day(26), dec!(510.40));
    input.allocations = vec![allocate(wrong, dec!(510.40))];
    let (payment, reply) = save_and_post(&world.admin, &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        lines(&db, payment).await,
        [
            ("320".to_owned(), dec!(25520.00), dec!(0)),
            ("102.01".to_owned(), dec!(0), dec!(25009.60)),
            ("646".to_owned(), dec!(0), dec!(510.40)),
        ]
    );

    // Ödenen kalemin para birimi ve tutarı değişmez; belge no ve vade değişir.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/opening/items/{wrong}"),
            &OpeningItemEdit {
                amount: dec!(500),
                ..edit.clone()
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(
        reply.problem().errors[0].message.contains("TD-2026-00001"),
        "{:?}",
        reply.problem()
    );
    let reply = world
        .admin
        .put(
            &format!("/api/v1/opening/items/{wrong}"),
            &OpeningItemEdit {
                doc_no: Some("OA-19".to_owned()),
                due_date: day(30),
                ..edit.clone()
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let detail: OpeningItemDetail = reply.json();
    assert_eq!(detail.doc_no.as_deref(), Some("OA-19"));
    assert_eq!(detail.due_date, day(30));
    assert_eq!(detail.open_amount, dec!(0.00));
    assert_eq!(detail.payments.len(), 1);
    assert_eq!(detail.payments[0].payment_id, payment);
    // Yalnız belge bilgisi değişti: yeni fiş yok.
    assert_eq!(lines(&db, wrong).await.len(), 3);
    // Ödenen kalem silinmez.
    let reply = world
        .admin
        .delete(&format!("/api/v1/opening/items/{wrong}"))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    // Tutar düzeltmesi: 300 TL → 250 TL. Öteki kalem yerinde.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/opening/items/{lira}"),
            &OpeningItemEdit {
                doc_no: Some("TD-1021".to_owned()),
                doc_date: day(21),
                due_date: day(21),
                currency: Currency::Try,
                amount: dec!(250),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        lines(&db, lira).await,
        [
            ("320".to_owned(), dec!(300.00), dec!(0)),
            ("320".to_owned(), dec!(0), dec!(250.00)),
            ("500".to_owned(), dec!(0), dec!(50.00)),
        ]
    );
    let open = open_items(&world.admin, "direction=payable").await;
    let open: Vec<_> = open
        .iter()
        .map(|item| (item.document_id, item.currency, item.open_amount))
        .collect();
    assert_eq!(
        open,
        [
            (euro, Currency::Eur, dec!(100.00)),
            (lira, Currency::Try, dec!(250.00)),
        ]
    );

    // Değişiklik geçmişi: iki para düzeltmesi, bir belge düzeltmesi.
    let history: Vec<(String,)> = sqlx::query_as(
        "SELECT summary FROM audit_log WHERE entity_type = 'opening_item' ORDER BY occurred_at, id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(history.len(), 3);
    assert_eq!(
        history[0].0,
        "Açılış kalemi düzeltildi: TD-1019 · Lab Tedarik · 510,40 TRY → 510,40 EUR"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_removed_opening_item_leaves_the_ledger_and_the_statement(db: PgPool) {
    use dirhem_api_types::OpeningItemEdit;

    let world = world(&db).await;
    let [wrong, lira, euro] = supplier_openings(&world).await;

    // Yalnız ayarları değiştirebilen düzeltir ve siler; kalemi herkes görür.
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert_eq!(
        employee
            .get(&format!("/api/v1/opening/items/{wrong}"))
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        employee
            .delete(&format!("/api/v1/opening/items/{wrong}"))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let edit = OpeningItemEdit {
        doc_no: None,
        doc_date: day(19),
        due_date: day(18),
        currency: Currency::Try,
        amount: dec!(0),
    };
    assert_eq!(
        employee
            .put(&format!("/api/v1/opening/items/{wrong}"), &edit)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // Girdi denetimi: tutar ve vade.
    let reply = world
        .admin
        .put(&format!("/api/v1/opening/items/{wrong}"), &edit)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<_> = reply
        .problem()
        .errors
        .iter()
        .map(|f| f.field.clone())
        .collect();
    assert_eq!(fields, ["amount", "due_date"]);

    // Borç geçişten önce ödenmiş: kalem silinir.
    let reply = world
        .admin
        .delete(&format!("/api/v1/opening/items/{wrong}"))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::NO_CONTENT,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    assert_eq!(
        lines(&db, wrong).await,
        [
            ("320".to_owned(), dec!(510.40), dec!(0)),
            ("500".to_owned(), dec!(0), dec!(510.40)),
        ]
    );
    assert_eq!(account_balance(&db, "320").await, dec!(-5300.00));
    assert_eq!(
        world
            .admin
            .get(&format!("/api/v1/opening/items/{wrong}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert_eq!(
        world
            .admin
            .delete(&format!("/api/v1/opening/items/{wrong}"))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let credit = |head: &str, amount| ("opening_item".to_owned(), head.to_owned(), dec!(0), amount);
    assert_eq!(
        supplier_statements(&world).await,
        [
            (
                Currency::Eur,
                vec![credit("Açılış kalemi TD-1005", dec!(100.00))]
            ),
            (
                Currency::Try,
                vec![credit("Açılış kalemi TD-1021", dec!(300.00))]
            ),
        ]
    );
    let open: Vec<_> = open_items(&world.admin, "direction=payable")
        .await
        .iter()
        .map(|item| item.document_id)
        .collect();
    assert_eq!(open, [euro, lira]);

    // Kalan TL kalemi de EUR'ya düzeltilince TL bölümü ekstreden kalkar.
    let reply = world
        .admin
        .put(
            &format!("/api/v1/opening/items/{lira}"),
            &OpeningItemEdit {
                doc_no: Some("TD-1021".to_owned()),
                doc_date: day(21),
                due_date: day(21),
                currency: Currency::Eur,
                amount: dec!(6),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(
        supplier_statements(&world).await,
        [(
            Currency::Eur,
            vec![
                credit("Açılış kalemi TD-1005", dec!(100.00)),
                credit("Açılış kalemi TD-1021", dec!(6.00)),
            ]
        )]
    );
    let summary: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", world.supplier))
        .await
        .json();
    assert_eq!(summary.accounts.len(), 1);
    assert_eq!(summary.accounts[0].balance, dec!(-106.00));

    // Dönem kilitliyse açılış günü tarihli düzeltme fişi yazılamaz.
    sqlx::query(
        "INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('F', '2026-11-24')",
    )
    .execute(&db)
    .await
    .unwrap();
    let reply = world
        .admin
        .delete(&format!("/api/v1/opening/items/{lira}"))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(open_items(&world.admin, "direction=payable").await.len(), 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_party_summary_totals_the_account_and_lists_the_latest_moves(db: PgPool) {
    let world = world(&db).await;
    let invoice = invoice(&world, 1).await;
    let mut transfer_in = transfer(&world, PaymentDirection::In, day(25), dec!(500));
    transfer_in.allocations = vec![allocate(invoice, dec!(500))];
    let (transfer_id, _) = save_and_post(&world.admin, &transfer_in).await;
    let mut cheque_in = transfer(&world, PaymentDirection::In, day(26), dec!(200));
    cheque_in.method = PaymentMethod::Cheque;
    cheque_in.money_account_id = None;
    cheque_in.cheque = Some(ChequeInput {
        cheque_no: "777".to_owned(),
        bank_name: "İş Bankası".to_owned(),
        drawer: None,
        due_date: day(30),
    });
    cheque_in.allocations = vec![allocate(invoice, dec!(200))];
    let (cheque_id, reply) = save_and_post(&world.admin, &cheque_in).await;
    assert_eq!(reply.status, StatusCode::OK);

    let summary: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", world.customer))
        .await
        .json();
    assert_eq!(summary.accounts.len(), 1);
    let eur = &summary.accounts[0];
    assert_eq!(eur.currency, Currency::Eur);
    assert_eq!(
        (eur.debit, eur.credit, eur.balance),
        (dec!(1050.00), dec!(700.00), dec!(350.00))
    );
    assert_eq!(eur.receivable_open, dec!(350.00));
    // Vade 30 gün (24.12): bugüne göre geçmiş ya da değil.
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    let overdue = if day(24) + time::Duration::days(30) < today {
        dec!(350.00)
    } else {
        Decimal::ZERO
    };
    assert_eq!(eur.receivable_overdue, overdue);
    assert_eq!((eur.payable_open, eur.payable_overdue), (dec!(0), dec!(0)));
    // EUR bakiyesinin EUR karşılığı için kur gerekmez.
    assert_eq!(summary.total_eur, Some(dec!(350.00)));
    // Yeniden eskiye; ekstreyle aynı satırlar.
    let recent: Vec<_> = summary
        .recent
        .iter()
        .map(|m| (m.source_id, m.date, m.debit, m.credit))
        .collect();
    assert_eq!(
        recent,
        [
            (cheque_id, day(26), dec!(0), dec!(200.00)),
            (transfer_id, day(25), dec!(0), dec!(500.00)),
            (invoice, day(24), dec!(1050.00), dec!(0)),
        ]
    );
    let last = summary.last_collection.unwrap();
    assert_eq!(
        (last.id, last.method, last.amount),
        (cheque_id, PaymentMethod::Cheque, dec!(200.00))
    );
    assert!(summary.last_disbursement.is_none());
    assert_eq!(summary.portfolio_cheques.len(), 1);
    assert_eq!(
        (
            summary.portfolio_cheques[0].count,
            summary.portfolio_cheques[0].amount
        ),
        (1, dec!(200.00))
    );

    // Tedarikçi: alış faturası borcumuzdur (eksi bakiye, açık borç).
    purchase(&world, "AL-1").await;
    let supplier: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", world.supplier))
        .await
        .json();
    assert_eq!(supplier.accounts.len(), 1);
    let account = &supplier.accounts[0];
    assert!(account.credit > Decimal::ZERO);
    assert_eq!(account.balance, -account.credit);
    assert_eq!(account.payable_open, account.credit);
    assert_eq!(account.receivable_open, Decimal::ZERO);
    assert_eq!(supplier.recent.len(), 1);
    assert!(supplier.last_collection.is_none() && supplier.portfolio_cheques.is_empty());

    // Hareketsiz cari: boş özet; olmayan cari: 404.
    let user = user_id(&db).await;
    let idle = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Boş', true, $2)",
    )
    .bind(idle)
    .bind(user)
    .execute(&db)
    .await
    .unwrap();
    let empty: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{idle}/summary"))
        .await
        .json();
    assert!(empty.accounts.is_empty() && empty.recent.is_empty() && empty.total_eur.is_none());
    let missing = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", Uuid::now_v7()))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_statement_shows_every_currency_and_the_summary_lists_the_advance(db: PgPool) {
    let world = world(&db).await;
    invoice(&world, 1).await;
    // Müşteri TL öder ama faturaya eşlenmez: TL hesabında avans kalır.
    let mut lira = transfer(&world, PaymentDirection::In, day(25), dec!(1000));
    lira.currency = Currency::Try;
    lira.money_account_id = Some(world.bank_try);
    let (payment, _) = save_and_post(&world.admin, &lira).await;

    // Para birimi verilmezse carinin bütün para birimleri; varsayılanı (EUR) önce.
    let all: Vec<Statement> = world
        .admin
        .get(&format!("/api/v1/parties/{}/statements", world.customer))
        .await
        .json();
    let closings: Vec<_> = all
        .iter()
        .map(|s| (s.currency, s.closing_balance))
        .collect();
    assert_eq!(
        closings,
        [(Currency::Eur, dec!(1050.00)), (Currency::Try, dec!(-1000))]
    );
    let lira_only: Vec<Statement> = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/statements?currency=TRY",
            world.customer
        ))
        .await
        .json();
    assert_eq!(lira_only.len(), 1);
    assert_eq!(lira_only[0].currency, Currency::Try);
    let pdf = world
        .admin
        .get(&format!("/api/v1/parties/{}/statement.pdf", world.customer))
        .await;
    assert_eq!(pdf.status, StatusCode::OK);
    assert!(pdf.body.starts_with(b"%PDF"));

    // Cari özeti eşlenmemiş avansı ve kaydını gösterir.
    let summary: PartySummary = world
        .admin
        .get(&format!("/api/v1/parties/{}/summary", world.customer))
        .await
        .json();
    let advances: Vec<_> = summary
        .advances
        .iter()
        .map(|a| (a.payment_id, a.direction, a.currency, a.unapplied))
        .collect();
    assert_eq!(
        advances,
        [(payment, PaymentDirection::In, Currency::Try, dec!(1000))]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_open_statement_lists_open_invoices_with_waiting_days_and_status(db: PgPool) {
    use dirhem_api_types::{
        DocumentKind, OpenStatement, OpeningDirection, OpeningItemInput, OpeningItemsInput,
    };
    use dirhem_domain::aging::{AgingStatus, overdue_days, waiting_days};

    let world = world(&db).await;
    // Geçişten kalan eski fatura (15.10), 24.11 faturası ve kısmi tahsilatı, eşlenmemiş TL
    // tahsilatı.
    let old_date = Date::from_calendar_date(2026, Month::October, 15).unwrap();
    let reply = world
        .admin
        .post(
            "/api/v1/opening/items",
            &OpeningItemsInput {
                id: Uuid::now_v7(),
                as_of: day(24),
                items: vec![OpeningItemInput {
                    id: Uuid::now_v7(),
                    party_id: world.customer,
                    direction: OpeningDirection::Receivable,
                    doc_no: Some("155".to_owned()),
                    doc_date: old_date,
                    due_date: day(14),
                    currency: Currency::Eur,
                    amount: dec!(1774.50),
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
    let invoice = invoice(&world, 1).await;
    let mut partial = transfer(&world, PaymentDirection::In, day(25), dec!(500));
    partial.allocations = vec![allocate(invoice, dec!(500))];
    save_and_post(&world.admin, &partial).await;
    let mut lira = transfer(&world, PaymentDirection::In, day(25), dec!(1000));
    lira.currency = Currency::Try;
    lira.money_account_id = Some(world.bank_try);
    save_and_post(&world.admin, &lira).await;

    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    let statement: OpenStatement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/open-statement",
            world.customer
        ))
        .await
        .json();
    assert_eq!(statement.as_of, today);
    assert_eq!(statement.party_name, "X Tüp Bebek");
    // EUR açık faturaları (eskisi önce), sonra yalnız eşlenmemiş tahsilatı olan TL bölümü.
    let heads: Vec<_> = statement
        .sections
        .iter()
        .map(|s| (s.direction, s.currency, s.total_open, s.unapplied, s.net))
        .collect();
    assert_eq!(
        heads,
        [
            (
                PaymentDirection::In,
                Currency::Eur,
                dec!(2324.50),
                dec!(0),
                dec!(2324.50)
            ),
            (
                PaymentDirection::In,
                Currency::Try,
                dec!(0),
                dec!(1000),
                dec!(-1000)
            ),
        ]
    );
    let items: Vec<_> = statement.sections[0]
        .items
        .iter()
        .map(|i| {
            (
                i.document_kind,
                i.document_no.as_str(),
                i.gross_amount,
                i.open_amount,
                i.waiting_days,
                i.overdue_days,
                i.status,
            )
        })
        .collect();
    let old_waiting = waiting_days(old_date, today);
    let new_waiting = waiting_days(day(24), today);
    assert_eq!(
        items,
        [
            (
                DocumentKind::Opening,
                "155",
                dec!(1774.50),
                dec!(1774.50),
                old_waiting,
                overdue_days(day(14), today),
                AgingStatus::from_waiting_days(old_waiting),
            ),
            (
                DocumentKind::SalesInvoice,
                statement.sections[0].items[1].document_no.as_str(),
                dec!(1050.00),
                dec!(550.00),
                new_waiting,
                overdue_days(day(24) + time::Duration::days(30), today),
                AgingStatus::from_waiting_days(new_waiting),
            ),
        ]
    );
    assert!(
        old_waiting >= 44 && AgingStatus::from_waiting_days(old_waiting) != AgingStatus::Waiting
    );

    // Para birimi verilince yalnız o bölüm; PDF basılır; olmayan cari 404.
    let lira_only: OpenStatement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/open-statement?currency=TRY",
            world.customer
        ))
        .await
        .json();
    assert_eq!(lira_only.sections.len(), 1);
    assert_eq!(lira_only.sections[0].currency, Currency::Try);
    let pdf = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/open-statement.pdf",
            world.customer
        ))
        .await;
    assert_eq!(pdf.status, StatusCode::OK);
    assert!(pdf.body.starts_with(b"%PDF"));
    let missing = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/open-statement",
            Uuid::now_v7()
        ))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);

    // Tedarikçide alış faturası bizim borcumuzdur; hareketsiz carinin bildirisi boştur.
    purchase(&world, "AL-1").await;
    let supplier: OpenStatement = world
        .admin
        .get(&format!(
            "/api/v1/parties/{}/open-statement",
            world.supplier
        ))
        .await
        .json();
    assert_eq!(supplier.sections.len(), 1);
    assert_eq!(supplier.sections[0].direction, PaymentDirection::Out);
    assert_eq!(supplier.sections[0].items[0].document_no, "AL-1");
    assert_eq!(supplier.sections[0].net, dec!(630.00));
    let user = user_id(&db).await;
    let idle = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Boş', true, $2)",
    )
    .bind(idle)
    .bind(user)
    .execute(&db)
    .await
    .unwrap();
    let empty: OpenStatement = world
        .admin
        .get(&format!("/api/v1/parties/{idle}/open-statement"))
        .await
        .json();
    assert!(empty.sections.is_empty());
    let empty_pdf = world
        .admin
        .get(&format!("/api/v1/parties/{idle}/open-statement.pdf"))
        .await;
    assert!(empty_pdf.body.starts_with(b"%PDF"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_top_search_finds_payments_and_cheques(db: PgPool) {
    let world = world(&db).await;
    let mut input = transfer(&world, PaymentDirection::In, day(24), dec!(300));
    input.method = PaymentMethod::Cheque;
    input.money_account_id = None;
    input.cheque = Some(ChequeInput {
        cheque_no: "CHK-4411".to_owned(),
        bank_name: "Ziraat".to_owned(),
        drawer: None,
        due_date: day(30),
    });
    let (id, reply) = save_and_post(&world.admin, &input).await;
    let number = reply.json::<Payment>().payment_no.unwrap();

    let found: dirhem_api_types::SearchResults = world
        .admin
        .get(&format!("/api/v1/search?q={number}"))
        .await
        .json();
    assert_eq!(found.payments.len(), 1);
    assert_eq!(found.payments[0].id, id);
    assert!(found.payments[0].detail.starts_with("Tahsilat · "));
    // Çek, çeki getiren tahsilatı açar.
    let found: dirhem_api_types::SearchResults =
        world.admin.get("/api/v1/search?q=chk-44").await.json();
    assert_eq!(found.cheques.len(), 1);
    assert_eq!(found.cheques[0].id, id);
    assert_eq!(
        found.cheques[0].label,
        "Çek CHK-4411 · Ziraat · X Tüp Bebek"
    );
}
