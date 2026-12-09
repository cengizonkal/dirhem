//! Satış faturası testleri: taslak, kesinleştirme, stok, yevmiye, iptal (Faz 2 3.1, 3.3).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelSalesInvoice, DocumentStatus, LotPick, PendingApproval, PendingReason, PostPreview,
    PostSalesInvoice, ProblemCode, SalesInvoice, SalesInvoiceInput, SalesLineInput, Settings,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

/// Test verisi: müşteri, ürünler, kur ve partiler.
struct World {
    customer: Uuid,
    dish: Uuid,
    pipette: Uuid,
    service: Uuid,
    admin: Client,
}

async fn user_id(db: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users ORDER BY created_at LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn product(db: &PgPool, code: &str, name: &str, kind: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, $2, $3, $4, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $5, $6)",
    )
    .bind(id)
    .bind(code)
    .bind(name)
    .bind(kind)
    .bind(kind == "goods")
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

/// EUR maliyetli parti açar: birim maliyet 60 EUR = 2.940 TL (açılış kuru 49).
async fn lot(
    db: &PgPool,
    product: Uuid,
    expiry: Option<Date>,
    received: Date,
    quantity: i32,
) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, $3, 'opening', $1, $4, 'EUR', 60, 2940, 60)",
    )
    .bind(id)
    .bind(product)
    .bind(expiry)
    .bind(received)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur,
                                      source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', $3, 2940, 60, 'opening', $2, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(quantity)
    .bind(received)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn balance(db: &PgPool, lot: Uuid) -> i32 {
    sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
        .bind(lot)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user = user_id(db).await;
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, payment_term_days, created_by)
         VALUES ($1, 'X Tüp Bebek', true, 60, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    // Fatura günü kuru 50 (PLAN.md 4.2).
    for (currency, rate) in [("EUR", dec!(50)), ("USD", dec!(42))] {
        sqlx::query(
            "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
             VALUES ('2026-11-24', $1, 'buying', $2, 'tcmb')",
        )
        .bind(currency)
        .bind(rate)
        .execute(db)
        .await
        .unwrap();
    }
    World {
        customer,
        dish: product(db, "DSH-100", "100 MM DISH", "goods").await,
        pipette: product(db, "PIP-1", "ICSI PIPET", "goods").await,
        service: product(db, "SRV-1", "Montaj", "service").await,
        admin,
    }
}

fn line(product: Uuid, quantity: u32, price: Decimal) -> SalesLineInput {
    SalesLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        description: "Kalem".to_owned(),
        quantity,
        unit_price: price,
        discount_percent: Decimal::ZERO,
        vat_percent: dec!(5),
        lots: Vec::new(),
    }
}

