//! Hazırlık ve teslimat (PLAN.md 6.5; Faz 3 3.2): hazırlık listesi, teslim durumu, teslim
//! edilmemiş faturalar.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::Delivery;

/// Hazırlık listesi: `GET /api/v1/sales-invoices/{id}/picking`. Fiyat ve maliyet taşımaz;
/// depoda mal toplayan kişi içindir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickingList {
    pub invoice_id: Uuid,
    pub invoice_no: String,
    pub form_no: Option<u32>,
    #[serde(default)]
    pub e_invoice_no: Option<String>,
    pub invoice_date: Date,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub customer_address: Option<String>,
    pub customer_phone: Option<String>,
    pub notes: Option<String>,
    pub delivery: Delivery,
    pub lines: Vec<PickingLine>,
}

/// Hazırlık listesinin kalemi: hangi partiden kaç adet alınacağı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickingLine {
    pub product_code: String,
    /// Faturadaki ad.
    pub description: String,
    pub brand: Option<String>,
    /// Hizmet kalemi: depodan mal alınmaz.
    pub service: bool,
    /// Kalemin toplam adedi.
    pub quantity: u32,
    /// Alınacak partiler, SKT'si en yakın önce.
    pub lots: Vec<PickingLot>,
    /// Stoğu bekleyen (henüz partiye eşlenmemiş) adet; mal gelince eşlenir.
    pub pending_quantity: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PickingLot {
    pub lot_id: Uuid,
    pub lot_no: Option<String>,
    pub expiry_date: Option<Date>,
    pub quantity: u32,
}

/// Teslimat listesinin satırı: `GET /api/v1/deliveries?status=preparing|delivered&q=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DeliverySummary {
    pub invoice_id: Uuid,
    pub invoice_no: String,
    pub form_no: Option<u32>,
    #[serde(default)]
    pub e_invoice_no: Option<String>,
    pub invoice_date: Date,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub customer_address: Option<String>,
    pub currency: Currency,
    pub gross_amount: Decimal,
    pub line_count: u32,
    /// Toplam adet.
    pub quantity: u32,
    /// Stoğu bekleyen adet.
    pub pending_quantity: u32,
    pub delivery: Delivery,
    /// Ödenmemiş kısım, fatura para biriminde (`SalesInvoice::open_amount`). Sıfırsa
    /// "Tahsilat gir" gösterilmez.
    #[serde(default)]
    pub open_amount: Decimal,
}

/// Teslimin geri alınması (yönetici): `POST /api/v1/sales-invoices/{id}/undeliver`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UndoDelivery {
    pub reason: String,
}
