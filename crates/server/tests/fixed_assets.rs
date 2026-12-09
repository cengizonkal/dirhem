//! Demirbaş listesi testleri (Faz 3 3.6).

use crate::common;

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::Client;
use dirhem_api_types::{
    AuditPage, ExpenseCategory, ExpenseInput, FixedAsset, FixedAssetExpense, FixedAssetInput,
    MoneyAccountInput, MoneyAccountKind,
};
use dirhem_domain::Currency;
use dirhem_server::{AppState, app};
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use tower::ServiceExt;
use uuid::Uuid;

fn day(day: u8) -> Date {
    Date::from_calendar_date(2026, Month::November, day).unwrap()
}

struct World {
    admin: Client,
    till: Uuid,
    supplier: Uuid,
    asset_category: Uuid,
    rent_category: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, c, 'buying', CASE c WHEN 'EUR' THEN 50 ELSE 42 END, 'tcmb'
           FROM generate_series('2026-11-01'::date, '2026-11-30', '1 day') d,
                (VALUES ('EUR'), ('USD')) AS cur(c)",
    )
    .execute(db)
    .await
    .unwrap();
    let till = Uuid::now_v7();
    admin
        .put(
            &format!("/api/v1/money-accounts/{till}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Cash,
                name: "Kasa TL".to_owned(),
                currency: Currency::Try,
                iban: None,
                is_active: true,
            },
        )
        .await;
    common::fund_till(db, &admin, till, rust_decimal::dec!(1_000_000)).await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let supplier = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_supplier, created_by) VALUES ($1, 'Bilgisayarcı', true, $2)",
    )
    .bind(supplier)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let categories: Vec<ExpenseCategory> = admin.get("/api/v1/expense-categories").await.json();
    let find = |name: &str| categories.iter().find(|c| c.input.name == name).unwrap().id;
    World {
        asset_category: find("Demirbaş alımı"),
        rent_category: find("Kira"),
        admin,
        till,
        supplier,
    }
}

fn asset(name: &str, currency: Currency, cost: Decimal) -> FixedAssetInput {
    FixedAssetInput {
        name: name.to_owned(),
        acquired_on: day(12),
        supplier_id: None,
        document_no: Some("F-77".to_owned()),
        expense_id: None,
        currency,
        cost,
        disposed_on: None,
        notes: None,
    }
}

