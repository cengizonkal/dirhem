//! Mevcut programın dört dışa aktarımı ve satırlarının tipli hali.
//!
//! Okunamayan zorunlu alan satırı atlatır ve bir sorun olarak kaydedilir; dosyanın geri
//! kalanı okunmaya devam eder. Bulunamayan sütun ise dosyanın tamamını okunmaz kılar.

use std::path::Path;

use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;

use crate::sheet::{Row, Sheet, SheetError, find_file};

pub const CUSTOMERS_FILE: &str = "Musteriler_";
pub const PRODUCTS_FILE: &str = "Stok_Listesi_";
pub const SALES_FILE: &str = "Satislar_";
pub const MOVEMENTS_FILE: &str = "Stok_Hareketleri_";

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Severity {
    Info,
    Warning,
    Error,
}

impl Severity {
    /// `legacy_import_log.severity`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Severity::Info => "info",
            Severity::Warning => "warning",
            Severity::Error => "error",
        }
    }
}

/// Raporda ya da aktarım günlüğünde bir satır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Issue {
    pub file: String,
    pub row: Option<u32>,
    pub severity: Severity,
    /// Raporun başlığı: "Kodsuz ürünler".
    pub category: &'static str,
    pub message: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Customer {
    pub row: u32,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub tax_no: Option<String>,
    pub address: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub row: u32,
    pub code: Option<String>,
    pub name: String,
    pub brand: Option<String>,
    pub sale_price: Option<Decimal>,
    pub vat_percent: Option<Decimal>,
    pub currency: Option<String>,
    pub stock: Option<Decimal>,
    pub min_stock: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sale {
    pub row: u32,
    /// `KM-2026-00235` (programda kesilmiş) ya da `GEC-…` (geçiş kaydı).
    pub invoice_no: String,
    /// Matbu numara; metin olarak (bazıları sayı değil).
    pub form_no: Option<String>,
    pub date: Date,
    pub customer: String,
    pub subtotal: Decimal,
    pub discount: Decimal,
    pub vat: Decimal,
    pub total: Decimal,
    pub currency: String,
    pub cancelled: bool,
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MovementKind {
    Sale,
    Purchase,
    PurchaseCancel,
    ExcelEntry,
    Entry,
    ReturnOrCancel,
    AdminFix,
    AdminDelete,
    Other(String),
}

impl MovementKind {
    fn parse(text: &str) -> Self {
        match crate::text::fold(text).as_str() {
            "satis" => Self::Sale,
            "alis" => Self::Purchase,
            "alis iptal" => Self::PurchaseCancel,
            "excel giris" => Self::ExcelEntry,
            "giris" => Self::Entry,
            "iade / iptal" => Self::ReturnOrCancel,
            "yonetici duzeltme" => Self::AdminFix,
            "yonetici silme" => Self::AdminDelete,
            _ => Self::Other(text.to_owned()),
        }
    }

    pub fn label(&self) -> &str {
        match self {
            Self::Sale => "Satış",
            Self::Purchase => "Alış",
            Self::PurchaseCancel => "Alış iptal",
            Self::ExcelEntry => "Excel girişi",
            Self::Entry => "Giriş",
            Self::ReturnOrCancel => "İade / iptal",
            Self::AdminFix => "Yönetici düzeltme",
            Self::AdminDelete => "Yönetici silme",
            Self::Other(text) => text,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Movement {
    pub row: u32,
    pub date: Date,
    pub code: Option<String>,
    pub product: String,
    pub kind: MovementKind,
    /// Girişte artı, çıkışta eksi.
    pub quantity: Decimal,
    pub description: Option<String>,
    /// Açıklamadaki `Fatura: …` değeri (satış hareketlerinde).
    pub invoice_ref: Option<String>,
}

/// Okunan bütün veri.
pub struct Legacy {
    pub customers_file: String,
    pub products_file: String,
    pub sales_file: String,
    pub movements_file: String,
    pub customers: Vec<Customer>,
    pub products: Vec<Product>,
    pub sales: Vec<Sale>,
    pub movements: Vec<Movement>,
    /// Okuma sırasında atlanan satırlar.
    pub issues: Vec<Issue>,
}

/// Dizindeki dört dosyayı okur.
pub fn load(dir: &Path) -> Result<Legacy, SheetError> {
    let customers = Sheet::open(&find_file(dir, CUSTOMERS_FILE)?)?;
    let products = Sheet::open(&find_file(dir, PRODUCTS_FILE)?)?;
    let sales = Sheet::open(&find_file(dir, SALES_FILE)?)?;
    let movements = Sheet::open(&find_file(dir, MOVEMENTS_FILE)?)?;
    let mut issues = Vec::new();
    Ok(Legacy {
        customers: read_customers(&customers, &mut issues)?,
        products: read_products(&products, &mut issues)?,
        sales: read_sales(&sales, &mut issues)?,
        movements: read_movements(&movements, &mut issues)?,
        customers_file: customers.file,
        products_file: products.file,
        sales_file: sales.file,
        movements_file: movements.file,
        issues,
    })
}

const UNREADABLE: &str = "Okunamayan satırlar";

fn skip(issues: &mut Vec<Issue>, sheet: &Sheet, row: &Row, message: String) {
    issues.push(Issue {
        file: sheet.file.clone(),
        row: Some(row.number),
        severity: Severity::Error,
        category: UNREADABLE,
        message,
    });
}

/// Zorunlu olmayan sayı: okunamazsa uyarı yazılır, değer yok sayılır.
/// Fatura tutarı kuruşa: eski program tutarları yuvarlamadan, kimi zaman kayan nokta artığıyla
/// saklamış (`924.575`, `6000.014999999999`). Önce artık atılır, sonra yarım yukarı yuvarlanır;
/// böylece rapor ve aktarılan arşiv aynı toplamı verir.
pub(crate) fn cents(value: Decimal) -> Decimal {
    value
        .round_dp(9)
        .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn optional_number(
    issues: &mut Vec<Issue>,
    sheet: &Sheet,
    row: &Row,
    column: usize,
    label: &str,
) -> Option<Decimal> {
    match row.number(column) {
        Ok(value) => value,
        Err(error) => {
            issues.push(Issue {
                file: sheet.file.clone(),
                row: Some(row.number),
                severity: Severity::Warning,
                category: UNREADABLE,
                message: format!("{label}: {error}; boş sayıldı"),
            });
            None
        }
    }
}

pub fn read_customers(sheet: &Sheet, issues: &mut Vec<Issue>) -> Result<Vec<Customer>, SheetError> {
    let name = sheet.column("Firma Adı")?;
    let phone = sheet.column("Telefon")?;
    let email = sheet.column("E-mail")?;
    let tax_no = sheet.column("Vergi No")?;
    let address = sheet.column("Adres")?;
    let mut out = Vec::new();
    for row in &sheet.rows {
        let Some(customer_name) = row.text(name) else {
            skip(issues, sheet, row, "firma adı boş".to_owned());
            continue;
        };
        out.push(Customer {
            row: row.number,
            name: customer_name,
            phone: row.text(phone),
            email: row.text(email),
            tax_no: row.text(tax_no),
            address: row.text(address),
        });
    }
    Ok(out)
}

pub fn read_products(sheet: &Sheet, issues: &mut Vec<Issue>) -> Result<Vec<Product>, SheetError> {
    let code = sheet.column("Stok Kodu")?;
    let name = sheet.column("Ürün Adı")?;
    let brand = sheet.column("Marka")?;
    let sale_price = sheet.column("Satış Fiyatı")?;
    let vat = sheet.column("KDV Oranı %")?;
    let currency = sheet.column("Para Birimi")?;
    let stock = sheet.column("Stok")?;
    let min_stock = sheet.column("Minimum Stok")?;
    let mut out = Vec::new();
    for row in &sheet.rows {
        let Some(product_name) = row.text(name) else {
            skip(issues, sheet, row, "ürün adı boş".to_owned());
            continue;
        };
        out.push(Product {
            row: row.number,
            code: row.text(code),
            name: product_name,
            brand: row.text(brand),
            sale_price: optional_number(issues, sheet, row, sale_price, "satış fiyatı"),
            vat_percent: optional_number(issues, sheet, row, vat, "KDV oranı"),
            currency: row.text(currency).map(|c| c.to_uppercase()),
            stock: optional_number(issues, sheet, row, stock, "stok"),
            min_stock: optional_number(issues, sheet, row, min_stock, "minimum stok"),
        });
    }
    Ok(out)
}

pub fn read_sales(sheet: &Sheet, issues: &mut Vec<Issue>) -> Result<Vec<Sale>, SheetError> {
    let invoice_no = sheet.column("Fatura No")?;
    let form_no = sheet.column("Matbu Fatura No")?;
    let date = sheet.column("Tarih")?;
    let customer = sheet.column("Müşteri")?;
    let subtotal = sheet.column("Ara Toplam")?;
    let discount = sheet.column("İskonto")?;
    let vat = sheet.column("KDV")?;
    let total = sheet.column("Genel Toplam")?;
    let currency = sheet.column("Para Birimi")?;
    let status = sheet.column("Durum")?;
    let reason = sheet.column("İptal Açıklaması")?;
    let mut out = Vec::new();
    for row in &sheet.rows {
        let Some(number) = row.text(invoice_no) else {
            skip(issues, sheet, row, "fatura numarası boş".to_owned());
            continue;
        };
        let invoice_date = match row.date(date) {
            Ok(Some(value)) => value,
            Ok(None) => {
                skip(issues, sheet, row, format!("{number}: tarih boş"));
                continue;
            }
            Err(error) => {
                skip(issues, sheet, row, format!("{number}: {error}"));
                continue;
            }
        };
        let Some(customer_name) = row.text(customer) else {
            skip(issues, sheet, row, format!("{number}: müşteri boş"));
            continue;
        };
        let gross = match row.number(total) {
            Ok(Some(value)) => value,
            Ok(None) => {
                skip(issues, sheet, row, format!("{number}: genel toplam boş"));
                continue;
            }
            Err(error) => {
                skip(
                    issues,
                    sheet,
                    row,
                    format!("{number}: genel toplam: {error}"),
                );
                continue;
            }
        };
        let Some(currency_code) = row.text(currency) else {
            skip(issues, sheet, row, format!("{number}: para birimi boş"));
            continue;
        };
        let zero = |value: Option<Decimal>| value.map_or(Decimal::ZERO, cents);
        out.push(Sale {
            row: row.number,
            form_no: row.text(form_no),
            date: invoice_date,
            customer: customer_name,
            subtotal: zero(optional_number(issues, sheet, row, subtotal, "ara toplam")),
            discount: zero(optional_number(issues, sheet, row, discount, "iskonto")),
            vat: zero(optional_number(issues, sheet, row, vat, "KDV")),
            total: cents(gross),
            currency: currency_code.to_uppercase(),
            cancelled: row
                .text(status)
                .is_some_and(|s| crate::text::fold(&s) == "iptal"),
            cancel_reason: row.text(reason),
            invoice_no: number,
        });
    }
    Ok(out)
}

pub fn read_movements(sheet: &Sheet, issues: &mut Vec<Issue>) -> Result<Vec<Movement>, SheetError> {
    let date = sheet.column("Tarih")?;
    let code = sheet.column("Stok Kodu")?;
    let product = sheet.column("Ürün")?;
    let kind = sheet.column("Hareket Tipi")?;
    let quantity = sheet.column("Miktar")?;
    let description = sheet.column("Açıklama")?;
    let mut out = Vec::new();
    for row in &sheet.rows {
        let moved_on = match row.date(date) {
            Ok(Some(value)) => value,
            Ok(None) => {
                skip(issues, sheet, row, "tarih boş".to_owned());
                continue;
            }
            Err(error) => {
                skip(issues, sheet, row, error);
                continue;
            }
        };
        let Some(product_name) = row.text(product) else {
            skip(issues, sheet, row, "ürün boş".to_owned());
            continue;
        };
        let amount = match row.number(quantity) {
            Ok(Some(value)) => value,
            Ok(None) => {
                skip(issues, sheet, row, "miktar boş".to_owned());
                continue;
            }
            Err(error) => {
                skip(issues, sheet, row, format!("miktar: {error}"));
                continue;
            }
        };
        let text = row.text(description);
        out.push(Movement {
            row: row.number,
            date: moved_on,
            code: row.text(code),
            product: product_name,
            kind: MovementKind::parse(&row.text(kind).unwrap_or_default()),
            quantity: amount,
            invoice_ref: text.as_deref().and_then(invoice_ref),
            description: text,
        });
    }
    Ok(out)
}

/// Satış hareketinin faturası: `Fatura: KM-2026-00123 - Müşteri adı` → `KM-2026-00123`.
pub fn invoice_ref(description: &str) -> Option<String> {
    field(description, "Fatura")?
        .split_whitespace()
        .next()
        .map(str::to_owned)
}

/// Açıklamadaki `Ad: değer | …` parçalarından birinin değeri; boşsa ya da "-" ise `None`.
pub fn field(text: &str, key: &str) -> Option<String> {
    let wanted = crate::text::fold(key);
    text.split('|').find_map(|part| {
        let (name, value) = part.split_once(':')?;
        let value = value.trim();
        (crate::text::fold(name) == wanted && !value.is_empty() && value != "-")
            .then(|| value.to_owned())
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn invoice_amounts_are_rounded_to_cents_without_float_residue() {
        let cases = [
            ("924.575", "924.58"),
            ("6000.014999999999", "6000.02"),
            ("525.0104999999999", "525.01"),
            ("0.07500000000000001", "0.08"),
            ("-1.575", "-1.58"),
            ("1050", "1050"),
        ];
        for (raw, expected) in cases {
            let raw: Decimal = raw.parse().unwrap();
            let expected: Decimal = expected.parse().unwrap();
            assert_eq!(cents(raw), expected, "{raw}");
        }
    }

    use super::*;

    #[test]
    fn description_fields_are_found_by_name() {
        let text = "Fatura: KM-2026-00012 | LOT: LOT-YOK | SKT: - | not";
        assert_eq!(field(text, "Fatura"), Some("KM-2026-00012".to_owned()));
        assert_eq!(field(text, "lot"), Some("LOT-YOK".to_owned()));
        assert_eq!(field(text, "SKT"), None);
        assert_eq!(field(text, "Matbu"), None);
    }

    #[test]
    fn the_invoice_number_is_the_first_word_of_the_reference() {
        assert_eq!(
            invoice_ref("Fatura: KM-2026-00012 - Örnek Klinik Ltd. | LOT: A1 | SKT: -"),
            Some("KM-2026-00012".to_owned())
        );
        assert_eq!(invoice_ref("Fatura: - | LOT: A1"), None);
    }

    #[test]
    fn movement_types_are_recognised() {
        assert_eq!(MovementKind::parse("SATIŞ"), MovementKind::Sale);
        assert_eq!(
            MovementKind::parse("İADE / İPTAL"),
            MovementKind::ReturnOrCancel
        );
        assert_eq!(
            MovementKind::parse("YÖNETİCİ SİLME"),
            MovementKind::AdminDelete
        );
        assert_eq!(
            MovementKind::parse("SAYIM"),
            MovementKind::Other("SAYIM".to_owned())
        );
    }
}
