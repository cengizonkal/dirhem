//! Ana ekran panosu (Faz 4 3.7): `GET /api/v1/dashboard`.
//!
//! Bu ayın cirosu (EUR), brüt kârı (yalnızca `cost.view`), son 12 ayın aynı sayıları, bugünkü
//! kurlar ve son gece yedeğinin durumu. Vadesi geçen alacaklar, SKT ve kritik stok kartları
//! kendi uçlarından gelir.

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, Dashboard, DashboardMonth, Permission};
use dirhem_domain::Currency;
use rust_decimal::Decimal;
use time::Date;

use crate::error::ApiError;
use crate::{AppState, payments, period_end, rates, weekly};

/// "Son 12 ay" grafiğindeki ay sayısı.
const MONTHS: usize = 12;

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/v1/dashboard", get(dashboard))
}

async fn dashboard(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Dashboard>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let today = payments::today(&mut connection).await?;
    let month_start = today.replace_day(1).unwrap_or(today);
    let sees_cost = user.can(Permission::CostView);
    // Son 12 ay, eskiden yeniye; sonuncusu bu ay.
    let mut starts = vec![month_start];
    for _ in 1..MONTHS {
        let first = starts[starts.len() - 1];
        let previous = first.previous_day().unwrap_or(first);
        starts.push(previous.replace_day(1).unwrap_or(previous));
    }
    starts.reverse();
    // Ciro raporuyla aynı tanım: 600 satırları, EUR karşılığı işlem günü kuruyla; iptal edilen
    // faturanın ters fişi de aynı güne düştüğü için kendiliğinden çıkar. Maliyet 621'den; yıl
    // sonu kapanış fişi sayılmaz (kâr/zarar raporundaki gibi). Geçiş öncesi satışlar (eski
    // program, `legacy_invoice`) da girer.
    let sums: Vec<(Date, Decimal, Decimal)> = sqlx::query_as(
        "SELECT date_trunc('month', e.entry_date)::date,
                coalesce(-sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END)
                         FILTER (WHERE a.code LIKE '600%'
                                  AND e.source_type IN ('sales_invoice', 'legacy_invoice')), 0),
                coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END)
                         FILTER (WHERE l.account_id = (SELECT account_id FROM posting_rules
                                                        WHERE rule_key = 'cogs')), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.entry_date BETWEEN $1 AND $2 AND e.source_type <> $3
          GROUP BY 1",
    )
    .bind(starts[0])
    .bind(today)
    .bind(period_end::CLOSING_SOURCE)
    .fetch_all(&mut *connection)
    .await?;
    let months: Vec<DashboardMonth> = starts
        .iter()
        .map(|&month| {
            let (turnover_eur, cogs_eur) = sums
                .iter()
                .find(|(start, _, _)| *start == month)
                .map_or((Decimal::ZERO, Decimal::ZERO), |(_, turnover, cogs)| {
                    (*turnover, *cogs)
                });
            DashboardMonth {
                month,
                turnover_eur,
                gross_profit_eur: sees_cost.then_some(turnover_eur - cogs_eur),
            }
        })
        .collect();
    let (turnover_eur, gross_profit_eur) = months.last().map_or((Decimal::ZERO, None), |this| {
        (this.turnover_eur, this.gross_profit_eur)
    });
    let invoice_count: i64 = sqlx::query_scalar(
        "SELECT (SELECT count(*) FROM sales_invoices
                  WHERE status = 'posted' AND invoice_date BETWEEN $1 AND $2)
              + (SELECT count(*) FROM journal_entries e
                  WHERE e.source_type = 'legacy_invoice' AND e.reverses_id IS NULL
                    AND e.entry_date BETWEEN $1 AND $2
                    AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id))",
    )
    .bind(month_start)
    .bind(today)
    .fetch_one(&mut *connection)
    .await?;
    let backup = weekly::backup_status(&mut connection, state.backup_dir.as_deref()).await?;
    drop(connection);
    let mut today_rates = Vec::new();
    for currency in [Currency::Eur, Currency::Usd] {
        // Kur yoksa (henüz çekilmemiş) pano yine açılır; kur uyarısı ayrı.
        if let Ok(rate) = rates::rate_for(&state.db, today, currency).await {
            today_rates.push(rate);
        }
    }
    Ok(Json(Dashboard {
        today,
        month_start,
        turnover_eur,
        invoice_count: u32::try_from(invoice_count).unwrap_or_default(),
        gross_profit_eur,
        months,
        rates: today_rates,
        backup,
    }))
}
