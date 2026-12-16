//! Gelen e-Faturalar (docs/e-fatura-plani.md Aşama 5).
//!
//! Saatlik iş ve "Şimdi denetle" Maliye'deki listeyi okur, yeni faturanın ayrıntısını ve resmî
//! dosyasını (UBL) saklar. Program hiçbir faturayı kendisi kaydetmez: kullanıcı alış, masraf ya
//! da "kaydetme" seçer. Tutarlar faturadan alınır, yeniden hesaplanmaz; programdaki kayıtların
//! toplamı faturanın toplamına kuruşu kuruşuna eşittir.

use std::collections::{HashMap, HashSet};

use axum::extract::{Path, Query, State};
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, DismissIncoming, EInvoiceEnvironment, ExpenseInput, FieldError, IncomingAlert,
    IncomingDocument, IncomingDocumentKind, IncomingInvoice, IncomingLine, IncomingList,
    IncomingProduct, IncomingSeller, IncomingStatus, IncomingSummary, IncomingSupplier,
    LinkIncoming, PurchaseInvoiceInput, PurchaseLineInput, RecordIncoming, RecordIncomingLine,
};
use dirhem_domain::e_invoice::is_vkn;
use dirhem_domain::{Currency, Money, distribution, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use serde_json::Value;
use sqlx::PgConnection;
use sqlx::types::Json as Jsonb;
use time::format_description::well_known::Rfc3339;
use time::{Date, Duration, OffsetDateTime};
use uuid::Uuid;

use super::client::{Failure, Session};
use super::{account, verify_url, wire};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, expenses, input, purchases};

const ENTITY: &str = "incoming_e_invoice";
/// Listenin okunduğu süre. Fatura izleyen ayın 20'sine kadar iptal edilebilir (en çok 51 gün):
/// bu süre içindeki her fatura her denetimde yeniden görülür, iptali kaçmaz.
const WINDOW_DAYS: i64 = 55;
/// Bir denetimde okunan en çok sayfa (50 fatura).
const MAX_PAGES: u32 = 40;
/// Bir denetimde yeniden istenen en çok resmî dosya.
const UBL_BATCH: i64 = 20;

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/incoming-e-invoices", get(list))
        .route("/api/v1/incoming-e-invoices/refresh", post(refresh_now))
        .route("/api/v1/incoming-e-invoices/{code}", get(one))
        .route("/api/v1/incoming-e-invoices/{code}/ubl", get(ubl))
        .route("/api/v1/incoming-e-invoices/{code}/record", post(record))
        .route("/api/v1/incoming-e-invoices/{code}/link", post(link))
        .route("/api/v1/incoming-e-invoices/{code}/dismiss", post(dismiss))
        .route("/api/v1/incoming-e-invoices/{code}/restore", post(restore))
}

fn missing() -> ApiError {
    crate::error::missing::incoming_e_invoice()
}

// ---------------------------------------------------------------------------
// İndirme
// ---------------------------------------------------------------------------

/// Maliye'deki listeyi okur ve sonucu hesaba yazar. Hesap yoksa bir şey yapmaz (`false`).
pub async fn refresh(state: &AppState) -> Result<bool, ApiError> {
    let environment = EInvoiceEnvironment::Production;
    let Some(account) = account::load(&mut *state.db.acquire().await?, environment).await? else {
        return Ok(false);
    };
    let Some(vkn) = account.vkn.clone() else {
        return Ok(false);
    };
    let session = account::session(state, environment, &account)?;
    let result = download(state, &session, &vkn).await;
    let error = match &result {
        Ok(()) => None,
        Err(Trouble::Ministry(failure)) => Some(failure.sentence()),
        Err(Trouble::Server(_)) => Some("Gelen faturalar kaydedilemedi.".to_owned()),
    };
    sqlx::query(
        "UPDATE e_invoice_accounts
            SET incoming_checked_at = CASE WHEN $2::text IS NULL THEN now()
                                           ELSE incoming_checked_at END,
                incoming_error = $2
          WHERE environment = $1",
    )
    .bind(environment.as_str())
    .bind(error)
    .execute(&state.db)
    .await?;
    match result {
        Ok(()) => Ok(true),
        Err(Trouble::Ministry(failure)) => Err(account::trouble(&failure)),
        Err(Trouble::Server(error)) => Err(error),
    }
}

enum Trouble {
    Ministry(Failure),
    Server(ApiError),
}

impl From<Failure> for Trouble {
    fn from(failure: Failure) -> Self {
        Self::Ministry(failure)
    }
}

impl From<sqlx::Error> for Trouble {
    fn from(error: sqlx::Error) -> Self {
        Self::Server(error.into())
    }
}

async fn download(state: &AppState, session: &Session, vkn: &str) -> Result<(), Trouble> {
    let since = OffsetDateTime::now_utc() - Duration::days(WINDOW_DAYS);
    // Bir faturanın ayrıntısı okunamazsa ötekiler yine alınır; hata en sonda bildirilir.
    let mut unread = None;
    'pages: for page in 0..MAX_PAGES {
        let list = session.incoming(vkn, page).await?;
        for row in &list.data {
            let created = row
                .olusturma_tarihi
                .as_deref()
                .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok());
            if created.is_some_and(|created| created < since) {
                break 'pages;
            }
            match one_row(state, row).await {
                Ok(()) => {}
                Err(Trouble::Ministry(
                    failure @ (Failure::Refused(_) | Failure::Unreadable(_)),
                )) => {
                    tracing::warn!("gelen e-Fatura {}: {}", row.fatura_no, failure.detail());
                    unread = Some(failure);
                }
                Err(other) => return Err(other),
            }
        }
        if page + 1 >= list.toplam_sayfa {
            break;
        }
    }
    missing_files(state).await?;
    unread.map_or(Ok(()), |failure| Err(failure.into()))
}

/// Listenin bir satırı: yeni fatura saklanır, bilinenin iptali yazılır.
async fn one_row(state: &AppState, row: &wire::ListRow) -> Result<(), Trouble> {
    let cancelled = row.iptal_edildigi_tarih.is_some();
    let known: Option<bool> = sqlx::query_scalar(
        "SELECT cancelled_at IS NOT NULL FROM incoming_e_invoices WHERE code = $1",
    )
    .bind(row.dogrulama_kodu)
    .fetch_optional(&state.db)
    .await?;
    match known {
        Some(was_cancelled) => {
            if cancelled && !was_cancelled {
                sqlx::query("UPDATE incoming_e_invoices SET cancelled_at = now() WHERE code = $1")
                    .bind(row.dogrulama_kodu)
                    .execute(&state.db)
                    .await?;
            }
            Ok(())
        }
        // Görülmeden iptal edilmiş fatura kimseyi ilgilendirmez.
        None if cancelled => Ok(()),
        None if before_dirhem(state, row).await? => Ok(()),
        None => store(state, row).await,
    }
}

