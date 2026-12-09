//! Üretim girişi testleri (Faz 3 3.5).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    AuditPage, CancelDocument, DocumentStatus, ManualCost, MatchPendingSale, PendingApproval,
    PendingReason, PendingSale, PostSalesInvoice, ProductionEntry, ProductionInput,
    ProductionMaterial, SalesInvoiceInput, SalesLineInput,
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
    staff: Client,
    /// Üretilen ürün (SKT takipli).
    medium: Uuid,
    /// Malzemeler: 10 adet × 10 EUR (500 TL) ve 20 adet × 4,5 EUR (225 TL).
    lot_a: Uuid,
    lot_b: Uuid,
    customer: Uuid,
}

async fn user_id(db: &PgPool) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE username = 'ali'")
        .fetch_one(db)
        .await
        .unwrap()
}

async fn product(db: &PgPool, code: &str, name: &str, tracked: bool) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, $2, $3, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $4, $5)",
    )
    .bind(id)
    .bind(code)
    .bind(name)
    .bind(tracked)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn lot(db: &PgPool, product: Uuid, expiry: &str, quantity: i32, eur: Decimal) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, $3::date, 'opening', $1, '2026-10-01', 'EUR', $4, $4 * 50, $4)",
    )
    .bind(id)
    .bind(product)
    .bind(expiry)
    .bind(eur)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur,
                                      source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', $3, $4 * 50, $4, 'opening', $2, '2026-10-01', $5)",
    )
    .bind(Uuid::now_v7())
    .bind(id)
    .bind(quantity)
    .bind(eur)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let staff = Client::signed_in(db, "ece", "Çalışan").await;
    let medium = product(db, "MED-1", "KÜLTÜR BESİYERİ", true).await;
    let pipette = product(db, "PIP-1", "ICSI PIPET", true).await;
    let dish = product(db, "DSH-100", "100 MM DISH", true).await;
    let lot_a = lot(db, pipette, "2027-06-30", 10, dec!(10)).await;
    let lot_b = lot(db, dish, "2027-03-31", 20, dec!(4.5)).await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', 50, 'tcmb' FROM generate_series('2026-11-01'::date, '2026-12-31', '1 day') d",
    )
    .execute(db)
    .await
    .unwrap();
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Klinik', true, $2)",
    )
    .bind(customer)
    .bind(user_id(db).await)
    .execute(db)
    .await
    .unwrap();
    World {
        admin,
        staff,
        medium,
        lot_a,
        lot_b,
        customer,
    }
}

async fn balance(db: &PgPool, lot: Uuid) -> i32 {
    sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
        .bind(lot)
        .fetch_one(db)
        .await
        .unwrap()
}

/// Hesap kodu → TL bakiyesi (borç − alacak).
async fn totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id GROUP BY a.code ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

fn with_materials(world: &World, quantity: u32) -> ProductionInput {
    ProductionInput {
        produced_on: day(24),
        product_id: world.medium,
        quantity,
        expiry_date: Some(Date::from_calendar_date(2027, Month::May, 31).unwrap()),
        materials: vec![
            ProductionMaterial {
                lot_id: world.lot_a,
                quantity: 3,
            },
            ProductionMaterial {
                lot_id: world.lot_b,
                quantity: 2,
            },
        ],
        manual_cost: None,
        notes: Some("deneme üretimi".to_owned()),
    }
}

