//! Stoğu bekleyen satışlar, ay sonu (KDV dökümü, dönem kilidi) ve matbu numara denetimi.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::PendingReason;

/// Stoğu bekleyen satış satırı: `GET /api/v1/pending-sales`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingSale {
    pub line_id: Uuid,
    pub invoice_id: Uuid,
    pub invoice_no: String,
    pub invoice_date: Date,
    pub customer_name: String,
    pub product_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub line_quantity: u32,
    /// Henüz partiye eşlenmemiş miktar.
    pub open_quantity: u32,
    pub reason: PendingReason,
    pub approved_by: String,
}

/// Bekleyen satırı gelen partiye eşleme: `POST /api/v1/pending-sales/{line_id}/match`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchPendingSale {
    pub lot_id: Uuid,
    pub quantity: u32,
}

/// KDV dökümünün bir satırı: oran bazında matrah ve KDV, TL.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatRow {
    pub percent: Decimal,
    pub base_try: Decimal,
    pub vat_try: Decimal,
}

/// Ay sonu KDV dökümü: `GET /api/v1/reports/vat?from=&to=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VatReport {
    pub from: Date,
    pub to: Date,
    /// Hesaplanan KDV (satış faturaları, iptaller düşülmüş; iadeler düşülmüş).
    pub output: Vec<VatRow>,
    /// İndirilecek KDV (191 hesabının dönem hareketi, belge türüne göre).
    pub input: Vec<InputVatRow>,
    pub output_total_try: Decimal,
    pub input_total_try: Decimal,
    /// Hesaplanan − indirilecek; artıysa ödenecek.
    pub payable_try: Decimal,
}

/// İndirilecek KDV, kaynak belge türüne göre.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct InputVatRow {
    /// `purchase_invoice`, `import_cost`, `expense` …
    pub source: String,
    pub vat_try: Decimal,
}

/// Dönem kilidi: `PUT /api/v1/settings/period-lock` (`period.lock` izni). `None` kilidi kaldırır.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodLock {
    pub lock_date: Option<Date>,
}

/// Boşa giden matbu form: `POST /api/v1/void-forms`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoidFormInput {
    pub form_no: u32,
    pub reason: String,
}

/// Matbu numara kontrolü: `GET /api/v1/reports/form-numbers?from_no=&to_no=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormNumberReport {
    pub from_no: u32,
    pub to_no: u32,
    /// Hiçbir faturada ya da boşa giden form kaydında olmayan numaralar.
    pub gaps: Vec<u32>,
    /// Boşa giden formlar ve nedenleri.
    pub voided: Vec<VoidedForm>,
    /// Birden fazla faturada geçen numaralar (yalnızca eski arşivde olabilir).
    pub duplicates: Vec<u32>,
    /// Faturayı keserken önerilecek matbu no: kullanılan en büyük numaranın bir fazlası, ilk
    /// matbu no daha büyükse o.
    #[serde(default)]
    pub next_form_no: u32,
    /// Yönetici ilk matbu numarayı yazdıysa o numara.
    #[serde(default)]
    pub start_no: Option<u32>,
}

/// İlk matbu no: `PUT /api/v1/form-numbers/start` (`settings.edit` izni). Yeni ofiste eldeki
/// formların ilk numarası; kullanılan numaradan küçük olamaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct FormStartInput {
    pub start_no: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct VoidedForm {
    pub form_no: u32,
    pub reason: String,
    pub voided_by: String,
}

/// Faturaya bağlı açık tutar özetinde para birimi (raporlarda ortak).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyAmount {
    pub currency: Currency,
    pub amount: Decimal,
}