/// Dirhem'e geçişten önceki fatura eski programın kaydındadır; ayrıntısı hiç istenmez (yoksa her
/// denetimde yeniden istenirdi). Tarihi listede yoksa `store` ayrıntıdaki tarihe bakar.
async fn before_dirhem(state: &AppState, row: &wire::ListRow) -> Result<bool, Trouble> {
    let Some(moment) = row
        .fatura_tarihi
        .as_deref()
        .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok())
    else {
        return Ok(false);
    };
    let before: Option<bool> = sqlx::query_scalar(
        "SELECT ($1::timestamptz AT TIME ZONE coalesce(
                    (SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date
                < (SELECT min(entry_date) FROM journal_entries WHERE reverses_id IS NULL)",
    )
    .bind(moment)
    .fetch_one(&state.db)
    .await?;
    Ok(before.unwrap_or(false))
}

async fn store(state: &AppState, row: &wire::ListRow) -> Result<(), Trouble> {
    let code = row.dogrulama_kodu;
    let environment = EInvoiceEnvironment::Production;
    let text = state
        .e_invoice
        .client
        .open(environment, &format!("/open/faturalar/{code}"))
        .await?;
    let raw: Value = serde_json::from_str(&text).map_err(unreadable)?;
    let detail: wire::InvoiceDetail = serde_json::from_value(raw.clone()).map_err(unreadable)?;
    let seller = detail.tedarikci.clone().unwrap_or_default();
    let title = seller
        .unvan
        .or_else(|| row.tedarikci_unvan.clone())
        .unwrap_or_else(|| "Adı yazılmamış tedarikçi".to_owned());
    let moment = detail
        .fatura_tarihi
        .as_deref()
        .or(row.fatura_tarihi.as_deref())
        .or(row.olusturma_tarihi.as_deref())
        .and_then(|text| OffsetDateTime::parse(text, &Rfc3339).ok())
        .ok_or_else(|| Failure::Unreadable("fatura tarihi yok".to_owned()))?;
    let gross = detail.vergi_dahil_toplam;
    // Dirhem'e geçişten önceki faturalar eski programın kaydındadır.
    sqlx::query(
        "WITH local AS (
             SELECT ($6::timestamptz AT TIME ZONE coalesce(
                        (SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date AS day)
         INSERT INTO incoming_e_invoices (code, number, seller_vkn, seller_title, currency,
                                          invoice_date, net_amount, vat_amount, gross_amount,
                                          detail)
         SELECT $1, $2, $3, $4, $5, day, $7, $8, $9, $10 FROM local
          WHERE day >= coalesce((SELECT min(entry_date) FROM journal_entries
                                  WHERE reverses_id IS NULL), day)
         ON CONFLICT (code) DO NOTHING",
    )
    .bind(code)
    .bind(&detail.fatura_no)
    .bind(
        seller
            .vkn
            .as_deref()
            .map(str::trim)
            .filter(|vkn| is_vkn(vkn)),
    )
    .bind(title.trim())
    .bind(&detail.para_birimi)
    .bind(moment)
    .bind(gross - detail.kdv_toplami)
    .bind(detail.kdv_toplami)
    .bind(gross)
    .bind(Jsonb(&raw))
    .execute(&state.db)
    .await?;
    Ok(())
}

fn unreadable(error: serde_json::Error) -> Failure {
    Failure::Unreadable(error.to_string())
}

/// Resmî dosyalar ayrıca istenir: biri alınamazsa fatura yine görünür, dosya sonra istenir.
async fn missing_files(state: &AppState) -> Result<(), Trouble> {
    let codes: Vec<Uuid> = sqlx::query_scalar(
        "SELECT code FROM incoming_e_invoices WHERE ubl IS NULL ORDER BY first_seen_at LIMIT $1",
    )
    .bind(UBL_BATCH)
    .fetch_all(&state.db)
    .await?;
    for code in codes {
        let file = state
            .e_invoice
            .client
            .open(
                EInvoiceEnvironment::Production,
                &format!("/open/faturalar/{code}/ubl"),
            )
            .await;
        match file {
            Ok(file) => {
                sqlx::query("UPDATE incoming_e_invoices SET ubl = $2 WHERE code = $1")
                    .bind(code)
                    .bind(file)
                    .execute(&state.db)
                    .await?;
            }
            Err(failure @ Failure::Unreachable(_)) => return Err(failure.into()),
            Err(failure) => tracing::warn!("gelen e-Fatura dosyası {code}: {}", failure.detail()),
        }
    }
    Ok(())
}

async fn refresh_now(State(state): State<AppState>) -> Result<Json<IncomingList>, ApiError> {
    if !refresh(&state).await? {
        return Err(ApiError::guided(
            "e-Fatura hesabı yazılmadı. Önce e-Fatura ayarlarında hesabı yazın ve bağlantıyı deneyin.",
            [super::settings_action()],
        ));
    }
    read_list(&state, "").await.map(Json)
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct Row {
    code: Uuid,
    number: String,
    seller_vkn: Option<String>,
    seller_title: String,
    invoice_date: Date,
    currency: String,
    net_amount: Decimal,
    vat_amount: Decimal,
    gross_amount: Decimal,
    cancelled: bool,
    dismissed: bool,
    dismiss_reason: Option<String>,
    has_ubl: bool,
}

macro_rules! rows {
    ($rest:literal) => {
        concat!(
            "SELECT i.code, i.number, i.seller_vkn, i.seller_title, i.invoice_date, i.currency,
                    i.net_amount, i.vat_amount, i.gross_amount,
                    i.cancelled_at IS NOT NULL AS cancelled,
                    i.dismissed_at IS NOT NULL AS dismissed, i.dismiss_reason,
                    i.ubl IS NOT NULL AS has_ubl
               FROM incoming_e_invoices i ",
            $rest
        )
    };
}

/// Faturaların programdaki kesinleşmiş kayıtları. İptal edilen kayıt sayılmaz: alış iptal
/// edilince fatura yeniden "kayıt bekliyor" olur.
async fn documents(
    connection: &mut PgConnection,
    codes: &[Uuid],
) -> Result<HashMap<Uuid, Vec<IncomingDocument>>, ApiError> {
    let rows: Vec<DocumentRow> = sqlx::query_as(
        "SELECT i.code, 'purchase' AS kind, p.id, p.supplier_invoice_no AS label,
                p.invoice_date AS date, p.gross_amount, p.currency
           FROM incoming_e_invoices i
           JOIN purchase_invoices p ON p.id = i.purchase_id AND p.status = 'posted'
          WHERE i.code = ANY($1)
          UNION ALL
         SELECT x.code, 'expense', e.id, e.description, e.expense_date, e.gross_amount, e.currency
           FROM incoming_e_invoice_expenses x
           JOIN expenses e ON e.id = x.expense_id AND e.status = 'posted'
          WHERE x.code = ANY($1)
          ORDER BY kind DESC, label",
    )
    .bind(codes)
    .fetch_all(connection)
    .await?;
    let mut found: HashMap<Uuid, Vec<IncomingDocument>> = HashMap::new();
    for row in rows {
        found.entry(row.code).or_default().push(row.into());
    }
    Ok(found)
}

#[derive(sqlx::FromRow)]
struct DocumentRow {
    code: Uuid,
    kind: String,
    id: Uuid,
    label: String,
    date: Date,
    gross_amount: Decimal,
    currency: String,
}

impl From<DocumentRow> for IncomingDocument {
    fn from(row: DocumentRow) -> Self {
        let purchase = row.kind == "purchase";
        Self {
            kind: if purchase {
                IncomingDocumentKind::Purchase
            } else {
                IncomingDocumentKind::Expense
            },
            id: row.id,
            label: if purchase {
                format!("Alış {}", row.label)
            } else {
                format!("Masraf: {}", row.label)
            },
            date: row.date,
            gross_amount: row.gross_amount,
            currency: row.currency,
        }
    }
}

fn summary(row: &Row, documents: Vec<IncomingDocument>) -> IncomingSummary {
    let status = if !documents.is_empty() {
        IncomingStatus::Recorded
    } else if row.cancelled {
        IncomingStatus::Cancelled
    } else if row.dismissed {
        IncomingStatus::Dismissed
    } else {
        IncomingStatus::Waiting
    };
    IncomingSummary {
        code: row.code,
        number: row.number.clone(),
        seller_title: row.seller_title.clone(),
        invoice_date: row.invoice_date,
        currency: row.currency.clone(),
        gross_amount: row.gross_amount,
        status,
        cancelled: row.cancelled,
        documents,
        dismiss_reason: row.dismiss_reason.clone(),
    }
}

async fn read_list(state: &AppState, needle: &str) -> Result<IncomingList, ApiError> {
    let mut connection = state.db.acquire().await?;
    let account: Option<(bool, Option<String>, Option<String>)> = sqlx::query_as(concat!(
        "SELECT vkn IS NOT NULL, ",
        local_time!("incoming_checked_at"),
        ", incoming_error FROM e_invoice_accounts WHERE environment = 'production'"
    ))
    .fetch_optional(&mut *connection)
    .await?;
    let rows: Vec<Row> = sqlx::query_as(rows!(
        "WHERE search_fold(i.number || ' ' || i.seller_title) LIKE '%' || search_fold($1) || '%'
         ORDER BY i.invoice_date DESC, i.first_seen_at DESC
         LIMIT 500"
    ))
    .bind(input::like_needle(needle))
    .fetch_all(&mut *connection)
    .await?;
    let codes: Vec<Uuid> = rows.iter().map(|row| row.code).collect();
    let mut known = documents(&mut connection, &codes).await?;
    let mut invoices: Vec<IncomingSummary> = rows
        .iter()
        .map(|row| summary(row, known.remove(&row.code).unwrap_or_default()))
        .collect();
    // Önce iş bekleyenler; sıra içinde tarih sırası korunur.
    invoices.sort_by_key(|invoice| match invoice.status {
        IncomingStatus::Recorded if invoice.cancelled => 0,
        IncomingStatus::Waiting => 1,
        _ => 2,
    });
    let (ready, checked_at, error) = account.unwrap_or((false, None, None));
    Ok(IncomingList {
        ready,
        checked_at,
        error,
        invoices,
    })
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<IncomingList>, ApiError> {
    read_list(&state, &query.q).await.map(Json)
}

/// Faturanın okunmuş hali: satırların tutarları denetlenmiş.
struct Reading {
    currency: Currency,
    lines: Vec<Amounts>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Amounts {
    net: Decimal,
    vat_percent: Decimal,
    vat: Decimal,
}

/// Satırların tutarları. Program tutarları kendisi hesaplamaz, faturanın yazdığını toplar;
/// toplam faturanın toplamına eşit değilse kaydetmez ve nedenini söyler.
fn amounts_of(
    detail: &wire::InvoiceDetail,
    vat_code: Option<&str>,
) -> Result<Vec<Amounts>, String> {
    let mut lines = Vec::with_capacity(detail.mal_hizmetler.len());
    for item in &detail.mal_hizmetler {
        let list = item.mal_hizmet_tutari.unwrap_or_else(|| {
            (item.birim_miktari * item.birim_fiyat)
                .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
        });
        let net = item
            .iskonto_ve_ek_ucretler
            .iter()
            .fold(list, |sum, row| match row.indirim_mi {
                true => sum - row.tutar,
                false => sum + row.tutar,
            });
        if net < Decimal::ZERO {
            return Err(format!("\"{}\" satırının tutarı eksi.", item.adi));
        }
        let taxes: Vec<&wire::Tax> = item
            .vergiler
            .iter()
            .filter(|tax| !tax.vergi_tutari.is_zero() || !tax.vergi_orani.is_zero())
            .collect();
        let (vat_percent, vat) = match taxes.as_slice() {
            [] => (Decimal::ZERO, Decimal::ZERO),
            [tax] if vat_code.is_none_or(|code| code == tax.vergi_kodu) => {
                (tax.vergi_orani, tax.vergi_tutari)
            }
            _ => {
                return Err(format!("\"{}\" satırında KDV dışında vergi var.", item.adi));
            }
        };
        lines.push(Amounts {
            net,
            vat_percent,
            vat,
        });
    }
    let total: Decimal = lines.iter().map(|line| line.net + line.vat).sum();
    if lines.is_empty() || total != detail.vergi_dahil_toplam {
        return Err("Satırların toplamı faturanın toplamına eşit değil.".to_owned());
    }
    Ok(lines)
}

fn reading(detail: &wire::InvoiceDetail, vat_code: Option<&str>) -> Result<Reading, String> {
    let advice = "Faturayı elle girin. Sonra burada \"Kaydetme\"yi seçin.";
    let currency = dirhem_api_types::known_currency(&detail.para_birimi)
        .ok_or_else(|| format!("Dirhem {} ile kayıt tutmuyor. {advice}", detail.para_birimi))?;
    let lines = amounts_of(detail, vat_code).map_err(|reason| format!("{reason} {advice}"))?;
    Ok(Reading { currency, lines })
}

/// Tedarikçinin satırını tanıtan metin: ürün kodu, yoksa satırın adı.
fn item_key(item: &wire::DetailItem) -> String {
    match item.satici_urun_kodu.as_deref().map(code_key) {
        Some(code) if !code.is_empty() => format!("kod:{code}"),
        _ => {
            let words: Vec<&str> = item.adi.split_whitespace().collect();
            format!("ad:{}", words.join(" ").to_lowercase())
        }
    }
}

async fn load_detail(
    connection: &mut PgConnection,
    code: Uuid,
) -> Result<(wire::InvoiceDetail, Option<String>), ApiError> {
    let detail: Jsonb<wire::InvoiceDetail> =
        sqlx::query_scalar("SELECT detail FROM incoming_e_invoices WHERE code = $1")
            .bind(code)
            .fetch_optional(&mut *connection)
            .await?
            .ok_or_else(missing)?;
    let vat_code: Option<Option<String>> = sqlx::query_scalar(
        "SELECT tax_code FROM e_invoice_accounts WHERE environment = 'production'",
    )
    .fetch_optional(connection)
    .await?;
    Ok((detail.0, vat_code.flatten()))
}

type Remembered = HashMap<String, (Option<IncomingProduct>, Option<Uuid>, Option<i32>)>;

/// Bu tedarikçinin satırları için önceden seçilenler. Pasif ürün ve kategori önerilmez.
async fn remembered(
    connection: &mut PgConnection,
    supplier_id: Uuid,
) -> Result<Remembered, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        String,
        Option<Uuid>,
        Option<String>,
        Option<bool>,
        Option<Uuid>,
        Option<i32>,
    )> = sqlx::query_as(
        "SELECT s.item, p.id, p.name || ' · ' || p.code, p.expiry_tracked, c.id, s.units
           FROM supplier_items s
           LEFT JOIN products p ON p.id = s.product_id AND p.is_active
           LEFT JOIN expense_categories c ON c.id = s.expense_category_id AND c.is_active
          WHERE s.supplier_id = $1",
    )
    .bind(supplier_id)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(item, id, label, expiry_tracked, category, units)| {
            let product = id.map(|id| IncomingProduct {
                id,
                label: label.unwrap_or_default(),
                expiry_tracked: expiry_tracked.unwrap_or_default(),
                same_code: false,
            });
            (item, (product, category, units))
        })
        .collect())
}

/// Karşılaştırılan kod: boşluk ve büyük-küçük harf farkı sayılmaz.
fn code_key(code: &str) -> String {
    code.split_whitespace().collect::<String>().to_lowercase()
}

/// Tedarikçinin koduyla aynı kodu taşıyan etkin mallar. Aynı koda iki ürün uyarsa hiçbiri
/// önerilmez: hangisi olduğunu kullanıcı bilir.
async fn same_codes(
    connection: &mut PgConnection,
    detail: &wire::InvoiceDetail,
) -> Result<HashMap<String, IncomingProduct>, ApiError> {
    let wanted: HashSet<String> = detail
        .mal_hizmetler
        .iter()
        .filter_map(|item| item.satici_urun_kodu.as_deref().map(code_key))
        .filter(|code| !code.is_empty())
        .collect();
    if wanted.is_empty() {
        return Ok(HashMap::new());
    }
    let rows: Vec<(Uuid, String, String, bool)> = sqlx::query_as(
        "SELECT id, name, code, expiry_tracked FROM products WHERE is_active AND kind = 'goods'",
    )
    .fetch_all(connection)
    .await?;
    let mut found: HashMap<String, Option<IncomingProduct>> = HashMap::new();
    for (id, name, code, expiry_tracked) in rows {
        let key = code_key(&code);
        if !wanted.contains(&key) {
            continue;
        }
        let product = IncomingProduct {
            id,
            label: format!("{name} · {code}"),
            expiry_tracked,
            same_code: true,
        };
        found
            .entry(key)
            .and_modify(|double| *double = None)
            .or_insert(Some(product));
    }
    Ok(found
        .into_iter()
        .filter_map(|(code, product)| Some((code, product?)))
        .collect())
}

/// Bu fatura zaten elle girilmiş olabilir: aynı numara ya da aynı gün ve aynı toplam.
async fn possible(
    connection: &mut PgConnection,
    row: &Row,
    supplier_id: Uuid,
) -> Result<Vec<IncomingDocument>, ApiError> {
    let rows: Vec<DocumentRow> = sqlx::query_as(
        "SELECT $6::uuid AS code, 'purchase' AS kind, p.id, p.supplier_invoice_no AS label,
                p.invoice_date AS date, p.gross_amount, p.currency
           FROM purchase_invoices p
          WHERE p.status = 'posted' AND p.supplier_id = $1
            AND (p.supplier_invoice_no = $2
                 OR (p.invoice_date = $3 AND p.gross_amount = $4 AND p.currency = $5))
            AND NOT EXISTS (SELECT 1 FROM incoming_e_invoices x WHERE x.purchase_id = p.id)
          UNION ALL
         SELECT $6, 'expense', e.id, e.description, e.expense_date, e.gross_amount, e.currency
           FROM expenses e
          WHERE e.status = 'posted' AND coalesce(e.payee_id, $1) = $1
            AND (e.document_no = $2
                 OR (e.expense_date = $3 AND e.gross_amount = $4 AND e.currency = $5))
            AND NOT EXISTS (SELECT 1 FROM incoming_e_invoice_expenses x WHERE x.expense_id = e.id)
          ORDER BY kind DESC, label",
    )
    .bind(supplier_id)
    .bind(&row.number)
    .bind(row.invoice_date)
    .bind(row.gross_amount)
    .bind(&row.currency)
    .bind(row.code)
    .fetch_all(connection)
    .await?;
    Ok(rows.into_iter().map(Into::into).collect())
}

async fn load(
    connection: &mut PgConnection,
    code: Uuid,
    supplier_id: Option<Uuid>,
) -> Result<IncomingInvoice, ApiError> {
    let row: Row = sqlx::query_as(rows!("WHERE i.code = $1"))
        .bind(code)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or_else(missing)?;
    let (detail, vat_code) = load_detail(connection, code).await?;
    let found: Option<(Uuid, String)> = sqlx::query_as(
        "SELECT id, name FROM parties
          WHERE is_supplier AND is_active
            AND CASE WHEN $1::uuid IS NULL
                     THEN regexp_replace(coalesce(tax_no, ''), '[^0-9]', '', 'g') = $2
                     ELSE id = $1 END
          ORDER BY created_at LIMIT 1",
    )
    .bind(supplier_id)
    .bind(&row.seller_vkn)
    .fetch_optional(&mut *connection)
    .await?;
    let (memory, doubles) = match &found {
        Some((id, _)) => (
            remembered(connection, *id).await?,
            possible(connection, &row, *id).await?,
        ),
        None => (Remembered::new(), Vec::new()),
    };
    let same_codes = same_codes(connection, &detail).await?;
    let (amounts, problem) = match reading(&detail, vat_code.as_deref()) {
        Ok(reading) => (reading.lines, None),
        Err(problem) => (Vec::new(), Some(problem)),
    };
    let lines = detail
        .mal_hizmetler
        .iter()
        .enumerate()
        .map(|(index, item)| {
            let (product, category_id, units) =
                memory.get(&item_key(item)).cloned().unwrap_or_default();
            // Hatırlanan bir eş varsa (ürün ya da masraf) o geçerlidir.
            let product = product.or_else(|| {
                let code = item.satici_urun_kodu.as_deref().map(code_key)?;
                same_codes
                    .get(&code)
                    .filter(|_| category_id.is_none())
                    .cloned()
            });
            let pieces = item.birim_miktari * Decimal::from(units.unwrap_or(1));
            let amounts = amounts.get(index).copied();
            IncomingLine {
                name: item.adi.clone(),
                seller_code: input::optional(item.satici_urun_kodu.clone()),
                quantity: item.birim_miktari.normalize(),
                unit: input::optional(item.birim_tur.clone()),
                unit_price: item.birim_fiyat.normalize(),
                net_amount: amounts.map(|a| a.net).unwrap_or_default(),
                vat_percent: amounts
                    .map(|a| a.vat_percent.normalize())
                    .unwrap_or_default(),
                vat_amount: amounts.map(|a| a.vat).unwrap_or_default(),
                product,
                category_id,
                pieces: pieces
                    .fract()
                    .is_zero()
                    .then(|| u32::try_from(pieces).ok())
                    .flatten(),
            }
        })
        .collect();
    let mut known = documents(connection, &[code]).await?;
    let seller = detail.tedarikci.clone().unwrap_or_default();
    let address = [seller.adres_satir1, seller.adres_satir2, seller.sehir]
        .into_iter()
        .flatten()
        .map(|part| part.trim().to_owned())
        .filter(|part| !part.is_empty())
        .collect::<Vec<_>>()
        .join(", ");
    Ok(IncomingInvoice {
        net_amount: row.net_amount,
        vat_amount: row.vat_amount,
        rate: detail.kur.filter(|_| row.currency != "TRY"),
        note: input::optional(detail.aciklama.clone()),
        seller: IncomingSeller {
            title: row.seller_title.clone(),
            vkn: row.seller_vkn.clone(),
            address: input::optional(Some(address)),
            phone: input::optional(seller.telefon),
            email: input::optional(seller.email),
        },
        supplier: found.map(|(id, name)| IncomingSupplier { id, name }),
        lines,
        problem,
        possible: doubles,
        verify_url: verify_url(EInvoiceEnvironment::Production, code),
        has_ubl: row.has_ubl,
        summary: summary(&row, known.remove(&code).unwrap_or_default()),
    })
}

#[derive(Deserialize)]
struct OneQuery {
    supplier_id: Option<Uuid>,
}

async fn one(
    State(state): State<AppState>,
    Path(code): Path<Uuid>,
    Query(query): Query<OneQuery>,
) -> Result<Json<IncomingInvoice>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, code, query.supplier_id)
        .await
        .map(Json)
}

