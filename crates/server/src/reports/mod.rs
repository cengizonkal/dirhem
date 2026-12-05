//! Raporlar (Faz 4). Her rapor aynı biçimde bir tablo (`ReportTable`) döndürür; arayüz tabloyu
//! çizer, Excel aynı tablodan üretilir.
//!
//! - `GET /api/v1/reports`: katalog (kullanıcının açabildikleri).
//! - `GET /api/v1/reports/{key}`: tablo. Sorgu: `from`, `to`, `as_of` (YYYY-AA-GG), `currency`
//!   (EUR / TRY), `by` (kırılım), `customer_id`, `supplier_id`, `product_id`, `brand`,
//!   `category` ve `account` (gider dökümü).
//! - `GET /api/v1/reports/{key}/xlsx`: aynı tablonun Excel dosyası.
//! - `GET /api/v1/accountant-package?month=2026-11`: müşavir paketi, birkaç rapor tek Excel
//!   dosyasında (`package`).
//!
//! Raporlar alanlarına göre alt modüllerdedir; her biri `catalog()` ve `run()` verir.
//!
//! Tutarlar: TL defterin kendisidir (`journal_lines.debit_try`/`credit_try`); EUR karşılığı her
//! satırın işlem günü kuruyla sabitlenmiş `amount_eur` sütunudur (işaretsiz; yönü borç/alacak
//! tarafından). Bu yüzden EUR toplamlar TL mizanın bugünkü kurla çevrilmiş hali değildir.

mod accounting;
mod cash;
pub mod excel;
mod package;
mod profit;
mod sales;
mod stock;

use axum::extract::{Path, Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    Cell, CurrentUser, PeriodKind, Permission, ReportCurrency, ReportInfo, ReportTable,
};
use dirhem_domain::format;
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgPool;
use time::Date;
use uuid::Uuid;

use crate::cash::date_param;
use crate::error::ApiError;
use crate::{AppState, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/reports", get(list))
        .route("/api/v1/reports/{key}", get(one))
        .route("/api/v1/reports/{key}/xlsx", get(xlsx))
        .merge(package::protected_routes())
}

/// Raporun çalıştığı ortam: veritabanı, kullanıcı ve varsayılanları doldurulmuş sorgu.
pub struct Ctx<'a> {
    pub db: &'a PgPool,
    pub user: &'a CurrentUser,
    pub info: &'a ReportInfo,
    /// Dönem (Range): başlangıç ve bitiş; varsayılan bu ayın başı – bugün.
    pub from: Date,
    pub to: Date,
    /// Tek gün (AsOf); varsayılan bugün.
    pub as_of: Date,
    pub currency: ReportCurrency,
    /// Kırılım; varsayılan katalogdaki ilk seçenek.
    pub by: String,
    pub customer_id: Option<Uuid>,
    pub supplier_id: Option<Uuid>,
    pub product_id: Option<Uuid>,
    pub brand: Option<String>,
    /// Gider kategorisinin adı (gider dökümü).
    pub category: Option<String>,
    /// Gider hesabının kodu (gider dökümü).
    pub account: Option<String>,
    /// Firmanın saat dilimine göre bugün.
    pub today: Date,
}

impl Ctx<'_> {
    /// Kullanıcı maliyet ve kârı görebiliyor mu (`cost.view`).
    pub fn sees_cost(&self) -> bool {
        self.user.can(Permission::CostView)
    }

    /// Tablonun alt başlığı: dönem ya da gün, para birimi.
    pub fn subtitle(&self) -> String {
        let when = match self.info.period {
            PeriodKind::Range => format!("{} – {}", format::date(self.from), format::date(self.to)),
            PeriodKind::AsOf => format!("{} itibarıyla", format::date(self.as_of)),
            PeriodKind::None => String::new(),
        };
        let currency = self
            .info
            .currency_choice
            .then(|| self.currency.code().to_owned());
        [Some(when).filter(|w| !w.is_empty()), currency]
            .into_iter()
            .flatten()
            .collect::<Vec<_>>()
            .join(" · ")
    }

    /// Kırılımın görünen adı.
    pub fn by_label(&self) -> &str {
        self.info
            .breakdowns
            .iter()
            .find(|c| c.key == self.by)
            .map_or("", |c| c.label.as_str())
    }
}

