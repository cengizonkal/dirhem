//! Açılış, ay sonu, matbu form ve baskı düzeni uçlarının istemcisi.

use dirhem_api_types::{
    FormNumberReport, FormStartInput, InvoiceFormLayout, InvoiceSeriesInput, OpeningItemDetail,
    OpeningItemEdit, OpeningItemsInput, OpeningMoneyInput, OpeningMovementCount, OpeningProposal,
    OpeningStatus, OpeningStockInput, OpeningStockPreview, PeriodLock, VatReport, VoidFormInput,
};
use gloo_net::http::Request;
use uuid::Uuid;

use crate::api::{ApiError, Fetch, empty, get, post, put, read};

pub async fn opening_status() -> Result<OpeningStatus, ApiError> {
    get("/api/v1/opening").await
}

/// Eski programdan aktarımın açılış önerisi; aktarım yapılmadıysa `None`.
pub async fn opening_proposal() -> Result<Option<OpeningProposal>, ApiError> {
    get("/api/v1/opening/proposal").await
}

pub async fn opening_stock_preview(
    input: &OpeningStockInput,
) -> Result<OpeningStockPreview, ApiError> {
    post("/api/v1/opening/stock/preview", input).await
}

pub async fn open_stock(input: &OpeningStockInput) -> Result<OpeningStatus, ApiError> {
    post("/api/v1/opening/stock", input).await
}

pub async fn open_items(input: &OpeningItemsInput) -> Result<OpeningStatus, ApiError> {
    post("/api/v1/opening/items", input).await
}

/// Yazılmış açık kalem.
pub async fn opening_item(id: Uuid) -> Result<OpeningItemDetail, ApiError> {
    get(&format!("/api/v1/opening/items/{id}")).await
}

/// Kalemi düzeltir (belge bilgisi, para birimi, tutar).
pub async fn edit_opening_item(
    id: Uuid,
    input: &OpeningItemEdit,
) -> Result<OpeningItemDetail, ApiError> {
    put(&format!("/api/v1/opening/items/{id}"), input).await
}

pub async fn delete_opening_item(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/opening/items/{id}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn open_money(input: &OpeningMoneyInput) -> Result<OpeningStatus, ApiError> {
    post("/api/v1/opening/money", input).await
}

/// Geçiş gününde ve öncesinde hareketi olan kasa/banka hesapları; `as_of`: `2026-11-27`.
pub async fn money_movements(as_of: &str) -> Result<Vec<OpeningMovementCount>, ApiError> {
    let request = Request::get("/api/v1/opening/money-movements").query([("as_of", as_of)]);
    read(request.fetch().await?).await
}

pub async fn set_series(input: &InvoiceSeriesInput) -> Result<OpeningStatus, ApiError> {
    put("/api/v1/opening/series", input).await
}

/// `from`, `to`: `2026-11-01`.
pub async fn vat_report(from: &str, to: &str) -> Result<VatReport, ApiError> {
    let request = Request::get("/api/v1/reports/vat").query([("from", from), ("to", to)]);
    read(request.fetch().await?).await
}

pub async fn set_period_lock(lock: &PeriodLock) -> Result<(), ApiError> {
    empty(
        Request::put("/api/v1/settings/period-lock")
            .json(lock)?
            .fetch()
            .await?,
    )
    .await
}

pub async fn void_form(input: &VoidFormInput) -> Result<(), ApiError> {
    empty(
        Request::post("/api/v1/void-forms")
            .json(input)?
            .fetch()
            .await?,
    )
    .await
}

pub async fn form_numbers() -> Result<FormNumberReport, ApiError> {
    get("/api/v1/reports/form-numbers").await
}

pub async fn set_form_start(input: &FormStartInput) -> Result<FormNumberReport, ApiError> {
    put("/api/v1/form-numbers/start", input).await
}

pub async fn invoice_layout() -> Result<InvoiceFormLayout, ApiError> {
    get("/api/v1/print-layouts/invoice-form").await
}

pub async fn save_invoice_layout(
    layout: &InvoiceFormLayout,
) -> Result<InvoiceFormLayout, ApiError> {
    put("/api/v1/print-layouts/invoice-form", layout).await
}

pub async fn reset_invoice_layout() -> Result<(), ApiError> {
    empty(
        Request::delete("/api/v1/print-layouts/invoice-form")
            .fetch()
            .await?,
    )
    .await
}