fn draft(world: &World, lines: Vec<SalesLineInput>) -> SalesInvoiceInput {
    SalesInvoiceInput {
        customer_id: world.customer,
        invoice_date: day(24),
        due_date: None,
        currency: Currency::Eur,
        notes: None,
        lines,
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/sales-invoices/{id}")
}

async fn post(client: &Client, id: Uuid, form_no: u32) -> common::Reply {
    client
        .post(
            &format!("{}/post", url(id)),
            &PostSalesInvoice {
                form_no,
                pending: Vec::new(),
            },
        )
        .await
}

/// Fişin satırları: hesap kodu, borç, alacak.
async fn entry_lines(db: &PgPool, invoice: Uuid) -> Vec<(String, Decimal, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try
           FROM journal_entries e
           JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 AND e.reverses_id IS NULL
          ORDER BY l.line_no",
    )
    .bind(invoice)
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_eur_invoice_posts_the_plan_entry(db: PgPool) {
    let world = world(&db).await;
    let lot = lot(
        &db,
        world.dish,
        Some(day(30).replace_year(2028).unwrap()),
        day(1),
        20,
    )
    .await;
    let id = Uuid::now_v7();
    // 10 × 100 EUR + %5 KDV = 1.050 EUR; partinin maliyeti 10 × 60 EUR = 29.400 TL.
    let reply = world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 10, dec!(100))]),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let saved: SalesInvoice = reply.json();
    assert_eq!(saved.status, DocumentStatus::Draft);
    assert_eq!(saved.gross_amount, dec!(1050.00));
    // Vade müşterinin 60 günü.
    assert_eq!(saved.due_date, day(24) + time::Duration::days(60));

    let preview: PostPreview = world
        .admin
        .get(&format!("{}/preview", url(id)))
        .await
        .json();
    assert_eq!(preview.rate.unwrap().rate, dec!(50));
    assert_eq!(preview.next_invoice_no, "KM-2026-00001");
    assert_eq!(preview.suggested_form_no, 1);
    assert!(preview.shortages.is_empty());

    let reply = post(&world.admin, id, 1234).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted: SalesInvoice = reply.json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(posted.invoice_no.as_deref(), Some("KM-2026-00001"));
    assert_eq!(posted.form_no, Some(1234));
    assert_eq!(posted.gross_try, Some(dec!(52500.00)));
    assert_eq!(posted.gross_eur, Some(dec!(1050.00)));
    assert_eq!(posted.lines[0].issued.len(), 1);

    assert_eq!(
        entry_lines(&db, id).await,
        // PLAN.md 4.2'deki tablo, aynı sırayla.
        [
            ("120".to_owned(), dec!(52500), dec!(0)),
            ("600".to_owned(), dec!(0), dec!(50000)),
            ("391".to_owned(), dec!(0), dec!(2500)),
            ("621".to_owned(), dec!(29400), dec!(0)),
            ("153".to_owned(), dec!(0), dec!(29400)),
        ]
    );
    assert_eq!(balance(&db, lot).await, 10);

    // Aynı istek tekrar gelirse ikinci fatura ya da ikinci fiş olmaz.
    let again = post(&world.admin, id, 1234).await;
    assert_eq!(again.status, StatusCode::OK);
    let entries: i64 = sqlx::query_scalar("SELECT count(*) FROM journal_entries")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(entries, 1);

    // Kesinleşmiş fatura ne API'den ne veritabanından değişir.
    let reply = world
        .admin
        .put(&url(id), &draft(&world, vec![line(world.dish, 1, dec!(1))]))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let direct = sqlx::query("UPDATE sales_invoices SET notes = 'x' WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await;
    assert!(direct.is_err());
    assert_eq!(
        world.admin.delete(&url(id)).await.status,
        StatusCode::CONFLICT
    );

    // Basılır.
    let pdf = world.admin.get(&format!("{}/pdf", url(id))).await;
    assert_eq!(pdf.status, StatusCode::OK);
    assert!(pdf.body.starts_with(b"%PDF"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn fefo_splits_a_line_and_skips_expired_lots(db: PgPool) {
    let world = world(&db).await;
    let expired = lot(&db, world.dish, Some(day(20)), day(1), 50).await;
    let late = lot(
        &db,
        world.dish,
        Some(day(30).replace_year(2027).unwrap()),
        day(2),
        10,
    )
    .await;
    let early = lot(
        &db,
        world.dish,
        Some(day(30).replace_month(Month::December).unwrap()),
        day(3),
        6,
    )
    .await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 8, dec!(10))]),
        )
        .await;
    let posted: SalesInvoice = post(&world.admin, id, 1).await.json();
    let issued: Vec<_> = posted.lines[0]
        .issued
        .iter()
        .map(|i| (i.lot_id, i.quantity))
        .collect();
    assert_eq!(issued, [(early, 6), (late, 2)]);
    assert_eq!(balance(&db, expired).await, 50);
    assert_eq!(balance(&db, early).await, 0);
    assert_eq!(balance(&db, late).await, 8);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_short_stock_writes_nothing_unless_a_manager_approves(db: PgPool) {
    let world = world(&db).await;
    let lot = lot(&db, world.dish, None, day(1), 3).await;
    let id = Uuid::now_v7();
    let first = line(world.dish, 5, dec!(10));
    let line_id = first.id;
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![first, line(world.service, 1, dec!(50))]),
        )
        .await;
    let preview: PostPreview = world
        .admin
        .get(&format!("{}/preview", url(id)))
        .await
        .json();
    assert_eq!(preview.shortages.len(), 1);
    assert_eq!(
        (
            preview.shortages[0].requested,
            preview.shortages[0].available
        ),
        (5, 3)
    );

    let reply = post(&world.admin, id, 7).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let message = reply.problem().title;
    assert!(
        message.contains("100 MM DISH · DSH-100: 5 istendi, 3 var"),
        "{message}"
    );
    // Tek transaction: hiçbir şey yazılmadı.
    let (movements, entries, numbers): (i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM stock_movements WHERE movement_type = 'sale'),
                (SELECT count(*) FROM journal_entries),
                (SELECT count(*) FROM document_series WHERE doc_type = 'sales_invoice')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((movements, entries, numbers), (0, 0, 0));
    assert_eq!(balance(&db, lot).await, 3);

    // Çalışan onay veremez.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let approval = PostSalesInvoice {
        form_no: 7,
        pending: vec![PendingApproval {
            line_id,
            reason: PendingReason::LoanExpected,
        }],
    };
    let reply = employee.post(&format!("{}/post", url(id)), &approval).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    // Yönetici onaylar: 3 adet partiden, 2 adet stoğu bekleyen satış.
    let reply = world
        .admin
        .post(&format!("{}/post", url(id)), &approval)
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let posted: SalesInvoice = reply.json();
    assert_eq!(posted.lines[0].pending_quantity, 2);
    assert_eq!(balance(&db, lot).await, 0);
    let open: i64 =
        sqlx::query_scalar("SELECT open_quantity FROM pending_sales WHERE line_id = $1")
            .bind(line_id)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(open, 2);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_chosen_lot_is_used_and_checked(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.pipette,
        Some(day(30).replace_month(Month::December).unwrap()),
        day(1),
        5,
    )
    .await;
    let chosen = lot(
        &db,
        world.pipette,
        Some(day(30).replace_year(2027).unwrap()),
        day(2),
        5,
    )
    .await;
    let expired = lot(&db, world.pipette, Some(day(20)), day(3), 5).await;

    let mut picked = line(world.pipette, 4, dec!(10));
    picked.lots = vec![LotPick {
        lot_id: chosen,
        quantity: 4,
    }];
    let id = Uuid::now_v7();
    world
        .admin
        .put(&url(id), &draft(&world, vec![picked.clone()]))
        .await;
    let posted: SalesInvoice = post(&world.admin, id, 1).await.json();
    assert_eq!(posted.lines[0].issued[0].lot_id, chosen);

    // Seçilen partinin SKT'si geçmişse satılmaz.
    picked.id = Uuid::now_v7();
    picked.lots = vec![LotPick {
        lot_id: expired,
        quantity: 4,
    }];
    let other = Uuid::now_v7();
    world
        .admin
        .put(&url(other), &draft(&world, vec![picked.clone()]))
        .await;
    let reply = post(&world.admin, other, 2).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("SKT"));

    // Seçim satır miktarını karşılamalı.
    picked.lots[0].quantity = 3;
    let reply = world
        .admin
        .put(&url(other), &draft(&world, vec![picked]))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
}

