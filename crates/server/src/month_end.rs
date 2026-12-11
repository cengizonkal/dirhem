//! Stoğu bekleyen satışların eşlenmesi (Faz 2 3.8), ay sonu: KDV dökümü ve dönem kilidi
//! (3.11), matbu form denetimi: boşa giden formlar ve numara boşlukları (3.4).

use std::collections::BTreeSet;

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, FormNumberReport, FormStartInput, InputVatRow, MatchPendingSale, PendingReason,
    PendingSale, PeriodLock, Permission, VatReport, VatRow, VoidFormInput, VoidedForm,
};
use dirhem_domain::format;
use dirhem_domain::posting::{AccountRef, JournalEntry, JournalLine, RuleKey, Side};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::stock::unit_cost_of;
use crate::{AppState, audit, authz, input, ledger, settings};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/pending-sales", get(pending_sales))
        .route("/api/v1/pending-sales/{line_id}/match", post(match_pending))
        .route("/api/v1/reports/vat", get(vat_report))
        .route("/api/v1/settings/period-lock", put(set_period_lock))
        .route("/api/v1/void-forms", post(void_form))
        .route("/api/v1/reports/form-numbers", get(form_numbers))
        .route("/api/v1/form-numbers/start", put(set_form_start))
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

/// Firmanın saat dilimine göre bugün.
async fn today(db: &sqlx::PgPool) -> Result<Date, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT (now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date",
    )
    .fetch_one(db)
    .await?)
}

// ---------------------------------------------------------------------------
// Stoğu bekleyen satışlar
// ---------------------------------------------------------------------------

async fn pending_sales(State(state): State<AppState>) -> Result<Json<Vec<PendingSale>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        Uuid,
        String,
        Date,
        String,
        Uuid,
        String,
        i32,
        i64,
        String,
        String,
    )> = sqlx::query_as(
        "SELECT ps.line_id, ps.invoice_id, i.invoice_no, i.invoice_date, c.name, ps.product_id,
                    p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                    ps.line_quantity, ps.open_quantity, ps.reason, u.display_name
               FROM pending_sales ps
               JOIN sales_invoices i ON i.id = ps.invoice_id
               JOIN parties c ON c.id = i.customer_id
               JOIN products p ON p.id = ps.product_id
               JOIN users u ON u.id = ps.approved_by
              ORDER BY i.invoice_date, i.invoice_no",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(
                |(
                    line_id,
                    invoice_id,
                    no,
                    date,
                    customer,
                    product_id,
                    product,
                    line_qty,
                    open,
                    reason,
                    by,
                )| {
                    PendingSale {
                        line_id,
                        invoice_id,
                        invoice_no: no,
                        invoice_date: date,
                        customer_name: customer,
                        product_id,
                        product,
                        line_quantity: u32::try_from(line_qty).unwrap_or_default(),
                        open_quantity: u32::try_from(open).unwrap_or_default(),
                        reason: match reason.as_str() {
                            "loan_expected" => PendingReason::LoanExpected,
                            "to_be_produced" => PendingReason::ToBeProduced,
                            "purchase_not_entered" => PendingReason::PurchaseNotEntered,
                            _ => PendingReason::Other,
                        },
                        approved_by: by,
                    }
                },
            )
            .collect(),
    ))
}