async fn produce(client: &Client, id: Uuid, input: &ProductionInput) -> ProductionEntry {
    let reply = client.put(&format!("/api/v1/production/{id}"), input).await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = client
        .post(
            &format!("/api/v1/production/{id}/post"),
            &serde_json::json!({}),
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

#[sqlx::test(migrations = "../../migrations")]
async fn materials_leave_stock_and_give_the_new_lot_its_cost(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let entry = produce(&world.admin, id, &with_materials(&world, 7)).await;
    assert_eq!(entry.status, DocumentStatus::Posted);
    let lot = entry.lot_id.unwrap();
    assert_eq!(entry.lot_quantity, Some(7));

    // Kabul ölçütü: yeni parti açılır, malzeme partilerinin miktarı azalır.
    assert_eq!(balance(&db, lot).await, 7);
    assert_eq!(balance(&db, world.lot_a).await, 7);
    assert_eq!(balance(&db, world.lot_b).await, 18);
    let (source, product, cost_try, cost_eur, expiry): (String, Uuid, Decimal, Decimal, Date) =
        sqlx::query_as(
            "SELECT source_type, product_id, unit_cost_try, unit_cost_eur, expiry_date
               FROM lots WHERE id = $1",
        )
        .bind(lot)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(source, "production");
    assert_eq!(product, world.medium);
    assert_eq!(
        expiry,
        Date::from_calendar_date(2027, Month::May, 31).unwrap()
    );
    // Malzeme maliyeti 3 × 10 + 2 × 4,5 = 39 EUR (1.950 TL); 7 adede bölünür.
    assert_eq!(cost_eur, dec!(5.5714));
    assert_eq!(cost_try, dec!(278.5714));
    let cost = entry.cost.unwrap();
    assert_eq!(cost.unit_cost_eur, dec!(5.5714));
    assert!(cost.manual.is_none());

    // Fiş 153'ten 153'e: hesap bakiyesi değişmez, üretilen partiye malzemelerin toplamı yazılır.
    assert_eq!(totals(&db).await, vec![("153".to_owned(), dec!(0))]);
    let produced: Decimal = sqlx::query_scalar(
        "SELECT sum(debit_try - credit_try) FROM journal_lines WHERE lot_id = $1",
    )
    .bind(lot)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(produced, dec!(1950));
    let movements: Vec<(String, i32)> = sqlx::query_as(
        "SELECT movement_type, quantity FROM stock_movements
          WHERE source_type = 'production' AND source_id = $1 ORDER BY quantity",
    )
    .bind(id)
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        movements,
        vec![
            ("production_use".to_owned(), -3),
            ("production_use".to_owned(), -2),
            ("production_in".to_owned(), 7)
        ]
    );

    // Maliyet yalnızca cost.view iznine görünür.
    let seen: ProductionEntry = world
        .staff
        .get(&format!("/api/v1/production/{id}"))
        .await
        .json();
    assert!(seen.cost.is_none());
    assert_eq!(seen.materials.len(), 2);
    let list: Vec<ProductionEntry> = world.staff.get("/api/v1/production").await.json();
    assert!(list.iter().all(|e| e.cost.is_none()));

    // Tekrar kesinleştirme ikinci parti açmaz.
    let again: ProductionEntry = world
        .admin
        .post(
            &format!("/api/v1/production/{id}/post"),
            &serde_json::json!({}),
        )
        .await
        .json();
    assert_eq!(again.lot_id, Some(lot));
    let lots: i64 =
        sqlx::query_scalar("SELECT count(*) FROM lots WHERE source_type = 'production'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(lots, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_manual_cost_is_booked_against_the_production_offset(db: PgPool) {
    let world = world(&db).await;
    let input = ProductionInput {
        materials: Vec::new(),
        manual_cost: Some(ManualCost {
            currency: Currency::Eur,
            unit_cost: dec!(8.25),
        }),
        ..with_materials(&world, 12)
    };
    let entry = produce(&world.staff, Uuid::now_v7(), &input).await;
    let lot = entry.lot_id.unwrap();
    assert_eq!(balance(&db, lot).await, 12);
    // Malzeme düşülmedi.
    assert_eq!(balance(&db, world.lot_a).await, 10);
    // 12 × 8,25 EUR = 99 EUR × 50 = 4.950 TL: 153 borç, 731 alacak.
    assert_eq!(
        totals(&db).await,
        vec![
            ("153".to_owned(), dec!(4950)),
            ("731".to_owned(), dec!(-4950))
        ]
    );
    let (currency, orig, eur): (String, Decimal, Decimal) = sqlx::query_as(
        "SELECT cost_currency, unit_cost_orig, unit_cost_eur FROM lots WHERE id = $1",
    )
    .bind(lot)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(
        (currency.as_str(), orig, eur),
        ("EUR", dec!(8.25), dec!(8.25))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn production_input_is_checked(db: PgPool) {
    let world = world(&db).await;
    let url = |id: Uuid| format!("/api/v1/production/{id}");
    // Ne malzeme ne maliyet.
    let mut input = with_materials(&world, 5);
    input.materials.clear();
    let reply = world.admin.put(&url(Uuid::now_v7()), &input).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "manual_cost");
    // Hem malzeme hem elle maliyet.
    let mut input = with_materials(&world, 5);
    input.manual_cost = Some(ManualCost {
        currency: Currency::Eur,
        unit_cost: dec!(1),
    });
    let reply = world.admin.put(&url(Uuid::now_v7()), &input).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // SKT takipli üründe SKT zorunlu; miktar artı olmalı.
    let mut input = with_materials(&world, 0);
    input.expiry_date = None;
    let reply = world.admin.put(&url(Uuid::now_v7()), &input).await;
    let fields: Vec<String> = reply
        .problem()
        .errors
        .into_iter()
        .map(|e| e.field)
        .collect();
    assert!(fields.contains(&"quantity".to_owned()), "{fields:?}");
    assert!(fields.contains(&"expiry_date".to_owned()), "{fields:?}");

    // Partide olandan fazlası kullanılamaz; hiçbir şey yazılmaz.
    let id = Uuid::now_v7();
    let mut input = with_materials(&world, 5);
    input.materials[0].quantity = 11;
    assert_eq!(
        world.admin.put(&url(id), &input).await.status,
        StatusCode::CREATED
    );
    let reply = world
        .admin
        .post(&format!("{}/post", url(id)), &serde_json::json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(balance(&db, world.lot_a).await, 10);
    // Taslak düzeltilir, sonra silinebilir.
    input.materials[0].quantity = 1;
    assert_eq!(
        world.admin.put(&url(id), &input).await.status,
        StatusCode::OK
    );
    assert_eq!(
        world.admin.delete(&url(id)).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        world.admin.get(&url(id)).await.status,
        StatusCode::NOT_FOUND
    );

    // SKT'si geçmiş malzeme kullanılmaz.
    let expired = lot(&db, world.medium, "2026-11-01", 5, dec!(3)).await;
    let id = Uuid::now_v7();
    let input = ProductionInput {
        materials: vec![ProductionMaterial {
            lot_id: expired,
            quantity: 1,
        }],
        ..with_materials(&world, 1)
    };
    world.admin.put(&url(id), &input).await;
    let reply = world
        .admin
        .post(&format!("{}/post", url(id)), &serde_json::json!({}))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("SKT"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn cancelling_returns_the_materials_and_reverses_the_entry(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let entry = produce(&world.admin, id, &with_materials(&world, 7)).await;
    let lot = entry.lot_id.unwrap();
    let cancel_url = format!("/api/v1/production/{id}/cancel");
    // Çalışan iptal edemez; neden zorunlu.
    let reason = CancelDocument {
        reason: "Yanlış miktar".to_owned(),
    };
    assert_eq!(
        world.staff.post(&cancel_url, &reason).await.status,
        StatusCode::FORBIDDEN
    );
    let blank = CancelDocument {
        reason: " ".to_owned(),
    };
    assert_eq!(
        world.admin.post(&cancel_url, &blank).await.status,
        StatusCode::UNPROCESSABLE_ENTITY
    );
    let cancelled: ProductionEntry = world.admin.post(&cancel_url, &reason).await.json();
    assert_eq!(cancelled.status, DocumentStatus::Cancelled);
    assert_eq!(cancelled.cancel_reason.as_deref(), Some("Yanlış miktar"));
    assert_eq!(balance(&db, lot).await, 0);
    assert_eq!(balance(&db, world.lot_a).await, 10);
    assert_eq!(balance(&db, world.lot_b).await, 20);
    let by_lot: Vec<(Uuid, Decimal)> = sqlx::query_as(
        "SELECT lot_id, sum(debit_try - credit_try) FROM journal_lines GROUP BY lot_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert!(
        by_lot.iter().all(|(_, total)| total.is_zero()),
        "{by_lot:?}"
    );
    let reversals: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM journal_entries WHERE source_type = 'production' AND reverses_id IS NOT NULL",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(reversals, 1);
    // İkinci iptal bir şey yapmaz.
    assert_eq!(
        world.admin.post(&cancel_url, &reason).await.status,
        StatusCode::OK
    );
    assert_eq!(balance(&db, world.lot_a).await, 10);

    // Değişiklik geçmişi: taslak, kesinleşme, iptal.
    let page: AuditPage = world
        .admin
        .get(&format!(
            "/api/v1/audit?entity_type=production&entity_id={id}"
        ))
        .await
        .json();
    let mut actions: Vec<String> = page.entries.iter().map(|e| e.action.clone()).collect();
    actions.sort();
    assert_eq!(actions, ["cancel", "create", "post"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_produced_lot_fills_a_pending_sale_and_then_cannot_be_cancelled(db: PgPool) {
    let world = world(&db).await;
    // Üretilecek mal stoksuz satılır (yönetici izniyle).
    let (invoice, line) = (Uuid::now_v7(), Uuid::now_v7());
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{invoice}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(20),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: line,
                    product_id: world.medium,
                    description: "Besiyeri".to_owned(),
                    quantity: 4,
                    unit_price: dec!(30),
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
            &format!("/api/v1/sales-invoices/{invoice}/post"),
            &PostSalesInvoice {
                form_no: 1,
                pending: vec![PendingApproval {
                    line_id: line,
                    reason: PendingReason::ToBeProduced,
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
    let id = Uuid::now_v7();
    let entry = produce(&world.admin, id, &with_materials(&world, 7)).await;
    let lot = entry.lot_id.unwrap();

    // Üretimle gelen parti bekleyen satırla eşlenir.
    let left: Vec<PendingSale> = world
        .admin
        .post(
            &format!("/api/v1/pending-sales/{line}/match"),
            &MatchPendingSale {
                lot_id: lot,
                quantity: 4,
            },
        )
        .await
        .json();
    assert!(left.is_empty());
    assert_eq!(balance(&db, lot).await, 3);
    // Satılan malın maliyeti üretilen partinin maliyetidir: 4 × 278,5714 TL.
    let cogs: Decimal = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = '621'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(cogs, dec!(1114.29));

    // Partiden mal çıktığı için üretim iptal edilemez.
    let reply = world
        .admin
        .post(
            &format!("/api/v1/production/{id}/cancel"),
            &CancelDocument {
                reason: "deneme".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("4 adet çıkmış"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_locked_period_takes_no_production(db: PgPool) {
    let world = world(&db).await;
    sqlx::query("INSERT INTO company_settings (legal_name, period_lock_date) VALUES ('Deneme', '2026-11-30')")
        .execute(&db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/production/{id}"),
            &with_materials(&world, 2),
        )
        .await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/production/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
    assert_eq!(balance(&db, world.lot_a).await, 10);
}
