//! Stoğu bekleyen satışın eşlenmesi, KDV dökümü, dönem kilidi, matbu form denetimi.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CompanySettings, FormNumberReport, MatchPendingSale, PendingApproval, PendingReason,
    PendingSale, PeriodLock, PostSalesInvoice, PurchaseInvoiceInput, PurchaseLineInput,
    RateDateRule, RateKind, SalesInvoice, SalesInvoiceInput, SalesLineInput, VatReport,
    VoidFormInput,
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
    dish: Uuid,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users LIMIT 1")
        .fetch_one(db)
        .await
        .unwrap();
    let (customer, supplier, dish) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, is_supplier, created_by) VALUES
            ($1, 'Klinik', true, false, $3), ($2, 'Tedarik', false, true, $3)",
    )
    .bind(customer)
    .bind(supplier)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, 'DSH-100', '100 MM DISH', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', false, $2)",
    )
    .bind(dish)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', 50, 'tcmb' FROM generate_series('2026-11-01'::date, '2026-12-31', '1 day') d",
    )
    .execute(db)
    .await
    .unwrap();
    World {
        admin,
        customer,
        supplier,
        dish,
    }
}

async fn sell(world: &World, quantity: u32, form_no: u32, pending: bool) -> (Uuid, Uuid) {
    let (id, line) = (Uuid::now_v7(), Uuid::now_v7());
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: day(20),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: line,
                    product_id: world.dish,
                    description: "DSH".to_owned(),
                    quantity,
                    unit_price: dec!(100),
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
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no,
                pending: if pending {
                    vec![PendingApproval {
                        line_id: line,
                        reason: PendingReason::PurchaseNotEntered,
                    }]
                } else {
                    Vec::new()
                },
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    (id, line)
}

