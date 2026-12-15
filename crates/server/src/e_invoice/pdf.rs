//! e-Fatura baskısı: gönderilen metinden yapılır, karttan değil. Müşteri kartı sonra değişse de
//! baskı Maliye'deki faturayla aynı kalır.

use axum::extract::{Path, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Router};
use dirhem_api_types::{
    CurrentUser, DocumentStatus, EInvoiceEnvironment, Permission, SalesInvoice,
};
use dirhem_domain::invoice::Line;
use dirhem_domain::{Currency, VatRate, format};
use dirhem_print::e_invoice::Party;
use dirhem_print::{EInvoiceDoc, FormLine};
use rust_decimal::Decimal;
use rust_decimal::prelude::ToPrimitive;
use uuid::Uuid;

use super::{verify_url, wire};
use crate::error::ApiError;
use crate::{AppState, authz, sales};

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/e-invoice/trials/{code}/pdf", get(trial_pdf))
        .route("/api/v1/sales-invoices/{id}/ubl", get(ubl))
}

/// Kesilmiş e-Fatura'nın baskısı. Maliye'nin cevabı beklenirken verilmez: fatura reddedilirse
/// müşteride geçersiz belge kalır.
pub async fn invoice_pdf(state: &AppState, invoice: &SalesInvoice) -> Result<Response, ApiError> {
    if invoice.status != DocumentStatus::Posted {
        return Err(ApiError::Conflict(
            "Yalnızca kesinleşmiş fatura basılır.".to_owned(),
        ));
    }
    let row: Option<(Uuid, String, sqlx::types::Json<wire::Invoice>)> = sqlx::query_as(
        "SELECT code, status, payload FROM e_invoices
          WHERE invoice_id = $1 AND environment = 'production' AND status <> 'failed'",
    )
    .bind(invoice.id)
    .fetch_optional(&state.db)
    .await?;
    let (code, status, payload) =
        row.ok_or_else(|| ApiError::internal("kesilmiş e-Fatura'nın kaydı yok"))?;
    match status.as_str() {
        "accepted" => {}
        "refused" => {
            return Err(ApiError::Conflict(
                "Maliye bu faturayı reddetti; baskısı verilmez. Faturayı iptal edin ve yeniden kesin."
                    .to_owned(),
            ));
        }
        _ => {
            return Err(ApiError::Conflict(
                "Maliye henüz cevap vermedi. Fatura onaylanınca baskısını alabilirsiniz."
                    .to_owned(),
            ));
        }
    }
    let number = payload.fatura_no.clone();
    let doc = document(
        state,
        EInvoiceEnvironment::Production,
        code,
        &payload,
        invoice,
    )
    .await?;
    render(doc, &number).await
}

/// Test ortamına gönderilen denemenin baskısı; Daire'ye onay için verilir.
async fn trial_pdf(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(code): Path<Uuid>,
) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let row: Option<(Uuid, sqlx::types::Json<wire::Invoice>)> = sqlx::query_as(
        "SELECT invoice_id, payload FROM e_invoices
          WHERE code = $1 AND environment = 'test' AND status = 'accepted'",
    )
    .bind(code)
    .fetch_optional(&state.db)
    .await?;
    let (invoice_id, payload) = row.ok_or(ApiError::NotFound)?;
    let invoice = sales::load(&mut *state.db.acquire().await?, invoice_id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    let number = payload.fatura_no.clone();
    let doc = document(&state, EInvoiceEnvironment::Test, code, &payload, &invoice).await?;
    render(doc, &number).await
}

async fn document(
    state: &AppState,
    environment: EInvoiceEnvironment,
    code: Uuid,
    payload: &wire::Invoice,
    invoice: &SalesInvoice,
) -> Result<EInvoiceDoc, ApiError> {
    let emblem: Vec<u8> = sqlx::query_scalar("SELECT svg FROM e_invoice_emblem")
        .fetch_optional(&state.db)
        .await?
        .ok_or_else(|| {
            ApiError::guided(
                "Baskıdaki Maliye amblemi henüz indirilmedi. e-Fatura ayarlarında \"Bağlantıyı dene\" düğmesine basın.",
                [super::settings_action()],
            )
        })?;
    let currency: Currency = payload
        .para_birimi
        .parse()
        .map_err(|_| ApiError::internal("e-Fatura: para birimi"))?;
    let foreign = currency != Currency::Try;
    let trial = environment == EInvoiceEnvironment::Test;
    let lines = payload
        .mal_hizmetler
        .iter()
        .map(form_line)
        .collect::<Option<Vec<_>>>()
        .ok_or_else(|| ApiError::internal("e-Fatura: kalem okunamadı"))?;
    let gross_try = currency_total(payload.odenecek_toplam, payload.kur);
    Ok(EInvoiceDoc {
        emblem,
        logo: crate::logo::load(&state.db).await?,
        seller: party(&payload.tedarikci, &payload.sube_kod),
        customer: party(&payload.musteri, ""),
        number: payload.fatura_no.clone(),
        invoice_no: if trial {
            String::new()
        } else {
            invoice.invoice_no.clone().unwrap_or_default()
        },
        code: code.to_string(),
        verify_url: verify_url(environment, code),
        issued_at: issued_at(&payload.fatura_tarihi),
        due_date: format::date(invoice.due_date),
        currency,
        rate: if foreign {
            format!("1 {currency} = {} TL", format::decimal(payload.kur, 4))
        } else {
            String::new()
        },
        gross_try: if foreign {
            format!(
                "{} TL",
                format::decimal(invoice.gross_try.filter(|_| !trial).unwrap_or(gross_try), 2)
            )
        } else {
            String::new()
        },
        notes: payload.aciklama.clone().unwrap_or_default(),
        lines,
        trial,
    })
}

