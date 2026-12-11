//! Muhasebe raporları, müşavir paketi, ana ekran panosu ve geri yükleme özeti; "bir ay"
//! senaryosunun verisiyle (beklenen bakiyeler `scenario.rs`'te).

use crate::common;
use crate::one_month;

use std::time::{Duration, SystemTime};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::Client;
use dirhem_api_types::{
    BackupState, Cell, Dashboard, Expense, ExpenseCategory, ExpenseInput, ReportTable, Row,
    VatReport,
};
use dirhem_domain::Currency;
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

use one_month::{OneMonth, day};

fn number(cell: &Cell) -> Decimal {
    cell.number().unwrap_or_default()
}

fn totals(table: &ReportTable) -> Vec<Decimal> {
    table
        .totals
        .as_ref()
        .expect("toplam satırı")
        .iter()
        .map(number)
        .collect()
}

fn row<'a>(table: &'a ReportTable, first: &str) -> &'a Row {
    table
        .rows
        .iter()
        .find(|r| r.cells[0].label() == Some(first))
        .unwrap_or_else(|| panic!("{first} satırı yok: {:#?}", table.rows))
}

/// Mizan satırının bakiyesi: borç artı, alacak eksi.
fn balance(table: &ReportTable, code: &str) -> Decimal {
    let r = row(table, code);
    number(&r.cells[6]) - number(&r.cells[7])
}

async fn report(client: &Client, key: &str, query: &str) -> ReportTable {
    let reply = client.get(&format!("/api/v1/reports/{key}?{query}")).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{key}: {}",
        String::from_utf8_lossy(&reply.body)
    );
    reply.json()
}

const NOVEMBER: &str = "from=2026-11-01&to=2026-11-30";

#[sqlx::test(migrations = "../../migrations")]
async fn trial_balance_is_balanced_and_matches_the_month(db: PgPool) {
    let OneMonth { admin, .. } = one_month::build(&db).await;
    let mizan = report(&admin, "trial-balance", NOVEMBER).await;
    assert_eq!(mizan.title, "Mizan");
    assert_eq!(mizan.subtitle, "01.11.2026 – 30.11.2026 · TL");
    for (code, expected) in [
        ("102", dec!(287390)),
        ("102.01", dec!(287390)),
        ("120", dec!(11880)),
        ("153", dec!(59600)),
        ("197", dec!(1200)),
        ("320", dec!(-5000)),
        ("391", dec!(-5380)),
        ("500", dec!(-321600)),
        ("600", dec!(-101000)),
        ("621", dec!(66200)),
        ("646", dec!(-2890)),
        ("689", dec!(9600)),
        // Hareketi olan ama kapanan hesaplar: çek ve ithalat avansı.
        ("101", dec!(0)),
        ("159", dec!(0)),
    ] {
        assert_eq!(balance(&mizan, code), expected, "{code}");
    }
    // Ana hesap alt hesabıyla: 102 kalın, 102.01 girintili.
    assert!(row(&mizan, "102").emphasis);
    assert_eq!(row(&mizan, "102.01").level, 1);
    assert_eq!(row(&mizan, "102.01").cells[1], Cell::text("Banka EUR"));
    // Hareketi olmayan hesap yok.
    assert!(mizan.rows.iter().all(|r| r.cells[0].label() != Some("100")));

    // Borç toplamı = alacak toplamı: devir, dönem ve bakiye.
    let t = totals(&mizan);
    assert_eq!((t[2], t[3]), (Decimal::ZERO, Decimal::ZERO));
    assert_eq!(t[4], t[5]);
    assert!(t[4] > Decimal::ZERO);
    assert_eq!(t[6], t[7]);
    // Bakiye toplamı: 287.390 + 11.880 + 59.600 + 1.200 + 66.200 + 9.600.
    assert_eq!(t[6], dec!(435870));

    // Ayın ortasından: 16 Kasım'dan önceki hareketler devirde.
    let late = report(&admin, "trial-balance", "from=2026-11-17&to=2026-11-30").await;
    let bank = row(&late, "102.01");
    // Açılış 240.000 − avans 48.000.
    assert_eq!(number(&bank.cells[2]), dec!(192000));
    assert_eq!(balance(&late, "102.01"), dec!(287390));
    let t = totals(&late);
    assert_eq!(t[2], t[3]);
    assert_eq!(t[4], t[5]);
    assert_eq!(t[6], t[7]);

    // Excel aynı tablodan.
    let file = admin
        .get(&format!("/api/v1/reports/trial-balance/xlsx?{NOVEMBER}"))
        .await;
    assert_eq!(file.status, StatusCode::OK);
    assert!(file.body.starts_with(b"PK"));
}

