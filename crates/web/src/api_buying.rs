//! Alış, ithalat, stok işlemleri, bekleyen satışlar ve belge ekleri için sunucu istekleri.

use dirhem_api_types::{
    Attachment, CancelPurchaseInvoice, ImportCostInput, ImportFile, ImportFileInput,
    ImportFileSummary, LastPurchasePrice, LegacyPurchase, MatchPendingSale, PendingSale,
    PurchaseInvoice, PurchaseInvoiceInput, PurchaseInvoiceSummary, ReceiveImport, StockCount,
    StockCountInput, StockCountSummary, StockIssue, StockIssueInput,
};
use gloo_net::http::Request;
use serde::Serialize;
use time::Date;
use uuid::Uuid;

use crate::api::{ApiError, Fetch, empty, get, post, put, read};

// ---------------------------------------------------------------------------
// Alış faturaları
// ---------------------------------------------------------------------------

/// Alış faturaları. Boş süzgeçler süzmez.
pub async fn purchase_invoices(
    search: String,
    status: String,
    import_file_id: Option<Uuid>,
) -> Result<Vec<PurchaseInvoiceSummary>, ApiError> {
    let file = import_file_id.map(|id| id.to_string()).unwrap_or_default();
    let mut query = vec![("q", search.as_str())];
    if !status.is_empty() {
        query.push(("status", status.as_str()));
    }
    if !file.is_empty() {
        query.push(("import_file_id", file.as_str()));
    }
    read(
        Request::get("/api/v1/purchase-invoices")
            .query(query)
            .fetch()
            .await?,
    )
    .await
}

/// Geçiş öncesi alışlar (salt okunur arşiv), yeniden eskiye.
pub async fn legacy_purchases(search: String) -> Result<Vec<LegacyPurchase>, ApiError> {
    read(
        Request::get("/api/v1/legacy-purchases")
            .query([("q", search.as_str())])
            .fetch()
            .await?,
    )
    .await
}

pub async fn purchase_invoice(id: Uuid) -> Result<PurchaseInvoice, ApiError> {
    get(&format!("/api/v1/purchase-invoices/{id}")).await
}

pub async fn save_purchase_invoice(
    id: Uuid,
    input: &PurchaseInvoiceInput,
) -> Result<PurchaseInvoice, ApiError> {
    put(&format!("/api/v1/purchase-invoices/{id}"), input).await
}

