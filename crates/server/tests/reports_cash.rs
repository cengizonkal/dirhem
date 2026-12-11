//! Kur ve nakit raporları "bir ay" verisiyle (gün gün tablo `one_month/mod.rs`'te). Beklenen
//! değerler elle hesaplanmıştır.
//!
//! Ayın üstüne bu dosyada eklenenler:
//!
//! | Gün | İş | Beklenen |
//! |---|---|---|
//! | 1 | Açılış kalemleri: K2 ESK-1 2.000 TL (vade 01.08), K1 ESK-2 500 EUR (vade 15.12), Lab GmbH'ye ESK-3 300 EUR borç (vade 31.10) | açık alacak EUR 668, TL 5.480 |
//! | 20 | Lab GmbH'den yerel alış: 2 A × 100 EUR (kur 50), vade 20.12 | 320 A 10.000 |
//! | 26 | Lab GmbH'ye 100 EUR havale (kur 51) → alışın yarısı | 656 B 100; banka −100 EUR (5.100 TL) |
//!
//! Kur farkı: INV-77 avansı 2.000 kâr (16.), havale 100 zarar (26.), çek 890 kâr (28.; çekin
//! kur farkı bankada tahsil edildiği gün çıkar, PLAN.md 4.2).
//! Banka: açılış 5.000 EUR (240.000 TL); giriş 1.000 + 890 EUR (50.000 + 45.390 TL); çıkış
//! 1.000 + 100 EUR (48.000 + 5.100 TL); kapanış 5.790 EUR (282.290 TL).

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::*;
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::{Date, Month};
use uuid::Uuid;

use one_month::{OneMonth, day};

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

/// Satırın sayı hücreleri (boş hücreler `None`), ilk sütun hariç.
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

fn href(cell: &Cell) -> &str {
    match cell {
        Cell::Link { href, .. } => href,
        _ => "",
    }
}

fn date(year: i32, month: Month, day: u8) -> Date {
    Date::from_calendar_date(year, month, day).unwrap()
}

