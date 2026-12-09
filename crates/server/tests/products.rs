//! Ürün kartlarının API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{Lookups, Permission, ProblemCode, Product, ProductInput, ProductKind};
use dirhem_domain::Currency;
use rust_decimal::dec;
use sqlx::PgPool;
use uuid::Uuid;

async fn vat(client: &Client, percent: rust_decimal::Decimal) -> Uuid {
    let lookups: Lookups = client.get("/api/v1/lookups").await.json();
    lookups
        .tax_rates
        .iter()
        .find(|rate| rate.percent == percent)
        .expect("KDV oranı başlangıç verisinde olmalı")
        .id
}

async fn dish(client: &Client) -> ProductInput {
    ProductInput {
        code: "DSH-100".to_owned(),
        name: "100 MM DISH".to_owned(),
        brand: Some("Marka A".to_owned()),
        kind: ProductKind::Goods,
        category: None,
        tax_rate_id: vat(client, dec!(5)).await,
        default_currency: Currency::Eur,
        list_price: Some(dec!(42.50)),
        expiry_tracked: true,
        units_per_box: Some(10),
        reorder_level: Some(20),
        is_active: true,
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/products/{id}")
}

async fn names(client: &Client, query: &str) -> Vec<String> {
    let list: Vec<Product> = client.get(&format!("/api/v1/products{query}")).await.json();
    list.into_iter().map(|p| p.fields.name).collect()
}

async fn audit_actions(db: &PgPool) -> Vec<(String, String)> {
    sqlx::query_as("SELECT action, summary FROM audit_log ORDER BY id")
        .fetch_all(db)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_product_is_created_listed_and_updated(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = dish(&client).await;

    let created = client.put(&url(id), &input).await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(
        created.json::<Product>(),
        Product {
            id,
            fields: input.clone()
        }
    );

    let list: Vec<Product> = client.get("/api/v1/products").await.json();
    assert_eq!(
        list,
        vec![Product {
            id,
            fields: input.clone()
        }]
    );

    input.name = "100 MM DISH (steril)".to_owned();
    input.list_price = Some(dec!(44));
    let updated = client.put(&url(id), &input).await;
    assert_eq!(updated.status, StatusCode::OK);
    let list: Vec<Product> = client.get("/api/v1/products").await.json();
    assert_eq!(list[0].fields, input);
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_change_leaves_a_trace_and_a_repeat_does_not(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = dish(&client).await;

    client.put(&url(id), &input).await;
    // Aynı istek yeniden gelirse (bağlantı koptu, düğmeye iki kez basıldı) ikinci kayıt açılmaz.
    let repeat = client.put(&url(id), &input).await;
    assert_eq!(repeat.status, StatusCode::OK);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);

    input.name = "100 MM DISH (steril)".to_owned();
    client.put(&url(id), &input).await;

    assert_eq!(
        audit_actions(&db).await,
        [
            (
                "create".to_owned(),
                "Ürün eklendi: 100 MM DISH · DSH-100".to_owned()
            ),
            (
                "update".to_owned(),
                "Ürün değiştirildi: 100 MM DISH (steril) · DSH-100".to_owned()
            ),
        ]
    );
    let (user, changes): (String, serde_json::Value) = sqlx::query_as(
        "SELECT u.username, a.changes FROM audit_log a JOIN users u ON u.id = a.user_id
          WHERE a.action = 'update'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(user, "ali");
    assert_eq!(
        changes,
        serde_json::json!({"name": ["100 MM DISH", "100 MM DISH (steril)"]})
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn invalid_input_is_rejected_field_by_field(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = dish(&client).await;
    input.code = "   ".to_owned();
    input.name = String::new();
    input.list_price = Some(dec!(1.23456));
    input.units_per_box = Some(0);
    input.kind = ProductKind::Service;

    let reply = client.put(&url(Uuid::now_v7()), &input).await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Validation);
    let mut fields: Vec<&str> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "code",
            "expiry_tracked",
            "list_price",
            "name",
            "units_per_box"
        ]
    );
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
    assert!(audit_actions(&db).await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn text_is_trimmed_and_blank_optionals_become_empty(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = dish(&client).await;
    input.code = "  DSH-100 ".to_owned();
    input.name = " 100 MM DISH  ".to_owned();
    input.brand = Some("   ".to_owned());
    input.category = Some(" Sarf ".to_owned());

    let saved: Product = client.put(&url(Uuid::now_v7()), &input).await.json();

    assert_eq!(saved.fields.code, "DSH-100");
    assert_eq!(saved.fields.name, "100 MM DISH");
    assert_eq!(saved.fields.brand, None);
    assert_eq!(saved.fields.category.as_deref(), Some("Sarf"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_stock_code_cannot_be_used_twice(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let input = dish(&client).await;
    client.put(&url(Uuid::now_v7()), &input).await;

    let reply = client.put(&url(Uuid::now_v7()), &input).await;

    assert_eq!(reply.status, StatusCode::CONFLICT);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Conflict);
    assert!(problem.title.contains("DSH-100"), "{}", problem.title);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_vat_rate_is_a_field_error(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = dish(&client).await;
    input.tax_rate_id = Uuid::now_v7();

    let reply = client.put(&url(Uuid::now_v7()), &input).await;

    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "tax_rate_id");
}

#[sqlx::test(migrations = "../../migrations")]
async fn search_ignores_case_and_turkish_letters(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let base = dish(&client).await;
    for (code, name, brand) in [
        ("P-1", "ICSI PIPETS", Some("Origio")),
        ("P-2", "Isıl işlem kabı", None),
        ("P-3", "ELDİVEN 7,5 STERİL", Some("Beybi")),
        ("P-4", "Çift kuyulu dish", None),
    ] {
        let input = ProductInput {
            code: code.to_owned(),
            name: name.to_owned(),
            brand: brand.map(str::to_owned),
            ..base.clone()
        };
        assert_eq!(
            client.put(&url(Uuid::now_v7()), &input).await.status,
            StatusCode::CREATED
        );
    }

    assert_eq!(names(&client, "?q=icsi").await, ["ICSI PIPETS"]);
    assert_eq!(names(&client, "?q=ICSI").await, ["ICSI PIPETS"]);
    assert_eq!(names(&client, "?q=isil").await, ["Isıl işlem kabı"]);
    assert_eq!(names(&client, "?q=ISIL").await, ["Isıl işlem kabı"]);
    assert_eq!(
        names(&client, "?q=%C4%B1s%C4%B1l").await,
        ["Isıl işlem kabı"]
    ); // "ısıl"
    assert_eq!(names(&client, "?q=eldiven").await, ["ELDİVEN 7,5 STERİL"]);
    assert_eq!(names(&client, "?q=cift").await, ["Çift kuyulu dish"]);
    // Marka ve stok kodu da aranır.
    assert_eq!(names(&client, "?q=origio").await, ["ICSI PIPETS"]);
    assert_eq!(names(&client, "?q=p-3").await, ["ELDİVEN 7,5 STERİL"]);
    // LIKE'ın özel karakterleri düz karakter sayılır.
    assert!(names(&client, "?q=%25").await.is_empty());
    assert!(names(&client, "?q=_").await.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_list_is_in_turkish_alphabetical_order(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let base = dish(&client).await;
    for (index, name) in ["Zar", "Şal", "Çay", "Cam", "İp", "Ilık"]
        .iter()
        .enumerate()
    {
        let input = ProductInput {
            code: format!("S-{index}"),
            name: (*name).to_owned(),
            ..base.clone()
        };
        client.put(&url(Uuid::now_v7()), &input).await;
    }

    assert_eq!(
        names(&client, "").await,
        ["Cam", "Çay", "Ilık", "İp", "Şal", "Zar"]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn inactive_products_are_hidden_unless_asked_for(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = dish(&client).await;
    input.is_active = false;
    client.put(&url(Uuid::now_v7()), &input).await;

    assert!(names(&client, "").await.is_empty());
    assert_eq!(
        names(&client, "?include_inactive=true").await,
        ["100 MM DISH"]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_employee_can_edit_cards_but_a_role_without_the_permission_cannot(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let input = dish(&admin).await;

    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.put(&url(Uuid::now_v7()), &input).await.status,
        StatusCode::CREATED
    );

    sqlx::query("INSERT INTO roles (id, name) VALUES ($1, 'Salt okur')")
        .bind(Uuid::now_v7())
        .execute(&db)
        .await
        .unwrap();
    let reader = Client::signed_in(&db, "okur", "Salt okur").await;
    let mut other = input.clone();
    other.code = "DSH-200".to_owned();
    let reply = reader.put(&url(Uuid::now_v7()), &other).await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(reply.problem().code, ProblemCode::Forbidden);
    // Okumak izin istemez.
    assert_eq!(names(&reader, "").await, ["100 MM DISH"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn products_and_lookups_need_a_session(db: PgPool) {
    let anonymous = Client::anonymous(&db);
    for uri in ["/api/v1/products", "/api/v1/lookups"] {
        assert_eq!(
            anonymous.get(uri).await.status,
            StatusCode::UNAUTHORIZED,
            "{uri}"
        );
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn lookups_offer_the_seeded_rates_and_currencies(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let lookups: Lookups = client.get("/api/v1/lookups").await.json();

    let percents: Vec<_> = lookups.tax_rates.iter().map(|r| r.percent).collect();
    assert_eq!(percents, [dec!(0), dec!(5), dec!(16)]);
    let codes: Vec<_> = lookups.currencies.iter().map(|c| c.code).collect();
    assert_eq!(codes, [Currency::Eur, Currency::Try, Currency::Usd]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn seeded_role_permissions_match_the_catalog(db: PgPool) {
    let stored: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.name, p.permission FROM role_permissions p JOIN roles r ON r.id = p.role_id",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    let known: Vec<&str> = Permission::ALL.iter().map(|p| p.as_str()).collect();

    for (role, permission) in &stored {
        assert!(
            known.contains(&permission.as_str()),
            "{role}: bilinmeyen izin {permission}"
        );
    }
    // Yönetici katalogdaki her izne sahiptir; çalışan yalnızca kart girer.
    for permission in &known {
        assert!(
            stored.contains(&("Yönetici".to_owned(), (*permission).to_owned())),
            "Yönetici'de eksik: {permission}"
        );
    }
    let employee: Vec<&str> = stored
        .iter()
        .filter(|(role, _)| role == "Çalışan")
        .map(|(_, permission)| permission.as_str())
        .collect();
    assert_eq!(employee, ["card.write"]);
}
