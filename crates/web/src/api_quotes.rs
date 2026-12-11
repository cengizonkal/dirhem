//! Teklif ve proforma uçlarının istemcisi.

use dirhem_api_types::{
    ConvertQuote, CopyQuote, Quote, QuoteInput, QuoteSummary, RejectQuote, SalesInvoice,
};
use gloo_net::http::Request;
use time::Date;
use uuid::Uuid;

use crate::api::{ApiError, Fetch, empty, get, post, put, read};

/// Teklifler. Boş süzgeçler süzmez; `search` numarada ve müşteri adında aranır.
pub async fn quotes(
    search: String,
    status: String,
    kind: String,
) -> Result<Vec<QuoteSummary>, ApiError> {
    let mut params = vec![("q", search)];
    for (key, value) in [("status", status), ("kind", kind)] {
        if !value.is_empty() {
            params.push((key, value));
        }
    }
    read(Request::get("/api/v1/quotes").query(params).fetch().await?).await
}

pub async fn quote(id: Uuid) -> Result<Quote, ApiError> {
    get(&format!("/api/v1/quotes/{id}")).await
}

/// Taslağı kaydeder (ekler ya da günceller).
pub async fn save_quote(id: Uuid, input: &QuoteInput) -> Result<Quote, ApiError> {
    put(&format!("/api/v1/quotes/{id}"), input).await
}

pub async fn delete_quote(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/quotes/{id}"))
            .fetch()
            .await?,
    )
    .await
}

/// Gönderildi: numara verilir, içerik dondurulur.
pub async fn send_quote(id: Uuid) -> Result<Quote, ApiError> {
    post(&format!("/api/v1/quotes/{id}/send"), &()).await
}

pub async fn accept_quote(id: Uuid) -> Result<Quote, ApiError> {
    post(&format!("/api/v1/quotes/{id}/accept"), &()).await
}

pub async fn reject_quote(id: Uuid, reason: Option<String>) -> Result<Quote, ApiError> {
    post(
        &format!("/api/v1/quotes/{id}/reject"),
        &RejectQuote { reason },
    )
    .await
}

/// Tekliften `invoice_id` kimliğiyle taslak fatura açar.
pub async fn convert_quote(
    id: Uuid,
    invoice_id: Uuid,
    invoice_date: Option<Date>,
) -> Result<SalesInvoice, ApiError> {
    post(
        &format!("/api/v1/quotes/{id}/invoice"),
        &ConvertQuote {
            id: invoice_id,
            invoice_date,
        },
    )
    .await
}

/// Teklifin kopyasını `new_id` kimliğiyle taslak olarak açar. `revise`: yeni sürüm
/// ("Düzenle"); taslak gönderilince eski teklif kapanır.
pub async fn copy_quote(id: Uuid, new_id: Uuid, revise: bool) -> Result<Quote, ApiError> {
    post(
        &format!("/api/v1/quotes/{id}/copy"),
        &CopyQuote { id: new_id, revise },
    )
    .await
}

/// PDF'in adresi (bağlantı ve paylaşma için).
pub fn quote_pdf_url(id: Uuid) -> String {
    format!("/api/v1/quotes/{id}/pdf")
}
