//! Eski programın tabloları: arşivden okunan metin satırlarının tipli kayıtlara çevrilmesi.
//!
//! Eski program tutarları kayan noktayla tutar (`5714.299999999999`); metin olduğu gibi
//! `Decimal`'e çevrilir, yuvarlama kullanıldığı yerde yapılır. Tarihler metindir
//! (`2026-11-25` ya da `2026-11-25 11:25:58`). Boş metin boş değer sayılır.

use std::collections::BTreeMap;
use std::str::FromStr;

use rust_decimal::Decimal;
use time::{Date, Month, PrimitiveDateTime};

use super::archive::{Archive, Table};

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SourceError {
    #[error("Yedekte \"{0}\" tablosu yok: bu dosya eski programın yedeği değil.")]
    MissingTable(&'static str),
    #[error("Yedekteki \"{table}\" tablosunda \"{column}\" sütunu yok.")]
    MissingColumn {
        table: &'static str,
        column: &'static str,
    },
    #[error("Yedekteki \"{table}\" tablosunun {row}. satırı okunamadı: {problem}.")]
    BadRow {
        table: &'static str,
        row: usize,
        problem: &'static str,
    },
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Party {
    pub id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub address: Option<String>,
    pub tax_no: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Product {
    pub id: i64,
    /// Stok kodu; boş ve "None" kodsuz sayılır.
    pub code: Option<String>,
    pub name: String,
    pub brand: Option<String>,
    pub purchase_price: Option<Decimal>,
    pub sale_price: Option<Decimal>,
    pub currency: Option<String>,
    /// Eski programın gösterdiği stok (partilerle tutmayabilir, eksi olabilir).
    pub stock: Decimal,
    pub min_stock: Option<Decimal>,
    pub vat_percent: Option<Decimal>,
    pub units_per_box: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Sale {
    pub id: i64,
    pub customer_id: Option<i64>,
    pub at: PrimitiveDateTime,
    pub number: String,
    pub currency: String,
    pub net: Option<Decimal>,
    pub vat: Option<Decimal>,
    pub gross: Decimal,
    /// Matbu numara metni ("228"; "test1" gibi sayı olmayanlar da olur).
    pub form_no: Option<String>,
    pub cancelled: bool,
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SaleLine {
    pub id: i64,
    pub sale_id: i64,
    pub product_id: Option<i64>,
    pub quantity: Decimal,
    pub unit_price: Option<Decimal>,
    pub vat_percent: Option<Decimal>,
    /// Faturaya basılan ad (ürün adından farklıysa).
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub id: i64,
    pub customer_id: Option<i64>,
    pub sale_id: Option<i64>,
    pub at: PrimitiveDateTime,
    pub amount: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Purchase {
    pub id: i64,
    pub supplier_id: Option<i64>,
    pub date: Date,
    pub doc_no: Option<String>,
    pub total: Decimal,
    pub currency: String,
    pub cancelled: bool,
    pub note: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SupplierPayment {
    pub id: i64,
    pub supplier_id: Option<i64>,
    pub purchase_id: Option<i64>,
    pub at: PrimitiveDateTime,
    pub amount: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportFile {
    pub file_no: String,
    pub invoice_no: Option<String>,
    pub cancelled: bool,
    pub cost_eur: Option<Decimal>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Lot {
    pub id: i64,
    pub product_id: i64,
    pub expiry: Option<Date>,
    pub received: Option<PrimitiveDateTime>,
    pub quantity: Decimal,
    pub remaining: Decimal,
    /// Birim maliyet, EUR; eski programda 0 ise boş.
    pub unit_cost_eur: Option<Decimal>,
    /// "İTHALAT", "YEREL_ALIŞ"; ilk stok aktarımında boş.
    pub source: Option<String>,
}

/// Partiye bağlı alış faturası kalemi.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseLine {
    pub purchase_id: i64,
    pub lot_id: i64,
    /// Kalemin para birimi (eski programda faturadakinden farklı olabilir).
    pub currency: String,
    /// Kalemin döviz kuru; eski program yerel alışlarda hep 1 yazdı.
    pub rate: Option<Decimal>,
    /// KDV hariç birim fiyat × kur ("maliyet_tl"). Kur 1 ise kalemin kendi para birimindedir.
    pub unit_tl: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Bank {
    pub id: i64,
    pub bank: String,
    pub holder: Option<String>,
    pub currency: String,
    pub iban: Option<String>,
    pub swift: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FixedAsset {
    pub id: i64,
    pub date: Date,
    pub category: Option<String>,
    pub name: String,
    pub model: Option<String>,
    pub serial: Option<String>,
    pub quantity: Option<Decimal>,
    pub total: Decimal,
    pub currency: String,
    pub supplier: Option<String>,
    pub doc_no: Option<String>,
    pub location: Option<String>,
    pub active: bool,
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Staff {
    pub id: i64,
    pub name: String,
    pub phone: Option<String>,
    pub iban: Option<String>,
    pub job_title: Option<String>,
    pub hired_on: Option<Date>,
    /// Aylık maaş, `currency` cinsinden.
    pub salary: Option<Decimal>,
    pub currency: Option<String>,
    pub active: bool,
}

/// Aylık maaş kaydı (`personel_maaslari`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Salary {
    pub id: i64,
    pub staff_id: i64,
    /// Dönem: ayın ilk günü ("2026-09" ya da "2026-9").
    pub period: Date,
    pub net: Decimal,
    pub currency: String,
    pub paid: bool,
}

/// Sigorta ve ihtiyat sandığı prim kaydı (`personel_sigorta`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Premium {
    pub id: i64,
    pub staff_id: i64,
    pub period: Date,
    /// "Sosyal Sigorta", "İhtiyat Sandığı".
    pub institution: String,
    /// Kuruma ödenen: çalışan ve işveren payı.
    pub total: Decimal,
    pub currency: String,
    pub paid_on: Option<Date>,
    pub reference: Option<String>,
    pub paid: bool,
}

/// Masraf kaydı (`giderler`) ve ödemelerinin toplamı (`gider_odemeleri`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Expense {
    pub id: i64,
    pub date: Date,
    pub category: String,
    pub payee: Option<String>,
    pub doc_no: Option<String>,
    pub description: Option<String>,
    pub notes: Option<String>,
    pub amount: Decimal,
    pub currency: String,
    /// Ödemelerin toplamı (masrafın para biriminde).
    pub paid: Decimal,
    pub cancelled: bool,
}

/// Yedekteki kur: gün ve para birimi → 1 birimin TL karşılığı.
pub type Rates = BTreeMap<(Date, String), Decimal>;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Source {
    pub customers: Vec<Party>,
    pub suppliers: Vec<Party>,
    pub products: Vec<Product>,
    pub sales: Vec<Sale>,
    pub sale_lines: Vec<SaleLine>,
    pub collections: Vec<Collection>,
    pub purchases: Vec<Purchase>,
    pub supplier_payments: Vec<SupplierPayment>,
    pub import_files: Vec<ImportFile>,
    pub lots: Vec<Lot>,
    pub purchase_lines: Vec<PurchaseLine>,
    pub banks: Vec<Bank>,
    pub fixed_assets: Vec<FixedAsset>,
    pub staff: Vec<Staff>,
    pub salaries: Vec<Salary>,
    pub premiums: Vec<Premium>,
    pub expenses: Vec<Expense>,
    pub rates: Rates,
}

/// Bir tablonun satırlarını okuyan yardımcı.
struct Rows<'a> {
    name: &'static str,
    table: &'a Table,
}

struct Row<'a> {
    rows: &'a Rows<'a>,
    index: usize,
    values: &'a [Option<String>],
}

impl<'a> Rows<'a> {
    fn of(archive: &'a Archive, name: &'static str) -> Option<Self> {
        archive.tables.get(name).map(|table| Self { name, table })
    }

    fn require(archive: &'a Archive, name: &'static str) -> Result<Self, SourceError> {
        Self::of(archive, name).ok_or(SourceError::MissingTable(name))
    }

    fn check(&self, columns: &[&'static str]) -> Result<(), SourceError> {
        for column in columns {
            if self.table.column(column).is_none() {
                return Err(SourceError::MissingColumn {
                    table: self.name,
                    column,
                });
            }
        }
        Ok(())
    }

    fn iter(&'a self) -> impl Iterator<Item = Row<'a>> + 'a {
        self.table
            .rows
            .iter()
            .enumerate()
            .map(move |(index, values)| Row {
                rows: self,
                index,
                values,
            })
    }
}

impl Row<'_> {
    fn bad(&self, problem: &'static str) -> SourceError {
        SourceError::BadRow {
            table: self.rows.name,
            row: self.index + 1,
            problem,
        }
    }

    /// Kırpılmış metin; boşsa ya da sütun yoksa `None`.
    fn text(&self, column: &str) -> Option<String> {
        let index = self.rows.table.column(column)?;
        self.values
            .get(index)?
            .as_deref()
            .map(str::trim)
            .filter(|text| !text.is_empty())
            .map(str::to_owned)
    }

    fn id(&self, column: &str) -> Option<i64> {
        self.text(column)?.parse().ok()
    }

    fn required_id(&self, column: &str) -> Result<i64, SourceError> {
        self.id(column).ok_or_else(|| self.bad("kimlik yok"))
    }

    fn decimal(&self, column: &str) -> Option<Decimal> {
        parse_decimal(&self.text(column)?)
    }

    fn date(&self, column: &str) -> Option<Date> {
        parse_datetime(&self.text(column)?).map(PrimitiveDateTime::date)
    }

    fn datetime(&self, column: &str) -> Option<PrimitiveDateTime> {
        parse_datetime(&self.text(column)?)
    }
}

/// Kayan noktanın metni: `5714.299999999999`, `1e-05`. Sonsuz ve `NaN` boştur.
pub fn parse_decimal(text: &str) -> Option<Decimal> {
    let text = text.trim();
    Decimal::from_str(text)
        .ok()
        .or_else(|| Decimal::from_scientific(text).ok())
}

/// `2026-11-25`, `2026-11-25 11:25:58`, `2026-11-25T11:25:58.123`.
pub fn parse_datetime(text: &str) -> Option<PrimitiveDateTime> {
    let text = text.trim();
    let (date, rest) = text.split_at(text.len().min(10));
    let mut parts = date.splitn(3, '-');
    let year: i32 = parts.next()?.parse().ok()?;
    let month: u8 = parts.next()?.parse().ok()?;
    let day: u8 = parts.next()?.parse().ok()?;
    let date = Date::from_calendar_date(year, Month::try_from(month).ok()?, day).ok()?;
    let rest = rest.trim_start_matches([' ', 'T']);
    let mut clock = rest.split([':', '.']).map(str::parse::<u8>);
    let hour = clock.next().and_then(Result::ok).unwrap_or(0);
    let minute = clock.next().and_then(Result::ok).unwrap_or(0);
    let second = clock.next().and_then(Result::ok).unwrap_or(0);
    let time = time::Time::from_hms(hour, minute, second).unwrap_or(time::Time::MIDNIGHT);
    Some(PrimitiveDateTime::new(date, time))
}

/// Dönem metni: `2026-09`, `2026-9` → ayın ilk günü.
pub fn parse_period(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(2, '-');
    let year: i32 = parts.next()?.trim().parse().ok()?;
    let month: u8 = parts.next()?.trim().parse().ok()?;
    Date::from_calendar_date(year, Month::try_from(month).ok()?, 1).ok()
}

fn is_paid(status: Option<String>) -> bool {
    status.is_some_and(|status| crate::old_program::fold(&status) == "odendi")
}

/// Test kaydı (`is_test = 1`): aktarılmaz.
fn is_test(row: &Row<'_>) -> bool {
    row.id("is_test").is_some_and(|flag| flag != 0)
}

fn is_cancelled(status: Option<String>) -> bool {
    status.is_some_and(|status| crate::old_program::fold(&status) == "iptal")
}

fn parties(rows: &Rows<'_>) -> Result<Vec<Party>, SourceError> {
    rows.check(&["id", "firma_adi"])?;
    let mut list = Vec::new();
    for row in rows.iter() {
        let Some(name) = row.text("firma_adi") else {
            continue;
        };
        list.push(Party {
            id: row.required_id("id")?,
            name,
            phone: row.text("telefon"),
            email: row.text("email"),
            address: row.text("adres"),
            tax_no: row.text("vergi_no"),
        });
    }
    Ok(list)
}

/// Arşivden eski programın kayıtlarını okur. Müşteri, ürün ve satış tabloları zorunludur;
/// diğerleri yoksa boş sayılır.
pub fn read(archive: &Archive) -> Result<Source, SourceError> {
    let mut source = Source {
        customers: parties(&Rows::require(archive, "musteriler")?)?,
        ..Source::default()
    };
    if let Some(rows) = Rows::of(archive, "tedarikciler") {
        source.suppliers = parties(&rows)?;
    }

    let rows = Rows::require(archive, "urunler")?;
    rows.check(&["id", "stok_kodu", "urun_adi", "para_birimi", "kdv_orani"])?;
    for row in rows.iter() {
        let Some(name) = row.text("urun_adi") else {
            continue;
        };
        source.products.push(Product {
            id: row.required_id("id")?,
            code: row
                .text("stok_kodu")
                .filter(|code| !code.eq_ignore_ascii_case("none")),
            name,
            brand: row.text("marka"),
            purchase_price: row.decimal("alis_fiyati"),
            sale_price: row.decimal("satis_fiyati"),
            currency: row.text("para_birimi").map(|c| c.to_uppercase()),
            stock: row.decimal("stok").unwrap_or_default(),
            min_stock: row.decimal("min_stok"),
            vat_percent: row.decimal("kdv_orani"),
            units_per_box: row.decimal("kutu_icerigi"),
        });
    }

    let rows = Rows::require(archive, "satislar")?;
    rows.check(&[
        "id",
        "musteri_id",
        "tarih",
        "toplam",
        "para_birimi",
        "fatura_no",
    ])?;
    for row in rows.iter() {
        let Some(number) = row.text("fatura_no") else {
            continue;
        };
        source.sales.push(Sale {
            id: row.required_id("id")?,
            customer_id: row.id("musteri_id"),
            at: row.datetime("tarih").ok_or_else(|| row.bad("tarih yok"))?,
            number,
            currency: row
                .text("para_birimi")
                .ok_or_else(|| row.bad("para birimi yok"))?
                .to_uppercase(),
            net: row.decimal("ara_toplam"),
            vat: row.decimal("kdv_toplam"),
            gross: row.decimal("toplam").ok_or_else(|| row.bad("tutar yok"))?,
            form_no: row.text("matbu_fatura_no"),
            cancelled: is_cancelled(row.text("durum")),
            cancel_reason: row.text("iptal_aciklama"),
        });
    }

    if let Some(rows) = Rows::of(archive, "satis_detaylari") {
        rows.check(&["id", "satis_id", "urun_id", "miktar"])?;
        for row in rows.iter() {
            source.sale_lines.push(SaleLine {
                id: row.required_id("id")?,
                sale_id: row.required_id("satis_id")?,
                product_id: row.id("urun_id"),
                quantity: row.decimal("miktar").unwrap_or_default(),
                unit_price: row.decimal("birim_fiyat"),
                vat_percent: row.decimal("kdv_orani"),
                name: row.text("urun_adi_override"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "tahsilatlar") {
        rows.check(&[
            "id",
            "musteri_id",
            "satis_id",
            "tarih",
            "tutar",
            "para_birimi",
        ])?;
        for row in rows.iter() {
            let (Some(at), Some(amount), Some(currency)) = (
                row.datetime("tarih"),
                row.decimal("tutar"),
                row.text("para_birimi"),
            ) else {
                return Err(row.bad("tarih, tutar ya da para birimi yok"));
            };
            source.collections.push(Collection {
                id: row.required_id("id")?,
                customer_id: row.id("musteri_id"),
                sale_id: row.id("satis_id"),
                at,
                amount,
                currency: currency.to_uppercase(),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "alislar") {
        rows.check(&["id", "tedarikci_id", "tarih", "toplam", "para_birimi"])?;
        for row in rows.iter() {
            let (Some(date), Some(total), Some(currency)) = (
                row.date("tarih"),
                row.decimal("toplam"),
                row.text("para_birimi"),
            ) else {
                return Err(row.bad("tarih, tutar ya da para birimi yok"));
            };
            source.purchases.push(Purchase {
                id: row.required_id("id")?,
                supplier_id: row.id("tedarikci_id"),
                date,
                doc_no: row.text("belge_no"),
                total,
                currency: currency.to_uppercase(),
                cancelled: is_cancelled(row.text("durum")),
                note: row.text("aciklama"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "tedarikci_odemeleri") {
        rows.check(&[
            "id",
            "tedarikci_id",
            "alis_id",
            "tarih",
            "tutar",
            "para_birimi",
        ])?;
        for row in rows.iter() {
            let (Some(at), Some(amount), Some(currency)) = (
                row.datetime("tarih"),
                row.decimal("tutar"),
                row.text("para_birimi"),
            ) else {
                return Err(row.bad("tarih, tutar ya da para birimi yok"));
            };
            source.supplier_payments.push(SupplierPayment {
                id: row.required_id("id")?,
                supplier_id: row.id("tedarikci_id"),
                purchase_id: row.id("alis_id"),
                at,
                amount,
                currency: currency.to_uppercase(),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "ithalat_dosyalari") {
        for row in rows.iter() {
            let Some(file_no) = row.text("dosya_no") else {
                continue;
            };
            source.import_files.push(ImportFile {
                file_no,
                invoice_no: row.text("fatura_no"),
                cancelled: is_cancelled(row.text("durum")),
                cost_eur: row.decimal("toplam_maliyet_eur"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "lotlar") {
        rows.check(&["id", "urun_id", "skt", "miktar", "kalan_miktar"])?;
        for row in rows.iter() {
            source.lots.push(Lot {
                id: row.required_id("id")?,
                product_id: row.required_id("urun_id")?,
                expiry: row.date("skt"),
                received: row.datetime("giris_tarihi"),
                quantity: row.decimal("miktar").unwrap_or_default(),
                remaining: row.decimal("kalan_miktar").unwrap_or_default(),
                unit_cost_eur: row
                    .decimal("maliyet_eur")
                    .filter(|cost| *cost > Decimal::ZERO),
                source: row.text("kaynak_tipi"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "alis_fatura_detaylari") {
        rows.check(&[
            "alis_id",
            "para_birimi",
            "doviz_tl_kuru",
            "maliyet_tl",
            "lot_id",
        ])?;
        for row in rows.iter() {
            let (Some(lot_id), Some(currency), Some(unit_tl)) = (
                row.id("lot_id"),
                row.text("para_birimi"),
                row.decimal("maliyet_tl"),
            ) else {
                continue;
            };
            source.purchase_lines.push(PurchaseLine {
                purchase_id: row.required_id("alis_id")?,
                lot_id,
                currency: currency.to_uppercase(),
                rate: row.decimal("doviz_tl_kuru"),
                unit_tl,
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "banka_hesaplari") {
        for row in rows.iter() {
            let (Some(bank), Some(currency)) = (row.text("banka_adi"), row.text("para_birimi"))
            else {
                continue;
            };
            source.banks.push(Bank {
                id: row.required_id("id")?,
                bank,
                holder: row.text("hesap_adi"),
                currency: currency.to_uppercase(),
                iban: row.text("iban"),
                swift: row.text("swift"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "demirbaslar") {
        for row in rows.iter() {
            let (Some(date), Some(name), Some(total), Some(currency)) = (
                row.date("tarih"),
                row.text("demirbas_adi"),
                row.decimal("toplam"),
                row.text("para_birimi"),
            ) else {
                continue;
            };
            source.fixed_assets.push(FixedAsset {
                id: row.required_id("id")?,
                date,
                category: row.text("kategori"),
                name,
                model: row.text("marka_model"),
                serial: row.text("seri_no"),
                quantity: row.decimal("adet"),
                total,
                currency: currency.to_uppercase(),
                supplier: row.text("tedarikci"),
                doc_no: row.text("belge_no"),
                location: row.text("konum"),
                active: !row
                    .text("durum")
                    .is_some_and(|status| crate::old_program::fold(&status) != "aktif"),
                notes: row.text("notlar"),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "personeller") {
        for row in rows.iter() {
            let Some(name) = row.text("ad_soyad") else {
                continue;
            };
            source.staff.push(Staff {
                id: row.required_id("id")?,
                name,
                phone: row.text("telefon"),
                iban: row.text("iban"),
                job_title: row.text("gorev"),
                hired_on: row.date("ise_giris_tarihi"),
                salary: row.decimal("maas"),
                currency: row.text("para_birimi").map(|c| c.to_uppercase()),
                active: !row
                    .text("durum")
                    .is_some_and(|status| crate::old_program::fold(&status) != "aktif")
                    && row.text("isten_cikis_tarihi").is_none(),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "personel_maaslari") {
        for row in rows.iter() {
            let (Some(staff_id), Some(period), Some(net)) = (
                row.id("personel_id"),
                row.text("donem").as_deref().and_then(parse_period),
                row.decimal("net_maas"),
            ) else {
                continue;
            };
            source.salaries.push(Salary {
                id: row.required_id("id")?,
                staff_id,
                period,
                net,
                currency: row
                    .text("para_birimi")
                    .map_or_else(|| "TRY".to_owned(), |c| c.to_uppercase()),
                paid: is_paid(row.text("durum")),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "personel_sigorta") {
        for row in rows.iter() {
            let (Some(staff_id), Some(period), Some(institution)) = (
                row.id("personel_id"),
                row.text("donem").as_deref().and_then(parse_period),
                row.text("kurum"),
            ) else {
                continue;
            };
            let total = row.decimal("toplam").or_else(|| {
                Some(
                    row.decimal("isveren_payi").unwrap_or_default()
                        + row.decimal("calisan_payi").unwrap_or_default(),
                )
            });
            source.premiums.push(Premium {
                id: row.required_id("id")?,
                staff_id,
                period,
                institution,
                total: total.unwrap_or_default(),
                currency: row
                    .text("para_birimi")
                    .map_or_else(|| "TRY".to_owned(), |c| c.to_uppercase()),
                paid_on: row.date("odeme_tarihi"),
                reference: row.text("referans_no"),
                paid: is_paid(row.text("durum")),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "giderler") {
        let mut paid: BTreeMap<i64, Decimal> = BTreeMap::new();
        if let Some(payments) = Rows::of(archive, "gider_odemeleri") {
            for row in payments.iter() {
                if is_test(&row) {
                    continue;
                }
                if let (Some(expense), Some(amount)) = (row.id("gider_id"), row.decimal("tutar")) {
                    *paid.entry(expense).or_default() += amount;
                }
            }
        }
        for row in rows.iter() {
            if is_test(&row) {
                continue;
            }
            let (Some(date), Some(amount), Some(currency)) = (
                row.date("tarih"),
                row.decimal("tutar"),
                row.text("para_birimi"),
            ) else {
                continue;
            };
            let id = row.required_id("id")?;
            source.expenses.push(Expense {
                id,
                date,
                category: row.text("kategori").unwrap_or_else(|| "Diğer".to_owned()),
                payee: row.text("firma_kisi"),
                doc_no: row.text("belge_no"),
                description: row.text("aciklama"),
                notes: row.text("notlar"),
                amount,
                currency: currency.to_uppercase(),
                paid: paid.get(&id).copied().unwrap_or_default(),
                cancelled: is_cancelled(row.text("durum")),
            });
        }
    }

    if let Some(rows) = Rows::of(archive, "doviz_kurlari") {
        for row in rows.iter() {
            let (Some(date), Some(currency), Some(rate)) = (
                row.date("tarih"),
                row.text("para_birimi"),
                row.decimal("tl_kuru"),
            ) else {
                continue;
            };
            if rate > Decimal::ZERO {
                source.rates.insert((date, currency.to_uppercase()), rate);
            }
        }
    }
    Ok(source)
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;
    use time::macros::datetime;

    use super::*;

    #[test]
    fn float_text() {
        assert_eq!(
            parse_decimal("5714.299999999999"),
            Some(dec!(5714.299999999999))
        );
        assert_eq!(parse_decimal("1e-05"), Some(dec!(0.00001)));
        assert_eq!(parse_decimal("420"), Some(dec!(420)));
        assert_eq!(parse_decimal("NaN"), None);
    }

    #[test]
    fn dates() {
        assert_eq!(
            parse_datetime("2026-11-25"),
            Some(datetime!(2026-11-25 0:00))
        );
        assert_eq!(
            parse_datetime("2026-11-25 11:25:58"),
            Some(datetime!(2026-11-25 11:25:58))
        );
        assert_eq!(
            parse_datetime("2026-11-25T11:25:58.123"),
            Some(datetime!(2026-11-25 11:25:58))
        );
        assert_eq!(parse_datetime("25.11.2026"), None);
    }
}