async fn ubl(State(state): State<AppState>, Path(code): Path<Uuid>) -> Result<Response, ApiError> {
    let (number, file): (String, Option<String>) =
        sqlx::query_as("SELECT number, ubl FROM incoming_e_invoices WHERE code = $1")
            .bind(code)
            .fetch_optional(&state.db)
            .await?
            .ok_or_else(missing)?;
    let file = file.ok_or_else(|| {
        ApiError::Conflict(
            "Resmî dosya henüz indirilmedi. Gelen e-Faturalar sayfasında \"Şimdi denetle\"ye basın. Sonra yeniden deneyin.".to_owned(),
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
                format!("attachment; filename=\"{}.xml\"", file_name(&number)),
            ),
        ],
        file,
    )
        .into_response())
}

/// Numara dışarıdan gelir: dosya adında yalnız harf, rakam ve tire kalır.
fn file_name(number: &str) -> String {
    number
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect()
}

/// Ana sayfadaki uyarılar: bekleyen fatura sayısı ve tedarikçinin sonradan iptal ettikleri.
pub async fn alerts(connection: &mut PgConnection) -> Result<(u32, Vec<IncomingAlert>), ApiError> {
    let rows: Vec<Row> = sqlx::query_as(rows!(
        "WHERE i.dismissed_at IS NULL
            OR i.cancelled_at IS NOT NULL
         ORDER BY i.invoice_date"
    ))
    .fetch_all(&mut *connection)
    .await?;
    let codes: Vec<Uuid> = rows.iter().map(|row| row.code).collect();
    let mut known = documents(connection, &codes).await?;
    let mut waiting = 0;
    let mut cancelled = Vec::new();
    for row in &rows {
        let found = summary(row, known.remove(&row.code).unwrap_or_default());
        match found.status {
            IncomingStatus::Waiting => waiting += 1,
            IncomingStatus::Recorded if found.cancelled => cancelled.push(IncomingAlert {
                code: found.code,
                number: found.number,
                seller_title: found.seller_title,
            }),
            _ => {}
        }
    }
    Ok((waiting, cancelled))
}

