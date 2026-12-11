//! Raporlar (Faz 4): ortak tablo biçimi ve rapor kataloğu.
//!
//! Her rapor aynı biçimde bir tablo döndürür (`ReportTable`); arayüz tabloyu, toplamları ve
//! grafiği bu biçimden çizer, sunucu aynı tablodan Excel dosyası üretir. Böylece Excel'deki
//! toplamlar ekrandakiyle aynıdır.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

/// Raporun para birimi: tutarlar EUR ile ya da TL ile gösterilir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "UPPERCASE")]
pub enum ReportCurrency {
    #[default]
    Eur,
    Try,
}

impl ReportCurrency {
    pub fn code(self) -> &'static str {
        match self {
            ReportCurrency::Eur => "EUR",
            ReportCurrency::Try => "TRY",
        }
    }
}

/// Rapor kataloğundaki bölüm.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportGroup {
    Sales,
    Profit,
    Cash,
    Stock,
    Accounting,
}

impl ReportGroup {
    pub const ALL: [ReportGroup; 5] = [
        ReportGroup::Sales,
        ReportGroup::Profit,
        ReportGroup::Cash,
        ReportGroup::Stock,
        ReportGroup::Accounting,
    ];

    pub fn label(self) -> &'static str {
        match self {
            ReportGroup::Sales => "Satış",
            ReportGroup::Profit => "Kârlılık",
            ReportGroup::Cash => "Kur ve nakit",
            ReportGroup::Stock => "Stok",
            ReportGroup::Accounting => "Muhasebe",
        }
    }
}

/// Raporun tarih biçimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PeriodKind {
    /// Başlangıç ve bitiş tarihi (ciro, kâr, nakit akışı).
    Range,
    /// Tek gün itibarıyla (stok değeri, yaşlandırma, mizan).
    AsOf,
    /// Tarih yok.
    None,
}

/// Raporun alabileceği süzgeçler.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReportFilter {
    /// `customer_id`
    Customer,
    /// `supplier_id`
    Supplier,
    /// `product_id`
    Product,
    /// `brand` (marka adı)
    Brand,
    /// `category`: gider kategorisinin adı; kategorisiz giderde kaynağın adı ("Yazılan maaşlar").
    ExpenseCategory,
    /// `account`: gider hesabının kodu ("770").
    ExpenseAccount,
}

/// Seçeneklerden biri (kırılım).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Choice {
    pub key: String,
    pub label: String,
}

impl Choice {
    pub fn new(key: &str, label: &str) -> Self {
        Choice {
            key: key.to_owned(),
            label: label.to_owned(),
        }
    }
}

/// Gerçek kırılımın etiketi.
pub const BREAKDOWN_LABEL: &str = "Kırılım";

fn default_breakdown_label() -> String {
    BREAKDOWN_LABEL.to_owned()
}

/// Rapor kataloğunun satırı: `GET /api/v1/reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportInfo {
    /// Adresteki ad: `/api/v1/reports/{key}`, arayüzde `/raporlar/{key}`.
    pub key: String,
    pub title: String,
    /// Raporun ne gösterdiği, bir cümle.
    pub description: String,
    pub group: ReportGroup,
    pub period: PeriodKind,
    /// EUR / TL seçimi var mı.
    pub currency_choice: bool,
    /// Kırılım seçenekleri (`by`); ilki varsayılan. Boşsa kırılım yok.
    pub breakdowns: Vec<Choice>,
    /// `by` seçeneğinin ekrandaki etiketi. Tabloyu satırlara ayıran gerçek kırılımda
    /// "Kırılım"; seçenekler başka bir şeyse (kaç müşteri, sıralama, gün eşiği) onun adı.
    #[serde(default = "default_breakdown_label")]
    pub breakdown_label: String,
    pub filters: Vec<ReportFilter>,
    /// Maliyet ya da kâr içeriyor: `cost.view` izni ister.
    pub needs_cost: bool,
}

