//! Gelen e-Faturalar: `/api/v1/incoming-e-invoices` (docs/e-fatura-plani.md Aşama 5).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Gelen faturanın programdaki durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomingStatus {
    /// Kullanıcının kaydetmesi bekleniyor.
    Waiting,
    /// Alış ya da masraf olarak kayıtlı.
    Recorded,
    /// Kullanıcı nedenini yazarak kaydetmedi.
    Dismissed,
    /// Tedarikçi Maliye'de iptal etti, programda kaydı yok.
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IncomingDocumentKind {
    Purchase,
    Expense,
}

/// Gelen faturanın programdaki kaydı ya da olabilecek kaydı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingDocument {
    pub kind: IncomingDocumentKind,
    pub id: Uuid,
    /// "Alış 2026-118" ya da "Masraf: Nakliye".
    pub label: String,
    pub date: Date,
    pub gross_amount: Decimal,
    pub currency: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingSummary {
    /// Maliye'nin doğrulama kodu.
    pub code: Uuid,
    pub number: String,
    pub seller_title: String,
    pub invoice_date: Date,
    pub currency: String,
    pub gross_amount: Decimal,
    pub status: IncomingStatus,
    /// Tedarikçi Maliye'de iptal etti. `Recorded` ile birlikteyse programdaki kayıt da iptal
    /// edilmelidir.
    pub cancelled: bool,
    pub documents: Vec<IncomingDocument>,
    pub dismiss_reason: Option<String>,
}

/// `GET /api/v1/incoming-e-invoices`, `POST …/refresh`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingList {
    /// Gerçek ortamın hesabı yazılmış ve denenmiş mi.
    pub ready: bool,
    /// Son başarılı denetim: `15.12.2026 14:05`.
    pub checked_at: Option<String>,
    /// Son denetim başarısızsa nedeni.
    pub error: Option<String>,
    pub invoices: Vec<IncomingSummary>,
}

/// Faturadaki satıcı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingSeller {
    pub title: String,
    pub vkn: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
}

/// Faturadaki satıcının programdaki kartı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingSupplier {
    pub id: Uuid,
    pub name: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingProduct {
    pub id: Uuid,
    /// "100 MM DISH · DSH-100"
    pub label: String,
    pub expiry_tracked: bool,
    /// Önceki faturalardan bilinmiyor: tedarikçinin ürün kodu bu ürünün koduyla aynı olduğu
    /// için önerildi. Kullanıcı denetler.
    #[serde(default)]
    pub same_code: bool,
}

/// Faturanın satırı. Tutarlar faturadandır; program yeniden hesaplamaz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingLine {
    pub name: String,
    /// Tedarikçinin ürün kodu.
    pub seller_code: Option<String>,
    pub quantity: Decimal,
    pub unit: Option<String>,
    pub unit_price: Decimal,
    /// İndirim ve ek ücret düşülmüş, KDV hariç.
    pub net_amount: Decimal,
    pub vat_percent: Decimal,
    pub vat_amount: Decimal,
    /// Önceki faturada bu satır için seçilen ürün ya da kategori; yoksa kodu aynı olan ürün.
    pub product: Option<IncomingProduct>,
    pub category_id: Option<Uuid>,
    /// Stoğa girecek adet; bilinmiyorsa faturadaki miktar (tam sayıysa).
    pub pieces: Option<u32>,
}

/// `GET /api/v1/incoming-e-invoices/{code}?supplier_id=`: `supplier_id` verilirse satırların
/// eşleri ve olası çift kayıtlar o tedarikçiye göre gelir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingInvoice {
    #[serde(flatten)]
    pub summary: IncomingSummary,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    /// Tedarikçinin yazdığı kur; TL faturada yok.
    pub rate: Option<Decimal>,
    pub note: Option<String>,
    pub seller: IncomingSeller,
    pub supplier: Option<IncomingSupplier>,
    pub lines: Vec<IncomingLine>,
    /// Programın bu faturayı neden kaydedemediği.
    pub problem: Option<String>,
    /// Bu fatura zaten elle girilmiş olabilir.
    pub possible: Vec<IncomingDocument>,
    pub verify_url: String,
    pub has_ubl: bool,
}

/// Malın bir partisi: aynı satırda birden çok SKT olabilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingPart {
    pub quantity: u32,
    #[serde(default)]
    pub expiry_date: Option<Date>,
    #[serde(default)]
    pub lot_no: Option<String>,
}

/// Satırın nereye yazılacağı; sırası faturadaki satırların sırasıdır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum RecordIncomingLine {
    Goods {
        product_id: Uuid,
        parts: Vec<IncomingPart>,
    },
    Expense {
        category_id: Uuid,
    },
}

/// `POST /api/v1/incoming-e-invoices/{code}/record`: alışı ve masraf fişlerini tek işlemde
/// kesinleştirir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecordIncoming {
    pub supplier_id: Uuid,
    pub lines: Vec<RecordIncomingLine>,
    /// Malın geldiği gün; boşsa fatura tarihi.
    #[serde(default)]
    pub received_on: Option<Date>,
    /// Boşsa tedarikçinin vadesi. Yalnız alışta.
    #[serde(default)]
    pub due_date: Option<Date>,
    /// Masraf peşin ödendiyse kasa ya da banka hesabı; boşsa tedarikçiye borç yazılır. Yalnız
    /// bütün satırlar masrafsa.
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    /// Masrafın KDV'si indirilir mi.
    #[serde(default = "yes")]
    pub vat_deductible: bool,
    /// Benzer bir kayıt var ama bu ayrı bir fatura.
    #[serde(default)]
    pub separate: bool,
}

const fn yes() -> bool {
    true
}

/// `POST …/{code}/link`: fatura zaten elle girilmiş; o kayda bağlanır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LinkIncoming {
    pub supplier_id: Uuid,
    pub kind: IncomingDocumentKind,
    pub id: Uuid,
}

/// `POST …/{code}/dismiss`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DismissIncoming {
    pub reason: String,
}

/// Maliye'de iptal edilmiş ama programda kayıtlı gelen fatura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IncomingAlert {
    pub code: Uuid,
    pub number: String,
    pub seller_title: String,
}

/// Faturanın para birimi programda tutuluyorsa.
pub fn known_currency(code: &str) -> Option<Currency> {
    code.parse().ok()
}