/// Kasım'a iki masraf ekler: 1.000 TL + %16 kira (gümrükçüye veresiye, KDV indirilir) ve
/// 20 EUR + %5 ofis (bankadan, KDV indirilemez).
async fn add_expenses(world: &OneMonth) {
    let categories: Vec<ExpenseCategory> =
        world.admin.get("/api/v1/expense-categories").await.json();
    let category = |name: &str| {
        categories
            .iter()
            .find(|c| c.input.name == name)
            .map(|c| c.id)
            .unwrap()
    };
    for input in [
        ExpenseInput {
            expense_date: day(21),
            category_id: category("Kira"),
            description: "Kasım kirası".to_owned(),
            document_no: Some("K-11".to_owned()),
            payee_id: Some(world.broker),
            money_account_id: None,
            currency: Currency::Try,
            net_amount: dec!(1000),
            vat_percent: dec!(16),
            vat_amount: None,
            vat_deductible: true,
            notes: None,
            employee_id: None,
        },
        ExpenseInput {
            expense_date: day(21),
            category_id: category("Ofis"),
            description: "Kırtasiye".to_owned(),
            document_no: None,
            payee_id: None,
            money_account_id: Some(world.bank),
            currency: Currency::Eur,
            net_amount: dec!(20),
            vat_percent: dec!(5),
            vat_amount: None,
            vat_deductible: false,
            notes: None,
            employee_id: None,
        },
    ] {
        let reply = world
            .admin
            .put(&format!("/api/v1/expenses/{}", Uuid::now_v7()), &input)
            .await;
        assert_eq!(
            reply.status,
            StatusCode::CREATED,
            "{}",
            String::from_utf8_lossy(&reply.body)
        );
        let _: Expense = reply.json();
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn vat_list_has_the_vat_report_totals(db: PgPool) {
    let world = one_month::build(&db).await;
    add_expenses(&world).await;
    let admin = &world.admin;
    let vat: VatReport = admin
        .get("/api/v1/reports/vat?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    let list = report(admin, "vat-list", NOVEMBER).await;
    let t = totals(&list);
    let base: Decimal = vat.output.iter().map(|r| r.base_try).sum();
    assert_eq!(
        (t[4], t[5], t[6]),
        (base, vat.output_total_try, vat.input_total_try)
    );
    assert_eq!((t[5], t[6]), (dec!(5380), dec!(160)));
    assert_eq!(base, dec!(101000));

    // Oran satırları ve altlarında faturalar: %5 = 4.500 + 400, %16 = 480.
    let five = row(&list, "Hesaplanan KDV · %5");
    assert!(five.emphasis);
    assert_eq!(number(&five.cells[5]), dec!(4900));
    let sixteen = row(&list, "Hesaplanan KDV · %16");
    assert_eq!(number(&sixteen.cells[5]), dec!(480));
    let invoices: Vec<&Row> = list
        .rows
        .iter()
        .filter(|r| r.level == 1 && matches!(r.cells[0], Cell::Link { .. }))
        .collect();
    // İptal edilen fatura yok; üç fatura.
    assert_eq!(invoices.len(), 3);
    let detail_vat: Decimal = invoices.iter().map(|r| number(&r.cells[5])).sum();
    assert_eq!(detail_vat, vat.output_total_try);
    // İndirilecek: masraflardan yalnızca kiranın KDV'si.
    let input = row(&list, "İndirilecek KDV · Masraflar");
    assert_eq!(number(&input.cells[6]), dec!(160));
    assert!(
        list.rows
            .iter()
            .any(|r| r.level == 1 && number(&r.cells[6]) == dec!(160))
    );
    assert!(list.notes[0].starts_with("Ödenecek KDV: 5.220,00 TL"));
}

#[sqlx::test(migrations = "../../migrations")]
async fn package_lists_match_the_ledger(db: PgPool) {
    let world = one_month::build(&db).await;
    add_expenses(&world).await;
    let admin = &world.admin;

    // Fatura listesi: dört fatura, biri iptal; tutarlar 600 / 391 / 120'den.
    let invoices = report(admin, "invoice-list", NOVEMBER).await;
    assert_eq!(invoices.rows.len(), 4);
    let t = totals(&invoices);
    assert_eq!((t[7], t[8], t[9]), (dec!(101000), dec!(5380), dec!(106380)));
    assert_eq!(invoices.totals.as_ref().unwrap()[1], Cell::text("3 fatura"));
    let cancelled = invoices
        .rows
        .iter()
        .find(|r| r.cells[10] == Cell::text("İptal: yanlış adet"))
        .expect("iptal edilen fatura");
    assert_eq!(cancelled.cells[7], Cell::Empty);

    // Firma bazında ödemeler, defterdeki değerleriyle: K1'den 1.000 × 50 havale ve 890 EUR çek
    // (kapattığı alacağın değeriyle, 890 × 50; kur farkı tahsil günü); Lab GmbH'ya avans
    // 1.000 × 48.
    let payments = report(admin, "party-payments", NOVEMBER).await;
    let t = totals(&payments);
    assert_eq!((t[7], t[8]), (dec!(94500), dec!(48000)));
    let k1 = row(&payments, "K1 Tüp Bebek");
    assert!(k1.emphasis);
    assert_eq!(number(&k1.cells[7]), dec!(94500));
    assert_eq!(payments.rows.iter().filter(|r| r.level == 1).count(), 3);

    // Aylık firma durumu: hesap satırları mizanla aynı; K1'in döviz bakiyesi 168 EUR.
    let balances = report(admin, "party-balances", NOVEMBER).await;
    let receivable = row(&balances, "120 Alıcılar");
    assert_eq!(number(&receivable.cells[5]), dec!(11880));
    let k1 = row(&balances, "K1 Tüp Bebek");
    assert_eq!(k1.level, 1);
    assert_eq!(number(&k1.cells[5]), dec!(8400));
    assert_eq!(k1.cells[7], Cell::text("168,00 EUR"));
    let payable = row(&balances, "320 Satıcılar");
    // Gümrükçü: navlun 5.000 + kira 1.160.
    assert_eq!(number(&payable.cells[6]), dec!(6160));
    // Cari hesapların bakiyeleri: alacaklar 11.880, borçlar 6.160 (159 kapandı).
    let t = totals(&balances);
    assert_eq!((t[5], t[6]), (dec!(11880), dec!(6160)));

    // Alış ve ithalat: INV-77 (10 × 100 EUR × 50) ve navlun 100 EUR × 50.
    let purchases = report(admin, "purchase-list", NOVEMBER).await;
    assert_eq!(purchases.rows.len(), 2);
    let t = totals(&purchases);
    assert_eq!((t[9], t[10]), (dec!(55000), dec!(0)));

    // Gider listesi: kira 1.000 + 160; ofis 21 EUR × 50 (KDV gidere girer).
    let expenses = report(admin, "expense-list", NOVEMBER).await;
    let t = totals(&expenses);
    assert_eq!((t[9], t[10], t[11]), (dec!(2050), dec!(160), dec!(2210)));
    assert_eq!(expenses.rows[0].cells[2], Cell::text("770"));

    // Paket: içindekiler + yedi sayfa, tek Excel dosyası.
    let file = admin.get("/api/v1/accountant-package?month=2026-11").await;
    assert_eq!(
        file.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&file.body)
    );
    assert!(file.body.starts_with(b"PK"), "xlsx bir zip dosyasıdır");
    let has = |name: &str| file.body.windows(name.len()).any(|w| w == name.as_bytes());
    assert!(has("xl/worksheets/sheet8.xml"));
    assert!(!has("xl/worksheets/sheet9.xml"));
    let bad = admin.get("/api/v1/accountant-package?month=2026-13").await;
    assert_eq!(bad.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(bad.problem().errors[0].field, "month");
}

#[sqlx::test(migrations = "../../migrations")]
async fn employees_cannot_open_the_trial_balance_or_the_package(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    for url in [
        "/api/v1/reports/trial-balance",
        "/api/v1/reports/purchase-list",
        "/api/v1/accountant-package?month=2026-11",
    ] {
        assert_eq!(
            employee.get(url).await.status,
            StatusCode::FORBIDDEN,
            "{url}"
        );
    }
    assert_eq!(
        employee.get("/api/v1/reports/vat-list").await.status,
        StatusCode::OK
    );
    // Boş veritabanında da açılır.
    let empty = admin.get("/api/v1/accountant-package?month=2026-11").await;
    assert_eq!(empty.status, StatusCode::OK);
    let mizan = report(&admin, "trial-balance", NOVEMBER).await;
    assert!(mizan.rows.is_empty());
    assert_eq!(totals(&mizan), [Decimal::ZERO; 8]);
}

/// Panoyu verilen yedek diziniyle ister.
async fn dashboard(db: &PgPool, client: &Client, backups: Option<&std::path::Path>) -> Dashboard {
    let state = AppState::new(db.clone()).with_backup_dir(backups.map(ToOwned::to_owned));
    let response = app(state)
        .oneshot(
            Request::get("/api/v1/dashboard")
                .header(header::COOKIE, client.cookie())
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    let body = response.into_body().collect().await.unwrap().to_bytes();
    serde_json::from_slice(&body).unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn dashboard_shows_turnover_rates_and_backup(db: PgPool) {
    let world = one_month::build(&db).await;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES (current_date, 'USD', 'buying', 42, 'tcmb'), (current_date, 'EUR', 'buying', 50, 'tcmb')
         ON CONFLICT DO NOTHING",
    )
    .execute(&db)
    .await
    .unwrap();

    let board = dashboard(&db, &world.admin, None).await;
    // Ciro, ciro raporuyla aynı (ayın başı – bugün).
    let turnover = report(
        &world.admin,
        "turnover",
        &format!("from={}&to={}", board.month_start, board.today),
    )
    .await;
    let column = turnover
        .columns
        .iter()
        .position(|c| c.label.starts_with("Ciro"))
        .expect("ciro sütunu");
    let reported = turnover
        .totals
        .as_ref()
        .and_then(|t| t.get(column))
        .map(number)
        .unwrap_or_default();
    assert_eq!(board.turnover_eur, reported);
    assert!(board.gross_profit_eur.is_some());
    if board.month_start == day(1) && board.today >= day(20) {
        // Kasım 2026: gelir 2.020, maliyet 1.370 EUR.
        assert_eq!(board.turnover_eur, dec!(2020));
        assert_eq!(board.invoice_count, 3);
        assert_eq!(board.gross_profit_eur, Some(dec!(650)));
    }
    // Son 12 ay: eskiden yeniye, sonuncusu bu ay; her ayın cirosu ciro raporuyla aynı.
    assert_eq!(board.months.len(), 12);
    let this_month = board.months.last().unwrap();
    assert_eq!(this_month.month, board.month_start);
    assert_eq!(this_month.turnover_eur, board.turnover_eur);
    assert_eq!(this_month.gross_profit_eur, board.gross_profit_eur);
    for pair in board.months.windows(2) {
        let next = pair[0].month + time::Duration::days(32);
        assert_eq!(pair[1].month, next.replace_day(1).unwrap());
    }
    for month in &board.months {
        let end = (month.month + time::Duration::days(32))
            .replace_day(1)
            .unwrap()
            - time::Duration::days(1);
        let table = report(
            &world.admin,
            "turnover",
            &format!("from={}&to={}", month.month, end.min(board.today)),
        )
        .await;
        let reported = table
            .totals
            .as_ref()
            .and_then(|t| t.get(column))
            .map(number)
            .unwrap_or_default();
        assert_eq!(month.turnover_eur, reported, "{}", month.month);
    }
    // Kasım 2026 (deneme ayı) listedeyse: gelir 2.020, maliyet 1.370 EUR.
    if let Some(november) = board.months.iter().find(|m| m.month == day(1))
        && board.today >= day(20)
    {
        assert_eq!(november.turnover_eur, dec!(2020));
        assert_eq!(november.gross_profit_eur, Some(dec!(650)));
    }
    let usd = board
        .rates
        .iter()
        .find(|r| r.currency == Currency::Usd)
        .expect("USD kuru");
    assert_eq!(usd.rate, dec!(42));
    assert_eq!(board.backup.state, BackupState::Unknown);

    // Çalışan kârı görmez.
    let seen = dashboard(&db, &employee, None).await;
    assert_eq!(seen.gross_profit_eur, None);
    assert_eq!(seen.turnover_eur, board.turnover_eur);
    assert_eq!(seen.months.len(), 12);
    assert!(seen.months.iter().all(|m| m.gross_profit_eur.is_none()));

    // Yedek: yeni dosya tamam, iki günlük dosya eski, boş dizin yok.
    let dir = std::env::temp_dir().join(format!("dirhem-dashboard-test-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    let file = dir.join("dirhem-20261124-023000.dump");
    std::fs::write(&file, b"x").unwrap();
    let ok = dashboard(&db, &world.admin, Some(&dir)).await;
    assert_eq!(ok.backup.state, BackupState::Ok);
    assert_eq!(
        ok.backup.file_name.as_deref(),
        Some("dirhem-20261124-023000.dump")
    );
    std::fs::File::options()
        .write(true)
        .open(&file)
        .unwrap()
        .set_modified(SystemTime::now() - Duration::from_secs(48 * 3600))
        .unwrap();
    let stale = dashboard(&db, &world.admin, Some(&dir)).await;
    assert_eq!(stale.backup.state, BackupState::Stale);
    assert_eq!(stale.backup.age_hours, Some(48));
    std::fs::remove_file(&file).unwrap();
    let missing = dashboard(&db, &world.admin, Some(&dir)).await;
    assert_eq!(missing.backup.state, BackupState::Missing);
    std::fs::remove_dir_all(dir).unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn check_totals_summarises_ledger_parties_and_lots(db: PgPool) {
    let world = one_month::build(&db).await;
    let summary = dirhem_server::restore_check::summary(&db, None)
        .await
        .unwrap();
    let lines: Vec<&str> = summary.lines().collect();
    assert_eq!(lines[0], "dirhem denetim özeti");
    assert_eq!(lines[1], "kesim: yok (bütün kayıtlar)");
    let ledger = lines
        .iter()
        .find(|l| l.starts_with("mizan: "))
        .expect("mizan satırı");
    assert!(ledger.ends_with("fark 0.00 · dengesiz fiş 0"), "{ledger}");
    assert!(
        lines
            .iter()
            .any(|l| l.starts_with("hesap 102.01 ") && l.ends_with(" bakiye 287390.00")),
        "{summary}"
    );
    assert!(
        lines
            .iter()
            .any(|l| *l == format!("cari {} 120 EUR 168.00 · TL 8400.00", world.k1)),
        "{summary}"
    );
    // Parti bakiyeleri: A 8, B 13 (C imha edildi).
    let units = lines.iter().find(|l| l.starts_with("parti: ")).unwrap();
    assert!(units.ends_with("adet: 21"), "{units}");
    assert_eq!(
        *lines.last().unwrap(),
        "parti tablosu: hareketlerle tutarlı"
    );
    // Aynı veritabanında aynı metin; kesim gelecekteyse yalnızca başlık değişir.
    assert_eq!(
        dirhem_server::restore_check::summary(&db, None)
            .await
            .unwrap(),
        summary
    );
    let future = dirhem_server::restore_check::parse_cutoff("2999-01-01 00:00").unwrap();
    let cut = dirhem_server::restore_check::summary(&db, Some(future))
        .await
        .unwrap();
    assert_eq!(cut.lines().skip(2).collect::<Vec<_>>(), lines[2..]);
    assert_eq!(cut.lines().nth(1), Some("kesim: 2999-01-01 00:00:00"));
    // Kesim her şeyden önceyse boş defter.
    let past = dirhem_server::restore_check::parse_cutoff("2000-01-01 00:00").unwrap();
    let empty = dirhem_server::restore_check::summary(&db, Some(past))
        .await
        .unwrap();
    assert!(empty.contains("fiş: 0 · satır: 0"), "{empty}");
    assert!(empty.contains("parti: 0 · adet: 0"), "{empty}");
}
