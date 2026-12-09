//! Parti/stok listesi ve genel arama testleri.

use crate::common;

use common::Client;
use dirhem_api_types::{LotStock, ProductInput, ProductKind, SearchResults};
use dirhem_domain::Currency;
use rust_decimal::dec;
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

async fn product(client: &Client, db: &PgPool, code: &str, name: &str, active: bool) -> Uuid {
    let tax_rate_id: Uuid = sqlx::query_scalar("SELECT id FROM tax_rates WHERE percent = 5")
        .fetch_one(db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    client
        .put(
            &format!("/api/v1/products/{id}"),
            &ProductInput {
                code: code.to_owned(),
                name: name.to_owned(),
                brand: Some("Marka".to_owned()),
                kind: ProductKind::Goods,
                category: None,
                tax_rate_id,
                default_currency: Currency::Eur,
                list_price: None,
                expiry_tracked: true,
                units_per_box: None,
                reorder_level: None,
                is_active: active,
            },
        )
        .await;
    id
}

/// Açılış hareketiyle bir parti açar.
async fn lot(db: &PgPool, product_id: Uuid, expiry: Option<Date>, quantity: i32) -> Uuid {
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur, cost_is_estimated)
         VALUES ($1, $2, $3, 'opening', $1, '2026-11-01', 'EUR', 12.5, 612.5, 12.5, true)",
    )
    .bind(id)
    .bind(product_id)
    .bind(expiry)
    .execute(db)
    .await
    .unwrap();
    if quantity != 0 {
        sqlx::query(
            "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                          unit_cost_eur, source_type, source_id, moved_on, created_by)
             VALUES ($1, $2, 'opening', $3, 612.5, 12.5, 'opening', $2, '2026-11-01', $4)",
        )
        .bind(Uuid::now_v7())
        .bind(id)
        .bind(quantity)
        .bind(user)
        .execute(db)
        .await
        .unwrap();
    }
    id
}

fn date(month: Month, day: u8) -> Date {
    Date::from_calendar_date(2027, month, day).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn lots_are_listed_by_product_then_nearest_expiry(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let dish = product(&admin, &db, "DSH-100", "100 MM DISH", true).await;
    let pipette = product(&admin, &db, "PIP-1", "Pipet", true).await;
    let late = lot(&db, dish, Some(date(Month::June, 1)), 6).await;
    let early = lot(&db, dish, Some(date(Month::March, 1)), 2).await;
    lot(&db, pipette, None, 10).await;
    let empty = lot(&db, pipette, Some(date(Month::January, 1)), 0).await;

    let lots: Vec<LotStock> = admin.get("/api/v1/stock").await.json();
    let order: Vec<_> = lots
        .iter()
        .map(|l| (l.product_code.as_str(), l.quantity))
        .collect();
    assert_eq!(order, [("DSH-100", 2), ("DSH-100", 6), ("PIP-1", 10)]);
    assert_eq!((lots[0].lot_id, lots[1].lot_id), (early, late));
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(
        lots[0].days_left,
        Some((date(Month::March, 1) - today).whole_days() as i32)
    );
    assert_eq!(lots[2].days_left, None);
    let cost = lots[0].cost.as_ref().expect("yönetici maliyeti görür");
    assert_eq!(
        (cost.unit_cost, cost.unit_cost_try, cost.estimated),
        (dec!(12.5), dec!(612.5), true)
    );

    let all: Vec<LotStock> = admin.get("/api/v1/stock?include_empty=true").await.json();
    assert!(all.iter().any(|l| l.lot_id == empty));
    let found: Vec<LotStock> = admin.get("/api/v1/stock?q=p%C4%B0pet").await.json();
    assert_eq!(found.len(), 1);

    // Çalışan miktarı görür, maliyeti görmez.
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let lots: Vec<LotStock> = employee.get("/api/v1/stock").await.json();
    assert_eq!(lots.len(), 3);
    assert!(lots.iter().all(|l| l.cost.is_none()));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_search_box_finds_products_and_parties(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    product(&admin, &db, "ISL-1", "Isıl kağıt", true).await;
    product(&admin, &db, "OLD-1", "Eski ısıl kağıt", false).await;
    product(&admin, &db, "DSH-1", "Dish", true).await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(&db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Isıl Klinik', true, $2)",
    )
    .bind(Uuid::now_v7())
    .bind(user)
    .execute(&db)
    .await
    .unwrap();

    let results: SearchResults = admin.get("/api/v1/search?q=ISIL").await.json();
    let products: Vec<_> = results.products.iter().map(|h| h.label.as_str()).collect();
    // Aktif ve adı aranan metinle başlayan önce; pasif sonda.
    assert_eq!(
        products,
        [
            "Isıl kağıt · Marka · ISL-1",
            "Eski ısıl kağıt · Marka · OLD-1"
        ]
    );
    assert_eq!(results.products[1].detail, "Ürün · pasif");
    assert_eq!(results.parties.len(), 1);
    assert_eq!(results.parties[0].detail, "Müşteri");

    let short: SearchResults = admin.get("/api/v1/search?q=i").await.json();
    assert!(short.products.is_empty() && short.parties.is_empty());
}
