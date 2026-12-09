//! Rapor çatısı: katalog, sorgu doğrulaması, Excel; örnek olarak ciro "bir ay" verisiyle.

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{Cell, ReportInfo, ReportTable};
use rust_decimal::dec;
use sqlx::PgPool;

fn numbers(table: &ReportTable, column: usize) -> Vec<rust_decimal::Decimal> {
    table
        .rows
        .iter()
        .filter_map(|r| r.cells.get(column).and_then(Cell::number))
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn turnover_matches_the_month_and_exports_to_excel(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    // Kasım: 600 = 101.000 TL; EUR karşılığı 1.800 + 160 + 60 (iptal edilen fatura düşer).
    let eur: ReportTable = admin
        .get("/api/v1/reports/turnover?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    assert_eq!(numbers(&eur, 2), [dec!(2020.00)]);
    assert_eq!(eur.rows[0].cells[0], Cell::text("Kasım 2026"));
    assert_eq!(eur.subtitle, "01.11.2026 – 30.11.2026 · EUR");
    let try_: ReportTable = admin
        .get("/api/v1/reports/turnover?from=2026-11-01&to=2026-11-30&currency=TRY&by=customer")
        .await
        .json();
    assert_eq!(numbers(&try_, 2), [dec!(98000.00), dec!(3000.00)]);
    assert_eq!(
        try_.totals.as_ref().and_then(|t| t[2].number()),
        Some(dec!(101000.00))
    );
    assert!(matches!(&try_.rows[0].cells[0], Cell::Link { text, .. } if text == "K1 Tüp Bebek"));

    // Müşteri süzgeci.
    let k2: ReportTable = admin
        .get(&format!(
            "/api/v1/reports/turnover?from=2026-11-01&to=2026-11-30&currency=TRY&customer_id={}",
            world.k2
        ))
        .await
        .json();
    assert_eq!(numbers(&k2, 2), [dec!(3000.00)]);

    // Excel aynı tablodan.
    let file = admin
        .get("/api/v1/reports/turnover/xlsx?from=2026-11-01&to=2026-11-30")
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert!(file.body.starts_with(b"PK"));

    // Doğrulama ve bilinmeyen rapor.
    let bad = admin
        .get("/api/v1/reports/turnover?currency=GBP&by=planet&from=2026-12-01&to=2026-11-01")
        .await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    let fields: Vec<String> = bad.problem().errors.into_iter().map(|e| e.field).collect();
    assert_eq!(fields, ["currency", "by", "to"]);
    assert_eq!(
        admin.get("/api/v1/reports/yok").await.status,
        StatusCode::NOT_FOUND
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn employees_see_only_reports_without_cost(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    let all: Vec<ReportInfo> = admin.get("/api/v1/reports").await.json();
    let visible: Vec<ReportInfo> = employee.get("/api/v1/reports").await.json();
    assert!(all.iter().any(|r| r.key == "turnover"));
    assert!(visible.iter().all(|r| !r.needs_cost));
    for report in all.iter().filter(|r| r.needs_cost) {
        let reply = employee
            .get(&format!("/api/v1/reports/{}", report.key))
            .await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{}", report.key);
    }
}

/// `by` seçeneğinin etiketi katalogdan gelir: gerçek kırılımda "Kırılım"; ilk N, sıralama ya da
/// gün eşiği seçtiren raporda seçeneğin kendi adı.
#[sqlx::test(migrations = "../../migrations")]
async fn the_by_option_is_labelled_for_what_it_chooses(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let all: Vec<ReportInfo> = admin.get("/api/v1/reports").await.json();
    let label = |key: &str| {
        all.iter()
            .find(|r| r.key == key)
            .map(|r| r.breakdown_label.clone())
            .unwrap_or_else(|| panic!("{key} katalogda yok"))
    };
    assert_eq!(label("turnover"), "Kırılım");
    assert_eq!(label("aging"), "Kırılım");
    assert_eq!(label("customer-concentration"), "Gösterilen müşteri");
    assert_eq!(label("top-products"), "Sıralama");
    assert_eq!(label("dead-stock"), "Çıkışsız geçen süre");
    // Seçenekli her raporun etiketi dolu.
    for report in all.iter().filter(|r| !r.breakdowns.is_empty()) {
        assert!(!report.breakdown_label.is_empty(), "{}", report.key);
    }
}