pub async fn delete_purchase_invoice(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/purchase-invoices/{id}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn post_purchase_invoice(id: Uuid) -> Result<PurchaseInvoice, ApiError> {
    post(&format!("/api/v1/purchase-invoices/{id}/post"), &Nothing {}).await
}

pub async fn cancel_purchase_invoice(
    id: Uuid,
    reason: String,
) -> Result<PurchaseInvoice, ApiError> {
    post(
        &format!("/api/v1/purchase-invoices/{id}/cancel"),
        &CancelPurchaseInvoice { reason },
    )
    .await
}

/// Ürünün son alış fiyatı: önce bu tedarikçiden, yoksa herhangi birinden. Hiç alınmadıysa `None`.
pub async fn last_purchase_price(
    product_id: Uuid,
    supplier_id: Option<Uuid>,
) -> Result<Option<LastPurchasePrice>, ApiError> {
    let product = product_id.to_string();
    let supplier = supplier_id.map(|id| id.to_string());
    let mut query = vec![("product_id", product.as_str())];
    if let Some(supplier) = &supplier {
        query.push(("supplier_id", supplier.as_str()));
    }
    read(
        Request::get("/api/v1/purchase-invoices/last-price")
            .query(query)
            .fetch()
            .await?,
    )
    .await
}

/// Gövdesi boş POST.
#[derive(Serialize)]
struct Nothing {}

// ---------------------------------------------------------------------------
// İthalat
// ---------------------------------------------------------------------------

pub async fn import_files(
    search: String,
    status: String,
) -> Result<Vec<ImportFileSummary>, ApiError> {
    let mut query = vec![("q", search.as_str())];
    if !status.is_empty() {
        query.push(("status", status.as_str()));
    }
    read(
        Request::get("/api/v1/import-files")
            .query(query)
            .fetch()
            .await?,
    )
    .await
}

pub async fn import_file(id: Uuid) -> Result<ImportFile, ApiError> {
    get(&format!("/api/v1/import-files/{id}")).await
}

pub async fn save_import_file(id: Uuid, input: &ImportFileInput) -> Result<ImportFile, ApiError> {
    put(&format!("/api/v1/import-files/{id}"), input).await
}

pub async fn save_import_cost(
    file: Uuid,
    cost: Uuid,
    input: &ImportCostInput,
) -> Result<ImportFile, ApiError> {
    put(&format!("/api/v1/import-files/{file}/costs/{cost}"), input).await
}

pub async fn delete_import_cost(file: Uuid, cost: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/import-files/{file}/costs/{cost}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn receive_import(id: Uuid, received_on: Date) -> Result<ImportFile, ApiError> {
    post(
        &format!("/api/v1/import-files/{id}/receive"),
        &ReceiveImport { received_on },
    )
    .await
}

pub async fn close_import(id: Uuid) -> Result<ImportFile, ApiError> {
    post(&format!("/api/v1/import-files/{id}/close"), &Nothing {}).await
}

// ---------------------------------------------------------------------------
// Sayım, hediye ve imha
// ---------------------------------------------------------------------------

pub async fn stock_counts() -> Result<Vec<StockCountSummary>, ApiError> {
    get("/api/v1/stock-counts").await
}

pub async fn stock_count(id: Uuid) -> Result<StockCount, ApiError> {
    get(&format!("/api/v1/stock-counts/{id}")).await
}

/// Sayımı eldeki partilerden başlatır; `product_ids` boşsa bütün partiler.
pub async fn start_stock_count(
    id: Uuid,
    counted_on: Date,
    product_ids: Vec<Uuid>,
) -> Result<StockCount, ApiError> {
    #[derive(Serialize)]
    struct Body {
        counted_on: Date,
        product_ids: Vec<Uuid>,
    }
    post(
        &format!("/api/v1/stock-counts/{id}/start"),
        &Body {
            counted_on,
            product_ids,
        },
    )
    .await
}

pub async fn save_stock_count(id: Uuid, input: &StockCountInput) -> Result<StockCount, ApiError> {
    put(&format!("/api/v1/stock-counts/{id}"), input).await
}

pub async fn delete_stock_count(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/stock-counts/{id}"))
            .fetch()
            .await?,
    )
    .await
}

pub async fn post_stock_count(id: Uuid) -> Result<StockCount, ApiError> {
    post(&format!("/api/v1/stock-counts/{id}/post"), &Nothing {}).await
}

pub async fn stock_issues() -> Result<Vec<StockIssue>, ApiError> {
    get("/api/v1/stock-issues").await
}

pub async fn save_stock_issue(id: Uuid, input: &StockIssueInput) -> Result<StockIssue, ApiError> {
    put(&format!("/api/v1/stock-issues/{id}"), input).await
}

pub async fn post_stock_issue(id: Uuid) -> Result<StockIssue, ApiError> {
    post(&format!("/api/v1/stock-issues/{id}/post"), &Nothing {}).await
}

pub async fn cancel_stock_issue(id: Uuid, reason: String) -> Result<StockIssue, ApiError> {
    #[derive(Serialize)]
    struct Body {
        reason: String,
    }
    post(
        &format!("/api/v1/stock-issues/{id}/cancel"),
        &Body { reason },
    )
    .await
}

// ---------------------------------------------------------------------------
// Stoğu bekleyen satışlar
// ---------------------------------------------------------------------------

pub async fn pending_sales() -> Result<Vec<PendingSale>, ApiError> {
    get("/api/v1/pending-sales").await
}

pub async fn match_pending_sale(
    line_id: Uuid,
    input: &MatchPendingSale,
) -> Result<Vec<PendingSale>, ApiError> {
    post(&format!("/api/v1/pending-sales/{line_id}/match"), input).await
}

// ---------------------------------------------------------------------------
// Belge ekleri
// ---------------------------------------------------------------------------

pub async fn attachments(entity_type: &str, entity_id: Uuid) -> Result<Vec<Attachment>, ApiError> {
    let id = entity_id.to_string();
    read(
        Request::get("/api/v1/attachments")
            .query([("entity_type", entity_type), ("entity_id", id.as_str())])
            .fetch()
            .await?,
    )
    .await
}

/// Dosyayı olduğu gibi (ham gövde) yükler; tür dosyanın kendi türüdür.
pub async fn upload_attachment(
    id: Uuid,
    entity_type: &str,
    entity_id: Uuid,
    file: web_sys::File,
) -> Result<Attachment, ApiError> {
    let entity = entity_id.to_string();
    let name = file.name();
    let content_type = file.type_();
    let request = Request::put(&format!("/api/v1/attachments/{id}"))
        .query([
            ("entity_type", entity_type),
            ("entity_id", entity.as_str()),
            ("file_name", name.as_str()),
        ])
        .header("Content-Type", &content_type)
        .body(file)?;
    read(request.fetch().await?).await
}

/// Ekin açılacağı adres.
pub fn attachment_url(id: Uuid) -> String {
    format!("/api/v1/attachments/{id}/file")
}