/// Raporun sorgusu (adres parametreleri). Boş alanlar raporun varsayılanını alır.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ReportQuery {
    #[serde(default)]
    pub from: Option<Date>,
    #[serde(default)]
    pub to: Option<Date>,
    #[serde(default)]
    pub as_of: Option<Date>,
    #[serde(default)]
    pub currency: Option<ReportCurrency>,
    #[serde(default)]
    pub by: Option<String>,
    #[serde(default)]
    pub customer_id: Option<uuid::Uuid>,
    #[serde(default)]
    pub supplier_id: Option<uuid::Uuid>,
    #[serde(default)]
    pub product_id: Option<uuid::Uuid>,
    #[serde(default)]
    pub brand: Option<String>,
    #[serde(default)]
    pub category: Option<String>,
    #[serde(default)]
    pub account: Option<String>,
}

/// Sütunun türü: arayüzde hizalama ve biçim, Excel'de hücre biçimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ColumnKind {
    Text,
    /// Tam sayı (adet).
    Integer,
    /// Para: iki ondalık.
    Money,
    /// Kur ya da birim fiyat: dört ondalığa kadar.
    Rate,
    /// Yüzde: `12.5` → "%12,5".
    Percent,
    Date,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Column {
    pub label: String,
    pub kind: ColumnKind,
}

impl Column {
    pub fn new(label: &str, kind: ColumnKind) -> Self {
        Column {
            label: label.to_owned(),
            kind,
        }
    }
}

/// Tablo hücresi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "t", content = "v", rename_all = "snake_case")]
pub enum Cell {
    Empty,
    Text(String),
    Number(Decimal),
    Date(Date),
    /// Belgeye ya da karta bağlantı: `href` arayüzdeki adres (`/satis/{id}`, `/cariler/{id}`).
    Link {
        text: String,
        href: String,
    },
}

impl Cell {
    pub fn text(text: impl Into<String>) -> Self {
        Cell::Text(text.into())
    }

    pub fn link(text: impl Into<String>, href: impl Into<String>) -> Self {
        Cell::Link {
            text: text.into(),
            href: href.into(),
        }
    }

    /// Sayıysa değeri.
    pub fn number(&self) -> Option<Decimal> {
        match self {
            Cell::Number(value) => Some(*value),
            _ => None,
        }
    }

    /// Ekranda ve Excel'de görünen metin (sayı ve tarih hariç).
    pub fn label(&self) -> Option<&str> {
        match self {
            Cell::Text(text) | Cell::Link { text, .. } => Some(text),
            _ => None,
        }
    }
}

/// Tablo satırı.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Row {
    pub cells: Vec<Cell>,
    /// Alt satır girintisi (0: ana satır).
    #[serde(default)]
    pub level: u8,
    /// Ara toplam gibi vurgulu satır.
    #[serde(default)]
    pub emphasis: bool,
}

impl Row {
    pub fn new(cells: Vec<Cell>) -> Self {
        Row {
            cells,
            ..Row::default()
        }
    }
}

/// Tablonun yanında çizilen yatay çubuk grafik: `label` sütunundaki adlar, `value` sütunundaki
/// sayılar (en büyük ilk `limit` satır).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BarChart {
    pub label: usize,
    pub value: usize,
    pub limit: usize,
}

/// Tablonun üstünde çizilen bölmeli çubuklar: her vurgulu satır (ara toplam) bir çubuktur.
/// `parts` sütunlarındaki tutarlar çubuğun bölmeleridir; bölmenin adı sütunun başlığıdır.
/// Bölmeler sıralıdır (yaşlandırma dilimleri): ilki nötr, sonrakiler açıktan koyuya boyanır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SegmentBars {
    /// Çubuğun adının okunduğu sütun (ör. para birimi).
    pub label: usize,
    pub parts: Vec<usize>,
}

/// Raporun sonucu: `GET /api/v1/reports/{key}`; Excel'i `GET /api/v1/reports/{key}.xlsx`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReportTable {
    pub title: String,
    /// Dönem, para birimi, süzgeçler: "01.11.2026 – 30.11.2026 · EUR".
    pub subtitle: String,
    pub columns: Vec<Column>,
    pub rows: Vec<Row>,
    /// Toplam satırı; yoksa gösterilmez.
    #[serde(default)]
    pub totals: Option<Vec<Cell>>,
    /// Tablonun altındaki açıklamalar (ör. EUR karşılıklarının işlem günü kuruyla olduğu).
    #[serde(default)]
    pub notes: Vec<String>,
    #[serde(default)]
    pub chart: Option<BarChart>,
    #[serde(default)]
    pub segments: Option<SegmentBars>,
}
