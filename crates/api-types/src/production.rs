//! Üretim girişi (PLAN.md 6.7; Faz 3 3.5).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Üretimde kullanılan malzeme: parti ve o partiden düşülecek miktar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionMaterial {
    pub lot_id: Uuid,
    pub quantity: u32,
}

/// Malzemesiz üretimde elle girilen birim maliyet.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualCost {
    pub currency: Currency,
    /// Birim maliyet, en çok dört basamak.
    pub unit_cost: Decimal,
}

/// Üretim girişi taslağı: `PUT /api/v1/production/{id}`. Kesinleştirme
/// `POST /api/v1/production/{id}/post`, iptal `…/cancel` (neden zorunlu).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionInput {
    pub produced_on: Date,
    /// Üretilen ürün.
    pub product_id: Uuid,
    pub quantity: u32,
    /// Üretilen partinin SKT'si; SKT takibi olan üründe zorunlu.
    #[serde(default)]
    pub expiry_date: Option<Date>,
    /// Kullanılan malzemeler. Boşsa maliyet elle girilir (`manual_cost`).
    #[serde(default)]
    pub materials: Vec<ProductionMaterial>,
    /// Malzemesiz üretimin birim maliyeti; malzeme varsa boş.
    #[serde(default)]
    pub manual_cost: Option<ManualCost>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionMaterialView {
    #[serde(flatten)]
    pub material: ProductionMaterial,
    /// "ad · marka · kod"
    pub product: String,
    pub expiry_date: Option<Date>,
}

/// Üretimin maliyeti. Yalnızca `cost.view` izni olana gösterilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionCostView {
    /// Malzemesiz üretimde elle girilen maliyet.
    pub manual: Option<ManualCost>,
    /// Üretilen partinin birim maliyeti (TL ve EUR). Malzemeli taslakta sıfır: maliyet
    /// kesinleşirken partilerden hesaplanır.
    pub unit_cost_try: Decimal,
    pub unit_cost_eur: Decimal,
}

/// Üretim girişi: `GET /api/v1/production/{id}`, liste `GET /api/v1/production`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductionEntry {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub produced_on: Date,
    pub product_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub quantity: u32,
    pub expiry_date: Option<Date>,
    pub notes: Option<String>,
    pub materials: Vec<ProductionMaterialView>,
    /// Malzeme düşülmediyse `true`: maliyet elle girilmiştir.
    pub manual: bool,
    /// Kesinleşince açılan parti.
    pub lot_id: Option<Uuid>,
    /// Üretilen partinin bugünkü miktarı (satış ya da eşleme ile azalır).
    pub lot_quantity: Option<u32>,
    pub cost: Option<ProductionCostView>,
    pub cancel_reason: Option<String>,
    /// Kaydı açan kullanıcının görünen adı.
    pub created_by: String,
}
