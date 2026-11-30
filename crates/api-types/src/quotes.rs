//! Teklif ve proforma (PLAN.md 6.5; Faz 3 3.1).
//!
//! Teklif stok düşürmez, yevmiye yazmaz. Taslakken düzenlenir; "gönderildi" yapılınca kendi
//! serisinden numara alır (`TK-2026-0001`, proformada `PF-2026-0001`) ve içeriği değişmez.
//! Kabul edilen teklif tek adımda taslak satış faturasına dönüşür.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Belgenin türü. İkisi aynı akıştan geçer; proformanın PDF'inde banka hesapları da yazar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuoteKind {
    #[default]
    Quote,
    Proforma,
}

impl QuoteKind {
    pub const ALL: [QuoteKind; 2] = [QuoteKind::Quote, QuoteKind::Proforma];

    /// Veritabanındaki ve API'deki adı.
    pub const fn as_str(self) -> &'static str {
        match self {
            QuoteKind::Quote => "quote",
            QuoteKind::Proforma => "proforma",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    /// Ekrandaki adı: "Teklif", "Proforma".
    pub const fn label(self) -> &'static str {
        match self {
            QuoteKind::Quote => "Teklif",
            QuoteKind::Proforma => "Proforma",
        }
    }
}

/// Teklifin durumu: taslak → gönderildi → kabul edildi | reddedildi → faturalandı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuoteStatus {
    /// Serbestçe düzenlenir ve silinir; numarası yok.
    Draft,
    /// Numara aldı, müşteriye gönderildi; içeriği değişmez.
    Sent,
    Accepted,
    Rejected,
    /// Taslak satış faturasına dönüştürüldü.
    Invoiced,
}

impl QuoteStatus {
    pub const ALL: [QuoteStatus; 5] = [
        QuoteStatus::Draft,
        QuoteStatus::Sent,
        QuoteStatus::Accepted,
        QuoteStatus::Rejected,
        QuoteStatus::Invoiced,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            QuoteStatus::Draft => "draft",
            QuoteStatus::Sent => "sent",
            QuoteStatus::Accepted => "accepted",
            QuoteStatus::Rejected => "rejected",
            QuoteStatus::Invoiced => "invoiced",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|status| status.as_str() == text)
    }

    /// Ekrandaki adı, küçük harfle (rozet).
    pub const fn label(self) -> &'static str {
        match self {
            QuoteStatus::Draft => "taslak",
            QuoteStatus::Sent => "gönderildi",
            QuoteStatus::Accepted => "kabul edildi",
            QuoteStatus::Rejected => "reddedildi",
            QuoteStatus::Invoiced => "faturalandı",
        }
    }
}

/// Teklif satırı (taslakta düzenlenen alanlar).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteLineInput {
    /// Satırın kimliği; arayüz üretir (UUIDv7).
    pub id: Uuid,
    pub product_id: Uuid,
    /// Teklife basılan ad; varsayılanı ürünün adı.
    pub description: String,
    /// Adet.
    pub quantity: u32,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub vat_percent: Decimal,
}

/// Taslak teklif: `PUT /api/v1/quotes/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteInput {
    #[serde(default)]
    pub kind: QuoteKind,
    pub customer_id: Uuid,
    pub quote_date: Date,
    /// Geçerlilik tarihi; boşsa PDF'te yazmaz.
    #[serde(default)]
    pub valid_until: Option<Date>,
    pub currency: Currency,
    /// Teklife basılan not (teslim süresi, ödeme koşulu …).
    #[serde(default)]
    pub notes: Option<String>,
    pub lines: Vec<QuoteLineInput>,
}

/// Teklif satırı, hesaplanmış tutarlarıyla.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteLine {
    #[serde(flatten)]
    pub input: QuoteLineInput,
    pub product_code: String,
    /// İskonto düşülmüş, KDV hariç.
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
}

/// Tekliften açılan satış faturası.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteInvoice {
    pub id: Uuid,
    /// Kesinleşince verilir; taslakta yok.
    pub invoice_no: Option<String>,
    pub status: DocumentStatus,
}