// ---------------------------------------------------------------------------
// Kaydetme
// ---------------------------------------------------------------------------

/// Faturayı kilitler ve kayda uygun olduğunu denetler. Zaten kayıtlıysa `None`.
async fn lock_waiting(connection: &mut PgConnection, code: Uuid) -> Result<Option<Row>, ApiError> {
    let row: Row = sqlx::query_as(rows!("WHERE i.code = $1 FOR UPDATE OF i"))
        .bind(code)
        .fetch_optional(&mut *connection)
        .await?
        .ok_or_else(missing)?;
    let mut known = documents(connection, &[code]).await?;
    match summary(&row, known.remove(&code).unwrap_or_default()).status {
        IncomingStatus::Recorded => Ok(None),
        IncomingStatus::Cancelled => Err(ApiError::Conflict(
            "Tedarikçi bu faturayı Maliye'de iptal etti. İptal edilen fatura kaydedilmez."
                .to_owned(),
        )),
        IncomingStatus::Waiting | IncomingStatus::Dismissed => Ok(Some(row)),
    }
}

/// Tedarikçi kartını denetler; kartta vergi no yoksa faturadaki VKN'yi yazar. Böylece sonraki
/// fatura tedarikçiyi kendisi bulur.
async fn supplier(
    connection: &mut PgConnection,
    user: &CurrentUser,
    row: &Row,
    supplier_id: Uuid,
) -> Result<String, ApiError> {
    let found: Option<(String, Option<String>)> = sqlx::query_as(
        "SELECT name, nullif(btrim(tax_no), '') FROM parties
          WHERE id = $1 AND is_supplier AND is_active FOR UPDATE",
    )
    .bind(supplier_id)
    .fetch_optional(&mut *connection)
    .await?;
    let (name, tax_no) =
        found.ok_or_else(|| ApiError::field("supplier_id", "Tedarikçiyi seçin."))?;
    let Some(vkn) = &row.seller_vkn else {
        return Ok(name);
    };
    let Some(tax_no) = tax_no else {
        sqlx::query("UPDATE parties SET tax_no = $2 WHERE id = $1")
            .bind(supplier_id)
            .bind(vkn)
            .execute(&mut *connection)
            .await?;
        audit::record(
            connection,
            user,
            audit::Entry {
                action: "update",
                entity_type: "party",
                entity_id: Some(supplier_id),
                summary: format!("{name}: vergi no gelen e-Fatura'dan yazıldı ({vkn})"),
                changes: None,
            },
        )
        .await?;
        return Ok(name);
    };
    let digits: String = tax_no.chars().filter(char::is_ascii_digit).collect();
    if digits != *vkn {
        return Err(ApiError::field(
            "supplier_id",
            &format!(
                "{name} kartındaki vergi no {tax_no}, faturadaki {vkn}. Kart bu satıcınınsa karttaki numarayı düzeltin; değilse başka tedarikçi seçin."
            ),
        ));
    }
    Ok(name)
}

