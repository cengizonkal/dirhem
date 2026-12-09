//! Stok raporları "bir ay" verisiyle (gün gün tablo `one_month/mod.rs`'te). Beklenen değerler
//! elle hesaplanmıştır.
//!
//! Partiler (birim maliyet EUR / TL):
//! - A açılış: 10 adet, 100 / 4.800; 17 Kasım'da 10'u satıldı → 0.
//! - A ithalat (16 Kasım): 10 adet, 110 / 5.500 (navlun dahil); 17 Kasım'da 2'si satıldı → 8.
//! - B açılış: 20 adet, 25 / 1.200; satış 4 + 2, sayım noksanı 1 → 13 (5'lik satış iptal).
//! - C açılış: 4 adet, 50 / 2.400; 26 Kasım'da imha → 0.
//!
//! 30 Kasım: A 8 × 110 = 880 EUR (44.000 TL), B 13 × 25 = 325 EUR (15.600 TL); toplam 1.205 EUR,
//! 59.600 TL (= 153). Kasım SMM: A 10 × 100 + 2 × 110 = 1.220 EUR (59.000 TL), B 6 × 25 = 150
//! EUR (7.200 TL); toplam 1.370 EUR, 66.200 TL (= 621).

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{Cell, ReportTable, Row};
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;

