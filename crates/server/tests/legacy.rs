//! Eski faturalar: aktarılan arşivin listesi, ayrıntısı ve genel aramada görünmesi.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{LegacyInvoice, LegacyInvoiceSummary, SearchResults};
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

fn day(month: Month, day: u8) -> Date {
    Date::from_calendar_date(2026, month, day).unwrap()
}

struct World {
    customer: Uuid,
    product: Uuid,
    first: Uuid,
    cancelled: Uuid,
    unmatched: Uuid,
}

/// Aktarım aracının yazdığı biçimde sentetik arşiv.
async fn world(db: &PgPool) -> World {
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let customer = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, default_currency, created_by)
         VALUES ($1, 'Deneme Tüp Bebek Merkezi', true, 'EUR', $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let product = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, kind, tax_rate_id, default_currency, created_by)
         VALUES ($1, 'DSH-60', '60 MM DISH', 'goods',
                 (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', $2)",
    )
    .bind(product)
    .bind(user)
    .execute(db)
    .await
    .unwrap();

    let invoice = |no: &'static str,
                   form_no: Option<i32>,
                   customer_id: Option<Uuid>,
                   name: &'static str,
                   date: Date,
                   currency: &'static str,
                   gross: Decimal,
                   cancelled: bool| {
        let id = Uuid::now_v7();
        async move {
            sqlx::query(
                "INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id, customer_name,
                                              invoice_date, currency, net_amount, vat_amount,
                                              gross_amount, is_cancelled, cancel_reason)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, round($8 / 1.05, 2),
                         $8 - round($8 / 1.05, 2), $8, $9,
                         CASE WHEN $9 THEN 'Yanlış müşteri' END)",
            )
            .bind(id)
            .bind(no)
            .bind(form_no)
            .bind(customer_id)
            .bind(name)
            .bind(date)
            .bind(currency)
            .bind(gross)
            .bind(cancelled)
            .execute(db)
            .await
            .unwrap();
            id
        }
    };
    let first = invoice(
        "KM-2026-00143",
        Some(201),
        Some(customer),
        "Deneme Tüp Bebek",
        day(Month::March, 5),
        "EUR",
        dec!(1050.00),
        false,
    )
    .await;
    let cancelled = invoice(
        "KM-2026-00150",
        Some(205),
        Some(customer),
        "Deneme Tüp Bebek",
        day(Month::April, 9),
        "EUR",
        dec!(210.00),
        true,
    )
    .await;
    let unmatched = invoice(
        "GEC-0007",
        None,
        None,
        "Kartı olmayan klinik",
        day(Month::January, 20),
        "TRY",
        dec!(5250.00),
        false,
    )
    .await;
    for (name, product_id, quantity) in
        [("60 MM DISH", Some(product), 400), ("toplu stok", None, 3)]
    {
        sqlx::query(
            "INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name, quantity,
                                               unit_price, vat_percent)
             VALUES ($1, $2, $3, $4, $5, NULL, 5)",
        )
        .bind(Uuid::now_v7())
        .bind(first)
        .bind(product_id)
        .bind(name)
        .bind(quantity)
        .execute(db)
        .await
        .unwrap();
    }
    World {
        customer,
        product,
        first,
        cancelled,
        unmatched,
    }
}

