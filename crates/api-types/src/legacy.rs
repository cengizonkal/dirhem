//! Mevcut programdan aktarılan geçmiş faturalar: salt okunur arşiv.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Eski fatura listesinin satırı: `GET /api/v1/legacy-invoices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyInvoiceSummary {
    pub id: Uuid,
    /// Eski programdaki numara: `KM-2026-00143` (programda kesilmiş) ya da `GEC-…` (geçiş kaydı).
    pub legacy_no: String,
    pub form_no: Option<u32>,
    /// Müşteri kartı eşlenebildiyse.
    pub customer_id: Option<Uuid>,
    pub customer_name: String,
    pub invoice_date: Date,
    pub currency: Currency,
    pub net_amount: Option<Decimal>,
    pub vat_amount: Option<Decimal>,
    pub gross_amount: Decimal,
    pub cancelled: bool,
    pub cancel_reason: Option<String>,
    pub line_count: u32,
}

/// Eski faturanın kalemi. Birim fiyat eski programın yedeğinden gelir; çıktılardan aktarılan
/// kalemde yoktur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyInvoiceLine {
    /// Ürün kartı eşlenebildiyse.
    pub product_id: Option<Uuid>,
    pub product_code: Option<String>,
    pub product_name: String,
    pub quantity: i32,
    pub unit_price: Option<Decimal>,
    pub vat_percent: Option<Decimal>,
}

/// Eski fatura, kalemleriyle: `GET /api/v1/legacy-invoices/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyInvoice {
    pub invoice: LegacyInvoiceSummary,
    pub lines: Vec<LegacyInvoiceLine>,
}

/// Geçiş öncesi alış (aktarım dosyasının "Geçmiş alışlar" sayfası): salt okunur arşiv,
/// `GET /api/v1/legacy-purchases`. Muhasebe kaydı ve stok hareketi yoktur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LegacyPurchase {
    pub id: Uuid,
    /// Tedarikçi kartı eşlenebildiyse.
    pub supplier_id: Option<Uuid>,
    pub supplier_name: String,
    /// Tedarikçinin fatura numarası.
    pub doc_no: Option<String>,
    pub purchase_date: Date,
    pub currency: Currency,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    pub gross_amount: Decimal,
    pub description: Option<String>,
}
