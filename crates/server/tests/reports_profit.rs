//! Kârlılık raporları (Faz 4 3.3): kâr/zarar, brüt kâr marjı, gider dağılımı, personel
//! maliyeti. Değerler "bir ay" senaryosundan elle hesaplandı.
//!
//! Satılan malın maliyeti (parti maliyetiyle; açılış kuru 48):
//!
//! | Fatura | Kalem | Partiler | EUR | TL |
//! |---|---|---|---:|---:|
//! | 1 | 12 A × 150 = 1.800 EUR (90.000 TL) | açılış 10 × 100 (tahmini) + A2 2 × 110 | 1.000 + 220 | 48.000 + 11.000 |
//! | 3 | 4 B × 40 = 160 EUR (8.000 TL) | açılış 4 × 25 (tahmini) | 100 | 4.800 |
//! | 4 | 2 B × 1.500 TL = 60 EUR | açılış 2 × 25 (tahmini) | 50 | 2.400 |
//!
//! SMM 1.370 EUR = 66.200 TL; tahmini maliyetli kısım 1.150 EUR = 55.200 TL. Brüt kâr 650 EUR
//! = 34.800 TL. Kur farkı 646: 2.000 (ithalat) + 890 (çek) = 2.890 TL, EUR'da 0. İmha 689:
//! 4 C × 50 EUR = 200 EUR = 9.600 TL. Sayım 197: 1 B = 25 EUR = 1.200 TL.
//! Dönem kârı: 650 − 200 − 25 = 425 EUR; 34.800 + 2.890 − 9.600 − 1.200 = 26.890 TL.

use crate::common;
use crate::one_month;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CancelDocument, Cell, EmployeeInput, ExpenseCategory, ExpenseInput, PayrollAccrualInput,
    PostSalesInvoice, PurchaseInvoiceInput, PurchaseLineInput, ReportInfo, ReportTable,
    SalesInvoiceInput, SalesLineInput,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use uuid::Uuid;

const NOVEMBER: &str = "from=2026-11-01&to=2026-11-30";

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

/// Satırlar: (girinti, vurgu, ilk sütun, sütunun sayısı).
fn rows(table: &ReportTable, column: usize) -> Vec<(u8, bool, String, Option<Decimal>)> {
    table
        .rows
        .iter()
        .map(|r| {
            (
                r.level,
                r.emphasis,
                r.cells[0].label().unwrap_or_default().to_owned(),
                r.cells.get(column).and_then(Cell::number),
            )
        })
        .collect()
}

fn row(
    level: u8,
    emphasis: bool,
    label: &str,
    amount: Decimal,
) -> (u8, bool, String, Option<Decimal>) {
    (level, emphasis, label.to_owned(), Some(amount))
}

fn total(table: &ReportTable, column: usize) -> Option<Decimal> {
    table.totals.as_ref().and_then(|t| t[column].number())
}

/// Bir satırın sayıları (ilk sütun hariç; boş hücre `None`).
fn figures(table: &ReportTable, label: &str, level: u8) -> Vec<Option<Decimal>> {
    let row = table
        .rows
        .iter()
        .find(|r| r.level == level && r.cells[0].label() == Some(label))
        .unwrap_or_else(|| panic!("{label} satırı yok"));
    row.cells[1..].iter().map(Cell::number).collect()
}

