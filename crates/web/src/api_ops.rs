//! Üretim girişi, demirbaş listesi ve haftalık özet uçlarının istemcisi.

use dirhem_api_types::{
    CancelDocument, FixedAsset, FixedAssetExpense, FixedAssetInput, GenerateWeeklyReport,
    ProductionEntry, ProductionInput, WeeklyReport, WeeklyReportSummary,
};
use gloo_net::http::Request;
use time::Date;
use uuid::Uuid;

use crate::api::{ApiError, Fetch, empty, get, post, put};

pub async fn production_entries() -> Result<Vec<ProductionEntry>, ApiError> {
    get("/api/v1/production").await
}

pub async fn production_entry(id: Uuid) -> Result<ProductionEntry, ApiError> {
    get(&format!("/api/v1/production/{id}")).await
}

/// Taslağı kaydeder (aynı kimlikle tekrar gönderilirse günceller).
pub async fn save_production(
    id: Uuid,
    input: &ProductionInput,
) -> Result<ProductionEntry, ApiError> {
    put(&format!("/api/v1/production/{id}"), input).await
}

/// Kesinleştirir: yeni parti açılır, malzemeler stoktan düşer.
pub async fn post_production(id: Uuid) -> Result<ProductionEntry, ApiError> {
    post(
        &format!("/api/v1/production/{id}/post"),
        &serde_json::json!({}),
    )
    .await
}

pub async fn cancel_production(id: Uuid, reason: String) -> Result<ProductionEntry, ApiError> {
    post(
        &format!("/api/v1/production/{id}/cancel"),
        &CancelDocument { reason },
    )
    .await
}

pub async fn delete_production(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/production/{id}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn fixed_assets() -> Result<Vec<FixedAsset>, ApiError> {
    get("/api/v1/fixed-assets").await
}

pub async fn fixed_asset(id: Uuid) -> Result<FixedAsset, ApiError> {
    get(&format!("/api/v1/fixed-assets/{id}")).await
}

pub async fn save_fixed_asset(id: Uuid, input: &FixedAssetInput) -> Result<FixedAsset, ApiError> {
    put(&format!("/api/v1/fixed-assets/{id}"), input).await
}

pub async fn delete_fixed_asset(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/fixed-assets/{id}"))
            .fetch()
            .await?,
    )
    .await
}

/// Karta bağlanabilecek masraf fişleri ("Demirbaş alımı" kategorisi önce).
pub async fn fixed_asset_expenses() -> Result<Vec<FixedAssetExpense>, ApiError> {
    get("/api/v1/fixed-assets/expenses").await
}

pub async fn weekly_reports() -> Result<Vec<WeeklyReportSummary>, ApiError> {
    get("/api/v1/weekly-reports").await
}

pub async fn weekly_report(week_start: Date) -> Result<WeeklyReport, ApiError> {
    get(&format!("/api/v1/weekly-reports/{week_start}")).await
}

/// "Şimdi üret": bu haftanın özeti.
pub async fn generate_weekly_report() -> Result<WeeklyReport, ApiError> {
    post(
        "/api/v1/weekly-reports/generate",
        &GenerateWeeklyReport::default(),
    )
    .await
}
