//! İthalat dosyası: sevkiyatın alış faturaları, ön ödemeleri ve masrafları (PLAN.md 6.6).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::{DocumentStatus, PurchaseInvoiceSummary};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportStatus {
    /// Açıldı; faturalar ve masraflar girilebilir.
    Open,
    /// Ön ödeme yapıldı.
    Paid,
    /// Mal geldi: faturalar kesinleşti, partiler stoğa girdi.
    Received,
    /// Kapandı: masraflar tamam.
    Closed,
    Cancelled,
}

/// Masrafların kalemlere dağıtım ölçüsü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AllocationBasis {
    /// Kalemlerin değerine göre (varsayılan).
    Value,
    /// Kalemlerin miktarına göre.
    Quantity,
}

/// İthalat dosyası açma ve değiştirme: `PUT /api/v1/import-files/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFileInput {
    pub supplier_id: Uuid,
    pub opened_on: Date,
    pub allocation_basis: AllocationBasis,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ImportCostKind {
    Freight,
    Customs,
    Transport,
    Broker,
    Bank,
    Other,
    /// Kalemlere ayrılmamış tek toplam.
    LumpSum,
}

/// İthalat masrafı: `PUT /api/v1/import-files/{id}/costs/{cost_id}`.
/// Mal gelmeden girilirse taslak kalır; mal gelmişse hemen partilere dağıtılıp kesinleşir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCostInput {
    pub kind: ImportCostKind,
    #[serde(default)]
    pub description: Option<String>,
    pub cost_date: Date,
    /// Masrafı kesen cari (nakliyeci, gümrükçü): borcu ona yazılır. Ya bu ya kasa/banka.
    #[serde(default)]
    pub payee_id: Option<Uuid>,
    /// Peşin ödendiyse kasa/banka hesabı.
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    pub currency: Currency,
    /// KDV hariç tutar.
    pub amount: Decimal,
    #[serde(default)]
    pub vat_amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportCost {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: ImportCostInput,
    pub status: DocumentStatus,
    pub payee_name: Option<String>,
    pub money_account_name: Option<String>,
    pub amount_try: Decimal,
    pub amount_eur: Decimal,
}

/// Dosyanın ön ödemesi (tedarikçiye avans) ve faturalara kapanan kısmı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportAdvance {
    pub payment_id: Uuid,
    pub payment_no: Option<String>,
    pub payment_date: Date,
    pub currency: Currency,
    pub amount: Decimal,
    /// Faturalara kapanan kısım (ödemenin para biriminde).
    pub used: Decimal,
}

/// Dosyanın açtığı parti ve gümrüklenmiş (masraflar eklenmiş) birim maliyeti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LandedLot {
    pub lot_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub quantity: u32,
    /// Elde kalan.
    pub on_hand: u32,
    pub currency: Currency,
    pub unit_cost: Decimal,
    pub unit_cost_try: Decimal,
    pub unit_cost_eur: Decimal,
}

/// İthalat dosyası: `GET /api/v1/import-files/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFile {
    pub id: Uuid,
    /// `IMP-2026-0010`
    pub file_no: String,
    pub status: ImportStatus,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub opened_on: Date,
    pub received_on: Option<Date>,
    pub allocation_basis: AllocationBasis,
    pub notes: Option<String>,
    pub invoices: Vec<PurchaseInvoiceSummary>,
    pub advances: Vec<ImportAdvance>,
    pub costs: Vec<ImportCost>,
    pub lots: Vec<LandedLot>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ImportFileSummary {
    pub id: Uuid,
    pub file_no: String,
    pub status: ImportStatus,
    pub supplier_name: String,
    pub opened_on: Date,
    pub received_on: Option<Date>,
    pub invoice_count: u32,
}

/// Mal girişi: `POST /api/v1/import-files/{id}/receive`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReceiveImport {
    pub received_on: Date,
}