async fn buy(world: &World, quantity: u32) -> Uuid {
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/purchase-invoices/{id}"),
            &PurchaseInvoiceInput {
                supplier_id: world.supplier,
                supplier_invoice_no: format!("A-{id}"),
                invoice_date: day(22),
                due_date: None,
                received_on: None,
                currency: Currency::Eur,
                import_file_id: None,
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.dish,
                    quantity,
                    unit_price: dec!(60),
                    vat_percent: dec!(5),
                    expiry_date: None,
                    lot_no: None,
                }],
            },
        )
        .await;
    let posted: dirhem_api_types::PurchaseInvoice = world
        .admin
        .post(
            &format!("/api/v1/purchase-invoices/{id}/post"),
            &serde_json::json!({}),
        )
        .await
        .json();
    posted.lines[0].lot_id.unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_pending_sale_is_matched_when_goods_arrive(db: PgPool) {
    let world = world(&db).await;
    let (invoice, line) = sell(&world, 5, 1, true).await;
    let pending: Vec<PendingSale> = world.admin.get("/api/v1/pending-sales").await.json();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].open_quantity, 5);
    // Faturanın kendi sayfası da eşlenmemiş (açık) miktarı gösterir.
    let pending_on_invoice = async || -> u32 {
        let invoice: SalesInvoice = world
            .admin
            .get(&format!("/api/v1/sales-invoices/{invoice}"))
            .await
            .json();
        invoice.lines[0].pending_quantity
    };
    assert_eq!(pending_on_invoice().await, 5);

    let lot = buy(&world, 10).await;
    let url = format!("/api/v1/pending-sales/{line}/match");
    let reply = world
        .admin
        .post(
            &url,
            &MatchPendingSale {
                lot_id: lot,
                quantity: 6,
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let left: Vec<PendingSale> = world
        .admin
        .post(
            &url,
            &MatchPendingSale {
                lot_id: lot,
                quantity: 3,
            },
        )
        .await
        .json();
    assert_eq!(left[0].open_quantity, 2);
    assert_eq!(pending_on_invoice().await, 2);
    let done: Vec<PendingSale> = world
        .admin
        .post(
            &url,
            &MatchPendingSale {
                lot_id: lot,
                quantity: 2,
            },
        )
        .await
        .json();
    assert!(done.is_empty());
    assert_eq!(pending_on_invoice().await, 0);

    let (on_hand, cogs): (i32, Decimal) = sqlx::query_as(
        "SELECT (SELECT quantity FROM lot_balances WHERE lot_id = $1),
                (SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
                   JOIN accounts a ON a.id = l.account_id WHERE a.code = '621')",
    )
    .bind(lot)
    .fetch_one(&db)
    .await
    .unwrap();
    // 5 adet × 60 EUR × 50 = 15.000 TL satılan malın maliyeti.
    assert_eq!((on_hand, cogs), (5, dec!(15000)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_vat_report_matches_the_ledger(db: PgPool) {
    let world = world(&db).await;
    buy(&world, 10).await;
    sell(&world, 4, 1, false).await;
    let report: VatReport = world
        .admin
        .get("/api/v1/reports/vat?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    // Satış 400 EUR × 50 = 20.000 TL matrah, 1.000 TL KDV; alış 600 EUR'nun KDV'si 1.500 TL.
    assert_eq!(report.output.len(), 1);
    assert_eq!(
        (
            report.output[0].percent,
            report.output[0].base_try,
            report.output[0].vat_try
        ),
        (dec!(5), dec!(20000), dec!(1000))
    );
    assert_eq!(report.input_total_try, dec!(1500));
    assert_eq!(report.payable_try, dec!(-500));
    let ledger: Decimal = sqlx::query_scalar(
        "SELECT sum(l.credit_try - l.debit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = '391'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(ledger, report.output_total_try);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_period_lock_needs_permission_and_stops_postings(db: PgPool) {
    let world = world(&db).await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let lock = PeriodLock {
        lock_date: Some(day(25)),
    };
    assert_eq!(
        employee
            .put("/api/v1/settings/period-lock", &lock)
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    // Ayarlar kaydedilmeden kilit konmaz.
    assert_eq!(
        world
            .admin
            .put("/api/v1/settings/period-lock", &lock)
            .await
            .status,
        StatusCode::CONFLICT
    );
    world
        .admin
        .put(
            "/api/v1/settings",
            &CompanySettings {
                legal_name: "Firma".to_owned(),
                tax_office: None,
                tax_no: None,
                address: None,
                phone: None,
                short_name: None,
                email: None,
                invoice_prefix: "KM".to_owned(),
                rate_kind: RateKind::Buying,
                rate_date_rule: RateDateRule::SameDay,
                expiry_warn_days: vec![180, 90],
                invoice_max_lines: 15,
                import_vat_deductible: true,
                reminders: Default::default(),
            },
        )
        .await;
    assert_eq!(
        world
            .admin
            .put("/api/v1/settings/period-lock", &lock)
            .await
            .status,
        StatusCode::NO_CONTENT
    );
    // 20.11'lik alış kilitli döneme düşer.
    let id = Uuid::now_v7();
    world
        .admin
        .put(
            &format!("/api/v1/purchase-invoices/{id}"),
            &PurchaseInvoiceInput {
                supplier_id: world.supplier,
                supplier_invoice_no: "K-1".to_owned(),
                invoice_date: day(20),
                due_date: None,
                received_on: None,
                currency: Currency::Eur,
                import_file_id: None,
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.dish,
                    quantity: 1,
                    unit_price: dec!(1),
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
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert!(reply.problem().title.contains("Dönem kilitli"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn void_forms_explain_gaps_in_form_numbers(db: PgPool) {
    let world = world(&db).await;
    buy(&world, 10).await;
    sell(&world, 1, 100, false).await;
    sell(&world, 1, 103, false).await;
    let reply = world
        .admin
        .post(
            "/api/v1/void-forms",
            &VoidFormInput {
                form_no: 101,
                reason: "yazıcı sıkıştı".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    // Kesilmiş faturanın numarası boşa çıkarılamaz.
    let reply = world
        .admin
        .post(
            "/api/v1/void-forms",
            &VoidFormInput {
                form_no: 100,
                reason: "deneme".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    // Aynı numara ikinci kez kaydedilmez; cevap bunu söyler ve ilk neden değişmez.
    let reply = world
        .admin
        .post(
            "/api/v1/void-forms",
            &VoidFormInput {
                form_no: 101,
                reason: "başka neden".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(
        reply.problem().errors[0].message,
        "Bu numara zaten boşa çıkarılmış."
    );
    let audited: i64 =
        sqlx::query_scalar("SELECT count(*) FROM audit_log WHERE entity_type = 'void_form'")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(audited, 1);
    let report: FormNumberReport = world.admin.get("/api/v1/reports/form-numbers").await.json();
    assert_eq!((report.from_no, report.to_no), (100, 103));
    assert_eq!(report.gaps, [102]);
    assert_eq!(report.voided.len(), 1);
    assert_eq!(report.voided[0].reason, "yazıcı sıkıştı");
    assert!(report.duplicates.is_empty());
}
