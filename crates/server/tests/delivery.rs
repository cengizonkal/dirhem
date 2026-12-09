//! Hazırlık ve teslimat testleri (Faz 3 3.2): hazırlık listesi, teslim durumu, teslimat listesi,
//! fatura sureti.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelSalesInvoice, Delivery, DeliverySummary, PendingApproval, PendingReason, PickingList,
    PostSalesInvoice, SalesInvoice, SalesInvoiceInput, SalesLineInput, UndoDelivery,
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
    customer: Uuid,
    dish: Uuid,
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
        "INSERT INTO products (id, code, name, brand, kind, tax_rate_id, default_currency,
                               expiry_tracked, created_by)
         VALUES ($1, $2, $3, 'Marka A', $4, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR',
                 $5, $6)",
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

/// Parti açar (lot numaralı); birim maliyet 60 EUR.
async fn lot(db: &PgPool, product: Uuid, expiry: Date, lot_no: &str, quantity: i32) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, lot_no, source_type, source_id,
                           received_on, cost_currency, unit_cost_orig, unit_cost_try,
                           unit_cost_eur)
         VALUES ($1, $2, $3, $4, 'opening', $1, $5, 'EUR', 60, 2940, 60)",
    )
    .bind(id)
    .bind(product)
    .bind(expiry)
    .bind(lot_no)
    .bind(day(1))
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', $3, 2940, 60, 'opening', $2, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(quantity)
    .bind(day(1))
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, address, phone, payment_term_days, created_by)
         VALUES ($1, 'X Tüp Bebek', true, 'Girne', '0392 111 11 11', 60, $2)",
    )
    .bind(customer)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-24', 'EUR', 'buying', 50, 'tcmb'), ('2026-11-24', 'USD', 'buying', 42, 'tcmb')",
    )
    .execute(db)
    .await
    .unwrap();
    World {
        customer,
        dish: product(db, "DSH-100", "100 MM DISH", "goods").await,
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

fn url(id: Uuid) -> String {
    format!("/api/v1/sales-invoices/{id}")
}

/// Taslak açar; `pending` verilen satırlar stoğu bekleyen satış olarak onaylanıp kesinleşir.
async fn invoice(
    world: &World,
    lines: Vec<SalesLineInput>,
    form_no: u32,
    pending: &[Uuid],
) -> Uuid {
    let id = Uuid::now_v7();
    let draft = SalesInvoiceInput {
        customer_id: world.customer,
        invoice_date: day(24),
        due_date: None,
        currency: Currency::Eur,
        notes: Some("Kapıda teslim".to_owned()),
        lines,
    };
    let reply = world.admin.put(&url(id), &draft).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let reply = world
        .admin
        .post(
            &format!("{}/post", url(id)),
            &PostSalesInvoice {
                form_no,
                pending: pending
                    .iter()
                    .map(|line_id| PendingApproval {
                        line_id: *line_id,
                        reason: PendingReason::PurchaseNotEntered,
                    })
                    .collect(),
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    id
}

async fn audit_actions(db: &PgPool, id: Uuid) -> Vec<(String, String)> {
    sqlx::query_as(
        "SELECT action, summary FROM audit_log
          WHERE entity_type = 'sales_invoice' AND entity_id = $1 AND action IN ('deliver', 'undeliver')
          ORDER BY id",
    )
    .bind(id)
    .fetch_all(db)
    .await
    .unwrap()
}

async fn deliveries(client: &Client, status: &str) -> Vec<DeliverySummary> {
    let reply = client
        .get(&format!("/api/v1/deliveries?status={status}"))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    reply.json()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_picking_list_names_the_lots_to_take(db: PgPool) {
    let world = world(&db).await;
    // FEFO: önce SKT'si yakın parti (4 adet), kalanı sonrakinden.
    let near = lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        4,
    )
    .await;
    let far = lot(
        &db,
        world.dish,
        day(30).replace_year(2028).unwrap(),
        "L-2",
        20,
    )
    .await;
    let id = invoice(
        &world,
        vec![
            line(world.dish, 10, dec!(42.5)),
            line(world.service, 1, dec!(50)),
        ],
        101,
        &[],
    )
    .await;

    let reply = world.admin.get(&format!("{}/picking", url(id))).await;
    assert_eq!(reply.status, StatusCode::OK);
    let list: PickingList = reply.json();
    assert_eq!(list.invoice_no, "KM-2026-00001");
    assert_eq!(list.form_no, Some(101));
    assert_eq!(list.customer_name, "X Tüp Bebek");
    assert_eq!(list.customer_address.as_deref(), Some("Girne"));
    assert_eq!(list.notes.as_deref(), Some("Kapıda teslim"));
    assert_eq!(list.delivery, Delivery::default());
    assert_eq!(list.lines.len(), 2);
    let dish = &list.lines[0];
    assert_eq!(dish.product_code, "DSH-100");
    assert_eq!(dish.brand.as_deref(), Some("Marka A"));
    assert!(!dish.service);
    assert_eq!(dish.quantity, 10);
    assert_eq!(dish.pending_quantity, 0);
    let lots: Vec<_> = dish
        .lots
        .iter()
        .map(|l| (l.lot_id, l.lot_no.as_deref(), l.quantity))
        .collect();
    assert_eq!(lots, [(near, Some("L-1"), 4), (far, Some("L-2"), 6)]);
    assert!(list.lines[1].service);
    assert!(list.lines[1].lots.is_empty());
    // Listede fiyat yok: çalışan da görür.
    let text = String::from_utf8_lossy(&reply.body);
    assert!(!text.contains("42.5") && !text.contains("price"), "{text}");
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert_eq!(
        employee.get(&format!("{}/picking", url(id))).await.status,
        StatusCode::OK
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn marking_delivered_is_idempotent_and_recorded(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        20,
    )
    .await;
    let id = invoice(&world, vec![line(world.dish, 3, dec!(10))], 102, &[]).await;

    let waiting = deliveries(&world.admin, "preparing").await;
    assert_eq!(waiting.len(), 1);
    assert_eq!(waiting[0].invoice_id, id);
    assert_eq!((waiting[0].line_count, waiting[0].quantity), (1, 3));
    assert_eq!(waiting[0].gross_amount, dec!(31.50));
    assert!(deliveries(&world.admin, "delivered").await.is_empty());

    // Teslimi çalışan işaretler.
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    let reply = employee
        .post(&format!("{}/deliver", url(id)), &serde_json::json!({}))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let first: Delivery = reply.json();
    assert!(first.is_delivered());
    assert_eq!(first.delivered_by.as_deref(), Some("ayse"));
    let stamp = first.delivered_at.clone().unwrap();
    assert_eq!(stamp.len(), "24.11.2026 14:05".len(), "{stamp}");

    // Tekrar eden istek ilk zamanı ve kişiyi korur; iz bir kez yazılır.
    let again: Delivery = world
        .admin
        .post(&format!("{}/deliver", url(id)), &serde_json::json!({}))
        .await
        .json();
    assert_eq!(again, first);
    let trail = audit_actions(&db, id).await;
    assert_eq!(trail.len(), 1);
    assert_eq!(trail[0].0, "deliver");
    assert!(
        trail[0].1.contains("KM-2026-00001") && trail[0].1.contains("X Tüp Bebek"),
        "{}",
        trail[0].1
    );

    // Fatura görünümü de durumu taşır; liste yer değiştirir.
    let invoice: SalesInvoice = world.admin.get(&url(id)).await.json();
    assert_eq!(invoice.delivery, first);
    assert!(deliveries(&world.admin, "preparing").await.is_empty());
    let done = deliveries(&world.admin, "delivered").await;
    assert_eq!(done.len(), 1);
    assert_eq!(done[0].delivery, first);
    // Tahsilat girilmedi: kartta "Tahsilat gir" için faturanın tamamı açık.
    assert_eq!(done[0].open_amount, invoice.gross_amount);
    // Arama: müşteri adı ve matbu numara.
    let found = world
        .admin
        .get("/api/v1/deliveries?status=delivered&q=tup%20bebek")
        .await
        .json::<Vec<DeliverySummary>>();
    assert_eq!(found.len(), 1);
    let none = world
        .admin
        .get("/api/v1/deliveries?status=delivered&q=999")
        .await
        .json::<Vec<DeliverySummary>>();
    assert!(none.is_empty());
    assert_eq!(
        world.admin.get("/api/v1/deliveries?status=x").await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_a_manager_undoes_a_delivery_with_a_reason(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        20,
    )
    .await;
    let id = invoice(&world, vec![line(world.dish, 2, dec!(10))], 103, &[]).await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    employee
        .post(&format!("{}/deliver", url(id)), &serde_json::json!({}))
        .await;

    let undo = |reason: &str| UndoDelivery {
        reason: reason.to_owned(),
    };
    let reply = employee
        .post(&format!("{}/undeliver", url(id)), &undo("Yanlış fatura"))
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = world
        .admin
        .post(&format!("{}/undeliver", url(id)), &undo("  "))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

    let reply = world
        .admin
        .post(&format!("{}/undeliver", url(id)), &undo("Yanlış fatura"))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json::<Delivery>(), Delivery::default());
    // Tekrar: değişiklik yok, iz yok.
    let reply = world
        .admin
        .post(&format!("{}/undeliver", url(id)), &undo("Yanlış fatura"))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let trail = audit_actions(&db, id).await;
    assert_eq!(
        trail.iter().map(|t| t.0.as_str()).collect::<Vec<_>>(),
        ["deliver", "undeliver"]
    );
    assert!(
        trail[1].1.contains("ayse") && trail[1].1.contains("neden: Yanlış fatura"),
        "{}",
        trail[1].1
    );
    assert_eq!(deliveries(&world.admin, "preparing").await.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn drafts_and_cancelled_invoices_are_not_delivered(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        20,
    )
    .await;
    let draft = Uuid::now_v7();
    world
        .admin
        .put(
            &url(draft),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(24),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![line(world.dish, 1, dec!(10))],
            },
        )
        .await;
    for path in ["deliver", "picking", "copy.pdf"] {
        let reply = if path == "deliver" {
            world
                .admin
                .post(&format!("{}/{path}", url(draft)), &serde_json::json!({}))
                .await
        } else {
            world.admin.get(&format!("{}/{path}", url(draft))).await
        };
        assert_eq!(reply.status, StatusCode::CONFLICT, "{path}");
    }

    let id = invoice(&world, vec![line(world.dish, 1, dec!(10))], 104, &[]).await;
    let reply = world
        .admin
        .post(
            &format!("{}/cancel", url(id)),
            &CancelSalesInvoice {
                reason: "Yanlış müşteri".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let reply = world
        .admin
        .post(&format!("{}/deliver", url(id)), &serde_json::json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("İptal"));
    assert!(deliveries(&world.admin, "preparing").await.is_empty());
    assert_eq!(
        world
            .admin
            .post(
                &format!("{}/deliver", url(Uuid::now_v7())),
                &serde_json::json!({})
            )
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    assert!(audit_actions(&db, id).await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_sale_waiting_for_stock_shows_the_open_quantity(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        3,
    )
    .await;
    let first = line(world.dish, 5, dec!(10));
    let line_id = first.id;
    let id = invoice(&world, vec![first], 105, &[line_id]).await;

    let list: PickingList = world
        .admin
        .get(&format!("{}/picking", url(id)))
        .await
        .json();
    assert_eq!(list.lines[0].quantity, 5);
    assert_eq!(list.lines[0].lots.len(), 1);
    assert_eq!(list.lines[0].lots[0].quantity, 3);
    assert_eq!(list.lines[0].pending_quantity, 2);
    assert_eq!(
        deliveries(&world.admin, "preparing").await[0].pending_quantity,
        2
    );

    // Mal fiziken gelmiş olabilir: işaretlenir, iz bunu söyler.
    let reply = world
        .admin
        .post(&format!("{}/deliver", url(id)), &serde_json::json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let trail = audit_actions(&db, id).await;
    assert!(
        trail[0].1.contains("2 adet stoğu bekliyordu"),
        "{}",
        trail[0].1
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_invoice_copy_is_a_pdf(db: PgPool) {
    let world = world(&db).await;
    lot(
        &db,
        world.dish,
        day(30).replace_year(2027).unwrap(),
        "L-1",
        20,
    )
    .await;
    let id = invoice(
        &world,
        vec![
            line(world.dish, 3, dec!(42.5)),
            line(world.service, 1, dec!(50)),
        ],
        106,
        &[],
    )
    .await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    let reply = employee.get(&format!("{}/copy.pdf", url(id))).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(reply.body.starts_with(b"%PDF"));
}