async fn ok<T: serde::de::DeserializeOwned>(reply: common::Reply) -> T {
    assert!(
        reply.status.is_success(),
        "{}: {}",
        reply.status,
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

/// Ayın üstüne açılış kalemleri, yerel alış ve kısmi ödeme (tablo dosyanın başında).
/// Alışın ve ödemenin kimliklerini döndürür.
async fn extras(world: &OneMonth) -> (Uuid, Uuid) {
    let admin = &world.admin;
    let item = |party: Uuid, direction, no: &str, doc: Date, due: Date, currency, amount| {
        OpeningItemInput {
            id: Uuid::now_v7(),
            party_id: party,
            direction,
            doc_no: Some(no.to_owned()),
            doc_date: doc,
            due_date: due,
            currency,
            amount,
        }
    };
    let _: OpeningStatus = ok(admin
        .post(
            "/api/v1/opening/items",
            &OpeningItemsInput {
                id: Uuid::now_v7(),
                as_of: day(1),
                items: vec![
                    item(
                        world.k2,
                        OpeningDirection::Receivable,
                        "ESK-1",
                        date(2026, Month::July, 1),
                        date(2026, Month::August, 1),
                        Currency::Try,
                        dec!(2000),
                    ),
                    item(
                        world.k1,
                        OpeningDirection::Receivable,
                        "ESK-2",
                        date(2026, Month::October, 15),
                        date(2026, Month::December, 15),
                        Currency::Eur,
                        dec!(500),
                    ),
                    item(
                        world.supplier,
                        OpeningDirection::Payable,
                        "ESK-3",
                        date(2026, Month::October, 1),
                        date(2026, Month::October, 31),
                        Currency::Eur,
                        dec!(300),
                    ),
                ],
            },
        )
        .await)
    .await;

    let bill = Uuid::now_v7();
    let _: PurchaseInvoice = ok(admin
        .put(
            &format!("/api/v1/purchase-invoices/{bill}"),
            &PurchaseInvoiceInput {
                supplier_id: world.supplier,
                supplier_invoice_no: "LOC-5".to_owned(),
                invoice_date: day(20),
                due_date: Some(date(2026, Month::December, 20)),
                received_on: None,
                currency: Currency::Eur,
                import_file_id: None,
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: world.a,
                    quantity: 2,
                    unit_price: dec!(100),
                    vat_percent: Decimal::ZERO,
                    expiry_date: None,
                    lot_no: None,
                }],
            },
        )
        .await)
    .await;
    let _: PurchaseInvoice = ok(admin
        .post(
            &format!("/api/v1/purchase-invoices/{bill}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;

    let paid = Uuid::now_v7();
    let _: Payment = ok(admin
        .put(
            &format!("/api/v1/payments/{paid}"),
            &PaymentInput {
                direction: PaymentDirection::Out,
                party_id: world.supplier,
                payment_date: day(26),
                method: PaymentMethod::Transfer,
                money_account_id: Some(world.bank),
                cheque: None,
                currency: Currency::Eur,
                amount: dec!(100),
                conversion_rate: None,
                import_file_id: None,
                notes: None,
                allocations: vec![AllocationInput {
                    id: None,
                    document_id: bill,
                    settled_amount: dec!(100),
                }],
            },
        )
        .await)
    .await;
    let _: Payment = ok(admin
        .post(
            &format!("/api/v1/payments/{paid}/post"),
            &serde_json::json!({}),
        )
        .await)
    .await;
    (bill, paid)
}

/// Açık kalemler listesinin (`GET /api/v1/open-items`) para birimi bazında toplamı.
async fn open_item_totals(admin: &Client, direction: &str) -> Vec<(Currency, Decimal)> {
    let items: Vec<OpenItem> = admin
        .get(&format!("/api/v1/open-items?direction={direction}"))
        .await
        .json();
    let mut totals: Vec<(Currency, Decimal)> = Vec::new();
    for item in items {
        match totals.iter_mut().find(|(c, _)| *c == item.currency) {
            Some((_, sum)) => *sum += item.open_amount,
            None => totals.push((item.currency, item.open_amount)),
        }
    }
    totals.sort_by_key(|(c, _)| c.code());
    totals
}

/// Yaşlandırmanın para birimi ara toplamları: (para birimi, toplam).
fn aging_subtotals(table: &ReportTable) -> Vec<(Currency, Decimal)> {
    let last = table.columns.len() - 1;
    let currency = table
        .columns
        .iter()
        .position(|c| c.label == "Para birimi")
        .unwrap();
    let mut list: Vec<(Currency, Decimal)> = table
        .rows
        .iter()
        .filter(|r| r.emphasis)
        .map(|r| {
            let code = label(&r.cells[currency]);
            let currency = match code {
                "EUR" => Currency::Eur,
                "TRY" => Currency::Try,
                other => panic!("para birimi {other}"),
            };
            (currency, r.cells[last].number().unwrap())
        })
        .collect();
    list.sort_by_key(|(c, _)| c.code());
    list
}

#[sqlx::test(migrations = "../../migrations")]
async fn fx_differences_and_cash_flow_follow_the_month(db: PgPool) {
    let world = one_month::build(&db).await;
    let (_, paid) = extras(&world).await;
    let admin = &world.admin;
    let inv77: Uuid =
        sqlx::query_scalar("SELECT id FROM purchase_invoices WHERE supplier_invoice_no = 'INV-77'")
            .fetch_one(&db)
            .await
            .unwrap();

    // --- Kur farkı, belge bazında ---
    let fx = report(
        admin,
        "/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-30",
    )
    .await;
    let documents: Vec<(Date, &str, &str, Vec<Option<Decimal>>)> = fx
        .rows
        .iter()
        .map(|r| {
            let Cell::Date(date) = r.cells[0] else {
                panic!("tarih")
            };
            (
                date,
                href(&r.cells[1]),
                label(&r.cells[2]),
                r.cells[4..].iter().map(Cell::number).collect(),
            )
        })
        .collect();
    let inv77_href = format!("/alis/{inv77}");
    let paid_href = format!("/odeme/{paid}");
    assert_eq!(
        documents,
        [
            (
                day(16),
                inv77_href.as_str(),
                "Lab GmbH",
                vec![Some(dec!(2000.00)), Some(dec!(0.00)), Some(dec!(2000.00))]
            ),
            (
                day(26),
                paid_href.as_str(),
                "Lab GmbH",
                vec![Some(dec!(0.00)), Some(dec!(100.00)), Some(dec!(-100.00))]
            ),
            (
                day(28),
                "/cekler",
                "K1 Tüp Bebek",
                vec![Some(dec!(890.00)), Some(dec!(0.00)), Some(dec!(890.00))]
            ),
        ]
    );
    assert_eq!(label(&fx.rows[0].cells[1]), "Alış faturası INV-77");
    assert_eq!(label(&fx.rows[2].cells[1]), "Çek İş Bankası 000123");
    // Toplam: 646 = 2.890, 656 = 100 (yevmiyeyle aynı).
    assert_eq!(
        totals(&fx)[3..],
        [Some(dec!(2890.00)), Some(dec!(100.00)), Some(dec!(2790.00))]
    );
    assert_eq!(fx.columns[4].label, "Kâr (646, TL)");
    assert_eq!(fx.columns[5].label, "Zarar (656 / 780, TL)");

    // Cari bazında: net büyükten küçüğe.
    let by_party = report(
        admin,
        "/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-30&by=party",
    )
    .await;
    let parties: Vec<(&str, Vec<Option<Decimal>>)> = by_party
        .rows
        .iter()
        .map(|r| (label(&r.cells[0]), amounts(r)))
        .collect();
    assert_eq!(
        parties,
        [
            (
                "Lab GmbH",
                vec![
                    Some(dec!(2)),
                    Some(dec!(2000.00)),
                    Some(dec!(100.00)),
                    Some(dec!(1900.00))
                ]
            ),
            (
                "K1 Tüp Bebek",
                vec![
                    Some(dec!(1)),
                    Some(dec!(890.00)),
                    Some(dec!(0.00)),
                    Some(dec!(890.00))
                ]
            ),
        ]
    );
    assert_eq!(
        totals(&by_party),
        [
            Some(dec!(3)),
            Some(dec!(2890.00)),
            Some(dec!(100.00)),
            Some(dec!(2790.00))
        ]
    );
    let by_month = report(
        admin,
        "/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-30&by=month",
    )
    .await;
    assert_eq!(label(&by_month.rows[0].cells[0]), "Kasım 2026");
    assert_eq!(by_month.rows.len(), 1);
    // Tedarikçi süzgeci ve kur farkı olmayan dönem.
    let supplier = report(
        admin,
        &format!(
            "/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-30&supplier_id={}",
            world.supplier
        ),
    )
    .await;
    assert_eq!(
        totals(&supplier)[3..],
        [Some(dec!(2000.00)), Some(dec!(100.00)), Some(dec!(1900.00))]
    );
    let quiet = report(
        admin,
        "/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-15",
    )
    .await;
    assert!(quiet.rows.is_empty());

    // --- Nakit akışı ---
    let eur = report(
        admin,
        "/api/v1/reports/cash-flow?from=2026-11-01&to=2026-11-30",
    )
    .await;
    assert_eq!(eur.rows.len(), 1);
    assert_eq!(label(&eur.rows[0].cells[0]), "Banka EUR");
    assert_eq!(
        href(&eur.rows[0].cells[0]),
        format!("/hesap-hareketleri/{}", world.bank)
    );
    // Açılış fişi girişe değil açılışa yazılır.
    assert_eq!(
        amounts(&eur.rows[0])[1..],
        [
            Some(dec!(5000.00)),
            Some(dec!(1890.00)),
            Some(dec!(1100.00)),
            Some(dec!(5790.00)),
            Some(dec!(5790.00))
        ]
    );
    let try_ = report(
        admin,
        "/api/v1/reports/cash-flow?from=2026-11-01&to=2026-11-30&currency=TRY",
    )
    .await;
    // Kapanış TL defterdeki 102.01 bakiyesidir; son sütun hesabın kendi para birimi (EUR).
    assert_eq!(
        amounts(&try_.rows[0])[1..],
        [
            Some(dec!(240000.00)),
            Some(dec!(95390.00)),
            Some(dec!(53100.00)),
            Some(dec!(282290.00)),
            Some(dec!(5790.00))
        ]
    );
    let ledger: Decimal = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = '102.01'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(ledger, dec!(282290));
    assert_eq!(
        totals(&try_)[1..5],
        [
            Some(dec!(240000.00)),
            Some(dec!(95390.00)),
            Some(dec!(53100.00)),
            Some(dec!(282290.00))
        ]
    );

    let kinds = report(
        admin,
        "/api/v1/reports/cash-flow?from=2026-11-01&to=2026-11-30&by=kind",
    )
    .await;
    let rows: Vec<(&str, Vec<Option<Decimal>>)> = kinds
        .rows
        .iter()
        .map(|r| (label(&r.cells[0]), amounts(r)))
        .collect();
    assert_eq!(
        rows,
        [
            ("Çek", vec![None, Some(dec!(890.00)), None, None]),
            ("Tahsilat", vec![None, Some(dec!(1000.00)), None, None]),
            ("Tediye", vec![None, None, Some(dec!(1100.00)), None]),
        ]
    );
    assert_eq!(
        totals(&kinds),
        [
            Some(dec!(5000.00)),
            Some(dec!(1890.00)),
            Some(dec!(1100.00)),
            Some(dec!(5790.00))
        ]
    );

    // Ay kırılımı: dönem başı 15 Kasım; açılış 3 Kasım avansı düşülmüş 4.000 EUR.
    let months = report(
        admin,
        "/api/v1/reports/cash-flow?from=2026-10-01&to=2026-11-30&by=month",
    )
    .await;
    let rows: Vec<(&str, Vec<Option<Decimal>>)> = months
        .rows
        .iter()
        .map(|r| (label(&r.cells[0]), amounts(r)))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Ekim 2026",
                vec![
                    Some(dec!(0.00)),
                    Some(dec!(0.00)),
                    Some(dec!(0.00)),
                    Some(dec!(0.00))
                ]
            ),
            (
                "Kasım 2026",
                vec![
                    Some(dec!(5000.00)),
                    Some(dec!(1890.00)),
                    Some(dec!(1100.00)),
                    Some(dec!(5790.00))
                ]
            ),
        ]
    );
    let second_half = report(
        admin,
        "/api/v1/reports/cash-flow?from=2026-11-15&to=2026-11-30&by=month",
    )
    .await;
    assert_eq!(
        amounts(&second_half.rows[0]),
        [
            Some(dec!(4000.00)),
            Some(dec!(1890.00)),
            Some(dec!(100.00)),
            Some(dec!(5790.00))
        ]
    );

    // --- Excel ve izin ---
    for key in [
        "fx-differences",
        "cash-flow",
        "collection-forecast",
        "aging",
        "payables-aging",
    ] {
        let file = admin
            .get(&format!(
                "/api/v1/reports/{key}/xlsx?from=2026-11-01&to=2026-11-30&as_of=2026-11-30"
            ))
            .await;
        assert_eq!(file.status, StatusCode::OK, "{key}");
        assert!(file.body.starts_with(b"PK"), "{key}");
    }
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    assert_eq!(
        employee
            .get("/api/v1/reports/fx-differences?from=2026-11-01&to=2026-11-30")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
    for key in [
        "cash-flow",
        "collection-forecast",
        "aging",
        "payables-aging",
    ] {
        let reply = employee.get(&format!("/api/v1/reports/{key}")).await;
        assert_eq!(reply.status, StatusCode::OK, "{key}");
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn open_items_age_and_project_like_the_open_items_list(db: PgPool) {
    let world = one_month::build(&db).await;
    let (bill, _) = extras(&world).await;
    let admin = &world.admin;

    // --- Alacak yaşlandırma, 30 Kasım ---
    // K1: ESK-2 500 EUR vadesi gelmemiş, 3 numaralı fatura 168 EUR 12 gün.
    // K2: 4 numaralı fatura 3.480 TL 10 gün; ESK-1 2.000 TL 121 gün.
    let aging = report(admin, "/api/v1/reports/aging?as_of=2026-11-30").await;
    let rows: Vec<(&str, bool, Vec<Option<Decimal>>)> = aging
        .rows
        .iter()
        .map(|r| (label(&r.cells[0]), r.emphasis, amounts(r)))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "K1 Tüp Bebek",
                false,
                vec![
                    None,
                    Some(dec!(500.00)),
                    Some(dec!(168.00)),
                    None,
                    None,
                    None,
                    Some(dec!(668.00))
                ]
            ),
            (
                "Toplam EUR",
                true,
                vec![
                    None,
                    Some(dec!(500.00)),
                    Some(dec!(168.00)),
                    Some(dec!(0.00)),
                    Some(dec!(0.00)),
                    Some(dec!(0.00)),
                    Some(dec!(668.00))
                ]
            ),
            (
                "K2 Hastane",
                false,
                vec![
                    None,
                    None,
                    Some(dec!(3480.00)),
                    None,
                    None,
                    Some(dec!(2000.00)),
                    Some(dec!(5480.00))
                ]
            ),
            (
                "Toplam TRY",
                true,
                vec![
                    None,
                    Some(dec!(0.00)),
                    Some(dec!(3480.00)),
                    Some(dec!(0.00)),
                    Some(dec!(0.00)),
                    Some(dec!(2000.00)),
                    Some(dec!(5480.00))
                ]
            ),
        ]
    );
    // Kabul ölçütü: yaşlandırmanın toplamı açık alacakların toplamına eşittir.
    let expected = vec![(Currency::Eur, dec!(668)), (Currency::Try, dec!(5480))];
    assert_eq!(open_item_totals(admin, "receivable").await, expected);
    assert_eq!(aging_subtotals(&aging), expected);
    // Bölmeli çubuk: çubuğun adı para birimi sütunu, bölmeler beş dilim sütunu.
    let bars = |table: &ReportTable| {
        let spec = table.segments.clone().expect("bölmeli çubuk");
        assert_eq!(table.columns[spec.label].label, "Para birimi");
        spec.parts
            .iter()
            .map(|&part| table.columns[part].label.clone())
            .collect::<Vec<_>>()
    };
    assert_eq!(bars(&aging), dirhem_domain::aging::DUE_BUCKETS);

    // Belge bazında: gün ve dilim.
    let documents = report(admin, "/api/v1/reports/aging?as_of=2026-11-30&by=document").await;
    assert_eq!(aging_subtotals(&documents), expected);
    assert_eq!(bars(&documents), dirhem_domain::aging::DUE_BUCKETS);
    let rows: Vec<(&str, Option<Decimal>)> = documents
        .rows
        .iter()
        .filter(|r| !r.emphasis)
        .map(|r| (label(&r.cells[0]), r.cells[3].number()))
        .collect();
    assert_eq!(rows[0].1, Some(dec!(12)));
    assert_eq!(rows[1], ("Açılış kalemi ESK-2", Some(dec!(-15))));
    assert_eq!(rows[2], ("Açılış kalemi ESK-1", Some(dec!(121))));
    assert_eq!(rows[3].1, Some(dec!(10)));
    assert!(href(&documents.rows[0].cells[0]).starts_with("/satis/"));

    // İki ay sonra: 168 EUR ve 3.480 TL 61–90, ESK-2 31–60, ESK-1 90+.
    let later = report(admin, "/api/v1/reports/aging?as_of=2027-02-01").await;
    assert_eq!(
        amounts(&later.rows[0]),
        [
            None,
            None,
            None,
            Some(dec!(500.00)),
            Some(dec!(168.00)),
            None,
            Some(dec!(668.00))
        ]
    );
    assert_eq!(
        amounts(&later.rows[2]),
        [
            None,
            None,
            None,
            None,
            Some(dec!(3480.00)),
            Some(dec!(2000.00)),
            Some(dec!(5480.00))
        ]
    );
    // Müşteri süzgeci.
    let k2 = report(
        admin,
        &format!(
            "/api/v1/reports/aging?as_of=2026-11-30&customer_id={}",
            world.k2
        ),
    )
    .await;
    assert_eq!(aging_subtotals(&k2), [(Currency::Try, dec!(5480))]);

    // --- Borç yaşlandırma: alışın kalan 100 EUR'su vadesi gelmemiş, ESK-3 300 EUR 30 gün;
    // INV-77 avansla kapandı. ---
    let payables = report(admin, "/api/v1/reports/payables-aging?as_of=2026-11-30").await;
    assert_eq!(label(&payables.rows[0].cells[0]), "Lab GmbH");
    assert_eq!(
        amounts(&payables.rows[0]),
        [
            None,
            Some(dec!(100.00)),
            Some(dec!(300.00)),
            None,
            None,
            None,
            Some(dec!(400.00))
        ]
    );
    let expected = vec![(Currency::Eur, dec!(400))];
    assert_eq!(open_item_totals(admin, "payable").await, expected);
    assert_eq!(aging_subtotals(&payables), expected);
    let payable_docs = report(
        admin,
        "/api/v1/reports/payables-aging?as_of=2026-11-30&by=document",
    )
    .await;
    assert_eq!(
        href(&payable_docs.rows[1].cells[0]),
        format!("/alis/{bill}")
    );

    // --- Tahsilat projeksiyonu, 30 Kasım (pazartesi) ---
    let forecast = report(
        admin,
        "/api/v1/reports/collection-forecast?as_of=2026-11-30",
    )
    .await;
    let rows: Vec<(&str, u8, Vec<Option<Decimal>>)> = forecast
        .rows
        .iter()
        .map(|r| (label(&r.cells[0]), r.level, amounts(r)))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Vadesi geçmiş",
                0,
                vec![Some(dec!(3)), Some(dec!(168.00)), Some(dec!(5480.00))]
            ),
            (
                "K1 Tüp Bebek",
                1,
                vec![Some(dec!(1)), Some(dec!(168.00)), None]
            ),
            (
                "K2 Hastane",
                1,
                vec![Some(dec!(2)), None, Some(dec!(5480.00))]
            ),
            (
                "14.12.2026 – 20.12.2026",
                0,
                vec![Some(dec!(1)), Some(dec!(500.00)), None]
            ),
            (
                "K1 Tüp Bebek",
                1,
                vec![Some(dec!(1)), Some(dec!(500.00)), None]
            ),
        ]
    );
    assert_eq!(
        totals(&forecast),
        [Some(dec!(4)), Some(dec!(668.00)), Some(dec!(5480.00))]
    );
    assert_eq!(forecast.columns[2].label, "Tutar (EUR)");
    let monthly = report(
        admin,
        "/api/v1/reports/collection-forecast?as_of=2026-11-30&by=month",
    )
    .await;
    assert_eq!(label(&monthly.rows[3].cells[0]), "Aralık 2026");

    // Geçmiş gün (17 Kasım, salı): ilk fatura henüz tahsil edilmemiş, 3 ve 4 numara yok.
    let past = report(
        admin,
        "/api/v1/reports/collection-forecast?as_of=2026-11-17",
    )
    .await;
    let rows: Vec<(&str, Vec<Option<Decimal>>)> = past
        .rows
        .iter()
        .filter(|r| r.level == 0)
        .map(|r| (label(&r.cells[0]), amounts(r)))
        .collect();
    assert_eq!(
        rows,
        [
            (
                "Vadesi geçmiş",
                vec![Some(dec!(1)), None, Some(dec!(2000.00))]
            ),
            (
                "17.11.2026 – 22.11.2026",
                vec![Some(dec!(1)), Some(dec!(1890.00)), None]
            ),
            (
                "14.12.2026 – 20.12.2026",
                vec![Some(dec!(1)), Some(dec!(500.00)), None]
            ),
        ]
    );
}