/// Bütün raporlar.
pub fn catalog() -> Vec<ReportInfo> {
    [
        sales::catalog(),
        profit::catalog(),
        cash::catalog(),
        stock::catalog(),
        accounting::catalog(),
    ]
    .concat()
}

async fn dispatch(key: &str, ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    if let Some(table) = sales::run(key, ctx).await {
        return table;
    }
    if let Some(table) = profit::run(key, ctx).await {
        return table;
    }
    if let Some(table) = cash::run(key, ctx).await {
        return table;
    }
    if let Some(table) = stock::run(key, ctx).await {
        return table;
    }
    if let Some(table) = accounting::run(key, ctx).await {
        return table;
    }
    Err(ApiError::NotFound)
}

async fn list(Extension(user): Extension<CurrentUser>) -> Json<Vec<ReportInfo>> {
    let sees_cost = user.can(Permission::CostView);
    Json(
        catalog()
            .into_iter()
            .filter(|info| sees_cost || !info.needs_cost)
            .collect(),
    )
}

/// Adresteki sorgu, olduğu gibi (doğrulama `resolve`'da, Türkçe hata mesajlarıyla).
#[derive(Debug, Default, Deserialize)]
pub struct RawQuery {
    from: Option<String>,
    to: Option<String>,
    as_of: Option<String>,
    currency: Option<String>,
    by: Option<String>,
    customer_id: Option<String>,
    supplier_id: Option<String>,
    product_id: Option<String>,
    brand: Option<String>,
    category: Option<String>,
    account: Option<String>,
}

fn uuid_param(errors: &mut input::Errors, field: &str, text: Option<&str>) -> Option<Uuid> {
    let text = text.map(str::trim).filter(|t| !t.is_empty())?;
    let id = text.parse().ok();
    if id.is_none() {
        errors.add(field, "Geçersiz kimlik.");
    }
    id
}

/// Raporu ve sorguyu çözer: izin, varsayılanlar, doğrulama.
pub async fn resolve<'a>(
    db: &'a PgPool,
    user: &'a CurrentUser,
    info: &'a ReportInfo,
    raw: &RawQuery,
) -> Result<Ctx<'a>, ApiError> {
    if info.needs_cost {
        crate::authz::require(user, Permission::CostView)?;
    }
    let mut errors = input::Errors::default();
    let from = date_param(&mut errors, "from", raw.from.as_deref());
    let to = date_param(&mut errors, "to", raw.to.as_deref());
    let as_of = date_param(&mut errors, "as_of", raw.as_of.as_deref());
    let currency = match raw.currency.as_deref().map(str::trim) {
        None | Some("") => ReportCurrency::Eur,
        Some(code) if code.eq_ignore_ascii_case("EUR") => ReportCurrency::Eur,
        Some(code) if code.eq_ignore_ascii_case("TRY") => ReportCurrency::Try,
        Some(_) => {
            errors.add("currency", "Para birimi EUR ya da TRY olmalı.");
            ReportCurrency::Eur
        }
    };
    let by = match raw.by.as_deref().map(str::trim).filter(|b| !b.is_empty()) {
        None => info
            .breakdowns
            .first()
            .map(|c| c.key.clone())
            .unwrap_or_default(),
        Some(by) if info.breakdowns.iter().any(|c| c.key == by) => by.to_owned(),
        Some(_) => {
            errors.add("by", "Bu rapor için geçersiz kırılım.");
            String::new()
        }
    };
    let customer_id = uuid_param(&mut errors, "customer_id", raw.customer_id.as_deref());
    let supplier_id = uuid_param(&mut errors, "supplier_id", raw.supplier_id.as_deref());
    let product_id = uuid_param(&mut errors, "product_id", raw.product_id.as_deref());
    let text = |value: &Option<String>| {
        value
            .as_deref()
            .map(str::trim)
            .filter(|t| !t.is_empty())
            .map(str::to_owned)
    };
    let (brand, category, account) = (text(&raw.brand), text(&raw.category), text(&raw.account));
    let today = crate::payments::today(&mut *db.acquire().await?).await?;
    let first_of_month = today.replace_day(1).unwrap_or(today);
    let (from, to) = (from.unwrap_or(first_of_month), to.unwrap_or(today));
    if from > to {
        errors.add("to", "Bitiş başlangıçtan önce olamaz.");
    }
    errors.finish()?;
    Ok(Ctx {
        db,
        user,
        info,
        from,
        to,
        as_of: as_of.unwrap_or(today),
        currency,
        by,
        customer_id,
        supplier_id,
        product_id,
        brand,
        category,
        account,
        today,
    })
}

