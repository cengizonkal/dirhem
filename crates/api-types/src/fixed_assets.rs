//! Demirbaş listesi (PLAN.md 6.9; Faz 3 3.6). Muhasebe kaydı ve amortisman yoktur; alımın
//! kaydı masraf fişindedir ("Demirbaş alımı" kategorisi, 255).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Demirbaş kartı: `PUT /api/v1/fixed-assets/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixedAssetInput {
    pub name: String,
    pub acquired_on: Date,
    #[serde(default)]
    pub supplier_id: Option<Uuid>,
    /// Alış belgesinin numarası.
    #[serde(default)]
    pub document_no: Option<String>,
    /// Alışın masraf fişi, varsa.
    #[serde(default)]
    pub expense_id: Option<Uuid>,
    pub currency: Currency,
    /// Bedel, kendi para biriminde. TL ve EUR karşılığı alış günü kuruyla hesaplanır.
    pub cost: Decimal,
    /// Elden çıkarma (satış, hurda) tarihi.
    #[serde(default)]
    pub disposed_on: Option<Date>,
    #[serde(default)]
    pub notes: Option<String>,
}

/// Demirbaş: `GET /api/v1/fixed-assets/{id}`, liste `GET /api/v1/fixed-assets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixedAsset {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: FixedAssetInput,
    pub supplier_name: Option<String>,
    /// Bağlı masraf fişinin kısa adı: "12.11.2026 · Dizüstü bilgisayar".
    pub expense_label: Option<String>,
    pub cost_try: Decimal,
    pub cost_eur: Decimal,
    /// Kaydı açan kullanıcının görünen adı.
    pub created_by: String,
}

/// Demirbaş kartına bağlanabilecek masraf fişi: `GET /api/v1/fixed-assets/expenses`.
/// "Demirbaş alımı" (hesabı duran varlık olan) kategorinin fişleri önce gelir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FixedAssetExpense {
    pub expense_id: Uuid,
    pub expense_date: Date,
    pub description: String,
    pub category_name: String,
    pub document_no: Option<String>,
    pub payee_id: Option<Uuid>,
    pub payee_name: Option<String>,
    pub currency: Currency,
    /// Demirbaşa yazılan tutar: KDV indirilebiliyorsa KDV hariç, değilse KDV dahil.
    pub asset_amount: Decimal,
    /// Kategorinin hesabı duran varlık hesabı (ör. 255 Demirbaşlar).
    pub asset_category: bool,
    /// Bu fişe bağlı demirbaş kartı sayısı.
    pub linked_assets: u32,
}
