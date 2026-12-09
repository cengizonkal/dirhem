//! Eski programdan aktarım testleri: sahte verili yedek (`fixtures/eski-program.sql`).
#![allow(clippy::type_complexity)]

use crate::common;

use std::collections::BTreeMap;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    Expense, MoneyAccountInput, MoneyAccountKind, OldProgramReport, OpeningDirection,
    OpeningItemInput, OpeningItemsInput, OpeningMoneyBalance, OpeningMoneyInput, OpeningProposal,
    OpeningStatus, OpeningStockInput, OpeningStockLine, PayrollAccrual, PriceSource,
    PriceSuggestion, ReportTable,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use time::macros::date;
use uuid::Uuid;

const DUMP: &[u8] = include_bytes!("fixtures/eski-program.dump");
const DUMP_UNCOMPRESSED: &[u8] = include_bytes!("fixtures/eski-program-z0.dump");

async fn admin(db: &PgPool) -> Client {
    Client::signed_in(db, "ali", "Yönetici").await
}

async fn count(db: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(db)
        .await
        .unwrap()
}

/// Başlık → (eklenen, tamamlanan, değişmeyen, atlanan).
fn sections(report: &OldProgramReport) -> BTreeMap<&str, (u32, u32, u32, u32)> {
    report
        .sections
        .iter()
        .map(|s| {
            (
                s.title.as_str(),
                (s.added, s.updated, s.unchanged, s.skipped),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn preview_tells_what_will_be_written_and_writes_nothing(db: PgPool) {
    let admin = admin(&db).await;
    let reply = admin
        .post_bytes("/api/v1/old-program/preview", DUMP.to_vec())
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let report: OldProgramReport = reply.json();
    assert!(!report.applied);
    assert_eq!(report.database, "sahte");
    assert_eq!(
        sections(&report),
        BTreeMap::from([
            ("Ürünler", (5, 0, 0, 1)),
            ("Müşteriler", (3, 0, 0, 0)),
            // GAMA TÜP BEBEK müşteri olarak zaten açıldı: tedarikçi olarak işaretlenir.
            ("Tedarikçiler", (2, 1, 0, 0)),
            ("Personel", (1, 0, 0, 0)),
            ("Eski faturalar", (6, 0, 0, 0)),
            ("Banka hesapları", (2, 0, 0, 0)),
            ("Demirbaşlar", (2, 0, 0, 0)),
            ("Maaşlar", (2, 0, 0, 1)),
            ("Sigorta ve ihtiyat sandığı", (3, 0, 1, 1)),
            ("Giderler", (4, 0, 0, 1)),
            ("Eski satışlar", (5, 0, 0, 1)),
        ])
    );
    assert_eq!(report.next_invoice_no.as_deref(), Some("KM-2026-00007"));
    assert_eq!(report.last_form_no, Some(105));
    assert_eq!(report.opening.receivables, 4);
    assert_eq!(
        report.opening.receivables_total,
        "755,00 EUR · 6.600,00 TRY"
    );
    assert_eq!(report.opening.payables, 2);
    assert_eq!(report.opening.payables_total, "300,00 EUR · 3.000,00 TRY");
    assert_eq!(report.opening.stock_lines, 6);
    assert_eq!(report.opening.stock_pieces, 181);
    assert_eq!(report.opening.stock_costed_lines, 3);
    assert_eq!(report.opening.stock_costed_eur, "57,70 EUR");
    assert_eq!(report.opening.accounts, 2);
    let notes: Vec<&str> = report.notes.iter().map(|n| n.text.as_str()).collect();
    assert!(
        notes.iter().any(|n| n.contains("\"toplu stok\"")),
        "{notes:#?}"
    );
    assert!(notes.iter().any(|n| n.contains("ESK-0001")), "{notes:#?}");
    assert!(
        notes.iter().any(|n| n.contains("1.000,00 EUR")),
        "maaş notu: {notes:#?}"
    );
    // Eldiven No 7'nin stoğu ve partisi aynı (-5): yalnızca Eldiven No 8 tutmuyor.
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("1 üründe eski programın")),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.contains("1 partinin maliyeti faturadaki fiyattan")
                && n.contains("1 partide fatura TRY yazılı")),
        "kur notu: {notes:#?}"
    );
    assert!(
        notes.iter().any(
            |n| n.starts_with("1 üründe eski programda partinin kalanı eksiydi")
                && n.contains("P-100B (4)")
        ),
        "eksi parti notu: {notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("1 ürünün eski programdaki stoğu eksi")
                && n.contains("Eldiven No 7 · ESK-0001 (eksi 5)")),
        "eksi stok notu: {notes:#?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("KM-2026-00006 (test1)")),
        "{notes:#?}"
    );

    for table in [
        "legacy_links",
        "legacy_invoices",
        "money_accounts",
        "fixed_assets",
        "payroll_accruals",
        "expenses",
        "journal_entries",
        "opening_proposals",
        "legacy_import_log",
    ] {
        assert_eq!(count(&db, table).await, 0, "{table}");
    }
    assert_eq!(count(&db, "products").await, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn import_writes_cards_archive_and_proposal_and_can_be_repeated(db: PgPool) {
    let admin = admin(&db).await;
    let report: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    assert!(report.applied);

    // Ürünler: kodsuzlara kod verildi; liste fiyatı, kutu içeriği, kritik seviye geldi.
    let products: Vec<(
        String,
        String,
        Option<Decimal>,
        Option<i32>,
        Option<i32>,
        String,
    )> = sqlx::query_as(
        "SELECT code, name, list_price, units_per_box, reorder_level, default_currency
               FROM products ORDER BY code",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        products,
        [
            (
                "ESK-0001".into(),
                "Eldiven No 7".into(),
                None,
                None,
                None,
                "EUR".into()
            ),
            (
                "ESK-0002".into(),
                "Eldiven No 8".into(),
                Some(dec!(3.5)),
                None,
                None,
                "EUR".into()
            ),
            (
                "P-100".into(),
                "Petri Kabı".into(),
                Some(dec!(1.2)),
                Some(10),
                Some(10),
                "EUR".into()
            ),
            (
                "P-100B".into(),
                "Petri Kabı".into(),
                None,
                None,
                None,
                "EUR".into()
            ),
            (
                "S-1".into(),
                "Montaj Tamir".into(),
                None,
                None,
                None,
                "TRY".into()
            ),
        ]
    );

    // Cariler: aynı ad hem müşteri hem tedarikçi; personel ayrıntısı.
    let parties: Vec<(String, bool, bool, bool, Option<String>)> = sqlx::query_as(
        "SELECT name, is_customer, is_supplier, is_employee, iban FROM parties ORDER BY name",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(parties.len(), 6);
    assert!(parties.contains(&("GAMA TÜP BEBEK".into(), true, true, false, None)));
    assert!(parties.contains(&(
        "AYŞE DENEME".into(),
        false,
        false,
        true,
        Some("TR400006200000000000000001".into())
    )));
    let (job, hired, salary): (Option<String>, Option<time::Date>, Decimal) =
        sqlx::query_as("SELECT job_title, hired_on, net_salary FROM employee_details")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        (job.as_deref(), hired),
        (Some("Satış"), Some(date!(2026 - 04 - 01)))
    );
    assert_eq!(salary, dec!(0), "EUR maaş TL tahakkuka yazılmaz");

    // Eski faturalar: kalemler fiyatlarıyla, iptal nedeni, küsurat yuvarlanmış.
    let invoices: Vec<(
        String,
        Option<i32>,
        Decimal,
        Decimal,
        bool,
        Option<String>,
        i64,
    )> = sqlx::query_as(
        "SELECT legacy_no, form_no, gross_amount, vat_amount, is_cancelled, cancel_reason,
                    (SELECT count(*) FROM legacy_invoice_lines l WHERE l.invoice_id = i.id)
               FROM legacy_invoices i ORDER BY legacy_no",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(invoices.len(), 6);
    assert_eq!(
        invoices[0],
        (
            "GEC-20260714-0001".into(),
            Some(101),
            dec!(1000),
            dec!(0),
            false,
            None,
            0
        )
    );
    assert_eq!(
        invoices[2],
        (
            "KM-2026-00003".into(),
            Some(103),
            dec!(210),
            dec!(10),
            true,
            Some("yanlış adet".into()),
            1
        )
    );
    assert_eq!(invoices[3].2, dec!(420.00));
    assert_eq!(invoices[5].1, None, "matbu numarası \"test1\"");
    let line: (String, i32, Option<Decimal>, Option<Decimal>) = sqlx::query_as(
        "SELECT l.product_name, l.quantity, l.unit_price, l.vat_percent
           FROM legacy_invoice_lines l JOIN legacy_invoices i ON i.id = l.invoice_id
          WHERE i.legacy_no = 'KM-2026-00002' AND l.product_id IS NOT NULL
          ORDER BY l.quantity DESC LIMIT 1",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(
        line,
        (
            "Petri Kabı 35 mm".into(),
            300,
            Some(dec!(1.5)),
            Some(dec!(5))
        )
    );
    let last: i32 = sqlx::query_scalar(
        "SELECT last_number FROM document_series WHERE doc_type = 'sales_invoice' AND year = 2026",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(last, 6);

    // Banka hesapları kendi alt hesaplarıyla.
    let accounts: Vec<(String, String, Option<String>, String)> = sqlx::query_as(
        "SELECT m.name, m.currency, m.iban, a.code FROM money_accounts m
           JOIN accounts a ON a.id = m.account_id ORDER BY a.code",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        accounts,
        [
            (
                "Garanti Bankası EUR".into(),
                "EUR".into(),
                Some("TR400006200000000000000001".into()),
                "102.01".into()
            ),
            (
                "Ziraat Bankası TRY".into(),
                "TRY".into(),
                Some("TR150001000000000000000002".into()),
                "102.02".into()
            ),
        ]
    );

    // Demirbaşlar: Dirhem'de kur yok, eski programın kuruyla.
    let assets: Vec<(String, Decimal, Decimal, Decimal, bool)> = sqlx::query_as(
        "SELECT name, cost, cost_try, cost_eur, supplier_id IS NOT NULL FROM fixed_assets
          ORDER BY acquired_on",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        assets,
        [
            (
                "Küçük Demirbaşlar".into(),
                dec!(7413.79),
                dec!(7413.79),
                dec!(149.77),
                true
            ),
            (
                "Otomatik bahçe kapısı · X-200".into(),
                dec!(907.63),
                dec!(45472.26),
                dec!(907.63),
                false
            ),
        ]
    );

    // Açılış önerisi.
    let proposal: Option<OpeningProposal> = admin.get("/api/v1/opening/proposal").await.json();
    let proposal = proposal.unwrap();
    assert_eq!(proposal.taken_at, report.taken_at);
    let items: Vec<(OpeningDirection, Option<&str>, Currency, Decimal, Decimal)> = proposal
        .items
        .iter()
        .map(|i| {
            (
                i.direction,
                i.doc_no.as_deref(),
                i.currency,
                i.amount,
                i.doc_amount,
            )
        })
        .collect();
    assert_eq!(
        items,
        [
            (
                OpeningDirection::Receivable,
                Some("KM-2026-00002"),
                Currency::Eur,
                dec!(330),
                dec!(630)
            ),
            (
                OpeningDirection::Receivable,
                Some("KM-2026-00004"),
                Currency::Eur,
                dec!(320),
                dec!(420)
            ),
            (
                OpeningDirection::Receivable,
                Some("KM-2026-00005"),
                Currency::Try,
                dec!(6600),
                dec!(11600)
            ),
            (
                OpeningDirection::Receivable,
                Some("KM-2026-00006"),
                Currency::Eur,
                dec!(105),
                dec!(105)
            ),
            (
                OpeningDirection::Payable,
                Some("F-1"),
                Currency::Eur,
                dec!(300),
                dec!(500)
            ),
            (
                OpeningDirection::Payable,
                Some("F-3"),
                Currency::Try,
                dec!(3000),
                dec!(3000)
            ),
        ]
    );
    let stock: Vec<(
        &str,
        Option<time::Date>,
        u32,
        Option<Decimal>,
        bool,
        Option<Decimal>,
    )> = proposal
        .stock
        .iter()
        .map(|s| {
            (
                s.product.as_str(),
                s.expiry_date,
                s.quantity,
                s.unit_cost_eur,
                s.cost_is_estimated,
                s.typical_price,
            )
        })
        .collect();
    assert_eq!(
        stock,
        [
            (
                "Eldiven No 8 · ESK-0002",
                Some(date!(2027 - 12 - 31)),
                40,
                None,
                true,
                Some(dec!(3))
            ),
            (
                "Petri Kabı · FALCON · P-100",
                None,
                50,
                Some(dec!(0.55)),
                false,
                Some(dec!(1.7))
            ),
            (
                "Petri Kabı · FALCON · P-100",
                Some(date!(2028 - 01 - 31)),
                60,
                Some(dec!(0.55)),
                true,
                Some(dec!(1.7))
            ),
            (
                "Petri Kabı · FALCON · P-100B",
                None,
                10,
                Some(dec!(1.1)),
                false,
                Some(dec!(2))
            ),
            // EUR kalem: eski programın 0,024'ü yerine fiyat; eksi parti için 4 adet düşüldü.
            (
                "Petri Kabı · FALCON · P-100B",
                None,
                16,
                Some(dec!(1.2)),
                false,
                Some(dec!(2))
            ),
            // TRY yazılı ama fiyat satış fiyatının altında: EUR sayılır, tahmini.
            (
                "Petri Kabı · FALCON · P-100B",
                None,
                5,
                Some(dec!(1.5)),
                true,
                Some(dec!(2))
            ),
        ]
    );
    let notes: Vec<&str> = proposal
        .stock
        .iter()
        .filter_map(|s| s.note.as_deref())
        .collect();
    assert!(
        notes.contains(
            &"Maliyet alış faturasından: F-1 faturasında 1,20 EUR. Eski program kuru 1 almış, \
              0,024 EUR yazmıştı. Eksi kalan için 4 adet düşüldü."
        ),
        "{notes:#?}"
    );
    assert!(
        notes.contains(
            &"Tahmini: F-1 faturasında 1,50 TRY yazılı; satış fiyatına göre EUR sayıldı. \
              Faturaya bakın."
        ),
        "{notes:#?}"
    );
    assert!(
        notes.contains(&"Maliyet alış faturasından: F-1 faturasında 27,50 TRY."),
        "{notes:#?}"
    );
    assert_eq!(proposal.accounts.len(), 2);

    // Fiyat önerisi eski faturanın kalem fiyatını kullanır.
    let (customer, product): (Uuid, Uuid) = sqlx::query_as(
        "SELECT (SELECT id FROM parties WHERE name = 'ALFA KLİNİK'),
                (SELECT id FROM products WHERE code = 'P-100')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    let suggestion: Option<PriceSuggestion> = admin
        .get(&format!(
            "/api/v1/prices/suggest?customer_id={customer}&product_id={product}&currency=EUR"
        ))
        .await
        .json();
    let suggestion = suggestion.unwrap();
    assert_eq!(suggestion.source, PriceSource::LastInvoice);
    assert_eq!(suggestion.unit_price, dec!(1.5));
    assert_eq!(suggestion.invoice_no.as_deref(), Some("KM-2026-00002"));

    // İkinci yükleme: hiçbir şey eklenmez.
    let counts = [
        count(&db, "products").await,
        count(&db, "parties").await,
        count(&db, "legacy_invoices").await,
        count(&db, "legacy_invoice_lines").await,
        count(&db, "money_accounts").await,
        count(&db, "fixed_assets").await,
    ];
    let again: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP_UNCOMPRESSED.to_vec())
        .await
        .json();
    assert_eq!(
        sections(&again),
        BTreeMap::from([
            ("Ürünler", (0, 0, 5, 1)),
            ("Müşteriler", (0, 0, 3, 0)),
            ("Tedarikçiler", (0, 0, 3, 0)),
            ("Personel", (0, 0, 1, 0)),
            ("Eski faturalar", (0, 0, 6, 0)),
            ("Banka hesapları", (0, 0, 2, 0)),
            ("Demirbaşlar", (0, 0, 2, 0)),
            ("Maaşlar", (0, 0, 2, 1)),
            ("Sigorta ve ihtiyat sandığı", (0, 0, 5, 0)),
            ("Giderler", (0, 0, 4, 1)),
            ("Eski satışlar", (0, 0, 5, 1)),
        ])
    );
    assert_eq!(
        counts,
        [
            count(&db, "products").await,
            count(&db, "parties").await,
            count(&db, "legacy_invoices").await,
            count(&db, "legacy_invoice_lines").await,
            count(&db, "money_accounts").await,
            count(&db, "fixed_assets").await,
        ]
    );
    assert_eq!(again.opening, report.opening);
}

#[sqlx::test(migrations = "../../migrations")]
async fn proposal_fills_the_opening_with_known_and_shared_costs(db: PgPool) {
    let admin = admin(&db).await;
    let reply = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-11-26', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(&db)
    .await
    .unwrap();
    let proposal: Option<OpeningProposal> = admin.get("/api/v1/opening/proposal").await.json();
    let proposal = proposal.unwrap();

    // Sayımda SKT'si eksik satırlara SKT yazıldı; maliyeti bilinmeyen satır 100 EUR'yu alır.
    let lines: Vec<OpeningStockLine> = proposal
        .stock
        .iter()
        .map(|s| OpeningStockLine {
            product_id: s.product_id,
            expiry_date: s.expiry_date.or(Some(date!(2027 - 06 - 30))),
            quantity: s.quantity,
            typical_price: s.typical_price,
            unit_cost_eur: s.unit_cost_eur,
            cost_is_estimated: s.cost_is_estimated,
        })
        .collect();
    let input = OpeningStockInput {
        id: Uuid::now_v7(),
        counted_on: date!(2026 - 11 - 27),
        total_cost_eur: dec!(100),
        lines,
    };
    let reply = admin.post("/api/v1/opening/stock", &input).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let status: OpeningStatus = reply.json();
    assert_eq!(
        status.entries[0].description,
        "Açılış stoğu 27.11.2026: 6 kalem, bedel 198,20 EUR (tahmini 140,50 EUR)"
    );
    let lots: Vec<(Decimal, bool)> = sqlx::query_as(
        "SELECT unit_cost_eur, cost_is_estimated FROM lots ORDER BY unit_cost_eur, cost_is_estimated",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        lots,
        [
            (dec!(0.55), false),
            (dec!(0.55), true),
            (dec!(1.1), false),
            (dec!(1.2), false),
            (dec!(1.5), true),
            (dec!(2.5), true),
        ]
    );

    // Bütün satırların maliyeti girildiyse toplam bedel boş kalmalı.
    let mut costed = input.clone();
    costed.id = Uuid::now_v7();
    costed.lines.retain(|line| line.unit_cost_eur.is_some());
    let reply = admin.post("/api/v1/opening/stock/preview", &costed).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    costed.total_cost_eur = Decimal::ZERO;
    let reply = admin.post("/api/v1/opening/stock/preview", &costed).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // Açık kalemler öneriden olduğu gibi açılır.
    let items = OpeningItemsInput {
        id: Uuid::now_v7(),
        as_of: date!(2026 - 11 - 27),
        items: proposal
            .items
            .iter()
            .map(|item| OpeningItemInput {
                id: Uuid::now_v7(),
                party_id: item.party_id,
                direction: item.direction,
                doc_no: item.doc_no.clone(),
                doc_date: item.doc_date,
                due_date: item.due_date,
                currency: item.currency,
                amount: item.amount,
            })
            .collect(),
    };
    let reply = admin.post("/api/v1/opening/items", &items).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn other_files_and_users_are_refused(db: PgPool) {
    let admin = admin(&db).await;
    let reply = admin
        .post_bytes("/api/v1/old-program/preview", b"not a dump".to_vec())
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem = reply.problem();
    assert!(
        problem.errors[0]
            .message
            .contains("PostgreSQL yedeği değil"),
        "{problem:?}"
    );
    let reply = admin
        .post_bytes("/api/v1/old-program/preview", Vec::new())
        .await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);

    let worker = Client::signed_in(&db, "ayse", "Çalışan").await;
    let reply = worker
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    let reply = worker.get("/api/v1/opening/proposal").await;
    assert_eq!(reply.status, StatusCode::FORBIDDEN);
    assert_eq!(count(&db, "legacy_links").await, 0);
}

/// Geçiş öncesi kayıtların hesap bazında TL bakiyesi (borç artı).
async fn history_totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_type IN ('expense', 'payroll_accrual')
          GROUP BY a.code ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

fn notes_of(report: &OldProgramReport) -> Vec<&str> {
    report.notes.iter().map(|n| n.text.as_str()).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn salaries_premiums_and_expenses_go_to_the_ledger_with_their_old_dates(db: PgPool) {
    let admin = admin(&db).await;
    let report: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    let notes = notes_of(&report);

    // Karşı hesap 500: kasa, banka, cari ve personel (335) satırı yok.
    // 770: maaş 60.000 + prim 11.500 + kira 1.000 GBP × 60 + bakım 1.000 + yemek 50 EUR × 50,1;
    // 760: akaryakıt (Araç) 2.000.
    assert_eq!(
        history_totals(&db).await,
        [
            ("500".to_owned(), dec!(-137005.00)),
            ("760".to_owned(), dec!(2000.00)),
            ("770".to_owned(), dec!(135005.00)),
        ]
    );
    let dates: Vec<(String, time::Date)> = sqlx::query_as(
        "SELECT source_type, entry_date FROM journal_entries
          WHERE source_type IN ('expense', 'payroll_accrual') ORDER BY entry_date, source_type",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        dates,
        [
            ("expense".to_owned(), date!(2026 - 08 - 01)),
            ("expense".to_owned(), date!(2026 - 08 - 10)),
            ("expense".to_owned(), date!(2026 - 08 - 11)),
            ("expense".to_owned(), date!(2026 - 08 - 31)),
            ("expense".to_owned(), date!(2026 - 08 - 31)),
            ("payroll_accrual".to_owned(), date!(2026 - 08 - 31)),
            ("expense".to_owned(), date!(2026 - 09 - 01)),
            ("expense".to_owned(), date!(2026 - 09 - 30)),
            ("payroll_accrual".to_owned(), date!(2026 - 09 - 30)),
        ]
    );

    let accruals: Vec<PayrollAccrual> = admin.get("/api/v1/payroll/accruals").await.json();
    assert_eq!(accruals.len(), 2);
    assert!(
        accruals
            .iter()
            .all(|a| a.before_opening && a.net_salary == dec!(30000))
    );
    let expenses: Vec<Expense> = admin
        .get("/api/v1/expenses?from=2026-01-01&to=2026-12-31")
        .await
        .json();
    assert_eq!(expenses.len(), 7);
    assert!(expenses.iter().all(|e| e.before_opening
        && e.input.money_account_id.is_none()
        && e.input.payee_id.is_none()));
    // Prim süzgeci (Personel sayfasındaki "Girilen primler"): yalnız personel maliyetine sayılan
    // kategorilerin fişleri.
    let premiums: Vec<Expense> = admin
        .get("/api/v1/expenses?from=2026-01-01&to=2026-12-31&personnel_cost=true")
        .await
        .json();
    let is_premium = |e: &Expense| e.category_name.ends_with("primleri");
    assert!(!premiums.is_empty() && premiums.iter().all(is_premium));
    // Aktarılan prim personeline bağlanır: personelin sayfasındaki "Primler" listesinde görünür.
    assert!(
        premiums
            .iter()
            .all(|e| e.input.employee_id.is_some() && e.employee_name.is_some()),
        "{premiums:#?}"
    );
    assert_eq!(
        premiums.len(),
        expenses.iter().filter(|&e| is_premium(e)).count()
    );
    let rent = expenses
        .iter()
        .find(|e| e.category_name == "Kira")
        .expect("kira");
    assert_eq!(
        (rent.input.currency, rent.gross_amount),
        (Currency::Try, dec!(60000))
    );
    assert_eq!(rent.input.description, "EV SAHİBİ");
    // Prim KDV'sizdir: kategori %0 ile açılır (boş oran masraf fişini %16 ile açardı).
    let fund: (bool, String, Option<Decimal>) = sqlx::query_as(
        "SELECT c.personnel_cost, a.code, c.vat_percent FROM expense_categories c
           JOIN accounts a ON a.id = c.account_id WHERE c.name = 'İhtiyat sandığı primleri'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(fund, (true, "770".to_owned(), Some(Decimal::ZERO)));

    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Eski programda ödenmemiş 1 maaş") && n.contains("Ekim 2026")),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("Eski programda ödenmemiş 1 prim")),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("1 gider eski programda ödenmemiş görünüyor (1.000,00 TRY)")),
        "{notes:#?}"
    );
    assert!(
        notes.iter().any(|n| n.contains("1.000,00 GBP × 60")),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n == &"Eski programda iptal edilmiş 1 gider aktarılmadı."),
        "{notes:#?}"
    );

    // Raporlar geçiş öncesini gösterir; kâr/zarar eksik olduğunu söyler.
    let query = "from=2026-08-01&to=2026-09-30&currency=TRY";
    let personnel: ReportTable = admin
        .get(&format!("/api/v1/reports/personnel-cost?{query}"))
        .await
        .json();
    let total = personnel
        .totals
        .as_ref()
        .and_then(|cells| cells.get(1))
        .and_then(|cell| cell.number());
    assert_eq!(total, Some(dec!(71500)), "{personnel:#?}");
    let profit: ReportTable = admin
        .get(&format!("/api/v1/reports/profit-loss?{query}"))
        .await
        .json();
    // Satışlar da deftere girdi: "eksik" notu çıkmaz.
    assert!(
        !profit
            .notes
            .iter()
            .any(|n| n.contains("henüz deftere girmedi")),
        "{:#?}",
        profit.notes
    );
    let november: ReportTable = admin
        .get("/api/v1/reports/profit-loss?from=2026-11-01&to=2026-11-30")
        .await
        .json();
    assert!(
        november
            .notes
            .iter()
            .any(|n| n.contains("geçiş öncesi satışlar")),
        "{:#?}",
        november.notes
    );

    // İkinci yükleme bir şey eklemez.
    let entries = count(&db, "journal_entries").await;
    let again: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    assert_eq!(sections(&again).get("Giderler"), Some(&(0, 0, 4, 1)));
    assert_eq!(count(&db, "journal_entries").await, entries);
}

#[sqlx::test(migrations = "../../migrations")]
async fn records_from_the_opening_day_on_stay_out(db: PgPool) {
    let admin = admin(&db).await;
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         VALUES ('2026-09-01', 'EUR', 'buying', 50, 'tcmb')",
    )
    .execute(&db)
    .await
    .unwrap();
    let bank = Uuid::now_v7();
    admin
        .put(
            &format!("/api/v1/money-accounts/{bank}"),
            &MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: "Banka TL".to_owned(),
                currency: Currency::Try,
                iban: None,
                is_active: true,
            },
        )
        .await;
    let reply = admin
        .post(
            "/api/v1/opening/money",
            &OpeningMoneyInput {
                id: Uuid::now_v7(),
                as_of: date!(2026 - 09 - 01),
                balances: vec![OpeningMoneyBalance {
                    money_account_id: bank,
                    amount: dec!(1000),
                }],
            },
        )
        .await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    let report: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    let all = sections(&report);
    assert_eq!(all.get("Maaşlar"), Some(&(1, 0, 0, 2)));
    // Ağustos: iki prim; Eylül: üçü de geçiş gününden sonra.
    assert_eq!(all.get("Sigorta ve ihtiyat sandığı"), Some(&(2, 0, 0, 3)));
    // 01.09'daki yemek geçiş günündedir; iptal edilen de girmez.
    assert_eq!(all.get("Giderler"), Some(&(3, 0, 0, 2)));
    let notes = notes_of(&report);
    assert!(
        notes.iter().any(
            |n| n.starts_with("2 maaş aktarılmadı: tarihi geçiş günü (01.09.2026)")
                && n.contains("Eylül 2026")
        ),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n.starts_with("1 gider aktarılmadı") && n.contains("LOKANTA")),
        "{notes:#?}"
    );
    // Bankanın açılış bakiyesi değişmez.
    let bank_total: Decimal = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN money_accounts m ON m.account_id = l.account_id WHERE m.id = $1",
    )
    .bind(bank)
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(bank_total, dec!(1000));
}