fn find(key: &str) -> Result<ReportInfo, ApiError> {
    catalog()
        .into_iter()
        .find(|info| info.key == key)
        .ok_or(ApiError::NotFound)
}

/// Raporu çalıştırır (ekran, Excel ve müşavir paketi aynı yoldan geçer).
pub async fn run(
    db: &PgPool,
    user: &CurrentUser,
    key: &str,
    raw: &RawQuery,
) -> Result<ReportTable, ApiError> {
    let info = find(key)?;
    let ctx = resolve(db, user, &info, raw).await?;
    dispatch(key, &ctx).await
}

async fn one(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(key): Path<String>,
    Query(raw): Query<RawQuery>,
) -> Result<Json<ReportTable>, ApiError> {
    run(&state.db, &user, &key, &raw).await.map(Json)
}

async fn xlsx(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(key): Path<String>,
    Query(raw): Query<RawQuery>,
) -> Result<Response, ApiError> {
    let table = run(&state.db, &user, &key, &raw).await?;
    let bytes = tokio::task::spawn_blocking(move || excel::workbook(&[&table]))
        .await
        .map_err(ApiError::internal)??;
    Ok(excel::response(bytes, &format!("{key}.xlsx")))
}

// ---------------------------------------------------------------------------
// Raporların ortak yardımcıları
// ---------------------------------------------------------------------------

/// Para hücresi: kuruşa yuvarlanmış.
pub fn money(value: Decimal) -> Cell {
    Cell::Number(value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero))
}

/// Tam sayı hücresi.
pub fn count(value: impl Into<Decimal>) -> Cell {
    Cell::Number(value.into())
}

/// `part / whole` yüzdesi, bir ondalık (`whole` sıfırsa boş).
pub fn percent(part: Decimal, whole: Decimal) -> Cell {
    if whole.is_zero() {
        return Cell::Empty;
    }
    Cell::Number(
        (part * Decimal::ONE_HUNDRED / whole)
            .round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero),
    )
}

/// Seçilen para birimindeki tutarın SQL ifadesi, yönüyle: borç artı, alacak eksi.
/// `l` journal_lines'ın takma adıdır. EUR'da işaret borç/alacak tarafından gelir.
pub fn signed_amount(currency: ReportCurrency) -> &'static str {
    match currency {
        ReportCurrency::Try => "(l.debit_try - l.credit_try)",
        ReportCurrency::Eur => {
            "(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END)"
        }
    }
}

/// Seçilen para biriminin EUR / TL notu (tablonun altına).
pub fn currency_note(currency: ReportCurrency) -> String {
    match currency {
        ReportCurrency::Eur => "EUR tutarlar her işlemin kendi günündeki kurla çevrilmiştir; \
                                TL mizanın bugünkü kurla çevrilmiş hali değildir."
            .to_owned(),
        ReportCurrency::Try => "TL tutarlar defterdeki (yevmiye) tutarlardır.".to_owned(),
    }
}

/// Bir sütunun toplamı (sayı olmayan hücreler atlanır).
pub fn column_sum(rows: &[dirhem_api_types::Row], column: usize) -> Decimal {
    rows.iter()
        .filter(|r| r.level == 0 && !r.emphasis)
        .filter_map(|r| r.cells.get(column).and_then(Cell::number))
        .sum()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_report_key_is_unique_and_has_a_default_breakdown() {
        let all = catalog();
        let mut keys: Vec<_> = all.iter().map(|i| i.key.as_str()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), all.len());
        for info in &all {
            assert!(
                !info.key.contains('/') && !info.key.contains('.'),
                "{}",
                info.key
            );
        }
    }

    #[test]
    fn percent_rounds_and_skips_zero() {
        assert_eq!(
            percent(Decimal::ONE, Decimal::from(3)),
            Cell::Number("33.3".parse().unwrap())
        );
        assert_eq!(percent(Decimal::ONE, Decimal::ZERO), Cell::Empty);
    }
}