#[sqlx::test(migrations = "../../migrations")]
async fn numbers_follow_each_other_and_a_form_number_is_used_once(db: PgPool) {
    let world = world(&db).await;
    lot(&db, world.dish, None, day(1), 100).await;
    let mut numbers = Vec::new();
    for form_no in [10, 11] {
        let id = Uuid::now_v7();
        world
            .admin
            .put(
                &url(id),
                &draft(&world, vec![line(world.dish, 1, dec!(10))]),
            )
            .await;
        let posted: SalesInvoice = post(&world.admin, id, form_no).await.json();
        numbers.push(posted.invoice_no.unwrap());
    }
    assert_eq!(numbers, ["KM-2026-00001", "KM-2026-00002"]);
    // Genel arama faturayı program ve matbu numarasıyla bulur.
    for query in ["KM-2026-00002", "00002", "11"] {
        let found: dirhem_api_types::SearchResults = world
            .admin
            .get(&format!("/api/v1/search?q={query}"))
            .await
            .json();
        assert_eq!(found.invoices.len(), 1, "{query}");
        assert_eq!(
            found.invoices[0].label,
            "KM-2026-00002 · matbu no 11 · X Tüp Bebek"
        );
    }

    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 1, dec!(10))]),
        )
        .await;
    let reply = post(&world.admin, id, 11).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "form_no");
    // Reddedilen kesinleştirme numara harcamaz: sıradaki yine 00003.
    let preview: PostPreview = world
        .admin
        .get(&format!("{}/preview", url(id)))
        .await
        .json();
    assert_eq!(preview.next_invoice_no, "KM-2026-00003");
    assert_eq!(preview.suggested_form_no, 12);
}