async fn list(client: &Client, query: &str) -> Vec<LegacyInvoiceSummary> {
    let reply = client
        .get(&format!("/api/v1/legacy-invoices?{query}"))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

fn numbers(list: &[LegacyInvoiceSummary]) -> Vec<&str> {
    list.iter().map(|i| i.legacy_no.as_str()).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_archive_is_listed_filtered_and_opened(db: PgPool) {
    // Çalışan da görür: arşiv salt okunurdur.
    let client = Client::signed_in(&db, "ayse", "Çalışan").await;
    let world = world(&db).await;

    let all = list(&client, "").await;
    assert_eq!(
        numbers(&all),
        ["KM-2026-00150", "KM-2026-00143", "GEC-0007"]
    );
    // Kartı eşlenen müşterinin güncel adı görünür; eşlenemeyenin eski adı.
    assert_eq!(all[1].customer_name, "Deneme Tüp Bebek Merkezi");
    assert_eq!(all[2].customer_name, "Kartı olmayan klinik");
    assert_eq!(all[2].customer_id, None);
    assert_eq!(all[1].line_count, 2);
    assert_eq!(all[1].form_no, Some(201));
    assert_eq!(all[1].net_amount, Some(dec!(1000.00)));
    assert_eq!(all[1].vat_amount, Some(dec!(50.00)));
    assert!(all[0].cancelled);
    assert_eq!(all[0].cancel_reason.as_deref(), Some("Yanlış müşteri"));

    // Süzgeçler: müşteri, durum, tarih, metin (eski numara, matbu numara, ad; Türkçe harf
    // ve büyük/küçük harf farkı gözetilmez).
    let customer = list(&client, &format!("customer_id={}", world.customer)).await;
    assert_eq!(numbers(&customer), ["KM-2026-00150", "KM-2026-00143"]);
    let active = list(
        &client,
        &format!("customer_id={}&status=active", world.customer),
    )
    .await;
    assert_eq!(numbers(&active), ["KM-2026-00143"]);
    assert_eq!(
        numbers(&list(&client, "status=cancelled").await),
        ["KM-2026-00150"]
    );
    assert_eq!(
        numbers(&list(&client, "from=2026-02-01&to=2026-03-31").await),
        ["KM-2026-00143"]
    );
    assert_eq!(numbers(&list(&client, "q=00143").await), ["KM-2026-00143"]);
    assert_eq!(numbers(&list(&client, "q=205").await), ["KM-2026-00150"]);
    assert_eq!(
        numbers(&list(&client, "q=KARTI%20OLMAYAN").await),
        ["GEC-0007"]
    );
    let bad = client.get("/api/v1/legacy-invoices?status=draft").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // Ayrıntı: kalemler; eşlenen ürünün kodu, eşlenemeyenin yalnızca adı.
    let reply = client
        .get(&format!("/api/v1/legacy-invoices/{}", world.first))
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let invoice: LegacyInvoice = reply.json();
    assert_eq!(invoice.invoice.legacy_no, "KM-2026-00143");
    let lines: Vec<_> = invoice
        .lines
        .iter()
        .map(|l| {
            (
                l.product_id,
                l.product_code.as_deref(),
                l.product_name.as_str(),
                l.quantity,
                l.unit_price,
            )
        })
        .collect();
    assert_eq!(
        lines,
        [
            (Some(world.product), Some("DSH-60"), "60 MM DISH", 400, None),
            (None, None, "toplu stok", 3, None),
        ]
    );
    assert_eq!(invoice.lines[0].vat_percent, Some(dec!(5)));
    let missing = client
        .get(&format!("/api/v1/legacy-invoices/{}", Uuid::now_v7()))
        .await;
    assert_eq!(missing.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
async fn global_search_finds_old_invoices_by_number_and_form(db: PgPool) {
    let client = Client::signed_in(&db, "ayse", "Çalışan").await;
    let world = world(&db).await;

    let found: SearchResults = client.get("/api/v1/search?q=KM-2026-00150").await.json();
    assert_eq!(found.legacy_invoices.len(), 1);
    assert_eq!(found.legacy_invoices[0].id, world.cancelled);
    assert_eq!(
        found.legacy_invoices[0].label,
        "KM-2026-00150 · matbu no 205 · Deneme Tüp Bebek Merkezi"
    );
    assert_eq!(
        found.legacy_invoices[0].detail,
        "Eski fatura · 09.04.2026 · 210,00 EUR · iptal"
    );
    let by_form: SearchResults = client.get("/api/v1/search?q=201").await.json();
    assert_eq!(
        by_form
            .legacy_invoices
            .iter()
            .map(|h| h.id)
            .collect::<Vec<_>>(),
        [world.first]
    );
    let by_old: SearchResults = client.get("/api/v1/search?q=gec-0007").await.json();
    assert_eq!(by_old.legacy_invoices[0].id, world.unmatched);
}
