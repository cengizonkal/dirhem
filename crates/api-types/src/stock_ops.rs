//! Stok sayımı ve satış dışı stok çıkışı (hediye, imha).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Sayım satırı: bir parti (ya da sayımda bulunan yeni parti) ve sayılan miktar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockCountLineInput {
    pub id: Uuid,
    pub product_id: Uuid,
    /// Boşsa sayımda bulunan, kayıtta olmayan parti: SKT ve maliyeti girilir.
    #[serde(default)]
    pub lot_id: Option<Uuid>,
    #[serde(default)]
    pub expiry_date: Option<Date>,
    pub counted_quantity: u32,
    /// Yeni partinin birim maliyeti (TL ve EUR); var olan partide boş.
    #[serde(default)]
    pub unit_cost_try: Option<Decimal>,
    #[serde(default)]
    pub unit_cost_eur: Option<Decimal>,
}

/// Sayım taslağı: `PUT /api/v1/stock-counts/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockCountInput {
    pub counted_on: Date,
    #[serde(default)]
    pub notes: Option<String>,
    pub lines: Vec<StockCountLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockCountLine {
    #[serde(flatten)]
    pub input: StockCountLineInput,
    /// "ad · marka · kod"
    pub product: String,
    /// Partinin lot numarası (üreticinin numarası); sayımda bulunan yeni partide yok.
    #[serde(default)]
    pub lot_no: Option<String>,
    /// Kayıttaki miktar: taslakta bugünkü, kesinleşmişte sayım anındaki.
    pub expected_quantity: u32,
}

/// Sayım: `GET /api/v1/stock-counts/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockCount {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub counted_on: Date,
    pub notes: Option<String>,
    pub lines: Vec<StockCountLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockCountSummary {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub counted_on: Date,
    pub line_count: u32,
    /// Farkı olan satır sayısı.
    pub difference_count: u32,
}

/// Satış dışı çıkışın türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IssueKind {
    /// Müşteriye stoktan bedelsiz verilen mal (hediye, numune).
    Giveaway,
    /// SKT'si geçen ya da bozulan malın imhası.
    Disposal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssueLine {
    pub lot_id: Uuid,
    pub quantity: u32,
}

/// Hediye ya da imha: `PUT /api/v1/stock-issues/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockIssueInput {
    pub kind: IssueKind,
    pub issued_on: Date,
    /// Hediyenin verildiği cari.
    #[serde(default)]
    pub recipient_id: Option<Uuid>,
    #[serde(default)]
    pub notes: Option<String>,
    pub lines: Vec<IssueLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockIssueLineView {
    #[serde(flatten)]
    pub line: IssueLine,
    pub product: String,
    pub expiry_date: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StockIssue {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub kind: IssueKind,
    pub issued_on: Date,
    pub recipient_id: Option<Uuid>,
    pub recipient_name: Option<String>,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
    pub lines: Vec<StockIssueLineView>,
}