/// Teklif ya da proforma: `GET /api/v1/quotes/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Quote {
    pub id: Uuid,
    pub kind: QuoteKind,
    pub status: QuoteStatus,
    /// `TK-2026-0001`; gönderilince verilir.
    pub quote_no: Option<String>,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub quote_date: Date,
    pub valid_until: Option<Date>,
    /// Gönderilmiş, karar bekleyen teklifin geçerlilik tarihi geçti mi (firmanın gününe göre).
    pub expired: bool,
    pub currency: Currency,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    pub gross_amount: Decimal,
    pub notes: Option<String>,
    /// Gönderildi olarak işaretlenme zamanı (`24.11.2026 14:05`) ve işaretleyen.
    pub sent_at: Option<String>,
    pub sent_by: Option<String>,
    /// Kabul ya da ret zamanı ve işaretleyen.
    pub decided_at: Option<String>,
    pub decided_by: Option<String>,
    pub reject_reason: Option<String>,
    /// Bu teklif hangi teklifin yeni sürümü (numarası); taslak gönderilince o teklif kapanır.
    #[serde(default)]
    pub revises_no: Option<String>,
    /// Tekliften açılan faturalar, eskiden yeniye. İptal edilmiş fatura da listelenir.
    pub invoices: Vec<QuoteInvoice>,
    pub lines: Vec<QuoteLine>,
}

impl Quote {
    /// "Düzenle" ile yeni sürümü açılabilir mi: gönderilmiş ya da kabul edilmiş, faturası yok.
    pub fn can_revise(&self) -> bool {
        matches!(self.status, QuoteStatus::Sent | QuoteStatus::Accepted)
    }

    /// Faturaya dönüştürülebilir mi: gönderilmiş ya da kabul edilmiş; faturalandıysa
    /// faturası silinmiş ya da iptal edilmiş.
    pub fn can_invoice(&self) -> bool {
        match self.status {
            QuoteStatus::Sent | QuoteStatus::Accepted => true,
            QuoteStatus::Invoiced => !self.has_live_invoice(),
            QuoteStatus::Draft | QuoteStatus::Rejected => false,
        }
    }

    /// Taslak ya da kesilmiş (iptal edilmemiş) bir faturası var mı.
    pub fn has_live_invoice(&self) -> bool {
        self.invoices
            .iter()
            .any(|invoice| invoice.status != DocumentStatus::Cancelled)
    }
}

/// Teklif listesinin satırı: `GET /api/v1/quotes`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteSummary {
    pub id: Uuid,
    pub kind: QuoteKind,
    pub status: QuoteStatus,
    pub quote_no: Option<String>,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub quote_date: Date,
    pub valid_until: Option<Date>,
    pub expired: bool,
    pub currency: Currency,
    pub gross_amount: Decimal,
    pub line_count: u32,
}

/// Teklifin reddedilmesi: `POST /api/v1/quotes/{id}/reject`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct RejectQuote {
    /// İsteğe bağlı neden ("fiyat yüksek bulundu").
    #[serde(default)]
    pub reason: Option<String>,
}

/// Tekliften taslak fatura: `POST /api/v1/quotes/{id}/invoice`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ConvertQuote {
    /// Açılacak faturanın kimliği (arayüz üretir). Aynı istek tekrarlanırsa ikinci fatura
    /// açılmaz, ilki döner.
    pub id: Uuid,
    /// Fatura tarihi; boşsa bugün (firmanın saat dilimine göre).
    #[serde(default)]
    pub invoice_date: Option<Date>,
}

/// Teklifin kopyası: `POST /api/v1/quotes/{id}/copy`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CopyQuote {
    /// Açılacak taslağın kimliği (arayüz üretir).
    pub id: Uuid,
    /// Yeni sürüm ("Düzenle"): taslak gönderilince bu teklif kapanır. Yalnız gönderilmiş ya da
    /// kabul edilmiş teklifte.
    #[serde(default)]
    pub revise: bool,
}