/// Satır hatalarını ve benzer kaydı denetler.
fn check_lines(input: &RecordIncoming, lines: &[Amounts]) -> input::Errors {
    let mut errors = input::Errors::default();
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        if let RecordIncomingLine::Goods { parts, .. } = line {
            if parts.is_empty() || parts.iter().any(|part| part.quantity == 0) {
                errors.add(&field, "Stoğa girecek adedi yazın.");
            } else if parts
                .iter()
                .any(|part| i32::try_from(part.quantity).is_err())
            {
                errors.add(&field, "Adet çok büyük.");
            }
        }
    }
    let all_expense = input
        .lines
        .iter()
        .all(|line| matches!(line, RecordIncomingLine::Expense { .. }));
    if input.money_account_id.is_some() && !all_expense {
        errors.add(
            "money_account_id",
            "Faturada mal varsa tutar tedarikçiye borç yazılır. Ödemeyi \"Ödemeler\" sayfasında girin.",
        );
    }
    if all_expense && lines.iter().all(|line| line.net.is_zero()) {
        errors.add(
            "lines[0]",
            "Tutarı sıfır olan fatura masraf olmaz. \"Kaydetme\"yi seçin.",
        );
    }
    errors
}

/// Bir masraf fişi: aynı kategori ve aynı KDV oranındaki satırlar.
struct Slip {
    category_id: Uuid,
    vat_percent: Decimal,
    net: Decimal,
    vat: Decimal,
    names: Vec<String>,
}