/// Bekleyen satırı gelen partiye eşler: stok o partiden düşer, satılan malın maliyeti
/// (621 / 153) eşleme günü yazılır. Fatura sonradan iptal edilirse bu kayıt da geri alınır.
async fn match_pending(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(line_id): Path<Uuid>,
    ApiJson(request): ApiJson<MatchPendingSale>,
) -> Result<Json<Vec<PendingSale>>, ApiError> {
    let date = today(&state.db).await?;
    if let Some(lock) = settings::load(&state.db).await?.period_lock_date
        && date <= lock
    {
        return Err(ApiError::guided(
            "Dönem kilitli.".to_owned(),
            [crate::error::period_lock_action()],
        ));
    }
    let mut tx = state.db.begin().await?;
    // Satır kilitlenir: aynı satır iki kez eşlenmesin.
    let pending: Option<(Uuid, Uuid, String)> = sqlx::query_as(
        "SELECT l.invoice_id, l.product_id, i.invoice_no
           FROM pending_sale_lines ps
           JOIN sales_invoice_lines l ON l.id = ps.line_id
           JOIN sales_invoices i ON i.id = l.invoice_id AND i.status = 'posted'
          WHERE ps.line_id = $1 FOR UPDATE OF ps",
    )
    .bind(line_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (invoice_id, product_id, invoice_no) = pending.ok_or(ApiError::NotFound)?;
    let open: i64 = sqlx::query_scalar(
        "SELECT coalesce((SELECT open_quantity FROM pending_sales WHERE line_id = $1), 0)",
    )
    .bind(line_id)
    .fetch_one(&mut *tx)
    .await?;
    #[allow(clippy::type_complexity)]
    let lot: Option<(Uuid, Option<Date>, i32, String, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT l.product_id, l.expiry_date, b.quantity, l.cost_currency, l.unit_cost_orig,
                l.unit_cost_try, l.unit_cost_eur
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE l.id = $1 FOR UPDATE OF b",
    )
    .bind(request.lot_id)
    .fetch_optional(&mut *tx)
    .await?;
    let (lot_product, expiry, on_hand, cost_currency, orig, cost_try, cost_eur) =
        lot.ok_or_else(|| ApiError::field("lot_id", "Parti bulunamadı."))?;
    let quantity = request.quantity;
    let mut errors = input::Errors::default();
    if lot_product != product_id {
        errors.add("lot_id", "Parti bu satırın ürününe ait değil.");
    }
    if expiry.is_some_and(|e| e < date) {
        errors.add("lot_id", "Partinin SKT'si geçmiş.");
    }
    if quantity == 0 || i64::from(quantity) > open {
        errors.add(
            "quantity",
            format!("Eşlenecek miktar 1 ile {open} arasında olmalı."),
        );
    } else if quantity as i32 > on_hand {
        errors.add("quantity", format!("Partide {on_hand} adet var."));
    }
    errors.finish()?;

    sqlx::query(
        "INSERT INTO sales_invoice_line_lots (line_id, lot_id, quantity) VALUES ($1, $2, $3)
         ON CONFLICT (line_id, lot_id) DO UPDATE
            SET quantity = sales_invoice_line_lots.quantity + EXCLUDED.quantity",
    )
    .bind(line_id)
    .bind(request.lot_id)
    .bind(quantity as i32)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                      unit_cost_eur, source_type, source_id, source_line_id,
                                      moved_on, created_by)
         VALUES ($1, $2, 'sale', $3, $4, $5, 'sales_invoice', $6, $7, $8, $9)",
    )
    .bind(Uuid::now_v7())
    .bind(request.lot_id)
    .bind(-(quantity as i32))
    .bind(cost_try)
    .bind(cost_eur)
    .bind(invoice_id)
    .bind(line_id)
    .bind(date)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let cost = unit_cost_of(&cost_currency, orig, cost_try, cost_eur)?;
    let total = cost
        .total(dirhem_domain::Quantity::new(quantity).map_err(internal)?)
        .map_err(internal)?;
    let entry = JournalEntry::new(vec![
        JournalLine::new(AccountRef::Rule(RuleKey::Cogs), Side::Debit, total).map_err(internal)?,
        JournalLine::new(AccountRef::Rule(RuleKey::StockGoods), Side::Credit, total)
            .map_err(internal)?
            .with_lot(request.lot_id),
    ])
    .map_err(internal)?;
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date,
            description: &format!("Stoğu bekleyen satış eşlendi: {invoice_no}"),
            source_type: "sales_invoice",
            source_id: invoice_id,
        },
        &entry,
    )
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "match",
            entity_type: "sales_invoice",
            entity_id: Some(invoice_id),
            summary: format!("Stoğu bekleyen satış eşlendi: {invoice_no} · {quantity} adet"),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    pending_sales(State(state)).await
}