async fn report(client: &Client, url: &str) -> ReportTable {
    let reply = client.get(url).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{url}: {}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Satırın sayı hücreleri (sayı olmayanlar `None`), ilk sütun hariç.
fn amounts(row: &Row) -> Vec<Option<Decimal>> {
    row.cells.iter().skip(1).map(Cell::number).collect()
}

fn totals(table: &ReportTable) -> Vec<Option<Decimal>> {
    table
        .totals
        .as_ref()
        .expect("toplam satırı")
        .iter()
        .skip(1)
        .map(Cell::number)
        .collect()
}

fn label(cell: &Cell) -> &str {
    cell.label().unwrap_or_default()
}

fn labels(table: &ReportTable) -> Vec<&str> {
    table.rows.iter().map(|r| label(&r.cells[0])).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn stock_value_is_lot_quantity_times_lot_cost(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    let value = report(admin, "/api/v1/reports/stock-value?as_of=2026-11-30").await;
    assert_eq!(labels(&value), ["A", "B"]);
    assert_eq!(
        value.rows.iter().map(amounts).collect::<Vec<_>>(),
        [
            vec![
                None,
                None,
                Some(dec!(8)),
                Some(dec!(880.00)),
                Some(dec!(44000.00)),
                Some(dec!(73.0))
            ],
            vec![
                None,
                None,
                Some(dec!(13)),
                Some(dec!(325.00)),
                Some(dec!(15600.00)),
                Some(dec!(27.0))
            ],
        ]
    );
    assert_eq!(
        totals(&value),
        [
            None,
            None,
            Some(dec!(21)),
            Some(dec!(1205.00)),
            Some(dec!(59600.00)),
            None
        ]
    );
    // Kabul ölçütü: parti miktarı × parti maliyeti toplamı; TL'de defterdeki 153 bakiyesi.
    let (eur, try_): (Decimal, Decimal) = sqlx::query_as(
        "SELECT sum(b.quantity * l.unit_cost_eur), sum(b.quantity * l.unit_cost_try)
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((eur, try_), (dec!(1205), dec!(59600)));
    assert!(
        value
            .notes
            .iter()
            .any(|n| n.contains("(153)") && n.contains("59.600,00 TL")),
        "{:?}",
        value.notes
    );
    // Açılış partisi tahmini maliyetlidir: B'nin 325 EUR'su.
    assert!(value.notes.iter().any(|n| n.contains("325,00 EUR")));

    // Parti kırılımı: A'nın açılış partisi bitti; ithalat partisi navlunla 110 EUR.
    let lots = report(admin, "/api/v1/reports/stock-value?as_of=2026-11-30&by=lot").await;
    assert_eq!(labels(&lots), ["A", "B"]);
    assert_eq!(
        lots.rows[0].cells[4..9]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        [
            Some(dec!(8)),
            Some(dec!(110)),
            Some(dec!(5500)),
            Some(dec!(880.00)),
            Some(dec!(44000.00))
        ]
    );
    assert_eq!(lots.rows[0].cells[9], Cell::Empty);
    assert_eq!(lots.rows[1].cells[9], Cell::text("Tahmini maliyet"));
    assert_eq!(
        totals(&lots)[3..8],
        [
            Some(dec!(21)),
            None,
            None,
            Some(dec!(1205.00)),
            Some(dec!(59600.00))
        ]
    );

    // Marka kırılımı: ürünlerin markası yok.
    let brands = report(
        admin,
        "/api/v1/reports/stock-value?as_of=2026-11-30&by=brand",
    )
    .await;
    assert_eq!(labels(&brands), ["Markasız"]);
    assert_eq!(
        amounts(&brands.rows[0]),
        [
            Some(dec!(2)),
            Some(dec!(21)),
            Some(dec!(1205.00)),
            Some(dec!(59600.00)),
            Some(dec!(100.0))
        ]
    );

    // Geçmiş gün (16 Kasım akşamı, satışlardan önce): hareketlerden geri hesap.
    // A 10 × 100 + 10 × 110 = 2.100 EUR (48.000 + 55.000 TL), B 500 EUR, C 200 EUR;
    // TL toplamı o günkü 153 bakiyesi: 81.600 + 50.000 + 5.000.
    let past = report(admin, "/api/v1/reports/stock-value?as_of=2026-11-16").await;
    assert_eq!(labels(&past), ["A", "B", "C"]);
    assert_eq!(
        totals(&past)[2..5],
        [Some(dec!(44)), Some(dec!(2800.00)), Some(dec!(136600.00))]
    );
    assert!(past.notes.iter().any(|n| n.contains("136.600,00 TL")));
    let before = report(admin, "/api/v1/reports/stock-value?as_of=2026-10-31").await;
    assert!(before.rows.is_empty());

    // Ürün ve marka süzgeçleri.
    let b_only = report(
        admin,
        &format!(
            "/api/v1/reports/stock-value?as_of=2026-11-30&product_id={}",
            world.b
        ),
    )
    .await;
    assert_eq!(labels(&b_only), ["B"]);
    let no_brand = report(
        admin,
        "/api/v1/reports/stock-value?as_of=2026-11-30&brand=Vitrolife",
    )
    .await;
    assert!(no_brand.rows.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn turnover_and_dead_stock_follow_the_month(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    // --- Devir hızı, Kasım, EUR ---
    // Dönem başı (31 Ekim) stok yok. A: ortalama 440, 1.220 ÷ 440 = 2,77 kat, 440 × 30 ÷
    // 1.220 = 10,8 gün. B: ortalama 162,5, 150 ÷ 162,5 = 0,92 kat, 32,5 gün.
    let eur = report(
        admin,
        "/api/v1/reports/stock-turnover?from=2026-11-01&to=2026-11-30",
    )
    .await;
    assert_eq!(labels(&eur), ["A", "B"]);
    assert_eq!(
        eur.rows.iter().map(amounts).collect::<Vec<_>>(),
        [
            vec![
                None,
                Some(dec!(12)),
                Some(dec!(1220.00)),
                Some(dec!(0)),
                Some(dec!(880.00)),
                Some(dec!(440.00)),
                Some(dec!(2.77)),
                Some(dec!(11))
            ],
            vec![
                None,
                Some(dec!(6)),
                Some(dec!(150.00)),
                Some(dec!(0)),
                Some(dec!(325.00)),
                Some(dec!(162.50)),
                Some(dec!(0.92)),
                Some(dec!(33))
            ],
        ]
    );
    // Toplam SMM 621'in EUR karşılığıdır (1.370).
    assert_eq!(
        totals(&eur),
        [
            None,
            Some(dec!(18)),
            Some(dec!(1370.00)),
            Some(dec!(0)),
            Some(dec!(1205.00)),
            Some(dec!(602.50)),
            Some(dec!(2.27)),
            Some(dec!(13))
        ]
    );

    // TL: SMM toplamı defterdeki 621 (66.200); 29.800 ortalama, 2,22 kat, 13,5 → 14 gün.
    let try_ = report(
        admin,
        "/api/v1/reports/stock-turnover?from=2026-11-01&to=2026-11-30&currency=TRY",
    )
    .await;
    assert_eq!(
        totals(&try_),
        [
            None,
            Some(dec!(18)),
            Some(dec!(66200.00)),
            Some(dec!(0)),
            Some(dec!(59600.00)),
            Some(dec!(29800.00)),
            Some(dec!(2.22)),
            Some(dec!(14))
        ]
    );
    assert_eq!(
        amounts(&try_.rows[0])[2..],
        [
            Some(dec!(59000.00)),
            Some(dec!(0)),
            Some(dec!(44000.00)),
            Some(dec!(22000.00)),
            Some(dec!(2.68)),
            Some(dec!(11))
        ]
    );

    // 2–30 Kasım: dönem başı 1 Kasım akşamı (açılış stoğu 1.700 EUR); C satılmadan imha
    // edildi: devir 0, gün yok.
    let later = report(
        admin,
        "/api/v1/reports/stock-turnover?from=2026-11-02&to=2026-11-30",
    )
    .await;
    assert_eq!(labels(&later), ["A", "B", "C"]);
    assert_eq!(
        amounts(&later.rows[2]),
        [
            None,
            Some(dec!(0)),
            Some(dec!(0)),
            Some(dec!(200.00)),
            Some(dec!(0)),
            Some(dec!(100.00)),
            Some(dec!(0)),
            None
        ]
    );
    // 1.370 ÷ 1.452,5 = 0,94 kat; 1.452,5 × 29 ÷ 1.370 = 30,7 gün.
    assert_eq!(
        totals(&later)[3..],
        [
            Some(dec!(1700.00)),
            Some(dec!(1205.00)),
            Some(dec!(1452.50)),
            Some(dec!(0.94)),
            Some(dec!(31))
        ]
    );
    let brands = report(
        admin,
        "/api/v1/reports/stock-turnover?from=2026-11-01&to=2026-11-30&by=brand",
    )
    .await;
    assert_eq!(labels(&brands), ["Markasız"]);

    // --- Ölü stok ---
    // 30 Kasım: her şey yeni.
    let now = report(admin, "/api/v1/reports/dead-stock?as_of=2026-11-30").await;
    assert!(now.rows.is_empty());
    assert_eq!(now.title, "Ölü stok · 180 gün");
    // 17 Şubat 2027, 90 gün: A'nın son çıkışı 17 Kasım (92 gün); B'ninki 20 Kasım (89 gün;
    // 29 Kasım sayım noksanı çıkış sayılmaz).
    let feb = report(admin, "/api/v1/reports/dead-stock?as_of=2027-02-17&by=90").await;
    assert_eq!(labels(&feb), ["A"]);
    assert_eq!(feb.rows[0].cells[2], Cell::Date(one_month::day(17)));
    assert_eq!(
        amounts(&feb.rows[0])[2..],
        [
            Some(dec!(92)),
            Some(dec!(8)),
            Some(dec!(880.00)),
            Some(dec!(44000.00))
        ]
    );
    // 1 Haziran 2027, 180 gün: ikisi de (196 ve 193 gün); 365 günde hiçbiri.
    let june = report(admin, "/api/v1/reports/dead-stock?as_of=2027-06-01").await;
    assert_eq!(labels(&june), ["A", "B"]);
    assert_eq!(june.rows[1].cells[3].number(), Some(dec!(193)));
    assert_eq!(
        totals(&june)[3..],
        [Some(dec!(21)), Some(dec!(1205.00)), Some(dec!(59600.00))]
    );
    let year = report(admin, "/api/v1/reports/dead-stock?as_of=2027-06-01&by=365").await;
    assert!(year.rows.is_empty());
    let bad = admin.get("/api/v1/reports/dead-stock?by=45").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);

    // --- Excel ve izin ---
    for key in ["stock-value", "stock-turnover", "dead-stock"] {
        let file = admin
            .get(&format!(
                "/api/v1/reports/{key}/xlsx?from=2026-11-01&to=2026-11-30&as_of=2026-11-30"
            ))
            .await;
        assert_eq!(file.status, StatusCode::OK, "{key}");
        assert!(file.body.starts_with(b"PK"), "{key}");
    }
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    for key in ["stock-value", "stock-turnover", "dead-stock"] {
        let reply = employee.get(&format!("/api/v1/reports/{key}")).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{key}");
    }
}