fn slips(input: &RecordIncoming, lines: &[Amounts], detail: &wire::InvoiceDetail) -> Vec<Slip> {
    let mut slips: Vec<Slip> = Vec::new();
    for ((line, amounts), item) in input.lines.iter().zip(lines).zip(&detail.mal_hizmetler) {
        let RecordIncomingLine::Expense { category_id } = line else {
            continue;
        };
        let same = slips.iter_mut().find(|slip| {
            slip.category_id == *category_id && slip.vat_percent == amounts.vat_percent
        });
        match same {
            Some(slip) => {
                slip.net += amounts.net;
                slip.vat += amounts.vat;
                slip.names.push(item.adi.trim().to_owned());
            }
            None => slips.push(Slip {
                category_id: *category_id,
                vat_percent: amounts.vat_percent,
                net: amounts.net,
                vat: amounts.vat,
                names: vec![item.adi.trim().to_owned()],
            }),
        }
    }
    slips.retain(|slip| !slip.net.is_zero());
    slips
}

impl Slip {
    /// "Nakliye" ya da "Nakliye ve 2 kalem daha".
    fn description(&self) -> String {
        let first: String = self
            .names
            .first()
            .map(|name| name.chars().take(150).collect())
            .unwrap_or_default();
        match self.names.len() {
            0 | 1 => first,
            more => format!("{first} ve {} kalem daha", more - 1),
        }
    }
}

/// Alışın satırları: malın her partisi bir satır. Satırın tutarı partilere adetle orantılı
/// dağıtılır; payların toplamı satırın tutarına kuruşu kuruşuna eşittir.
struct GoodsLines {
    inputs: Vec<PurchaseLineInput>,
    amounts: Vec<(Decimal, Decimal)>,
    /// Alış satırının faturadaki satırı; hata doğru satırda gösterilir.
    origin: Vec<usize>,
}

fn goods(input: &RecordIncoming, reading: &Reading) -> Result<GoodsLines, ApiError> {
    let mut goods = GoodsLines {
        inputs: Vec::new(),
        amounts: Vec::new(),
        origin: Vec::new(),
    };
    for (index, (line, amounts)) in input.lines.iter().zip(&reading.lines).enumerate() {
        let RecordIncomingLine::Goods { product_id, parts } = line else {
            continue;
        };
        let weights: Vec<Decimal> = parts
            .iter()
            .map(|part| Decimal::from(part.quantity))
            .collect();
        let split = |total: Decimal| {
            Money::new(total, reading.currency)
                .map_err(ApiError::internal)
                .and_then(|total| {
                    distribution::distribute(total, &weights).map_err(ApiError::internal)
                })
        };
        let (nets, vats) = (split(amounts.net)?, split(amounts.vat)?);
        for ((part, net), vat) in parts.iter().zip(nets).zip(vats) {
            goods.inputs.push(PurchaseLineInput {
                id: Uuid::now_v7(),
                product_id: *product_id,
                quantity: part.quantity,
                // Bilgi içindir: satırın tutarı faturadandır.
                unit_price: (net.amount() / Decimal::from(part.quantity))
                    .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero),
                vat_percent: amounts.vat_percent,
                expiry_date: part.expiry_date,
                lot_no: part.lot_no.clone(),
            });
            goods.amounts.push((net.amount(), vat.amount()));
            goods.origin.push(index);
        }
    }
    Ok(goods)
}

