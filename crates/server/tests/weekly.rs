//! Haftalık özet testleri (Faz 3 3.4).

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    BackupState, CancelSalesInvoice, GenerateWeeklyReport, MoneyAccountInput, MoneyAccountKind,
    PendingApproval, PendingReason, PostSalesInvoice, SalesInvoiceInput, SalesLineInput,
    WeeklyReport, WeeklyReportSummary,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Duration};
use uuid::Uuid;

struct World {
    admin: Client,
    staff: Client,
    user: Uuid,
    customer: Uuid,
    dish: Uuid,
    medium: Uuid,
    till: Uuid,
    /// Firmanın saatine göre bugün.
    today: Date,
}

async fn world(db: &PgPool) -> World {
    let admin = Client::signed_in(db, "ali", "Yönetici").await;
    let staff = Client::signed_in(db, "ece", "Çalışan").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE username = 'ali'")
        .fetch_one(db)
        .await
        .unwrap();
    let today: Date = sqlx::query_scalar("SELECT (now() AT TIME ZONE 'Europe/Nicosia')::date")
        .fetch_one(db)
        .await
        .unwrap();
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, 'EUR', 'buying', 50, 'tcmb'
           FROM generate_series($1 - 40, $1 + 40, '1 day'::interval) d",
    )
    .bind(today)
    .execute(db)
    .await
    .unwrap();
    let (customer, dish, medium) = (Uuid::now_v7(), Uuid::now_v7(), Uuid::now_v7());
    sqlx::query(
        "INSERT INTO parties (id, name, is_customer, created_by) VALUES ($1, 'Işık Tüp Bebek', true, $2)",
    )
    .bind(customer)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked,
                               reorder_level, created_by)
         VALUES ($1, 'DSH-100', '100 MM DISH', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', true, 10, $3),
                ($2, 'MED-1', 'KÜLTÜR BESİYERİ', (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', true, NULL, $3)",
    )
    .bind(dish)
    .bind(medium)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    // 6 adet, SKT 60 gün sonra; maliyeti 10 EUR.
    let lot = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                           cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur)
         VALUES ($1, $2, $3 + 60, 'opening', $1, $3 - 30, 'EUR', 10, 500, 10)",
    )
    .bind(lot)
    .bind(dish)
    .bind(today)
    .execute(db)
    .await
    .unwrap();
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try, unit_cost_eur,
                                      source_type, source_id, moved_on, created_by)
         VALUES ($1, $2, 'opening', 6, 500, 10, 'opening', $2, $3 - 30, $4)",
    )
    .bind(Uuid::now_v7())
    .bind(lot)
    .bind(today)
    .bind(user)
    .execute(db)
    .await
    .unwrap();
    let till = Uuid::now_v7();
    admin
        .put(
            &format!("/api/v1/money-accounts/{till}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "Banka EUR".to_owned(),
                currency: Currency::Eur,
                iban: None,
                is_active: true,
            },
        )
        .await;
    World {
        admin,
        staff,
        user,
        customer,
        dish,
        medium,
        till,
        today,
    }
}