fn some(values: &[Decimal]) -> Vec<Option<Decimal>> {
    values.iter().copied().map(Some).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn profit_and_loss_in_euro_and_lira(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    let eur = report(admin, "profit-loss", NOVEMBER).await;
    assert_eq!(
        rows(&eur, 1),
        [
            row(0, false, "Brüt satışlar", dec!(2020)),
            row(1, false, "600 Yurt İçi Satışlar", dec!(2020)),
            row(0, true, "Net satışlar", dec!(2020)),
            row(0, false, "Satılan malın maliyeti", dec!(-1370)),
            row(1, false, "Tahmini maliyetli partilerden", dec!(-1150)),
            row(1, false, "Kesin maliyetli partilerden", dec!(-220)),
            row(0, true, "Brüt satış kârı", dec!(650)),
            row(0, false, "Faaliyet giderleri", dec!(0)),
            row(0, true, "Faaliyet kârı", dec!(650)),
            // Kur farkı TL defterde; EUR alacağın EUR tahsilinde EUR'da yok.
            row(0, false, "Diğer faaliyetlerden gelir ve kârlar", dec!(0)),
            row(1, false, "646 Kambiyo Kârları", dec!(0)),
            row(0, false, "Olağandışı gider ve zararlar", dec!(-200)),
            row(
                1,
                false,
                "689 Diğer Olağandışı Gider ve Zararlar (-)",
                dec!(-200)
            ),
            row(0, false, "Sayım farkları", dec!(-25)),
            row(1, false, "197 Sayım ve Tesellüm Noksanları", dec!(-25)),
        ]
    );
    assert_eq!(total(&eur, 1), Some(dec!(425.00)));
    // Oran net satışlara göre: brüt kâr 650 / 2.020 = %32,2.
    assert_eq!(figures(&eur, "Brüt satış kârı", 0)[1], Some(dec!(32.2)));

    let try_ = report(admin, "profit-loss", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(
        rows(&try_, 1),
        [
            row(0, false, "Brüt satışlar", dec!(101000)),
            row(1, false, "600 Yurt İçi Satışlar", dec!(101000)),
            row(0, true, "Net satışlar", dec!(101000)),
            row(0, false, "Satılan malın maliyeti", dec!(-66200)),
            row(1, false, "Tahmini maliyetli partilerden", dec!(-55200)),
            row(1, false, "Kesin maliyetli partilerden", dec!(-11000)),
            row(0, true, "Brüt satış kârı", dec!(34800)),
            row(0, false, "Faaliyet giderleri", dec!(0)),
            row(0, true, "Faaliyet kârı", dec!(34800)),
            row(0, false, "Diğer faaliyetlerden gelir ve kârlar", dec!(2890)),
            row(1, false, "646 Kambiyo Kârları", dec!(2890)),
            row(0, false, "Olağandışı gider ve zararlar", dec!(-9600)),
            row(
                1,
                false,
                "689 Diğer Olağandışı Gider ve Zararlar (-)",
                dec!(-9600)
            ),
            row(0, false, "Sayım farkları", dec!(-1200)),
            row(1, false, "197 Sayım ve Tesellüm Noksanları", dec!(-1200)),
        ]
    );
    assert_eq!(total(&try_, 1), Some(dec!(26890.00)));

    // Tutarlılık: TL dönem kârı = gelir ve gider hesaplarının (ve 197/397) alacak − borç farkı.
    let ledger: Decimal = sqlx::query_scalar(
        "SELECT sum(l.credit_try - l.debit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id
          WHERE a.kind IN ('income', 'expense') OR a.code IN ('197', '397')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(ledger, dec!(26890.00));
}

#[sqlx::test(migrations = "../../migrations")]
async fn gross_margin_separates_estimated_opening_costs(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;

    // Ürün | Adet | Satış | Maliyet | Brüt kâr | Marj.
    let eur = report(admin, "gross-margin", NOVEMBER).await;
    let labels: Vec<(u8, bool, String)> = rows(&eur, 1)
        .into_iter()
        .map(|(level, emphasis, label, _)| (level, emphasis, label))
        .collect();
    let tahmini = "Tahmini maliyetli partilerden";
    assert_eq!(
        labels,
        [
            (0, false, "A · A".to_owned()),
            (1, false, tahmini.to_owned()),
            (0, false, "B · B".to_owned()),
            (1, false, tahmini.to_owned()),
            (
                0,
                true,
                "Kesin maliyetli partilerden yapılan satışlar".to_owned()
            ),
            (
                0,
                true,
                "Tahmini maliyetli partilerden yapılan satışlar".to_owned()
            ),
        ]
    );
    // A: 12 × 150 = 1.800; maliyet 10 × 100 + 2 × 110 = 1.220; kâr 580 (%32,2).
    let a = &eur.rows[0].cells;
    assert_eq!(
        a[1..].iter().map(Cell::number).collect::<Vec<_>>(),
        some(&[dec!(12), dec!(1800), dec!(1220), dec!(580), dec!(32.2)])
    );
    // A'nın açılış partisinden kısmı: 10 adet, satışın 10/12'si = 1.500; maliyet 1.000.
    assert_eq!(
        eur.rows[1].cells[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(10), dec!(1500), dec!(1000), dec!(500), dec!(33.3)])
    );
    // B: 160 + 60 = 220; maliyet 6 × 25 = 150; hepsi açılış partisinden.
    assert_eq!(
        eur.rows[2].cells[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(6), dec!(220), dec!(150), dec!(70), dec!(31.8)])
    );
    assert_eq!(
        figures(&eur, "Kesin maliyetli partilerden yapılan satışlar", 0),
        some(&[dec!(2), dec!(300), dec!(220), dec!(80), dec!(26.7)])
    );
    assert_eq!(
        figures(&eur, "Tahmini maliyetli partilerden yapılan satışlar", 0),
        some(&[dec!(16), dec!(1720), dec!(1150), dec!(570), dec!(33.1)])
    );
    assert_eq!(
        eur.totals.as_ref().unwrap()[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(18), dec!(2020), dec!(1370), dec!(650), dec!(32.2)])
    );

    // TL: maliyet yevmiyedeki 621 satırlarıyla aynı.
    let try_ = report(admin, "gross-margin", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(
        try_.rows[0].cells[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(12), dec!(90000), dec!(59000), dec!(31000), dec!(34.4)])
    );
    assert_eq!(
        figures(&try_, "Tahmini maliyetli partilerden yapılan satışlar", 0),
        some(&[dec!(16), dec!(86000), dec!(55200), dec!(30800), dec!(35.8)])
    );
    assert_eq!(
        try_.totals.as_ref().unwrap()[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(18), dec!(101000), dec!(66200), dec!(34800), dec!(34.5)])
    );
    let cogs: Decimal = sqlx::query_scalar(
        "SELECT sum(l.debit_try - l.credit_try) FROM journal_lines l
           JOIN accounts a ON a.id = l.account_id WHERE a.code = '621'",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(total(&try_, 3), Some(cogs));

    // Müşteri kırılımı ve süzgeç: K2'ye 2 B, 60 EUR, maliyet 50.
    let k2 = report(
        admin,
        "gross-margin",
        &format!("{NOVEMBER}&by=customer&customer_id={}", world.k2),
    )
    .await;
    assert_eq!(
        k2.rows[0].cells[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(2), dec!(60), dec!(50), dec!(10), dec!(16.7)])
    );
    assert_eq!(k2.rows[0].cells[0].label(), Some("K2 Hastane"));
    // Marka kırılımı: markasız ürünler tek satır.
    let brand = report(admin, "gross-margin", &format!("{NOVEMBER}&by=brand")).await;
    assert_eq!(brand.rows[0].cells[0].label(), Some("Markasız"));
    assert_eq!(total(&brand, 4), Some(dec!(650.00)));
}