fn currency_total(amount: Decimal, rate: Decimal) -> Decimal {
    (amount * rate).round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
}

fn form_line(item: &wire::Item) -> Option<FormLine> {
    Some(FormLine {
        code: item.satici_urun_kodu.clone().unwrap_or_default(),
        description: item.adi.clone(),
        line: Line {
            quantity: item.birim_miktari.to_u32()?,
            unit_price: item.fiyat,
            discount_percent: item
                .iskonto_ve_ek_ucretler
                .first()
                .and_then(|discount| discount.oran)
                .unwrap_or_default(),
            vat_rate: VatRate::from_percent(item.vergiler.first()?.vergi_orani).ok()?,
        },
    })
}

fn party(party: &wire::Party, branch: &str) -> Party {
    let join = |parts: &[&Option<String>]| {
        parts
            .iter()
            .filter_map(|part| part.as_deref())
            .collect::<Vec<_>>()
            .join(", ")
    };
    Party {
        name: party.unvan.clone().unwrap_or_default(),
        address: join(&[&party.adres_satir1, &party.adres_satir2, &party.sehir]),
        vkn: party.vkn.clone().unwrap_or_default(),
        document: match (&party.belge_tipi, &party.belge_no) {
            (Some(kind), Some(no)) => format!("{}: {no}", document_label(kind)),
            _ => String::new(),
        },
        branch: branch.to_owned(),
        phone: party.telefon.clone().unwrap_or_default(),
        email: party.email.clone().unwrap_or_default(),
    }
}

/// Maliye'nin belge tipi kodunun okunur adı; bilinmeyen kod olduğu gibi yazılır.
fn document_label(kind: &str) -> String {
    match kind {
        "VERGI_SICILNO" => "Vergi sicil no".to_owned(),
        "KIMLIKNO" => "Kimlik no".to_owned(),
        "YABANCI_KIMLIKNO" => "Yabancı kimlik no".to_owned(),
        "PASAPORTNO" => "Pasaport no".to_owned(),
        "RESMIKURUM" => "Resmî kurum no".to_owned(),
        other => other.replace('_', " "),
    }
}

/// `2026-12-15T14:30:00+02:00` → `15.12.2026 14:30`.
fn issued_at(text: &str) -> String {
    let (Some(year), Some(month), Some(day), Some(time)) = (
        text.get(0..4),
        text.get(5..7),
        text.get(8..10),
        text.get(11..16),
    ) else {
        return text.to_owned();
    };
    format!("{day}.{month}.{year} {time}")
}

async fn render(doc: EInvoiceDoc, number: &str) -> Result<Response, ApiError> {
    let rendered = tokio::task::spawn_blocking(move || doc.render())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{number}.pdf\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        rendered.pdf,
    )
        .into_response())
}

/// Faturanın resmî dosyası (UBL, XML).
async fn ubl(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Response, ApiError> {
    let row: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT number, ubl FROM e_invoices
          WHERE invoice_id = $1 AND environment = 'production' AND status <> 'failed'",
    )
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    let (number, ubl) = row.ok_or(ApiError::NotFound)?;
    let ubl = ubl.ok_or_else(|| {
        ApiError::Conflict(
            "Resmî dosya henüz inmedi. Program birkaç dakika içinde indirir.".to_owned(),
        )
    })?;
    Ok((
        [
            (
                header::CONTENT_TYPE,
                "application/xml; charset=utf-8".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{number}.xml\""),
            ),
        ],
        ubl,
    )
        .into_response())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_issue_time_is_written_as_it_was_sent() {
        assert_eq!(issued_at("2026-12-15T14:30:00+02:00"), "15.12.2026 14:30");
        assert_eq!(issued_at("x"), "x");
    }
}