/// Alışın `lines[3]` hatasını faturadaki satırın numarasına çevirir.
fn to_invoice_lines(error: ApiError, origin: &[usize]) -> ApiError {
    let ApiError::Validation(errors) = error else {
        return error;
    };
    ApiError::Validation(
        errors
            .into_iter()
            .map(|error| {
                let line = error
                    .field
                    .strip_prefix("lines[")
                    .and_then(|rest| rest.split(']').next())
                    .and_then(|index| index.parse::<usize>().ok())
                    .and_then(|index| origin.get(index));
                match line {
                    Some(line) => FieldError {
                        field: format!("lines[{line}]"),
                        message: error.message,
                    },
                    None => error,
                }
            })
            .collect(),
    )
}

async fn record(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(code): Path<Uuid>,
    ApiJson(input): ApiJson<RecordIncoming>,
) -> Result<Json<IncomingInvoice>, ApiError> {
    let mut tx = state.db.begin().await?;
    let Some(row) = lock_waiting(&mut tx, code).await? else {
        return load(&mut tx, code, None).await.map(Json);
    };
    let (detail, vat_code) = load_detail(&mut tx, code).await?;
    let reading = reading(&detail, vat_code.as_deref()).map_err(ApiError::Conflict)?;
    if input.lines.len() != reading.lines.len() {
        return Err(ApiError::BadRequest(
            "satır sayısı faturadakinden farklı".to_owned(),
        ));
    }
    let supplier_name = supplier(&mut tx, &user, &row, input.supplier_id).await?;
    let mut errors = check_lines(&input, &reading.lines);
    if !input.separate && !possible(&mut tx, &row, input.supplier_id).await?.is_empty() {
        errors.add(
            "separate",
            "Benzer bir kayıt var. Aynı faturaysa o kayda bağlayın; değilse kutuyu işaretleyin.",
        );
    }
    errors.finish()?;

    let goods = goods(&input, &reading)?;
    if !goods.inputs.is_empty() {
        let id = Uuid::now_v7();
        let draft = PurchaseInvoiceInput {
            supplier_id: input.supplier_id,
            supplier_invoice_no: row.number.clone(),
            invoice_date: row.invoice_date,
            due_date: input.due_date,
            received_on: input.received_on,
            currency: reading.currency,
            import_file_id: None,
            notes: None,
            prices_include_vat: false,
            lines: goods.inputs.clone(),
        };
        purchases::write_draft(&state.db, &mut tx, &user, id, draft, Some(&goods.amounts))
            .await
            .map_err(|error| to_invoice_lines(error, &goods.origin))?;
        purchases::post_in(&state.db, &mut tx, &user, id).await?;
        sqlx::query("UPDATE incoming_e_invoices SET purchase_id = $2 WHERE code = $1")
            .bind(code)
            .bind(id)
            .execute(&mut *tx)
            .await?;
    }
    for slip in slips(&input, &reading.lines, &detail) {
        let id = Uuid::now_v7();
        let expense = ExpenseInput {
            expense_date: row.invoice_date,
            category_id: slip.category_id,
            description: slip.description(),
            document_no: Some(row.number.clone()),
            payee_id: input
                .money_account_id
                .is_none()
                .then_some(input.supplier_id),
            money_account_id: input.money_account_id,
            currency: reading.currency,
            net_amount: slip.net,
            vat_percent: slip.vat_percent,
            vat_amount: Some(slip.vat),
            vat_deductible: input.vat_deductible,
            notes: input
                .money_account_id
                .map(|_| format!("Tedarikçi: {supplier_name}")),
            employee_id: None,
        };
        expenses::create(&state.db, &mut tx, &user, id, expense, None).await?;
        sqlx::query("INSERT INTO incoming_e_invoice_expenses (expense_id, code) VALUES ($1, $2)")
            .bind(id)
            .bind(code)
            .execute(&mut *tx)
            .await?;
    }
    remember(&mut tx, &input, &detail).await?;
    clear_dismissal(&mut tx, code).await?;
    note(
        &mut tx,
        &user,
        &row,
        "post",
        "Gelen e-Fatura kaydedildi",
        None,
    )
    .await?;
    let saved = load(&mut tx, code, Some(input.supplier_id)).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

/// Seçilen ürün ve kategoriler bu tedarikçi için saklanır.
async fn remember(
    connection: &mut PgConnection,
    input: &RecordIncoming,
    detail: &wire::InvoiceDetail,
) -> Result<(), ApiError> {
    for (line, item) in input.lines.iter().zip(&detail.mal_hizmetler) {
        let (product, category, units) = match line {
            RecordIncomingLine::Goods { product_id, parts } => {
                let pieces: Decimal = parts.iter().map(|part| Decimal::from(part.quantity)).sum();
                // "5 kutu" faturada, 500 adet stokta: bir birim 100 adet.
                let units = pieces
                    .checked_div(item.birim_miktari)
                    .filter(|units| units.fract().is_zero() && *units > Decimal::ZERO)
                    .and_then(|units| i32::try_from(units).ok());
                (Some(*product_id), None, units)
            }
            RecordIncomingLine::Expense { category_id } => (None, Some(*category_id), None),
        };
        sqlx::query(
            "INSERT INTO supplier_items (supplier_id, item, product_id, expense_category_id, units)
             VALUES ($1, $2, $3, $4, $5)
             ON CONFLICT (supplier_id, item) DO UPDATE
                SET product_id = $3, expense_category_id = $4, units = $5",
        )
        .bind(input.supplier_id)
        .bind(item_key(item))
        .bind(product)
        .bind(category)
        .bind(units)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

async fn clear_dismissal(connection: &mut PgConnection, code: Uuid) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE incoming_e_invoices
            SET dismissed_at = NULL, dismissed_by = NULL, dismiss_reason = NULL
          WHERE code = $1",
    )
    .bind(code)
    .execute(connection)
    .await?;
    Ok(())
}

async fn note(
    connection: &mut PgConnection,
    user: &CurrentUser,
    row: &Row,
    action: &'static str,
    text: &str,
    reason: Option<&str>,
) -> Result<(), ApiError> {
    let mut summary = format!(
        "{text}: {} · {} · {} {}",
        row.seller_title,
        row.number,
        format::decimal(row.gross_amount, 2),
        row.currency
    );
    if let Some(reason) = reason {
        summary.push_str(&format!(" · neden: {reason}"));
    }
    audit::record(
        connection,
        user,
        audit::Entry {
            action,
            entity_type: ENTITY,
            entity_id: Some(row.code),
            summary,
            changes: None,
        },
    )
    .await?;
    Ok(())
}

/// Elle girilmiş kayda bağlar. Yalnız benzer kayıtlar ([`possible`]) bağlanabilir.
async fn link(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(code): Path<Uuid>,
    ApiJson(input): ApiJson<LinkIncoming>,
) -> Result<Json<IncomingInvoice>, ApiError> {
    let mut tx = state.db.begin().await?;
    let Some(row) = lock_waiting(&mut tx, code).await? else {
        return load(&mut tx, code, None).await.map(Json);
    };
    supplier(&mut tx, &user, &row, input.supplier_id).await?;
    let found = possible(&mut tx, &row, input.supplier_id)
        .await?
        .into_iter()
        .find(|document| document.kind == input.kind && document.id == input.id)
        .ok_or_else(|| {
            ApiError::Conflict(
                "Bu kayıt artık bağlanamaz. Sayfayı yenileyin, sonra yeniden seçin.".to_owned(),
            )
        })?;
    let query = match input.kind {
        IncomingDocumentKind::Purchase => {
            "UPDATE incoming_e_invoices SET purchase_id = $2 WHERE code = $1"
        }
        IncomingDocumentKind::Expense => {
            "INSERT INTO incoming_e_invoice_expenses (code, expense_id) VALUES ($1, $2)"
        }
    };
    sqlx::query(query)
        .bind(code)
        .bind(found.id)
        .execute(&mut *tx)
        .await?;
    clear_dismissal(&mut tx, code).await?;
    let text = format!("Gelen e-Fatura var olan kayda bağlandı ({})", found.label);
    note(&mut tx, &user, &row, "update", &text, None).await?;
    let saved = load(&mut tx, code, Some(input.supplier_id)).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

async fn dismiss(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(code): Path<Uuid>,
    ApiJson(input): ApiJson<DismissIncoming>,
) -> Result<Json<IncomingInvoice>, ApiError> {
    let reason = input.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "Neden", 300);
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    if let Some(row) = lock_waiting(&mut tx, code).await? {
        sqlx::query(
            "UPDATE incoming_e_invoices
                SET dismissed_at = now(), dismissed_by = $2, dismiss_reason = $3
              WHERE code = $1",
        )
        .bind(code)
        .bind(user.id)
        .bind(&reason)
        .execute(&mut *tx)
        .await?;
        note(
            &mut tx,
            &user,
            &row,
            "update",
            "Gelen e-Fatura kaydedilmedi",
            Some(&reason),
        )
        .await?;
    }
    let saved = load(&mut tx, code, None).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

/// "Kaydetme" kararını geri alır: fatura yeniden kayıt bekler.
async fn restore(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(code): Path<Uuid>,
) -> Result<Json<IncomingInvoice>, ApiError> {
    let mut tx = state.db.begin().await?;
    if let Some(row) = lock_waiting(&mut tx, code).await?
        && row.dismissed
    {
        clear_dismissal(&mut tx, code).await?;
        note(
            &mut tx,
            &user,
            &row,
            "update",
            "Gelen e-Fatura yeniden kayıt bekliyor",
            None,
        )
        .await?;
    }
    let saved = load(&mut tx, code, None).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;
    use serde_json::json;

    use super::*;

    fn detail(items: Value, gross: &str) -> wire::InvoiceDetail {
        serde_json::from_value(json!({
            "faturaNo": "F-1", "dogrulamaKodu": Uuid::nil(), "paraBirimi": "TRY",
            "malHizmetler": items, "faturaToplami": "0", "iskontoToplami": "0",
            "kdvToplami": "0", "vergiDahilToplam": gross,
        }))
        .unwrap()
    }

    fn item(price: &str, adjustments: Value, taxes: Value) -> Value {
        json!({"adi": "Eldiven", "birimMiktari": "3", "birimFiyat": price,
               "iskontoVeEkUcretler": adjustments, "vergiler": taxes})
    }

    fn vat(percent: &str, amount: &str) -> Value {
        json!({"vergiKodu": "0002", "vergiOrani": percent, "vergiTutari": amount})
    }

    #[test]
    fn amounts_come_from_the_invoice() {
        let found = amounts_of(
            &detail(
                json!([
                    item(
                        "33.335",
                        json!([{"indirimMi": true, "tutar": "10.01"}, {"indirimMi": false, "tutar": "1"}]),
                        json!([vat("16", "14.56")]),
                    ),
                    item("10", json!([]), json!([])),
                ]),
                "135.56",
            ),
            Some("0002"),
        )
        .unwrap();
        // 100,005 → 100,01; − 10,01 + 1,00 = 91,00.
        assert_eq!(
            found,
            [
                Amounts {
                    net: dec!(91.00),
                    vat_percent: dec!(16),
                    vat: dec!(14.56)
                },
                Amounts {
                    net: dec!(30.00),
                    vat_percent: dec!(0),
                    vat: dec!(0)
                },
            ]
        );
    }

    #[test]
    fn unreadable_amounts_are_refused() {
        let error = amounts_of(
            &detail(
                json!([item("10", json!([]), json!([vat("16", "4.80")]))]),
                "34.81",
            ),
            Some("0002"),
        )
        .unwrap_err();
        assert!(error.contains("eşit değil"), "{error}");
        let other_tax = json!([{"vergiKodu": "0003", "vergiOrani": "10", "vergiTutari": "3"}]);
        let error = amounts_of(
            &detail(json!([item("10", json!([]), other_tax)]), "33"),
            Some("0002"),
        )
        .unwrap_err();
        assert!(error.contains("KDV dışında"), "{error}");
        let error = reading(
            &wire::InvoiceDetail {
                para_birimi: "GBP".to_owned(),
                ..detail(json!([]), "0")
            },
            None,
        )
        .err()
        .unwrap();
        assert!(error.contains("GBP"), "{error}");
    }

    #[test]
    fn the_item_key_prefers_the_sellers_code() {
        let item = |code: Option<&str>, name: &str| wire::DetailItem {
            satici_urun_kodu: code.map(str::to_owned),
            ..serde_json::from_value(json!({"adi": name, "birimMiktari": "1", "birimFiyat": "1"}))
                .unwrap()
        };
        assert_eq!(item_key(&item(Some(" A  1 "), "Eldiven")), "kod:a1");
        assert_eq!(item_key(&item(Some(" "), " Eldiven   M ")), "ad:eldiven m");
        assert_eq!(item_key(&item(None, "Eldiven M")), "ad:eldiven m");
    }

    #[test]
    fn file_names_are_safe() {
        assert_eq!(file_name("123-2026-A\"/../x"), "123-2026-A_____x");
    }
}
