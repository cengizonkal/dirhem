//! Uydurma verilerle uçtan uca testler. Gerçek müşteri verisi kullanılmaz: dört dosya her
//! testte geçici bir dizine `rust_xlsxwriter` ile yazılır.

use std::path::{Path, PathBuf};

use rust_decimal::Decimal;
use rust_xlsxwriter::Workbook;
use sqlx::PgPool;
use uuid::Uuid;

use crate::import::{self, Existing};
use crate::records::{self, Severity};
use crate::report;

/// Hücre: metin, sayı ya da boş.
enum Cell<'a> {
    T(&'a str),
    N(f64),
    E,
}
use Cell::{E, N, T};

fn write(dir: &Path, file: &str, header: &[&str], rows: &[Vec<Cell>]) {
    let mut workbook = Workbook::new();
    let sheet = workbook.add_worksheet();
    for (col, name) in header.iter().enumerate() {
        sheet.write_string(0, col as u16, *name).unwrap();
    }
    for (r, row) in rows.iter().enumerate() {
        for (c, cell) in row.iter().enumerate() {
            let (r, c) = (r as u32 + 1, c as u16);
            match cell {
                T(text) => {
                    sheet.write_string(r, c, *text).unwrap();
                }
                N(number) => {
                    sheet.write_number(r, c, *number).unwrap();
                }
                E => {}
            }
        }
    }
    workbook.save(dir.join(file)).unwrap();
}

/// Dört dosyalık uydurma bir dışa aktarım.
struct Export(PathBuf);