#[sqlx::test(migrations = "../../migrations")]
async fn cancelling_returns_stock_and_reverses_the_entry(db: PgPool) {
    let world = world(&db).await;
    let lot = lot(&db, world.dish, None, day(1), 10).await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 4, dec!(100))]),
        )
        .await;
    post(&world.admin, id, 1).await;
    assert_eq!(balance(&db, lot).await, 6);

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let reply = employee
        .post(
            &format!("{}/cancel", url(id)),
            &CancelSalesInvoice {
                reason: "yanlış adet".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(id)),
            &CancelSalesInvoice {
                reason: "  ".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.problem().code, ProblemCode::Validation);

    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(id)),
            &CancelSalesInvoice {
                reason: "yanlış adet".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let cancelled: SalesInvoice = reply.json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert_eq!(cancelled.cancel_reason.as_deref(), Some("yanlış adet"));
    assert_eq!(balance(&db, lot).await, 10);
    // Her hesap ve cari sıfırlanır.
    let open: Vec<(String, Decimal)> = sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          GROUP BY a.code HAVING sum(l.debit_try - l.credit_try) <> 0",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(open.is_empty(), "{open:?}");

    // Düzelterek yeniden kes: kopyası taslak olarak açılır.
    let new_id = Uuid::now_v7();
    let reply = world
        .admin
        .post(
            &format!("{}/reissue", url(id)),
            &serde_json::json!({ "id": new_id }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let copy: SalesInvoice = reply.json();
    assert_eq!(copy.status, DocumentStatus::Draft);
    assert_eq!(copy.replaces_id, Some(id));
    assert_eq!(copy.lines[0].input.quantity, 4);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_locked_period_takes_no_invoice_and_no_cancel(db: PgPool) {
    let world = world(&db).await;
    lot(&db, world.dish, None, day(1), 10).await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 1, dec!(10))]),
        )
        .await;
    post(&world.admin, id, 1).await;
    let other = Uuid::now_v7();
    world
        .admin
        .put(
            &url(other),
            &draft(&world, vec![line(world.dish, 1, dec!(10))]),
        )
        .await;

    sqlx::query(
        "INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('Firma', '2026-11-30')",
    )
    .execute(&db)
    .await
    .unwrap();
    let reply = post(&world.admin, other, 2).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(id)),
            &CancelSalesInvoice {
                reason: "deneme".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn drafts_are_checked_listed_and_deleted(db: PgPool) {
    let world = world(&db).await;
    // Kalem sınırı ayardan (varsayılan 15).
    let lines: Vec<_> = (0..16).map(|_| line(world.dish, 1, dec!(1))).collect();
    let reply = world
        .admin
        .put(&url(Uuid::now_v7()), &draft(&world, lines))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "lines");

    let mut bad = line(world.dish, 1, dec!(1.23456));
    bad.discount_percent = dec!(101);
    let reply = world
        .admin
        .put(&url(Uuid::now_v7()), &draft(&world, vec![bad]))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

    let id = Uuid::now_v7();
    let mut input = draft(&world, vec![line(world.dish, 2, dec!(10))]);
    input.currency = Currency::Usd;
    world.admin.put(&url(id), &input).await;
    input.lines.push(line(world.pipette, 1, dec!(5)));
    let saved: SalesInvoice = world.admin.put(&url(id), &input).await.json();
    assert_eq!(saved.lines.len(), 2);
    assert_eq!(saved.gross_amount, dec!(26.25));

    let list: Vec<dirhem_api_types::SalesInvoiceSummary> = world
        .admin
        .get("/api/v1/sales-invoices?status=draft")
        .await
        .json();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].line_count, 2);
    let found: Vec<dirhem_api_types::SalesInvoiceSummary> = world
        .admin
        .get("/api/v1/sales-invoices?q=t%C3%BCp")
        .await
        .json();
    assert_eq!(found.len(), 1);

    assert_eq!(
        world.admin.delete(&url(id)).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        world.admin.get(&url(id)).await.status,
        StatusCode::NOT_FOUND
    );
    let traces: Vec<String> = sqlx::query_scalar(
        "SELECT summary FROM audit_log WHERE entity_type = 'sales_invoice' ORDER BY id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(traces.len(), 3, "{traces:?}");
    assert!(traces[2].starts_with("Taslak fatura silindi"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_price_suggestion_prefers_agreed_then_last_invoice_then_list(db: PgPool) {
    use dirhem_api_types::{
        CustomerPrice, CustomerPriceInput, PriceHistoryRow, PriceSource, PriceSuggestion,
    };

    let world = world(&db).await;
    lot(&db, world.dish, None, day(1), 100).await;
    sqlx::query("UPDATE products SET list_price = 45 WHERE id = $1")
        .bind(world.dish)
        .execute(&db)
        .await
        .unwrap();
    let suggest = |currency: &str| {
        format!(
            "/api/v1/prices/suggest?customer_id={}&product_id={}&currency={currency}",
            world.customer, world.dish
        )
    };
    let first: Option<PriceSuggestion> = world.admin.get(&suggest("EUR")).await.json();
    let first = first.unwrap();
    assert_eq!(
        (first.unit_price, first.source),
        (dec!(45), PriceSource::ListPrice)
    );
    // Liste fiyatı EUR; TL faturaya öneri yok.
    let none: Option<PriceSuggestion> = world.admin.get(&suggest("TRY")).await.json();
    assert!(none.is_none());

    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 2, dec!(42.5))]),
        )
        .await;
    post(&world.admin, id, 1).await;
    let last: PriceSuggestion = world
        .admin
        .get(&suggest("EUR"))
        .await
        .json::<Option<_>>()
        .unwrap();
    assert_eq!(
        (last.unit_price, last.source),
        (dec!(42.5), PriceSource::LastInvoice)
    );
    assert_eq!(last.invoice_no.as_deref(), Some("KM-2026-00001"));

    let agreed_url = format!("/api/v1/customer-prices/{}/{}", world.customer, world.dish);
    let reply = world
        .admin
        .put(
            &agreed_url,
            &CustomerPriceInput {
                currency: Currency::Eur,
                unit_price: dec!(40),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    let agreed: PriceSuggestion = world
        .admin
        .get(&suggest("EUR"))
        .await
        .json::<Option<_>>()
        .unwrap();
    assert_eq!(
        (agreed.unit_price, agreed.source),
        (dec!(40), PriceSource::Agreed)
    );

    let list: Vec<CustomerPrice> = world
        .admin
        .get(&format!(
            "/api/v1/customer-prices?customer_id={}",
            world.customer
        ))
        .await
        .json();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].last_invoice_price, Some(dec!(42.5)));
    let history: Vec<PriceHistoryRow> = world
        .admin
        .get(&format!(
            "/api/v1/prices/history?customer_id={}&product_id={}",
            world.customer, world.dish
        ))
        .await
        .json();
    assert_eq!(history.len(), 1);
    assert_eq!(history[0].quantity, 2);

    assert_eq!(
        world.admin.delete(&agreed_url).await.status,
        StatusCode::NO_CONTENT
    );
    let back: PriceSuggestion = world
        .admin
        .get(&suggest("EUR"))
        .await
        .json::<Option<_>>()
        .unwrap();
    assert_eq!(back.source, PriceSource::LastInvoice);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_price_history_lists_archived_invoices_like_the_suggestion(db: PgPool) {
    use dirhem_api_types::{PriceHistoryRow, PriceSource, PriceSuggestion};
    let world = world(&db).await;
    lot(&db, world.dish, None, day(1), 100).await;
    // Eski programdan aktarılan iki fatura: biri geçerli, biri iptal (sayılmaz). Fiyatsız
    // kalem de sayılmaz.
    for (no, date, cancelled, price) in [
        ("KM-2026-00143", day(10), false, Some(dec!(38.5))),
        ("KM-2026-00150", day(12), true, Some(dec!(30))),
        ("KM-2026-00151", day(13), false, None),
    ] {
        let invoice = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO legacy_invoices (id, legacy_no, customer_id, customer_name, invoice_date,
                                          currency, gross_amount, is_cancelled)
             VALUES ($1, $2, $3, 'X Tüp Bebek', $4, 'EUR', 100, $5)",
        )
        .bind(invoice)
        .bind(no)
        .bind(world.customer)
        .bind(date)
        .bind(cancelled)
        .execute(&db)
        .await
        .unwrap();
        sqlx::query(
            "INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name, quantity,
                                               unit_price, vat_percent)
             VALUES ($1, $2, $3, '100 MM DISH', 4, $4, 5)",
        )
        .bind(Uuid::now_v7())
        .bind(invoice)
        .bind(world.dish)
        .bind(price)
        .execute(&db)
        .await
        .unwrap();
    }
    let suggest = format!(
        "/api/v1/prices/suggest?customer_id={}&product_id={}&currency=EUR",
        world.customer, world.dish
    );
    let history_url = format!(
        "/api/v1/prices/history?customer_id={}&product_id={}",
        world.customer, world.dish
    );
    // Dirhem'de fatura yokken öneri eski faturadan gelir; geçmiş de onu gösterir.
    let suggestion: PriceSuggestion = world.admin.get(&suggest).await.json::<Option<_>>().unwrap();
    assert_eq!(
        (suggestion.unit_price, suggestion.source),
        (dec!(38.5), PriceSource::LastInvoice)
    );
    let history: Vec<PriceHistoryRow> = world.admin.get(&history_url).await.json();
    let rows: Vec<_> = history
        .iter()
        .map(|r| (r.invoice_no.as_str(), r.unit_price, r.quantity, r.legacy))
        .collect();
    assert_eq!(rows, [("KM-2026-00143", dec!(38.5), 4, true)]);

    // Dirhem'de kesilen fatura önce gelir.
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 2, dec!(41))]),
        )
        .await;
    post(&world.admin, id, 1).await;
    let history: Vec<PriceHistoryRow> = world.admin.get(&history_url).await.json();
    let rows: Vec<_> = history
        .iter()
        .map(|r| (r.invoice_id == id, r.unit_price, r.legacy))
        .collect();
    assert_eq!(rows, [(true, dec!(41), false), (false, dec!(38.5), true)]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_product_stock_counts_sellable_and_expired_lots(db: PgPool) {
    use dirhem_api_types::ProductStock;
    let world = world(&db).await;
    lot(&db, world.dish, Some(day(20)), day(1), 50).await;
    lot(
        &db,
        world.dish,
        Some(day(30).replace_year(2027).unwrap()),
        day(2),
        10,
    )
    .await;
    lot(&db, world.dish, None, day(3), 6).await;
    let stock = |ids: &[Uuid]| {
        let ids = ids
            .iter()
            .map(Uuid::to_string)
            .collect::<Vec<_>>()
            .join(",");
        format!("/api/v1/products/stock?ids={ids}")
    };
    let mut found: Vec<ProductStock> = world
        .admin
        .get(&stock(&[world.dish, world.pipette, world.service]))
        .await
        .json();
    found.sort_by_key(|s| s.product_id != world.dish);
    // Hizmetin stoğu yoktur; partisi olmayan ürün sıfırdır.
    assert_eq!(
        found,
        [
            ProductStock {
                product_id: world.dish,
                available: 16,
                expired: 50,
            },
            ProductStock {
                product_id: world.pipette,
                available: 0,
                expired: 0,
            },
        ]
    );
    // Satılan mal düşer.
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &draft(&world, vec![line(world.dish, 4, dec!(10))]),
        )
        .await;
    post(&world.admin, id, 1).await;
    let after: Vec<ProductStock> = world.admin.get(&stock(&[world.dish])).await.json();
    assert_eq!(after[0].available, 12);

    let reply = world.admin.get("/api/v1/products/stock?ids=abc").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "ids");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_invoice_prefix_comes_from_the_settings_until_the_first_invoice_of_the_year(
    db: PgPool,
) {
    let world = world(&db).await;
    lot(&db, world.dish, None, day(1), 10).await;
    // Bu yılın faturası: önek kilidi bugünün yılına bakar.
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ($1, 'EUR', 'buying', 50, 'tcmb') ON CONFLICT DO NOTHING",
    )
    .bind(today)
    .execute(&db)
    .await
    .unwrap();

    let settings: Settings = world.admin.get("/api/v1/settings").await.json();
    assert_eq!(settings.fields.invoice_prefix, "KM");
    assert!(!settings.invoice_prefix_locked);
    let mut fields = settings.fields;
    fields.legal_name = "Firma".to_owned();
    fields.invoice_prefix = " ab1 ".to_owned();
    let saved: Settings = world.admin.put("/api/v1/settings", &fields).await.json();
    assert_eq!(saved.fields.invoice_prefix, "AB1");

    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &url(id),
            &SalesInvoiceInput {
                invoice_date: today,
                ..draft(&world, vec![line(world.dish, 1, dec!(10))])
            },
        )
        .await;
    let preview: PostPreview = world
        .admin
        .get(&format!("{}/preview", url(id)))
        .await
        .json();
    let year = today.year();
    assert_eq!(preview.next_invoice_no, format!("AB1-{year}-00001"));
    let posted: SalesInvoice = post(&world.admin, id, 1).await.json();
    assert_eq!(posted.invoice_no, Some(format!("AB1-{year}-00001")));

    // Bu yıl fatura kesildi: önek yıl içinde değişmez, öteki ayarlar değişir.
    let locked: Settings = world.admin.get("/api/v1/settings").await.json();
    assert!(locked.invoice_prefix_locked);
    let mut fields = locked.fields;
    fields.invoice_prefix = "CD".to_owned();
    let reply = world.admin.put("/api/v1/settings", &fields).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "invoice_prefix");
    fields.invoice_prefix = "AB1".to_owned();
    fields.invoice_max_lines = 12;
    assert_eq!(
        world.admin.put("/api/v1/settings", &fields).await.status,
        StatusCode::OK
    );
}