async fn insert_product(db: &PgPool, code: &str) -> Uuid {
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO products (id, code, name, tax_rate_id, default_currency, expiry_tracked, created_by)
         VALUES ($1, $2, $2, (SELECT id FROM tax_rates WHERE percent = 5), 'EUR', false,
                 (SELECT id FROM users LIMIT 1))",
    )
    .bind(id)
    .bind(code)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn sell_eur(admin: &Client, customer: Uuid, day: u8, line: SalesLineInput, form_no: u32) {
    let id = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/sales-invoices/{id}"),
            &SalesInvoiceInput {
                customer_id: customer,
                invoice_date: one_month::day(day),
                due_date: None,
                currency: Currency::Eur,
                notes: None,
                lines: vec![line],
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = admin
        .post(
            &format!("/api/v1/sales-invoices/{id}/post"),
            &PostSalesInvoice {
                form_no,
                pending: Vec::new(),
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
}

/// Kabul ölçütü: EUR ile alınıp EUR ile satılan malın brüt kârı kur değişiminden etkilenmez.
/// D: 5. gün (kur 48) 5 × 80 EUR alış; 20. gün (kur 50) 2 adet, 26. gün (kur 51) 3 adet,
/// ikisi de 120 EUR. EUR kârı her satışta adet başına 40 EUR (%33,3); TL kârı kurla değişir:
/// 2 × 120 × 50 − 2 × 3.840 = 4.320 TL (%36,0) ve 3 × 120 × 51 − 3 × 3.840 = 6.840 TL (%37,3).
#[sqlx::test(migrations = "../../migrations")]
async fn euro_profit_of_euro_goods_ignores_the_exchange_rate(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;
    let d = insert_product(&db, "D").await;
    let bill = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/purchase-invoices/{bill}"),
            &PurchaseInvoiceInput {
                supplier_id: world.supplier,
                supplier_invoice_no: "D-1".to_owned(),
                invoice_date: one_month::day(5),
                due_date: None,
                received_on: None,
                currency: Currency::Eur,
                import_file_id: None,
                notes: None,
                prices_include_vat: false,
                lines: vec![PurchaseLineInput {
                    id: Uuid::now_v7(),
                    product_id: d,
                    quantity: 5,
                    unit_price: dec!(80),
                    vat_percent: Decimal::ZERO,
                    expiry_date: None,
                    lot_no: None,
                }],
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = admin
        .post(
            &format!("/api/v1/purchase-invoices/{bill}/post"),
            &serde_json::json!({}),
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let sale = |quantity| SalesLineInput {
        id: Uuid::now_v7(),
        product_id: d,
        description: "D".to_owned(),
        quantity,
        unit_price: dec!(120),
        discount_percent: Decimal::ZERO,
        vat_percent: dec!(5),
        lots: Vec::new(),
    };
    sell_eur(admin, world.k1, 20, sale(2), 20).await;
    sell_eur(admin, world.k1, 26, sale(3), 21).await;

    let margin = |from: u8, to: u8, currency: &'static str| {
        let query =
            format!("from=2026-11-{from:02}&to=2026-11-{to:02}&currency={currency}&product_id={d}");
        async move {
            let table = report(admin, "gross-margin", &query).await;
            table.totals.unwrap()[1..]
                .iter()
                .map(Cell::number)
                .collect::<Vec<_>>()
        }
    };
    assert_eq!(
        margin(20, 20, "EUR").await,
        some(&[dec!(2), dec!(240), dec!(160), dec!(80), dec!(33.3)])
    );
    assert_eq!(
        margin(26, 26, "EUR").await,
        some(&[dec!(3), dec!(360), dec!(240), dec!(120), dec!(33.3)])
    );
    assert_eq!(
        margin(1, 30, "EUR").await,
        some(&[dec!(5), dec!(600), dec!(400), dec!(200), dec!(33.3)])
    );
    assert_eq!(
        margin(20, 20, "TRY").await,
        some(&[dec!(2), dec!(12000), dec!(7680), dec!(4320), dec!(36.0)])
    );
    assert_eq!(
        margin(26, 26, "TRY").await,
        some(&[dec!(3), dec!(18360), dec!(11520), dec!(6840), dec!(37.3)])
    );
    // Kesin maliyetli parti: tahmini satır yok.
    let table = report(admin, "gross-margin", &format!("{NOVEMBER}&product_id={d}")).await;
    assert_eq!(table.rows.len(), 1);
}

async fn category(admin: &Client, name: &str) -> Uuid {
    let all: Vec<ExpenseCategory> = admin.get("/api/v1/expense-categories").await.json();
    all.into_iter()
        .find(|c| c.input.name == name)
        .unwrap_or_else(|| panic!("{name} kategorisi yok"))
        .id
}

async fn expense(
    admin: &Client,
    world: &one_month::OneMonth,
    day: u8,
    category: Uuid,
    net: Decimal,
    vat: Decimal,
) -> Uuid {
    let id = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/expenses/{id}"),
            &ExpenseInput {
                expense_date: one_month::day(day),
                category_id: category,
                description: "Gider".to_owned(),
                document_no: None,
                payee_id: Some(world.broker),
                money_account_id: None,
                currency: Currency::Try,
                net_amount: net,
                vat_percent: vat,
                vat_amount: None,
                vat_deductible: true,
                notes: None,
                employee_id: None,
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    id
}

/// Gider dökümünün satırları: (açıklama, kategori, tutar).
fn detail_lines(table: &ReportTable) -> Vec<(String, String, Decimal)> {
    table
        .rows
        .iter()
        .map(|r| {
            (
                r.cells[1].label().unwrap_or_default().to_owned(),
                r.cells[3].label().unwrap_or_default().to_owned(),
                r.cells[5].number().unwrap_or_default(),
            )
        })
        .collect()
}

fn detail_line(text: &str, category: &str, amount: Decimal) -> (String, String, Decimal) {
    (text.to_owned(), category.to_owned(), amount)
}

/// Giderler ve personel: 21. gün (kur 50) kira 10.000 TL + %16 KDV (gider KDV hariç), sosyal
/// sigorta 5.000 TL; 27. gün (kur 51) elektrik 2.550 TL; maaş tahakkuku 30.000 + 1.000 TL
/// (30.11, kur 51).
///
/// | Kalem | TL | EUR |
/// |---|---:|---:|
/// | Kira (770) | 10.000 | 200,00 |
/// | Sosyal sigorta primleri (770) | 5.000 | 100,00 |
/// | Elektrik (770) | 2.550 | 50,00 |
/// | Maaş tahakkukları (770) | 31.000 | 607,84 |
/// | Toplam | 48.550 | 957,84 |
#[sqlx::test(migrations = "../../migrations")]
async fn expenses_by_category_and_personnel_cost(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;
    let rent = expense(
        admin,
        &world,
        21,
        category(admin, "Kira").await,
        dec!(10000),
        dec!(16),
    )
    .await;
    expense(
        admin,
        &world,
        21,
        category(admin, "Sosyal sigorta primleri").await,
        dec!(5000),
        Decimal::ZERO,
    )
    .await;
    expense(
        admin,
        &world,
        27,
        category(admin, "Elektrik").await,
        dec!(2550),
        Decimal::ZERO,
    )
    .await;
    let employee = Uuid::now_v7();
    let reply = admin
        .put(
            &format!("/api/v1/employees/{employee}"),
            &EmployeeInput {
                name: "Ayşe Kaya".to_owned(),
                national_id: None,
                phone: None,
                hired_on: None,
                job_title: None,
                net_salary: dec!(30000),
                iban: None,
                is_active: true,
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let reply = admin
        .put(
            &format!("/api/v1/payroll/accruals/{}", Uuid::now_v7()),
            &PayrollAccrualInput {
                employee_id: employee,
                period: one_month::day(1),
                net_salary: None,
                extras: dec!(1000),
                notes: None,
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );

    // Gider dağılımı, kategori: Kategori | Hesap | Tutar | Pay.
    let by_category = report(
        admin,
        "expense-breakdown",
        &format!("{NOVEMBER}&currency=TRY"),
    )
    .await;
    assert_eq!(
        rows(&by_category, 2),
        [
            row(0, false, "Yazılan maaşlar", dec!(31000)),
            row(0, false, "Kira", dec!(10000)),
            row(0, false, "Sosyal sigorta primleri", dec!(5000)),
            row(0, false, "Elektrik", dec!(2550)),
        ]
    );
    assert_eq!(by_category.rows[0].cells[1], Cell::text("770"));
    assert_eq!(total(&by_category, 2), Some(dec!(48550.00)));
    let eur = report(admin, "expense-breakdown", NOVEMBER).await;
    assert_eq!(
        rows(&eur, 2),
        [
            row(0, false, "Yazılan maaşlar", dec!(607.84)),
            row(0, false, "Kira", dec!(200)),
            row(0, false, "Sosyal sigorta primleri", dec!(100)),
            row(0, false, "Elektrik", dec!(50)),
        ]
    );
    assert_eq!(total(&eur, 2), Some(dec!(957.84)));
    // Hesap kırılımı: hesap ve altında kategoriler.
    let by_account = report(
        admin,
        "expense-breakdown",
        &format!("{NOVEMBER}&currency=TRY&by=account"),
    )
    .await;
    assert_eq!(
        rows(&by_account, 1)[..2],
        [
            row(0, false, "770 Genel Yönetim Giderleri", dec!(48550)),
            row(1, false, "Yazılan maaşlar", dec!(31000)),
        ]
    );
    let by_month = report(admin, "expense-breakdown", &format!("{NOVEMBER}&by=month")).await;
    assert_eq!(
        rows(&by_month, 1)[0],
        row(0, false, "Kasım 2026", dec!(957.84))
    );

    // Her satırın adı gider dökümüne bağlantıdır: raporun dönemi ve para birimi, satırın
    // süzgeci. Alt satır ana satırın süzgecine kategorisini ekler; ay satırı dönemin o aya
    // düşen kısmıdır.
    const DETAIL: &str = "/raporlar/expense-detail?from=2026-11-01&to=2026-11-30";
    assert_eq!(
        by_category.rows[0].cells[0],
        Cell::link(
            "Yazılan maaşlar",
            format!("{DETAIL}&currency=TRY&category=Yaz%C4%B1lan%20maa%C5%9Flar")
        )
    );
    assert_eq!(
        by_category.rows[1].cells[0],
        Cell::link("Kira", format!("{DETAIL}&currency=TRY&category=Kira"))
    );
    assert_eq!(
        by_account.rows[0].cells[0],
        Cell::link(
            "770 Genel Yönetim Giderleri",
            format!("{DETAIL}&currency=TRY&account=770")
        )
    );
    assert_eq!(
        by_account.rows[2].cells[0],
        Cell::link(
            "Kira",
            format!("{DETAIL}&currency=TRY&category=Kira&account=770")
        )
    );
    assert_eq!(
        by_month.rows[0].cells[0],
        Cell::link("Kasım 2026", format!("{DETAIL}&currency=EUR"))
    );
    let from_tenth = report(
        admin,
        "expense-breakdown",
        "from=2026-11-10&to=2026-12-05&by=month",
    )
    .await;
    assert_eq!(
        from_tenth.rows[0].cells[0],
        Cell::link(
            "Kasım 2026",
            "/raporlar/expense-detail?from=2026-11-10&to=2026-11-30&currency=EUR"
        )
    );

    // Gider dökümü: dağılımdaki tutarların belgeleri, tarih sırasıyla; toplam dağılımın
    // toplamına eşit. Masraf fişi kendi sayfasına, maaş personelin sayfasına bağlanır.
    let detail = report(admin, "expense-detail", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(
        detail_lines(&detail),
        [
            detail_line("Gider", "Kira", dec!(10000)),
            detail_line("Gider", "Sosyal sigorta primleri", dec!(5000)),
            detail_line("Gider", "Elektrik", dec!(2550)),
            detail_line(
                "Kasım 2026 maaşı · Ayşe Kaya",
                "Yazılan maaşlar",
                dec!(31000)
            ),
        ]
    );
    assert_eq!(total(&detail, 5), Some(dec!(48550.00)));
    assert_eq!(detail.totals.as_ref().unwrap()[1], Cell::text("4 satır"));
    assert_eq!(
        detail.rows[0].cells[..2],
        [
            Cell::Date(one_month::day(21)),
            Cell::link("Gider", format!("/giderler/{rent}"))
        ]
    );
    assert_eq!(detail.rows[0].cells[4], Cell::text("770"));
    assert_eq!(
        detail.rows[3].cells[1],
        Cell::link(
            "Kasım 2026 maaşı · Ayşe Kaya",
            format!("/personel/{employee}")
        )
    );
    let eur = report(admin, "expense-detail", NOVEMBER).await;
    assert_eq!(total(&eur, 5), Some(dec!(957.84)));
    // Tutara göre: en büyük üstte.
    let by_amount = report(
        admin,
        "expense-detail",
        &format!("{NOVEMBER}&currency=TRY&by=amount"),
    )
    .await;
    assert_eq!(
        detail_lines(&by_amount)
            .iter()
            .map(|l| l.2)
            .collect::<Vec<_>>(),
        [dec!(31000), dec!(10000), dec!(5000), dec!(2550)]
    );
    // Dağılımdaki bağlantının süzgeçleri: kategori (kategorisiz giderde kaynağın adı) ve hesap.
    let rent_only = report(
        admin,
        "expense-detail",
        &format!("{NOVEMBER}&currency=TRY&category=Kira"),
    )
    .await;
    assert_eq!(
        detail_lines(&rent_only),
        [detail_line("Gider", "Kira", dec!(10000))]
    );
    assert_eq!(rent_only.title, "Gider dökümü · Kira");
    assert_eq!(
        rent_only.subtitle,
        "01.11.2026 – 30.11.2026 · TRY · Kategori: Kira"
    );
    let salaries = report(
        admin,
        "expense-detail",
        &format!("{NOVEMBER}&category=Yaz%C4%B1lan%20maa%C5%9Flar"),
    )
    .await;
    assert_eq!(salaries.rows.len(), 1);
    assert_eq!(total(&salaries, 5), Some(dec!(607.84)));
    let account = report(
        admin,
        "expense-detail",
        &format!("{NOVEMBER}&currency=TRY&account=770&category=Elektrik"),
    )
    .await;
    assert_eq!(
        detail_lines(&account),
        [detail_line("Gider", "Elektrik", dec!(2550))]
    );
    assert_eq!(
        account.subtitle,
        "01.11.2026 – 30.11.2026 · TRY · Hesap: 770 · Kategori: Elektrik"
    );
    let other_account = report(admin, "expense-detail", &format!("{NOVEMBER}&account=760")).await;
    assert!(other_account.rows.is_empty());
    assert_eq!(total(&other_account, 5), Some(Decimal::ZERO));

    // Kâr/zarar: faaliyet giderleri hesap ve kategori bazında; dönem kârı 425 − 957,84.
    let pl = report(admin, "profit-loss", NOVEMBER).await;
    assert_eq!(
        figures(&pl, "Faaliyet giderleri", 0)[0],
        Some(dec!(-957.84))
    );
    assert_eq!(figures(&pl, "Kira", 2)[0], Some(dec!(-200.00)));
    assert_eq!(total(&pl, 1), Some(dec!(-532.84)));
    let pl_try = report(admin, "profit-loss", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(total(&pl_try, 1), Some(dec!(-21660.00)));

    // Personel maliyeti: maaş + sosyal sigorta (vergi kategorisinde gider yok).
    let personnel = report(admin, "personnel-cost", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(
        rows(&personnel, 1),
        [
            row(0, false, "Yazılan maaşlar", dec!(31000)),
            row(1, false, "Ayşe Kaya", dec!(31000)),
            row(0, false, "Sosyal sigorta primleri", dec!(5000)),
        ]
    );
    assert_eq!(total(&personnel, 1), Some(dec!(36000.00)));
    assert!(
        personnel.notes.iter().any(|n| n
            == "Personel maliyetine sayılan gider kategorileri: İhtiyat sandığı primleri, Sosyal sigorta primleri."),
        "{:#?}",
        personnel.notes
    );
    let monthly = report(admin, "personnel-cost", &format!("{NOVEMBER}&by=month")).await;
    assert_eq!(
        monthly.rows[0].cells[1..]
            .iter()
            .map(Cell::number)
            .collect::<Vec<_>>(),
        some(&[dec!(607.84), dec!(100), dec!(707.84)])
    );

    // Maliyet görebilen ama maaş göremeyen rolde kişi satırı yok.
    sqlx::raw_sql(
        "INSERT INTO roles (id, name, is_system) VALUES ('00000000-0000-0000-0000-00000000c057', 'Muhasebe', false);
         INSERT INTO role_permissions (role_id, permission) VALUES
             ('00000000-0000-0000-0000-00000000c057', 'cost.view');",
    )
    .execute(&db)
    .await
    .unwrap();
    let accountant = Client::signed_in(&db, "mehmet", "Muhasebe").await;
    let personnel = report(&accountant, "personnel-cost", NOVEMBER).await;
    assert_eq!(personnel.rows.len(), 2);
    assert!(personnel.rows.iter().all(|r| r.level == 0));
    // Gider dökümünde de: maaşlar ayın toplamı, kişi adı ve bağlantı yok.
    let detail = report(
        &accountant,
        "expense-detail",
        &format!("{NOVEMBER}&currency=TRY"),
    )
    .await;
    assert_eq!(detail.rows[3].cells[1], Cell::text("Kasım 2026 maaşları"));
    assert_eq!(total(&detail, 5), Some(dec!(48550.00)));
    assert!(
        detail
            .notes
            .iter()
            .any(|n| n.starts_with("Yazılan maaşlar ayın toplamı")),
        "{:#?}",
        detail.notes
    );

    // İptal edilen masraf fişi dökümden düşer (ters kayıt fişin tarihini taşır).
    let reply = admin
        .post(
            &format!("/api/v1/expenses/{rent}/cancel"),
            &CancelDocument {
                reason: "Yanlış girildi".to_owned(),
            },
        )
        .await;
    assert!(
        reply.status.is_success(),
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let detail = report(admin, "expense-detail", &format!("{NOVEMBER}&currency=TRY")).await;
    assert_eq!(detail.rows.len(), 3);
    assert_eq!(total(&detail, 5), Some(dec!(38550.00)));
    let by_category = report(
        admin,
        "expense-breakdown",
        &format!("{NOVEMBER}&currency=TRY"),
    )
    .await;
    assert_eq!(total(&by_category, 2), Some(dec!(38550.00)));
}

#[sqlx::test(migrations = "../../migrations")]
async fn profit_reports_are_closed_to_employees_and_export_to_excel(db: PgPool) {
    let world = one_month::build(&db).await;
    let admin = &world.admin;
    let employee = Client::signed_in(&db, "ayse", "Çalışan").await;
    let profit = [
        "profit-loss",
        "gross-margin",
        "expense-breakdown",
        "expense-detail",
        "personnel-cost",
    ];
    let catalog: Vec<ReportInfo> = admin.get("/api/v1/reports").await.json();
    for key in profit {
        let info = catalog.iter().find(|r| r.key == key).expect(key);
        assert!(info.needs_cost, "{key}");
        for by in info.breakdowns.iter().map(|c| c.key.as_str()).chain([""]) {
            let file = admin
                .get(&format!("/api/v1/reports/{key}/xlsx?{NOVEMBER}&by={by}"))
                .await;
            assert_eq!(file.status, StatusCode::OK, "{key} {by}");
            assert!(file.body.starts_with(b"PK"), "{key} {by}");
        }
        for url in [
            format!("/api/v1/reports/{key}?{NOVEMBER}"),
            format!("/api/v1/reports/{key}/xlsx?{NOVEMBER}"),
        ] {
            assert_eq!(
                employee.get(&url).await.status,
                StatusCode::FORBIDDEN,
                "{url}"
            );
        }
    }
    let visible: Vec<ReportInfo> = employee.get("/api/v1/reports").await.json();
    assert!(visible.iter().all(|r| !profit.contains(&r.key.as_str())));
}