// ---------------------------------------------------------------------------
// KDV dökümü ve dönem kilidi
// ---------------------------------------------------------------------------

#[derive(Deserialize)]
struct RangeQuery {
    from: String,
    to: String,
}

fn range(query: &RangeQuery) -> Result<(Date, Date), ApiError> {
    let mut errors = input::Errors::default();
    let from = input::parse_iso_date(&query.from);
    let to = input::parse_iso_date(&query.to);
    if from.is_none() {
        errors.add("from", "Tarih YYYY-AA-GG biçiminde olmalı.");
    }
    if to.is_none() {
        errors.add("to", "Tarih YYYY-AA-GG biçiminde olmalı.");
    }
    errors.finish()?;
    Ok((from.unwrap_or(Date::MIN), to.unwrap_or(Date::MAX)))
}

fn try_round(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Ay sonu KDV dökümü. Hesaplanan KDV kesinleşmiş satış faturalarından oran bazında (fatura
/// ve oran başına kurla çevrilip yuvarlanır; yevmiyedeki 391 satırlarıyla aynı yol); indirilecek
/// KDV 191 hesabının dönem hareketinden, kaynak belge türüne göre.
async fn vat_report(
    State(state): State<AppState>,
    Query(query): Query<RangeQuery>,
) -> Result<Json<VatReport>, ApiError> {
    let (from, to) = range(&query)?;
    vat_totals(&state.db, from, to).await.map(Json)
}

/// KDV dökümünün hesabı; rapor çatısındaki KDV listesi ve müşavir paketi de bunu kullanır.
pub async fn vat_totals(db: &sqlx::PgPool, from: Date, to: Date) -> Result<VatReport, ApiError> {
    let rows: Vec<(Decimal, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT l.vat_percent, i.rate_try, sum(l.net_amount), sum(l.vat_amount)
           FROM sales_invoices i JOIN sales_invoice_lines l ON l.invoice_id = i.id
          WHERE i.status = 'posted' AND i.invoice_date BETWEEN $1 AND $2
          GROUP BY i.id, l.vat_percent, i.rate_try",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await?;
    let mut output: Vec<VatRow> = Vec::new();
    for (percent, rate, net, vat) in rows {
        let percent = percent.normalize();
        let (base, vat) = (try_round(net * rate), try_round(vat * rate));
        match output.iter_mut().find(|row| row.percent == percent) {
            Some(row) => {
                row.base_try += base;
                row.vat_try += vat;
            }
            None => output.push(VatRow {
                percent,
                base_try: base,
                vat_try: vat,
            }),
        }
    }
    output.sort_by_key(|row| row.percent);
    let input_rows: Vec<(String, Decimal)> = sqlx::query_as(
        "SELECT e.source_type, sum(l.debit_try - l.credit_try)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN posting_rules r ON r.account_id = l.account_id AND r.rule_key = 'vat.input'
          WHERE e.entry_date BETWEEN $1 AND $2
          GROUP BY e.source_type HAVING sum(l.debit_try - l.credit_try) <> 0
          ORDER BY e.source_type",
    )
    .bind(from)
    .bind(to)
    .fetch_all(db)
    .await?;
    let output_total: Decimal = output.iter().map(|r| r.vat_try).sum();
    let input_total: Decimal = input_rows.iter().map(|(_, v)| *v).sum();
    Ok(VatReport {
        from,
        to,
        output,
        input: input_rows
            .into_iter()
            .map(|(source, vat)| InputVatRow {
                source,
                vat_try: vat,
            })
            .collect(),
        output_total_try: output_total,
        input_total_try: input_total,
        payable_try: output_total - input_total,
    })
}

/// Dönem kilidini değiştirir. Kilit tarihine ve öncesine hiçbir kayıt atılamaz (veritabanı da
/// denetler). Kilidi geri almak da kayda geçer.
async fn set_period_lock(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(request): ApiJson<PeriodLock>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let current = settings::load(&state.db).await?;
    if !current.configured {
        return Err(ApiError::guided(
            "Önce firma ayarlarını kaydedin.".to_owned(),
            [crate::error::settings_action()],
        ));
    }
    let mut tx = state.db.begin().await?;
    // Kapanan yılın kilidi açılmaz (Faz 5 3.5).
    if let Some(closed) = crate::period_end::closed_through(&mut tx).await?
        && request.lock_date.is_none_or(|lock| lock < closed)
    {
        return Err(ApiError::Conflict(format!(
            "{} yılı kapanmış: kilit {} tarihinden geriye alınamaz.",
            closed.year(),
            format::date(closed)
        )));
    }
    sqlx::query("UPDATE company_settings SET period_lock_date = $1")
        .bind(request.lock_date)
        .execute(&mut *tx)
        .await?;
    let describe = |date: Option<Date>| date.map_or_else(|| "yok".to_owned(), format::date);
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: "period_lock",
            entity_id: None,
            summary: format!(
                "Dönem kilidi: {} → {}",
                describe(current.period_lock_date),
                describe(request.lock_date)
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

// ---------------------------------------------------------------------------
// Matbu form
// ---------------------------------------------------------------------------

async fn void_form(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<VoidFormInput>,
) -> Result<StatusCode, ApiError> {
    let reason = input.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    if input.form_no == 0 || i32::try_from(input.form_no).is_err() {
        errors.add("form_no", "Matbu numarayı yazın.");
    }
    errors.required("reason", &reason, "Neden", 300);
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    let used: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM sales_invoices WHERE form_no = $1 AND status = 'posted')",
    )
    .bind(input.form_no as i32)
    .fetch_one(&mut *tx)
    .await?;
    if used {
        return Err(ApiError::field(
            "form_no",
            "Bu numara kesilmiş bir faturada; önce faturayı iptal edin.",
        ));
    }
    let inserted = sqlx::query(
        "INSERT INTO void_forms (form_no, reason, voided_by) VALUES ($1, $2, $3)
         ON CONFLICT (form_no) DO NOTHING",
    )
    .bind(input.form_no as i32)
    .bind(&reason)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    // Numara daha önce kaydedildiyse hiçbir şey yazılmaz; bunu söylemek gerekir (yeni nedenin
    // kaydedildiği sanılmasın).
    if inserted.rows_affected() == 0 {
        return Err(ApiError::field(
            "form_no",
            "Bu numara zaten boşa çıkarılmış.",
        ));
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "void",
            entity_type: "void_form",
            entity_id: None,
            summary: format!("Matbu form boşa gitti: {} · {reason}", input.form_no),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
struct FormQuery {
    from_no: Option<u32>,
    to_no: Option<u32>,
}

/// Matbu numara kontrolü: kullanılan (kesilmiş ya da iptal edilmiş fatura, eski arşiv) ve
/// boşa giden numaralar dışındaki boşluklar; tekrar eden numaralar.
async fn form_numbers(
    State(state): State<AppState>,
    Query(query): Query<FormQuery>,
) -> Result<Json<FormNumberReport>, ApiError> {
    let used: Vec<i32> = sqlx::query_scalar(
        "SELECT form_no FROM sales_invoices WHERE form_no IS NOT NULL AND status <> 'draft'
         UNION ALL SELECT form_no FROM legacy_invoices WHERE form_no IS NOT NULL",
    )
    .fetch_all(&state.db)
    .await?;
    let voided: Vec<(i32, String, String)> = sqlx::query_as(
        "SELECT v.form_no, v.reason, u.display_name FROM void_forms v
           JOIN users u ON u.id = v.voided_by ORDER BY v.form_no",
    )
    .fetch_all(&state.db)
    .await?;
    let numbers: Vec<u32> = used.iter().filter_map(|n| u32::try_from(*n).ok()).collect();
    let mut seen = BTreeSet::new();
    let mut duplicates = BTreeSet::new();
    for n in &numbers {
        if !seen.insert(*n) {
            duplicates.insert(*n);
        }
    }
    let void_set: BTreeSet<u32> = voided
        .iter()
        .filter_map(|(n, ..)| u32::try_from(*n).ok())
        .collect();
    let all_min = seen.iter().chain(&void_set).min().copied().unwrap_or(1);
    let all_max = seen.iter().chain(&void_set).max().copied().unwrap_or(0);
    let from_no = query.from_no.unwrap_or(all_min);
    let to_no = query.to_no.unwrap_or(all_max);
    let gaps = (from_no..=to_no)
        .filter(|n| !seen.contains(n) && !void_set.contains(n))
        .take(1000)
        .collect();
    let start_no: Option<i32> = sqlx::query_scalar("SELECT start_no FROM form_start")
        .fetch_optional(&state.db)
        .await?;
    let next_form_no = next_form_no(&state.db).await?;
    Ok(Json(FormNumberReport {
        from_no,
        to_no,
        gaps,
        voided: voided
            .into_iter()
            .filter_map(|(n, reason, by)| {
                let form_no = u32::try_from(n).ok()?;
                (from_no..=to_no).contains(&form_no).then_some(VoidedForm {
                    form_no,
                    reason,
                    voided_by: by,
                })
            })
            .collect(),
        duplicates: duplicates.into_iter().collect(),
        next_form_no,
        start_no: start_no.and_then(|n| u32::try_from(n).ok()),
    }))
}

/// Kullanılan en büyük matbu numara (kesilmiş, iptal edilmiş ya da taslakta yazılmış fatura,
/// boşa giden form, eski arşiv); hiç yoksa 0.
async fn highest_form_no(db: &sqlx::PgPool) -> Result<i32, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT greatest(coalesce((SELECT max(form_no) FROM sales_invoices WHERE form_no IS NOT NULL), 0),
                         coalesce((SELECT max(form_no) FROM void_forms), 0),
                         -- Eski programdan devralınan arşiv (geçiş).
                         coalesce((SELECT max(form_no) FROM legacy_invoices), 0))",
    )
    .fetch_one(db)
    .await?)
}

/// Faturayı keserken önerilen matbu no: kullanılan en büyük numaranın bir fazlası; yönetici
/// ilk matbu numarayı yazdıysa ondan küçük olmaz.
pub async fn next_form_no(db: &sqlx::PgPool) -> Result<u32, ApiError> {
    let start: Option<i32> = sqlx::query_scalar("SELECT start_no FROM form_start")
        .fetch_optional(db)
        .await?;
    let next = (highest_form_no(db).await? + 1).max(start.unwrap_or(1));
    Ok(u32::try_from(next).unwrap_or(1))
}

/// İlk matbu no: yeni ofiste eldeki formların ilk numarası. Kullanılan bir numaradan küçük ya
/// da ona eşit olamaz (o numaralar zaten geçti).
async fn set_form_start(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<FormStartInput>,
) -> Result<Json<FormNumberReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let start = i32::try_from(input.start_no).unwrap_or(0);
    if start == 0 {
        return Err(ApiError::field("start_no", "Matbu numarayı yazın."));
    }
    let highest = highest_form_no(&state.db).await?;
    if start <= highest {
        return Err(ApiError::field(
            "start_no",
            &format!(
                "{highest} numaralı form kullanıldı; sıradaki matbu no zaten {}. Daha büyük bir \
                 numara yazın.",
                highest + 1
            ),
        ));
    }
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO form_start (id, start_no, set_by) VALUES (1, $1, $2)
         ON CONFLICT (id) DO UPDATE SET start_no = EXCLUDED.start_no, set_at = now(),
                                        set_by = EXCLUDED.set_by",
    )
    .bind(start)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: "form_start",
            entity_id: None,
            summary: format!("İlk matbu no: {start}"),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    form_numbers(
        State(state),
        Query(FormQuery {
            from_no: None,
            to_no: None,
        }),
    )
    .await
}