fn expense(world: &World, category: Uuid, net: Decimal) -> ExpenseInput {
    ExpenseInput {
        expense_date: day(12),
        category_id: category,
        description: "Dizüstü bilgisayar".to_owned(),
        document_no: Some("F-77".to_owned()),
        payee_id: None,
        money_account_id: Some(world.till),
        currency: Currency::Try,
        net_amount: net,
        vat_percent: dec!(16),
        vat_amount: None,
        vat_deductible: true,
        notes: None,
        employee_id: None,
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_asset_purchase_is_booked_to_255_not_to_expense(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let reply = world
        .admin
        .put(
            &format!("/api/v1/expenses/{id}"),
            &expense(&world, world.asset_category, dec!(40000)),
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::CREATED,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let lines: Vec<(String, Decimal, Decimal)> = sqlx::query_as(
        "SELECT a.code, l.debit_try, l.credit_try
           FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_id = $1 ORDER BY l.line_no",
    )
    .bind(id)
    .fetch_all(&db)
    .await
    .unwrap();
    // Demirbaş 255'e (gider değil), KDV 191'e, kasa alacak.
    assert_eq!(lines[0], ("255".to_owned(), dec!(40000), dec!(0)));
    assert_eq!(lines[1], ("191".to_owned(), dec!(6400), dec!(0)));
    assert_eq!(lines[2].0, "100.01");
    assert_eq!(lines[2].2, dec!(46400));

    // Kartta seçilecek fişler: demirbaş alımı kategorisi önce, karta bağlı olmadığı görünür.
    let other = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/expenses/{other}"),
            &expense(&world, world.rent_category, dec!(1000)),
        )
        .await;
    let options: Vec<FixedAssetExpense> = world
        .admin
        .get("/api/v1/fixed-assets/expenses")
        .await
        .json();
    assert_eq!(options.len(), 2);
    assert_eq!(options[0].expense_id, id);
    assert!(options[0].asset_category);
    assert_eq!(options[0].asset_amount, dec!(40000));
    assert_eq!(options[0].linked_assets, 0);
    assert!(!options[1].asset_category);

    // Kart fişe bağlanır.
    let card = Uuid::now_v7();
    let input = FixedAssetInput {
        expense_id: Some(id),
        supplier_id: Some(world.supplier),
        ..asset("Dizüstü bilgisayar", Currency::Try, dec!(40000))
    };
    let saved: FixedAsset = world
        .admin
        .put(&format!("/api/v1/fixed-assets/{card}"), &input)
        .await
        .json();
    assert_eq!(
        saved.expense_label.as_deref(),
        Some("12.11.2026 · Dizüstü bilgisayar")
    );
    assert_eq!(saved.supplier_name.as_deref(), Some("Bilgisayarcı"));
    // TL bedelin EUR karşılığı alış günü kuruyla: 40.000 / 50.
    assert_eq!((saved.cost_try, saved.cost_eur), (dec!(40000), dec!(800)));
    let options: Vec<FixedAssetExpense> = world
        .admin
        .get("/api/v1/fixed-assets/expenses")
        .await
        .json();
    assert_eq!(options[0].linked_assets, 1);
    // Demirbaş kartı muhasebe kaydı üretmez.
    let entries: i64 =
        sqlx::query_scalar("SELECT count(*) FROM journal_entries WHERE source_id = $1")
            .bind(card)
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(entries, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_card_is_listed_changed_and_its_history_kept(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let url = format!("/api/v1/fixed-assets/{id}");
    let input = asset("Buzdolabı", Currency::Usd, dec!(1200));
    let reply = world.admin.put(&url, &input).await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let saved: FixedAsset = reply.json();
    // 1.200 USD × 42 = 50.400 TL; / 50 = 1.008 EUR.
    assert_eq!((saved.cost_try, saved.cost_eur), (dec!(50400), dec!(1008)));
    assert_eq!(saved.created_by, "ali");

    // Aynı istek ikinci kart açmaz; elden çıkarma tarihi değişikliği geçmişe yazılır.
    assert_eq!(world.admin.put(&url, &input).await.status, StatusCode::OK);
    let disposed = FixedAssetInput {
        disposed_on: Some(day(20)),
        notes: Some("Arızalandı".to_owned()),
        ..input.clone()
    };
    let changed: FixedAsset = world.admin.put(&url, &disposed).await.json();
    assert_eq!(changed.input.disposed_on, Some(day(20)));
    let page: AuditPage = world
        .admin
        .get(&format!(
            "/api/v1/audit?entity_type=fixed_asset&entity_id={id}"
        ))
        .await
        .json();
    assert_eq!(page.entries.len(), 2);
    assert_eq!(page.entries[0].action, "update");
    let fields: Vec<&str> = page.entries[0]
        .changes
        .iter()
        .map(|c| c.field.as_str())
        .collect();
    assert_eq!(fields, ["disposed_on", "notes"]);

    let second = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/fixed-assets/{second}"),
            &asset("Masa", Currency::Eur, dec!(300)),
        )
        .await;
    let list: Vec<FixedAsset> = world.admin.get("/api/v1/fixed-assets").await.json();
    // Elde olanlar önce, elden çıkanlar sonra.
    assert_eq!(
        list.iter()
            .map(|a| a.input.name.as_str())
            .collect::<Vec<_>>(),
        ["Masa", "Buzdolabı"]
    );
    let employee = Client::signed_in(&db, "ece", "Çalışan").await;
    let seen: FixedAsset = employee.get(&url).await.json();
    assert_eq!(seen.input.name, "Buzdolabı");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_duplicate_card_is_deleted_but_not_one_with_an_attachment(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    let url = format!("/api/v1/fixed-assets/{id}");
    world
        .admin
        .put(&url, &asset("Raf", Currency::Try, dec!(26565.72)))
        .await;

    // Kart yazma izni olmayan silemez.
    sqlx::query("INSERT INTO roles (id, name) VALUES ($1, 'Salt okur')")
        .bind(Uuid::now_v7())
        .execute(&db)
        .await
        .unwrap();
    let reader = Client::signed_in(&db, "ece", "Salt okur").await;
    assert_eq!(reader.delete(&url).await.status, StatusCode::FORBIDDEN);

    assert_eq!(
        world.admin.delete(&url).await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(world.admin.get(&url).await.status, StatusCode::NOT_FOUND);
    // Tekrar gelen istek de başarılı döner.
    assert_eq!(
        world.admin.delete(&url).await.status,
        StatusCode::NO_CONTENT
    );
    let page: AuditPage = world
        .admin
        .get(&format!(
            "/api/v1/audit?entity_type=fixed_asset&entity_id={id}"
        ))
        .await
        .json();
    assert_eq!(page.entries[0].action, "delete");
    assert!(
        page.entries[0].summary.contains("Raf") && page.entries[0].summary.contains("26.565,72"),
        "{}",
        page.entries[0].summary
    );

    // Belge eki olan kart silinmez.
    let kept = Uuid::now_v7();
    let kept_url = format!("/api/v1/fixed-assets/{kept}");
    world
        .admin
        .put(&kept_url, &asset("Masa", Currency::Eur, dec!(300)))
        .await;
    sqlx::query(
        "INSERT INTO attachments (id, entity_type, entity_id, file_name, content_type,
                                  size_bytes, sha256, uploaded_by)
         SELECT $1, 'fixed_asset', $2, 'fatura.pdf', 'application/pdf', 10, repeat('a', 64), id
           FROM users LIMIT 1",
    )
    .bind(Uuid::now_v7())
    .bind(kept)
    .execute(&db)
    .await
    .unwrap();
    let reply = world.admin.delete(&kept_url).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(world.admin.get(&kept_url).await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_card_is_checked(db: PgPool) {
    let world = world(&db).await;
    let url = format!("/api/v1/fixed-assets/{}", Uuid::now_v7());
    let reply = world
        .admin
        .put(&url, &asset(" ", Currency::Eur, Decimal::ZERO))
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<String> = reply
        .problem()
        .errors
        .into_iter()
        .map(|e| e.field)
        .collect();
    assert_eq!(fields, ["name", "cost"]);
    let reply = world
        .admin
        .put(
            &url,
            &FixedAssetInput {
                disposed_on: Some(day(1)),
                ..asset("Yazıcı", Currency::Eur, dec!(250))
            },
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "disposed_on");
    let reply = world
        .admin
        .put(
            &url,
            &FixedAssetInput {
                expense_id: Some(Uuid::now_v7()),
                ..asset("Yazıcı", Currency::Eur, dec!(250))
            },
        )
        .await;
    assert_eq!(reply.problem().errors[0].field, "expense_id");
    // Kur yoksa bedel çevrilemez: açık bir hata.
    let reply = world
        .admin
        .put(
            &url,
            &FixedAssetInput {
                acquired_on: Date::from_calendar_date(2025, Month::January, 5).unwrap(),
                ..asset("Yazıcı", Currency::Eur, dec!(250))
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_document_can_be_attached_to_a_card(db: PgPool) {
    let world = world(&db).await;
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/fixed-assets/{id}"),
            &asset("Klima", Currency::Eur, dec!(900)),
        )
        .await;
    let files = std::env::temp_dir().join(format!("dirhem-test-files-{}", Uuid::now_v7()));
    let response = app(AppState::new(db.clone()).with_files_dir(files.clone()))
        .oneshot(
            Request::put(format!(
                "/api/v1/attachments/{}?entity_type=fixed_asset&entity_id={id}&file_name=fatura.pdf",
                Uuid::now_v7()
            ))
            .header(header::COOKIE, world.admin.cookie())
            .header(header::CONTENT_TYPE, "application/pdf")
            .body(Body::from(b"%PDF-1.4 sahte".to_vec()))
            .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::CREATED);
    let list: Vec<dirhem_api_types::Attachment> = world
        .admin
        .get(&format!(
            "/api/v1/attachments?entity_type=fixed_asset&entity_id={id}"
        ))
        .await
        .json();
    assert_eq!(list.len(), 1);
    std::fs::remove_dir_all(files).ok();
}
