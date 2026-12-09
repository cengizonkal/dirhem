//! Sayım ve satış dışı çıkış testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    DocumentStatus, IssueKind, IssueLine, StockCount, StockCountInput, StockCountLineInput,
    StockIssue, StockIssueInput,
};
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

async fn setup(db: &PgPool) -> (Client, Uuid, Uuid, Uuid) {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let product = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, created_by)
         VALUES ($1, 'DSH-100', '100 MM DISH', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $2)",
    )
    .bind(product)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Klinik', true, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let lot = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, '2026-11-15', 'opening', $1, '2026-10-01', 'EUR', 10, 500, 10)",
    )
    .bind(lot)
    .bind(product)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur,
                                      source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', 10, 500, 10, 'opening', $2, '2026-10-01', $3)",
    )
    .bind(Uuid::now_v7())
    .bind(lot)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    (admin, product, lot, customer)
}

async fn balance(db: &PgPool, lot: Uuid) -> i32 {
    sqlx::query_scalar("SELECT quantity FROM lot_balances WHERE lot_id = $1")
        .bind(lot)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id GROUP BY a.code ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_count_turns_differences_into_197_and_397(db: PgPool) {
    let (admin, product, lot, _) = setup(&db).await;
    let id = Uuid::now_v7();
    let reply = admin
        .post(
            &format!("/api/v1/stock-counts/{id}/start"),
            &serde_json::json!({ "counted_on": "2026-11-24" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let started: StockCount = reply.json();
    assert_eq!(started.lines.len(), 1);
    assert_eq!(started.lines[0].expected_quantity, 10);

    // Partide 7 sayıldı; ayrıca kayıtta olmayan 3 adetlik yeni parti bulundu.
    let mut line = started.lines[0].input.clone();
    line.counted_quantity = 7;
    let found = StockCountLineInput {
        id: Uuid::now_v7(),
        product_id: product,
        lot_id: None,
        expiry_date: Some(Date::from_calendar_date(2027, Month::June, 1).unwrap()),
        counted_quantity: 3,
        unit_cost_try: Some(dec!(520)),
        unit_cost_eur: Some(dec!(10.4)),
    };
    let mut input = StockCountInput {
        counted_on: day(24),
        notes: None,
        lines: vec![line, found.clone()],
    };
    // Yeni partinin maliyeti girilmeden kaydedilmez.
    input.lines[1].unit_cost_try = None;
    let reply = admin
        .put(&format!("/api/v1/stock-counts/{id}"), &input)
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    input.lines[1] = found;
    let reply = admin
        .put(&format!("/api/v1/stock-counts/{id}"), &input)
        .await;
    assert_eq!(reply.status, StatusCode::OK);

    let reply = admin
        .post(
            &format!("/api/v1/stock-counts/{id}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let posted: StockCount = reply.json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(balance(&db, lot).await, 7);
    let new_lot = posted
        .lines
        .iter()
        .find_map(|l| (l.input.lot_id != Some(lot)).then_some(l.input.lot_id))
        .flatten()
        .unwrap();
    assert_eq!(balance(&db, new_lot).await, 3);
    // Noksan 3 × 500 = 1.500 (197), fazla 3 × 520 = 1.560 (397).
    assert_eq!(
        totals(&db).await,
        [
            ("153".to_owned(), dec!(60)),
            ("197".to_owned(), dec!(1500)),
            ("397".to_owned(), dec!(-1560)),
        ]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn giveaways_and_disposals_leave_stock_at_cost(db: PgPool) {
    let (admin, _, lot, customer) = setup(&db).await;
    // Partinin SKT'si 15.11; 24.11'de hediye edilmez, imha edilir.
    let gift = Uuid::now_v7();
    admin
        .put(
            &format!("/api/v1/stock-issues/{gift}"),
            &StockIssueInput {
                kind: IssueKind::Giveaway,
                issued_on: day(24),
                recipient_id: Some(customer),
                notes: None,
                lines: vec![IssueLine {
                    lot_id: lot,
                    quantity: 2,
                }],
            },
        )
        .await;
    let reply = admin
        .post(
            &format!("/api/v1/stock-issues/{gift}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("imha"));

    let disposal = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/stock-issues/{disposal}"),
            &StockIssueInput {
                kind: IssueKind::Disposal,
                issued_on: day(24),
                recipient_id: None,
                notes: Some("SKT geçti".to_owned()),
                lines: vec![IssueLine {
                    lot_id: lot,
                    quantity: 4,
                }],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let posted: StockIssue = admin
        .post(
            &format!("/api/v1/stock-issues/{disposal}/post"),
            &serde_json::json!({}),
        )
        .await
        .json();
    assert_eq!(posted.status, DocumentStatus::Posted);
    assert_eq!(balance(&db, lot).await, 6);
    assert_eq!(
        totals(&db).await,
        [
            ("153".to_owned(), dec!(-2000)),
            ("689".to_owned(), dec!(2000))
        ]
    );

    // İptal: stok ve hesaplar geri döner.
    let reply = admin
        .post(
            &format!("/api/v1/stock-issues/{disposal}/cancel"),
            &serde_json::json!({ "reason": "yanlış parti" }),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(balance(&db, lot).await, 10);
    assert!(totals(&db).await.iter().all(|(_, total)| total.is_zero()));
}