/// Eski satışların fişlerinin hesap bazında TL bakiyesi (borç artı).
async fn sale_totals(db: &PgPool) -> Vec<(String, Decimal)> {
    sqlx::query_as(
        "SELECT a.code, sum(l.debit_try - l.credit_try)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.source_type = 'legacy_invoice'
          GROUP BY a.code ORDER BY a.code",
    )
    .fetch_all(db)
    .await
    .unwrap()
}

/// Raporun satırları: (ilk sütun, sondan bir önceki sütun).
fn label_and_amount(table: &ReportTable) -> Vec<(String, Decimal)> {
    table
        .rows
        .iter()
        .map(|row| {
            let n = row.cells.len();
            (
                row.cells[0].label().unwrap_or_default().to_owned(),
                row.cells[n - 2].number().unwrap_or_default(),
            )
        })
        .collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn old_sales_go_to_the_ledger_with_an_estimated_cost(db: PgPool) {
    let admin = admin(&db).await;
    let report: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    // Beş fatura deftere girer; iptal edilen girmez.
    assert_eq!(sections(&report).get("Eski satışlar"), Some(&(5, 0, 0, 1)));
    let notes = notes_of(&report);
    assert!(
        notes.iter().any(|n| n.starts_with(
            "Satılan malın maliyeti tahminidir: satış × %35,3. Hizmet satışının maliyeti yoktur."
        )),
        "{notes:#?}"
    );
    assert!(
        notes
            .iter()
            .any(|n| n == &"Eski programda iptal edilmiş 1 fatura deftere girmedi."),
        "{notes:#?}"
    );
    // 600: KDV hariç satış (EUR × eski programın kuru, TL fatura olduğu gibi); 621: satış × 0,3534;
    // karşı hesap 500. Cari (120) ve stok (153) satırı yok.
    assert_eq!(
        sale_totals(&db).await,
        [
            ("500".to_owned(), dec!(74106.83)),
            ("600".to_owned(), dec!(-114610.00)),
            ("621".to_owned(), dec!(40503.17)),
        ]
    );
    let dates: Vec<time::Date> = sqlx::query_scalar(
        "SELECT entry_date FROM journal_entries WHERE source_type = 'legacy_invoice'
          ORDER BY entry_date",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        dates,
        [
            date!(2026 - 07 - 14),
            date!(2026 - 10 - 01),
            date!(2026 - 10 - 06),
            date!(2026 - 11 - 02),
            date!(2026 - 11 - 20),
        ]
    );

    // Ciro raporu eski satışları ayında gösterir; kalemi olmayan fatura ürün kırılımında ayrı
    // satırdır.
    let query = "from=2026-01-01&to=2026-12-31&currency=EUR";
    let months: ReportTable = admin
        .get(&format!("/api/v1/reports/turnover?{query}&by=month"))
        .await
        .json();
    assert_eq!(
        label_and_amount(&months),
        [
            ("Temmuz 2026".to_owned(), dec!(1000.00)),
            ("Ekim 2026".to_owned(), dec!(1000.00)),
            ("Kasım 2026".to_owned(), dec!(299.60)),
        ]
    );
    let products: ReportTable = admin
        .get(&format!("/api/v1/reports/turnover?{query}&by=product"))
        .await
        .json();
    assert_eq!(
        products.rows[0].cells[0].label(),
        Some("Ürünü bilinmeyen eski satışlar")
    );
    let profit: ReportTable = admin
        .get(&format!("/api/v1/reports/profit-loss?{query}"))
        .await
        .json();
    assert!(
        profit
            .notes
            .iter()
            .any(|n| n.contains("geçiş öncesi satışlar var") && n.contains("satış × %35,3")),
        "{:#?}",
        profit.notes
    );

    // Ürün sonradan hizmet yapılırsa ikinci yüklemede faturanın maliyeti kalkar: fiş geri alınır
    // ve yeniden yazılır. Öteki faturalar değişmez.
    sqlx::query("UPDATE products SET kind = 'service', expiry_tracked = false WHERE code = 'S-1'")
        .execute(&db)
        .await
        .unwrap();
    let again: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    assert_eq!(sections(&again).get("Eski satışlar"), Some(&(0, 1, 4, 1)));
    assert_eq!(
        sale_totals(&db).await,
        [
            ("500".to_owned(), dec!(77640.83)),
            ("600".to_owned(), dec!(-114610.00)),
            ("621".to_owned(), dec!(36969.17)),
        ]
    );
    let margin: ReportTable = admin
        .get(&format!("/api/v1/reports/gross-margin?{query}&by=product"))
        .await
        .json();
    let service = margin
        .rows
        .iter()
        .find(|row| row.cells[0].label().is_some_and(|l| l.contains("Montaj")))
        .expect("hizmet satırı");
    // Satış 10.000 TL / 50,1; maliyet yok.
    assert_eq!(service.cells[2].number(), Some(dec!(199.60)));
    assert_eq!(service.cells[3].number(), Some(dec!(0)));

    // Üçüncü yükleme bir şey değiştirmez.
    let entries = count(&db, "journal_entries").await;
    let third: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    assert_eq!(sections(&third).get("Eski satışlar"), Some(&(0, 0, 5, 1)));
    assert_eq!(count(&db, "journal_entries").await, entries);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_corrected_backup_fixes_the_net_amount_of_an_old_invoice(db: PgPool) {
    let admin = admin(&db).await;
    admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await;
    // Fatura Dirhem'de KDV dahil kalmış: KDV hariç tutar brütle aynı, KDV sıfır.
    sqlx::query(
        "UPDATE legacy_invoices SET net_amount = gross_amount, vat_amount = 0
          WHERE legacy_no = 'KM-2026-00004'",
    )
    .execute(&db)
    .await
    .unwrap();
    let again: OldProgramReport = admin
        .post_bytes("/api/v1/old-program/import", DUMP.to_vec())
        .await
        .json();
    // Yedekteki KDV hariç tutar ve KDV geri gelir.
    assert_eq!(sections(&again).get("Eski faturalar"), Some(&(0, 1, 5, 0)));
    let amounts: (Decimal, Decimal) = sqlx::query_as(
        "SELECT net_amount, vat_amount FROM legacy_invoices WHERE legacy_no = 'KM-2026-00004'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(amounts, (dec!(400.00), dec!(20.00)));
}