/// Bugünün tarihli, kesinleşmiş satış faturası; `pending` ise stoksuz satır onaylanır.
async fn sell(
    world: &World,
    product: Uuid,
    quantity: u32,
    price: Decimal,
    form_no: u32,
    pending: bool,
) -> Uuid {
    let (id, line) = (Uuid::now_v7(), Uuid::now_v7());
    world
        .admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: world.customer,
                invoice_date: world.today,
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![SalesLineInput {
                    id: line,
                    product_id: product,
                    description: "kalem".to_owned(),
                    quantity,
                    unit_price: price,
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
                        reason: PendingReason::ToBeProduced,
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
    id
}

async fn collect(db: &PgPool, world: &World, amount: Decimal) {
    sqlx::query(
        "INSERT INTO payments (id, status, payment_no, direction, party_id, payment_date, method,
                               money_account_id, currency, amount, rate_try, eur_rate_try,
                               amount_try, amount_eur, created_by, posted_at, posted_by)
         VALUES ($1, 'posted', $2, 'in', $3, $4, 'transfer', $5, 'EUR', $6, 50, 50, $6 * 50, $6,
                 $7, now(), $7)",
    )
    .bind(Uuid::now_v7())
    .bind(format!("T-{}", Uuid::now_v7()))
    .bind(world.customer)
    .bind(world.today)
    .bind(world.till)
    .bind(amount)
    .bind(world.user)
    .execute(db)
    .await
    .unwrap();
}

/// Bu haftayı "geçen hafta" sayan özet: gelecek pazartesinin haftası.
fn next_week(world: &World) -> GenerateWeeklyReport {
    GenerateWeeklyReport {
        date: Some(world.today + Duration::days(7)),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_summary_reports_last_week(db: PgPool) {
    let world = world(&db).await;
    // 2 × 100 EUR (maliyet 2 × 10), stoksuz 1 × 50 EUR, iptal edilen 1 × 30 EUR.
    sell(&world, world.dish, 2, dec!(100), 1, false).await;
    sell(&world, world.medium, 1, dec!(50), 2, true).await;
    let cancelled = sell(&world, world.dish, 1, dec!(30), 3, false).await;
    let reply = world
        .admin
        .post(
            &format!("/api/v1/sales-invoices/{cancelled}/cancel"),
            &CancelSalesInvoice {
                reason: "Müşteri vazgeçti".to_owned(),
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    collect(&db, &world, dec!(100)).await;

    let reply = world
        .admin
        .post("/api/v1/weekly-reports/generate", &next_week(&world))
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let report: WeeklyReport = reply.json();
    let monday = report.week_start;
    assert_eq!(monday.weekday(), time::Weekday::Monday);
    assert!(report.period_start <= world.today && world.today <= report.period_end);
    assert_eq!(report.as_of, monday);

    // Ciro: iptal edilen hariç, KDV hariç.
    assert_eq!(report.sales.total_eur, dec!(250));
    assert_eq!(report.sales.count, 2);
    assert_eq!(report.sales.by_currency[0].currency, Currency::Eur);
    assert_eq!(report.collections.total_eur, dec!(100));
    // Kâr: 250 − 20; stoğu bekleyen satırın maliyeti henüz yok.
    let profit = report.profit.clone().unwrap();
    assert_eq!(
        (profit.revenue_eur, profit.cost_eur, profit.profit_eur),
        (dec!(250), dec!(20), dec!(230))
    );
    assert_eq!(profit.unmatched_lines, 1);
    // Vadesi bugün olan faturalar pazartesi itibarıyla gecikmiştir.
    assert_eq!(report.overdue.len(), 2);
    assert_eq!(report.overdue_totals.total_eur, dec!(262.5));
    assert!(report.due_this_week.is_empty());
    // SKT'si 60 gün sonra olan parti, kritik seviyenin altındaki ürün (4 / 10).
    assert_eq!(report.expiry_warn_days, [180, 90]);
    assert_eq!(report.expiring_lots.len(), 1);
    assert_eq!(report.expiring_lots[0].quantity, 4);
    assert_eq!(report.low_stock.len(), 1);
    assert_eq!(
        (
            report.low_stock[0].on_hand,
            report.low_stock[0].reorder_level
        ),
        (4, 10)
    );
    // İptal ve nedeni; stoğu bekleyen satış.
    assert_eq!(report.cancellations.len(), 1);
    assert_eq!(report.cancellations[0].reason, "Müşteri vazgeçti");
    assert!(report.cancellations[0].is_sale);
    assert_eq!(report.pending_sales.len(), 1);
    assert_eq!(report.pending_sales[0].open_quantity, 1);
    // Yedek dizini tanımlı değil.
    assert_eq!(report.backup.state, BackupState::Unknown);

    // Liste ve haftanın herhangi bir günüyle açma.
    let list: Vec<WeeklyReportSummary> = world.staff.get("/api/v1/weekly-reports").await.json();
    assert_eq!(list.len(), 1);
    assert_eq!(list[0].week_start, monday);
    assert_eq!(list[0].sales_eur, dec!(250));
    assert!(!list[0].is_current);
    let wednesday = monday + Duration::days(2);
    let again: WeeklyReport = world
        .admin
        .get(&format!("/api/v1/weekly-reports/{wednesday}"))
        .await
        .json();
    assert_eq!(again, report);
    assert_eq!(
        world
            .admin
            .get(&format!(
                "/api/v1/weekly-reports/{}",
                monday + Duration::days(7)
            ))
            .await
            .status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn profit_is_shown_only_to_cost_view(db: PgPool) {
    let world = world(&db).await;
    sell(&world, world.dish, 2, dec!(100), 1, false).await;
    // Çalışan özeti üretemez; görürken kâr çıkarılmıştır.
    assert_eq!(
        world
            .staff
            .post("/api/v1/weekly-reports/generate", &next_week(&world))
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    let report: WeeklyReport = world
        .admin
        .post("/api/v1/weekly-reports/generate", &next_week(&world))
        .await
        .json();
    assert!(report.profit.is_some());
    let url = format!("/api/v1/weekly-reports/{}", report.week_start);
    let seen: WeeklyReport = world.staff.get(&url).await.json();
    assert_eq!(seen.profit, None);
    assert_eq!(seen.sales.total_eur, dec!(200));
    let body = String::from_utf8(world.staff.get(&url).await.body).unwrap();
    assert!(!body.contains("cost_eur"), "{body}");
    let mine: WeeklyReport = world.admin.get(&url).await.json();
    assert_eq!(mine.profit.unwrap().profit_eur, dec!(180));
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_same_week_is_stored_once(db: PgPool) {
    let world = world(&db).await;
    let first: WeeklyReport = world
        .admin
        .post(
            "/api/v1/weekly-reports/generate",
            &GenerateWeeklyReport::default(),
        )
        .await
        .json();
    // Tarih verilmezse bugünün haftası; vade ve SKT bugüne göre.
    assert_eq!(first.as_of, world.today);
    assert!(first.week_start <= world.today);
    assert_eq!(first.collections.total_eur, Decimal::ZERO);

    // Arada geçen haftaya tahsilat girilir, özet yeniden üretilir: tek kayıt kalır, yenilenir.
    let last_week = world.today - Duration::days(7);
    sqlx::query(
        "INSERT INTO payments (id, status, payment_no, direction, party_id, payment_date, method,
                               money_account_id, currency, amount, rate_try, eur_rate_try,
                               amount_try, amount_eur, created_by, posted_at, posted_by)
         VALUES ($1, 'posted', 'T-1', 'in', $2, $3, 'transfer', $4, 'EUR', 75, 50, 50, 3750, 75,
                 $5, now(), $5)",
    )
    .bind(Uuid::now_v7())
    .bind(world.customer)
    .bind(last_week)
    .bind(world.till)
    .bind(world.user)
    .execute(&db)
    .await
    .unwrap();
    let second: WeeklyReport = world
        .admin
        .post(
            "/api/v1/weekly-reports/generate",
            &GenerateWeeklyReport {
                date: Some(world.today),
            },
        )
        .await
        .json();
    assert_eq!(second.week_start, first.week_start);
    assert_eq!(second.collections.total_eur, dec!(75));
    let rows: Vec<(Date, serde_json::Value)> =
        sqlx::query_as("SELECT week_start, content FROM weekly_reports")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(rows.len(), 1);
    let stored: Decimal = rows[0].1["collections"]["total_eur"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(stored, dec!(75));
    let list: Vec<WeeklyReportSummary> = world.admin.get("/api/v1/weekly-reports").await.json();
    assert_eq!(list.len(), 1);
    assert!(list[0].is_current);

    // Zamanlanmış çalıştırma da aynı kaydı yeniler ve sonucunu job_runs'a yazar; yedek dizini
    // verilirse en yeni yedeğin zamanı okunur.
    let dir = std::env::temp_dir().join(format!("dirhem-weekly-test-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    std::fs::write(dir.join("dirhem-20261124-023000.dump"), b"x").unwrap();
    let message = dirhem_server::weekly::run_job(&db, Some(world.today), Some(&dir))
        .await
        .unwrap();
    assert!(message.starts_with("Haftalık özet hazırlandı"), "{message}");
    let report: WeeklyReport = world
        .admin
        .get(&format!("/api/v1/weekly-reports/{}", world.today))
        .await
        .json();
    assert_eq!(report.backup.state, BackupState::Ok);
    assert_eq!(
        report.backup.file_name.as_deref(),
        Some("dirhem-20261124-023000.dump")
    );
    assert!(report.backup.last_backup_at.is_some());
    let runs: Vec<(String, bool)> = sqlx::query_as("SELECT job, ok FROM job_runs")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(runs, [("weekly.report".to_owned(), true)]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM weekly_reports")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 1);
    // Boş yedek dizini: yedek yok.
    std::fs::remove_file(dir.join("dirhem-20261124-023000.dump")).unwrap();
    let report = dirhem_server::weekly::generate(&db, Some(world.today), Some(&dir))
        .await
        .unwrap();
    assert_eq!(report.backup.state, BackupState::Missing);
    std::fs::remove_dir_all(dir).unwrap();
}