impl Drop for Export {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn export() -> Export {
    let dir = std::env::temp_dir().join(format!("dirhem-legacy-{}", Uuid::now_v7()));
    std::fs::create_dir_all(&dir).unwrap();
    write(
        &dir,
        "Musteriler_20260101.xlsx",
        &["Firma Adı", "Telefon", "E-mail", "Vergi No", "Adres"],
        &[
            vec![T("Alfa Klinik"), E, E, E, E],
            vec![T("Beta Lab"), T("0392 000"), E, T("123"), T("Lefkoşa")],
            vec![T("ALFA  klinik"), E, E, E, E],
        ],
    );
    // Sütun sırası bilerek karışık: başlıktan eşlenmeli.
    write(
        &dir,
        "Stok_Listesi_20260101.xlsx",
        &[
            "Ürün Adı",
            "Stok Kodu",
            "Marka",
            "Alış Fiyatı",
            "Satış Fiyatı",
            "KDV Oranı %",
            "Para Birimi",
            "Stok",
            "Minimum Stok",
        ],
        &[
            vec![
                T("Petri 90"),
                T("P-90"),
                T("Marka A"),
                N(10.0),
                N(42.5),
                N(5.0),
                T("EUR"),
                N(12.0),
                N(5.0),
            ],
            vec![
                T("Petri 90"),
                T("P-90B"),
                T("Marka B"),
                N(9.0),
                N(40.0),
                N(5.0),
                T("EUR"),
                N(-3.0),
                E,
            ],
            vec![
                T("Eldiven"),
                E,
                E,
                E,
                N(0.45),
                N(16.0),
                T("TRY"),
                N(100.0),
                E,
            ],
            vec![
                T("Toplu stok"),
                T("TOPLU"),
                E,
                E,
                E,
                N(0.0),
                T("EUR"),
                N(1.0),
                E,
            ],
            vec![
                T("Kablo"),
                T("K-1"),
                E,
                E,
                N(5.0),
                N(18.0),
                T("EUR"),
                N(2.0),
                E,
            ],
        ],
    );
    write(
        &dir,
        "Satislar_20260101.xlsx",
        &[
            "Satış No",
            "Fatura No",
            "Matbu Fatura No",
            "Tarih",
            "Müşteri",
            "Ara Toplam",
            "İskonto",
            "KDV",
            "Genel Toplam",
            "Para Birimi",
            "Durum",
            "İptal Tarihi",
            "İptal Açıklaması",
        ],
        &[
            vec![
                N(1.0),
                T("GEC-20250101-0001"),
                T("10"),
                T("2025-12-01 10:00:00"),
                T("Alfa Klinik"),
                N(100.0),
                N(0.0),
                N(0.0),
                N(100.0),
                T("EUR"),
                T("AKTİF"),
                E,
                E,
            ],
            vec![
                N(2.0),
                T("KM-2026-00007"),
                T("11"),
                T("2026-01-05 11:00:00"),
                T("Beta Lab"),
                N(85.0),
                N(0.0),
                N(4.25),
                N(89.25),
                T("EUR"),
                T("AKTİF"),
                E,
                E,
            ],
            vec![
                N(3.0),
                T("KM-2026-00008"),
                T("X12"),
                T("2026-01-06 09:30:00"),
                T("Gama Ltd"),
                N(10.0),
                N(0.0),
                N(0.5),
                N(10.5),
                T("EUR"),
                T("İPTAL"),
                T("2026-01-06 10:00:00"),
                T("test faturası"),
            ],
            vec![
                N(4.0),
                T("KM-2026-00009"),
                E,
                T("2026-01-07 09:30:00"),
                T("Alfa Klinik"),
                N(4.5),
                N(0.0),
                N(0.72),
                N(5.22),
                T("TRY"),
                T("AKTİF"),
                E,
                E,
            ],
        ],
    );
    write(
        &dir,
        "Stok_Hareketleri_20260101.xlsx",
        &[
            "Hareket No",
            "Tarih",
            "Stok Kodu",
            "Ürün",
            "Hareket Tipi",
            "Miktar",
            "Açıklama",
        ],
        &[
            vec![
                N(1.0),
                T("2026-01-05 11:00:00"),
                T("P-90"),
                T("Petri 90"),
                T("SATIŞ"),
                N(-1.0),
                T("Fatura: KM-2026-00007 - Beta Lab | LOT: L1 | SKT: 2027-01-01"),
            ],
            vec![
                N(2.0),
                T("2026-01-05 11:00:00"),
                T("P-90"),
                T("Petri 90"),
                T("SATIŞ"),
                N(-1.0),
                T("Fatura: KM-2026-00007 - Beta Lab | LOT: L2 | SKT: -"),
            ],
            vec![
                N(3.0),
                T("2026-01-05 11:00:00"),
                E,
                T("Eldiven"),
                T("SATIŞ"),
                N(-10.0),
                T("Fatura: KM-2026-00009 - Alfa Klinik | LOT: - | SKT: -"),
            ],
            vec![
                N(4.0),
                T("2026-01-02 08:00:00"),
                T("P-90"),
                T("Petri 90"),
                T("ALIŞ"),
                N(20.0),
                T("Yerel alış | LOT: AUTO-1 | not"),
            ],
            vec![
                N(5.0),
                T("2026-01-03 08:00:00"),
                T("P-90"),
                T("Petri 90"),
                T("YÖNETİCİ SİLME"),
                N(-1.0),
                T("Silinen LOT: L9 | Kaynak: x | Neden: y"),
            ],
        ],
    );
    Export(dir)
}

fn existing_rates() -> Existing {
    Existing {
        tax_rates: [0, 5, 16]
            .into_iter()
            .map(|p| (Uuid::now_v7(), Decimal::from(p)))
            .collect(),
        ..Existing::default()
    }
}

fn categories(issues: &[records::Issue]) -> Vec<(&'static str, usize)> {
    let mut out: Vec<(&'static str, usize)> = Vec::new();
    for issue in issues {
        match out.iter_mut().find(|(c, _)| *c == issue.category) {
            Some((_, n)) => *n += 1,
            None => out.push((issue.category, 1)),
        }
    }
    out.sort();
    out
}

#[test]
fn the_report_lists_the_cleanup_items() {
    let export = export();
    let legacy = records::load(&export.0).unwrap();
    assert_eq!(
        (
            legacy.customers.len(),
            legacy.products.len(),
            legacy.sales.len(),
            legacy.movements.len()
        ),
        (3, 5, 4, 5)
    );
    let issues = report::analyse(&legacy);
    let found = categories(&issues);
    for expected in [
        ("Kodsuz ürünler", 1),
        ("Eksi stoklu ürünler", 1),
        ("\"Toplu stok\" kalemi", 1),
        ("Tekrar eden ürün adları", 2),
        ("Tekrar eden müşteri adları", 2),
        ("Faturadaki müşteri listede yok", 1),
        ("Test faturaları", 1),
        ("Matbu numara sorunları", 2),
        ("Bilinmeyen KDV oranı", 1),
        ("Yönetici düzeltme ve silmeleri", 1),
    ] {
        assert!(found.contains(&expected), "{expected:?} yok: {found:?}");
    }
    // Satış hareketleri faturalarına bağlanır.
    assert!(
        !found
            .iter()
            .any(|(c, _)| *c == "Satış hareketinin faturası bulunamadı")
    );

    let text = report::render(&legacy, &issues);
    assert!(
        text.contains("program KM-2026-00010 ile devam eder"),
        "{text}"
    );
    assert!(text.contains("En büyük matbu numara: 11"), "{text}");
}

#[test]
fn a_missing_column_is_a_clear_error() {
    let export = export();
    write(
        &export.0,
        "Musteriler_20260102.xlsx",
        &["Firma", "Telefon"],
        &[vec![T("Alfa Klinik"), E]],
    );
    let error = records::load(&export.0)
        .err()
        .expect("hata beklenirdi")
        .to_string();
    assert!(error.contains("\"Firma Adı\" sütunu yok"), "{error}");
    assert!(
        error.contains("Musteriler_20260102.xlsx"),
        "en yeni dosya okunmalı: {error}"
    );
}

#[test]
fn the_plan_cleans_codes_and_builds_archive_lines() {
    let export = export();
    let legacy = records::load(&export.0).unwrap();
    let plan = import::plan(&legacy, &existing_rates());

    let codes: Vec<&str> = plan.products.iter().map(|p| p.code.as_str()).collect();
    // Toplu stok ve tanınmayan KDV oranlı kablo aktarılmaz; kodsuz eldivene kod üretilir.
    assert_eq!(codes, ["P-90", "P-90B", "ESK-0001"]);
    assert!(plan.products[2].generated_code);
    assert_eq!(plan.products[0].list_price, Some(Decimal::new(425, 1)));
    assert_eq!(plan.products[0].reorder_level, Some(5));

    let names: Vec<&str> = plan.customers.iter().map(|c| c.name.as_str()).collect();
    assert_eq!(names, ["Alfa Klinik", "Beta Lab"], "aynı ad bir kez");

    assert_eq!(plan.invoices.len(), 4);
    let km7 = plan
        .invoices
        .iter()
        .find(|i| i.legacy_no == "KM-2026-00007")
        .unwrap();
    // İki partiden çıkan aynı ürün tek kalem olur.
    assert_eq!(km7.lines.len(), 1);
    assert_eq!(km7.lines[0].quantity, 2);
    assert_eq!(km7.lines[0].product_id, Some(plan.products[0].id));
    assert_eq!(km7.lines[0].vat_percent, Some(Decimal::from(5)));
    assert_eq!(km7.form_no, Some(11));
    let km9 = plan
        .invoices
        .iter()
        .find(|i| i.legacy_no == "KM-2026-00009")
        .unwrap();
    assert_eq!(
        km9.lines[0].product_id,
        Some(plan.products[2].id),
        "kodsuz ürün adıyla bulunur"
    );
    let km8 = plan
        .invoices
        .iter()
        .find(|i| i.legacy_no == "KM-2026-00008")
        .unwrap();
    assert!(km8.cancelled && km8.customer_id.is_none() && km8.form_no.is_none());

    assert_eq!(plan.series, [(2026, 9)]);
    assert_eq!(plan.max_form_no, Some(11));
    assert!(
        plan.log
            .iter()
            .any(|l| l.severity == Severity::Error && l.message.contains("KDV oranı tanınmıyor"))
    );
}

#[test]
fn existing_records_are_skipped() {
    let export = export();
    let legacy = records::load(&export.0).unwrap();
    let mut existing = existing_rates();
    existing.products.push(import::ExistingProduct {
        id: Uuid::now_v7(),
        code: "p-90".to_owned(),
        name: "Petri 90".to_owned(),
        brand: Some("Marka A".to_owned()),
    });
    existing
        .parties
        .push((Uuid::now_v7(), "alfa KLİNİK".to_owned()));
    existing.legacy_numbers.insert("KM-2026-00007".to_owned());
    existing.series.insert(2026, 50);
    let plan = import::plan(&legacy, &existing);
    let codes: Vec<&str> = plan.products.iter().map(|p| p.code.as_str()).collect();
    assert_eq!(codes, ["P-90B", "ESK-0001"]);
    assert_eq!(plan.customers.len(), 1);
    assert_eq!(plan.invoices.len(), 3);
    assert!(plan.series.is_empty(), "sayaç zaten ileride");
}

async fn admin(db: &PgPool) -> Uuid {
    let role: Uuid = sqlx::query_scalar("SELECT id FROM roles WHERE name = 'Yönetici'")
        .fetch_one(db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO users (id, username, display_name, password_hash, role_id)
         VALUES ($1, 'ali', 'Ali', 'x', $2)",
    )
    .bind(id)
    .bind(role)
    .execute(db)
    .await
    .unwrap();
    id
}

async fn run_import(db: &PgPool, dir: &Path) -> import::Plan {
    let legacy = records::load(dir).unwrap();
    let mut tx = db.begin().await.unwrap();
    let user = import::find_user(&mut tx, "ALI").await.unwrap().unwrap();
    let existing = import::load_existing(&mut tx).await.unwrap();
    let plan = import::plan(&legacy, &existing);
    import::apply(&mut tx, &plan, user).await.unwrap();
    tx.commit().await.unwrap();
    plan
}

#[sqlx::test(migrations = "../../migrations")]
async fn applying_writes_everything_once(db: PgPool) {
    admin(&db).await;
    let export = export();
    let first = run_import(&db, &export.0).await;
    assert_eq!(
        (
            first.products.len(),
            first.customers.len(),
            first.invoices.len()
        ),
        (3, 2, 4)
    );

    let counts: (i64, i64, i64, i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM products), (SELECT count(*) FROM parties WHERE is_customer),
                (SELECT count(*) FROM legacy_invoices), (SELECT count(*) FROM legacy_invoice_lines),
                (SELECT count(*) FROM audit_log WHERE action = 'import')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    // Her ürün ve müşteri için kart geçmişinde bir satır, artı bir özet.
    assert_eq!(counts, (3, 2, 4, 2, 3 + 2 + 1));
    let series: (String, i32) = sqlx::query_as(
        "SELECT prefix, last_number FROM document_series WHERE doc_type = 'sales_invoice' AND year = 2026",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!(series, ("KM".to_owned(), 9));
    let logged: i64 = sqlx::query_scalar("SELECT count(*) FROM legacy_import_log")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(logged as usize, first.log.len());
    let km7_customer: Option<String> = sqlx::query_scalar(
        "SELECT p.name FROM legacy_invoices i JOIN parties p ON p.id = i.customer_id
          WHERE i.legacy_no = 'KM-2026-00007'",
    )
    .fetch_optional(&db)
    .await
    .unwrap();
    assert_eq!(km7_customer.as_deref(), Some("Beta Lab"));

    // İkinci çalıştırma hiçbir şey eklemez.
    let second = run_import(&db, &export.0).await;
    assert_eq!(
        (
            second.products.len(),
            second.customers.len(),
            second.invoices.len(),
            second.series.len()
        ),
        (0, 0, 0, 0)
    );
    let products: i64 = sqlx::query_scalar("SELECT count(*) FROM products")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(products, 3);
}
