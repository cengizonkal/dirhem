//! Haftalık otomatik özet (PLAN.md 6.10; Faz 3 3.4).
//!
//! Her pazartesi sabahı systemd zamanlayıcısı `dirhem-server weekly-report` alt komutunu
//! çağırır (`deploy/pi/dirhem-weekly@.timer`); yönetici "Şimdi üret" ile istediği an da
//! üretebilir. Özet `weekly_reports` tablosuna haftanın pazartesisiyle yazılır; aynı hafta
//! yeniden üretilirse kayıt yenilenir (tek kayıt kalır).
//!
//! İçerik (taslak, kullanımla değişebilir): geçen haftanın (pazartesi–pazar) cirosu ve
//! tahsilatları, brüt kâr (yalnızca `cost.view`), vadesi geçen ve bu hafta dolacak alacaklar,
//! vadesi dolan çekler, SKT uyarıları, kritik stok, iptal edilen faturalar, stoğu bekleyen
//! satışlar ve son yedeğin durumu. Saklanan içerik bütündür; kâr, cevap verilirken izne göre
//! çıkarılır.

use std::collections::BTreeMap;
use std::path::Path as FsPath;
use std::time::SystemTime;

use axum::extract::{Path, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    BackupState, BackupStatus, CurrencyTotal, CurrentUser, DiskSpace, DocumentKind,
    GenerateWeeklyReport, PaymentDirection, Permission, Totals, WeeklyCancellation, WeeklyCheque,
    WeeklyLot, WeeklyLowStock, WeeklyPendingSale, WeeklyProfit, WeeklyReceivable, WeeklyReport,
    WeeklyReportSummary,
};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use sqlx::{PgConnection, PgPool};
use time::{Date, Duration};
use uuid::Uuid;

use crate::cash::{currency_of, internal};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, payments, settings};

/// `job_runs` tablosundaki iş adı.
pub const JOB: &str = "weekly.report";

/// Bu kadar saatten eski yedek "eski" sayılır (gece yedeği her gün 02:30'da).
const BACKUP_STALE_HOURS: i64 = 36;

/// Firmanın saat dilimi (SQL ifadesi).
const TZ: &str = "coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia')";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/weekly-reports", get(list))
        .route("/api/v1/weekly-reports/generate", post(generate_now))
        .route("/api/v1/weekly-reports/{week_start}", get(one))
}

/// Tarihin haftasının pazartesisi.
pub fn week_of(date: Date) -> Date {
    date - Duration::days(i64::from(date.weekday().number_days_from_monday()))
}

/// Vade ve SKT hesaplarının günü: bugün özetin haftasındaysa bugün, değilse pazartesi (geçmiş
/// bir hafta yeniden üretiliyordur).
pub fn as_of(week_start: Date, today: Date) -> Date {
    if today >= week_start && today < week_start + Duration::days(7) {
        today
    } else {
        week_start
    }
}

/// Firmanın saat dilimine göre bugün.
async fn today(connection: &mut PgConnection) -> Result<Date, ApiError> {
    Ok(sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT (now() AT TIME ZONE {TZ})::date"
    )))
    .fetch_one(connection)
    .await?)
}

// ---------------------------------------------------------------------------
// Yedek
// ---------------------------------------------------------------------------

/// Yedek dizinindeki en yeni yedek dosyası (`*.dump`; yarım kalan `.partial` sayılmaz): adı
/// ve değişme zamanı. Dizinde yedek yoksa `None`.
pub fn newest_backup(dir: &FsPath) -> std::io::Result<Option<(String, SystemTime)>> {
    let mut newest: Option<(String, SystemTime)> = None;
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let name = entry.file_name().to_string_lossy().into_owned();
        if !name.ends_with(".dump") {
            continue;
        }
        let metadata = entry.metadata()?;
        if !metadata.is_file() {
            continue;
        }
        let modified = metadata.modified()?;
        if newest.as_ref().is_none_or(|(_, time)| modified > *time) {
            newest = Some((name, modified));
        }
    }
    Ok(newest)
}

/// Yedeğin yaşına göre durumu.
pub fn backup_state(age_hours: Option<i64>, found: bool) -> BackupState {
    match (found, age_hours) {
        (false, _) => BackupState::Missing,
        (true, Some(hours)) if hours <= BACKUP_STALE_HOURS => BackupState::Ok,
        (true, _) => BackupState::Stale,
    }
}

/// Dizinin bulunduğu diskin boş ve toplam yeri. Boş yer, root olmayan kullanıcının
/// yazabileceği kısımdır (`df`'nin "Avail" sütunu).
pub fn disk_space(dir: &FsPath) -> std::io::Result<DiskSpace> {
    let stat = rustix::fs::statvfs(dir)?;
    Ok(DiskSpace {
        free_bytes: stat.f_bavail.saturating_mul(stat.f_frsize),
        total_bytes: stat.f_blocks.saturating_mul(stat.f_frsize),
    })
}

/// Son yedeğin durumu ve yedek diskinin doluluğu: haftalık özet ve ana ekran panosu.
pub async fn backup_status(
    connection: &mut PgConnection,
    dir: Option<&FsPath>,
) -> Result<BackupStatus, ApiError> {
    let Some(dir) = dir else {
        return Ok(BackupStatus::default());
    };
    let disk = match disk_space(dir) {
        Ok(disk) => Some(disk),
        Err(error) => {
            tracing::warn!("diskin boş yeri okunamadı ({}): {error}", dir.display());
            None
        }
    };
    let newest = match newest_backup(dir) {
        Ok(newest) => newest,
        Err(error) => {
            tracing::warn!("yedek dizini okunamadı ({}): {error}", dir.display());
            return Ok(BackupStatus {
                disk,
                ..BackupStatus::default()
            });
        }
    };
    let Some((name, modified)) = newest else {
        return Ok(BackupStatus {
            state: BackupState::Missing,
            disk,
            ..BackupStatus::default()
        });
    };
    let seconds = modified
        .duration_since(SystemTime::UNIX_EPOCH)
        .map(|d| i64::try_from(d.as_secs()).unwrap_or_default())
        .unwrap_or_default();
    let age_hours = SystemTime::now()
        .duration_since(modified)
        .map(|d| i64::try_from(d.as_secs() / 3600).unwrap_or_default())
        .unwrap_or_default();
    let at: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_char(to_timestamp($1::bigint) AT TIME ZONE {TZ}, 'DD.MM.YYYY HH24:MI')"
    )))
    .bind(seconds)
    .fetch_one(connection)
    .await?;
    Ok(BackupStatus {
        state: backup_state(Some(age_hours), true),
        last_backup_at: Some(at),
        file_name: Some(name),
        age_hours: Some(age_hours),
        disk,
    })
}

// ---------------------------------------------------------------------------
// Özetin hesaplanması
// ---------------------------------------------------------------------------

fn totals(rows: impl IntoIterator<Item = (Currency, Decimal, Decimal, u32)>) -> Totals {
    let mut by: BTreeMap<&'static str, CurrencyTotal> = BTreeMap::new();
    for (currency, amount, amount_eur, count) in rows {
        let total = by.entry(currency.code()).or_insert(CurrencyTotal {
            currency,
            amount: Decimal::ZERO,
            amount_eur: Decimal::ZERO,
            count: 0,
        });
        total.amount += amount;
        total.amount_eur += amount_eur;
        total.count += count;
    }
    let by_currency: Vec<CurrencyTotal> = by.into_values().collect();
    Totals {
        total_eur: by_currency.iter().map(|t| t.amount_eur).sum(),
        count: by_currency.iter().map(|t| t.count).sum(),
        by_currency,
    }
}

fn count_of(n: i64) -> u32 {
    u32::try_from(n).unwrap_or_default()
}

/// Geçen haftanın cirosu: kesinleşmiş (bugün iptal edilmemiş) faturalar, KDV hariç. EUR
/// karşılığı faturanın fişindeki gelir satırlarından.
async fn sales(connection: &mut PgConnection, from: Date, to: Date) -> Result<Totals, ApiError> {
    let rows: Vec<(String, i64, Decimal, Decimal)> = sqlx::query_as(
        "SELECT i.currency, count(*), sum(i.net_amount), coalesce(sum(r.eur), 0)
           FROM sales_invoices i
           LEFT JOIN LATERAL (
                SELECT sum(CASE WHEN l.credit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END) AS eur
                  FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
                 WHERE e.source_type = 'sales_invoice' AND e.source_id = i.id
                   AND e.reverses_id IS NULL
                   AND l.account_id = (SELECT account_id FROM posting_rules
                                        WHERE rule_key = 'sales.revenue')) r ON true
          WHERE i.status = 'posted' AND i.invoice_date BETWEEN $1 AND $2
          GROUP BY i.currency",
    )
    .bind(from)
    .bind(to)
    .fetch_all(connection)
    .await?;
    Ok(totals(
        rows.into_iter()
            .map(|(currency, count, amount, eur)| {
                Ok((currency_of(&currency)?, amount, eur, count_of(count)))
            })
            .collect::<Result<Vec<_>, ApiError>>()?,
    ))
}

/// Brüt kâr: ciro − satılan malın maliyeti (faturaların fişlerindeki 621 satırları; stoğu
/// bekleyen satırlar eşlenince yazılır).
async fn profit(
    connection: &mut PgConnection,
    from: Date,
    to: Date,
    revenue_eur: Decimal,
) -> Result<WeeklyProfit, ApiError> {
    let cost_eur: Decimal = sqlx::query_scalar(
        "SELECT coalesce(sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END), 0)
           FROM sales_invoices i
           JOIN journal_entries e ON e.source_type = 'sales_invoice' AND e.source_id = i.id
                                 AND e.reverses_id IS NULL
           JOIN journal_lines l ON l.entry_id = e.id
          WHERE i.status = 'posted' AND i.invoice_date BETWEEN $1 AND $2
            AND l.account_id = (SELECT account_id FROM posting_rules WHERE rule_key = 'cogs')",
    )
    .bind(from)
    .bind(to)
    .fetch_one(&mut *connection)
    .await?;
    let unmatched: i64 = sqlx::query_scalar(
        "SELECT count(*) FROM pending_sales ps JOIN sales_invoices i ON i.id = ps.invoice_id
          WHERE i.invoice_date BETWEEN $1 AND $2",
    )
    .bind(from)
    .bind(to)
    .fetch_one(connection)
    .await?;
    Ok(WeeklyProfit {
        revenue_eur,
        cost_eur,
        profit_eur: revenue_eur - cost_eur,
        unmatched_lines: count_of(unmatched),
    })
}

async fn collections(
    connection: &mut PgConnection,
    from: Date,
    to: Date,
) -> Result<Totals, ApiError> {
    let rows: Vec<(String, i64, Decimal, Decimal)> = sqlx::query_as(
        "SELECT currency, count(*), sum(amount), sum(amount_eur) FROM payments
          WHERE direction = 'in' AND status = 'posted' AND payment_date BETWEEN $1 AND $2
          GROUP BY currency",
    )
    .bind(from)
    .bind(to)
    .fetch_all(connection)
    .await?;
    Ok(totals(
        rows.into_iter()
            .map(|(currency, count, amount, eur)| {
                Ok((currency_of(&currency)?, amount, eur, count_of(count)))
            })
            .collect::<Result<Vec<_>, ApiError>>()?,
    ))
}

/// Vadesi geçen ve bu hafta (özet günü – pazar) dolacak alacaklar.
async fn receivables(
    connection: &mut PgConnection,
    as_of: Date,
    week_end: Date,
) -> Result<(Vec<WeeklyReceivable>, Vec<WeeklyReceivable>), ApiError> {
    let documents =
        payments::open_documents(connection, PaymentDirection::In, None, None, false).await?;
    let mut overdue = Vec::new();
    let mut due = Vec::new();
    for document in documents {
        if document.due_date > week_end {
            continue;
        }
        let item = WeeklyReceivable {
            document_id: document.id,
            is_invoice: document.kind == DocumentKind::SalesInvoice,
            document_no: document.document_no,
            party_id: document.party_id,
            party_name: document.party_name,
            due_date: document.due_date,
            overdue_days: (as_of - document.due_date).whole_days() as i32,
            currency: document.currency,
            open_amount: document.open.original.amount(),
            open_eur: document.open.eur_amount.amount(),
        };
        if item.due_date < as_of {
            overdue.push(item);
        } else {
            due.push(item);
        }
    }
    overdue.sort_by_key(|item| std::cmp::Reverse(item.overdue_days));
    Ok((overdue, due))
}

fn receivable_totals(items: &[WeeklyReceivable]) -> Totals {
    totals(
        items
            .iter()
            .map(|i| (i.currency, i.open_amount, i.open_eur, 1)),
    )
}

async fn cheques(
    connection: &mut PgConnection,
    week_end: Date,
) -> Result<Vec<WeeklyCheque>, ApiError> {
    let rows: Vec<(Uuid, String, String, String, Date, String, Decimal)> = sqlx::query_as(
        "SELECT c.id, c.cheque_no, c.bank_name, p.name, c.due_date, c.currency, c.amount
           FROM cheques c
           JOIN parties p ON p.id = c.party_id
           JOIN payments pay ON pay.cheque_id = c.id AND pay.direction = 'in'
          WHERE pay.status = 'posted' AND c.status = 'portfolio' AND c.due_date <= $1
          ORDER BY c.due_date, c.bank_name, c.cheque_no",
    )
    .bind(week_end)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(
            |(cheque_id, cheque_no, bank_name, party_name, due_date, currency, amount)| {
                Ok(WeeklyCheque {
                    cheque_id,
                    cheque_no,
                    bank_name,
                    party_name,
                    due_date,
                    currency: currency_of(&currency)?,
                    amount,
                })
            },
        )
        .collect()
}

async fn expiring_lots(
    connection: &mut PgConnection,
    as_of: Date,
    largest: u32,
) -> Result<Vec<WeeklyLot>, ApiError> {
    let rows: Vec<(Uuid, Uuid, String, Date, i32, i32)> = sqlx::query_as(
        "SELECT l.id, l.product_id, p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                l.expiry_date, l.expiry_date - $1, b.quantity
           FROM lots l
           JOIN lot_balances b ON b.lot_id = l.id
           JOIN products p ON p.id = l.product_id
          WHERE b.quantity > 0 AND l.expiry_date IS NOT NULL AND l.expiry_date - $1 <= $2
          ORDER BY l.expiry_date, p.name COLLATE \"tr-x-icu\"",
    )
    .bind(as_of)
    .bind(i32::try_from(largest).unwrap_or(i32::MAX))
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(lot_id, product_id, product, expiry_date, days_left, quantity)| WeeklyLot {
                lot_id,
                product_id,
                product,
                expiry_date,
                days_left,
                quantity: u32::try_from(quantity).unwrap_or_default(),
            },
        )
        .collect())
}

async fn low_stock(
    connection: &mut PgConnection,
    as_of: Date,
) -> Result<Vec<WeeklyLowStock>, ApiError> {
    let rows: Vec<(Uuid, String, i64, i32)> = sqlx::query_as(
        "SELECT p.id, p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code,
                coalesce(sum(b.quantity) FILTER (WHERE l.expiry_date IS NULL OR l.expiry_date >= $1), 0)::bigint,
                p.reorder_level
           FROM products p
           LEFT JOIN lots l ON l.product_id = p.id
           LEFT JOIN lot_balances b ON b.lot_id = l.id
          WHERE p.reorder_level IS NOT NULL AND p.is_active AND p.kind = 'goods'
          GROUP BY p.id
         HAVING coalesce(sum(b.quantity) FILTER (WHERE l.expiry_date IS NULL OR l.expiry_date >= $1), 0)
                < p.reorder_level
          ORDER BY p.name COLLATE \"tr-x-icu\"",
    )
    .bind(as_of)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(product_id, product, on_hand, level)| WeeklyLowStock {
            product_id,
            product,
            on_hand: count_of(on_hand),
            reorder_level: u32::try_from(level).unwrap_or_default(),
        })
        .collect())
}

/// Geçen hafta (firmanın saatine göre) iptal edilen satış ve alış faturaları.
async fn cancellations(
    connection: &mut PgConnection,
    from: Date,
    to: Date,
) -> Result<Vec<WeeklyCancellation>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        bool,
        String,
        String,
        Date,
        Date,
        String,
        String,
        String,
        Decimal,
    )> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "SELECT i.id, true, i.invoice_no, c.name, i.invoice_date,
                    (i.cancelled_at AT TIME ZONE {TZ})::date AS cancelled_on, u.display_name,
                    i.cancel_reason, i.currency, i.gross_amount
               FROM sales_invoices i
               JOIN parties c ON c.id = i.customer_id
               JOIN users u ON u.id = i.cancelled_by
              WHERE i.status = 'cancelled'
                AND (i.cancelled_at AT TIME ZONE {TZ})::date BETWEEN $1 AND $2
             UNION ALL
             SELECT i.id, false, i.supplier_invoice_no, s.name, i.invoice_date,
                    (i.cancelled_at AT TIME ZONE {TZ})::date, u.display_name, i.cancel_reason,
                    i.currency, i.gross_amount
               FROM purchase_invoices i
               JOIN parties s ON s.id = i.supplier_id
               JOIN users u ON u.id = i.cancelled_by
              WHERE i.status = 'cancelled'
                AND (i.cancelled_at AT TIME ZONE {TZ})::date BETWEEN $1 AND $2
              ORDER BY 6, 3"
    )))
    .bind(from)
    .bind(to)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(
            |(id, is_sale, no, party, date, cancelled_on, by, reason, currency, gross)| {
                Ok(WeeklyCancellation {
                    document_id: id,
                    is_sale,
                    document_no: no,
                    party_name: party,
                    document_date: date,
                    cancelled_on,
                    cancelled_by: by,
                    reason,
                    currency: currency_of(&currency)?,
                    gross_amount: gross,
                })
            },
        )
        .collect()
}

async fn pending_sales(connection: &mut PgConnection) -> Result<Vec<WeeklyPendingSale>, ApiError> {
    let rows: Vec<(Uuid, String, Date, String, String, i64)> = sqlx::query_as(
        "SELECT ps.invoice_id, i.invoice_no, i.invoice_date, c.name,
                p.name || coalesce(' · ' || p.brand, '') || ' · ' || p.code, ps.open_quantity
           FROM pending_sales ps
           JOIN sales_invoices i ON i.id = ps.invoice_id
           JOIN parties c ON c.id = i.customer_id
           JOIN products p ON p.id = ps.product_id
          ORDER BY i.invoice_date, i.invoice_no",
    )
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(invoice_id, invoice_no, invoice_date, customer_name, product, open)| {
                WeeklyPendingSale {
                    invoice_id,
                    invoice_no,
                    invoice_date,
                    customer_name,
                    product,
                    open_quantity: count_of(open),
                }
            },
        )
        .collect())
}

/// Özeti hesaplar ve saklar. `date` verilirse o tarihin haftası, yoksa bugünün haftası.
/// Aynı hafta için var olan kayıt yenilenir.
pub async fn generate(
    db: &PgPool,
    date: Option<Date>,
    backup_dir: Option<&FsPath>,
) -> Result<WeeklyReport, ApiError> {
    let warn_days = settings::load(db).await?.fields.expiry_warn_days;
    let mut tx = db.begin().await?;
    let today = today(&mut tx).await?;
    let week_start = week_of(date.unwrap_or(today));
    let period_start = week_start - Duration::days(7);
    let period_end = week_start - Duration::days(1);
    let week_end = week_start + Duration::days(6);
    let as_of = as_of(week_start, today);

    let sales = sales(&mut tx, period_start, period_end).await?;
    let profit = profit(&mut tx, period_start, period_end, sales.total_eur).await?;
    let collections = collections(&mut tx, period_start, period_end).await?;
    let (overdue, due_this_week) = receivables(&mut tx, as_of, week_end).await?;
    let mut warn_days = warn_days;
    warn_days.sort_unstable_by_key(|days| std::cmp::Reverse(*days));
    let largest = warn_days.first().copied().unwrap_or(180);
    let generated_at: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_char(now() AT TIME ZONE {TZ}, 'DD.MM.YYYY HH24:MI')"
    )))
    .fetch_one(&mut *tx)
    .await?;
    let report = WeeklyReport {
        week_start,
        period_start,
        period_end,
        as_of,
        generated_at,
        overdue_totals: receivable_totals(&overdue),
        due_this_week_totals: receivable_totals(&due_this_week),
        sales,
        collections,
        profit: Some(profit),
        overdue,
        due_this_week,
        cheques_due: cheques(&mut tx, week_end).await?,
        expiring_lots: expiring_lots(&mut tx, as_of, largest).await?,
        expiry_warn_days: warn_days,
        low_stock: low_stock(&mut tx, as_of).await?,
        cancellations: cancellations(&mut tx, period_start, period_end).await?,
        pending_sales: pending_sales(&mut tx).await?,
        backup: backup_status(&mut tx, backup_dir).await?,
    };
    let content = serde_json::to_value(&report).map_err(internal)?;
    sqlx::query(
        "INSERT INTO weekly_reports (week_start, generated_at, content) VALUES ($1, now(), $2)
         ON CONFLICT (week_start) DO UPDATE SET generated_at = now(), content = EXCLUDED.content",
    )
    .bind(week_start)
    .bind(content)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(report)
}

/// Zamanlanmış çalıştırma (alt komut): özeti üretir, sonucu `job_runs`'a yazar.
pub async fn run_job(
    db: &PgPool,
    date: Option<Date>,
    backup_dir: Option<&FsPath>,
) -> Result<String, ApiError> {
    let result = generate(db, date, backup_dir).await;
    let (ok, message) = match &result {
        Ok(report) => (
            true,
            format!(
                "Haftalık özet hazırlandı: {}–{}",
                format::date(report.period_start),
                format::date(report.period_end)
            ),
        ),
        Err(error) => (false, format!("Haftalık özet hazırlanamadı: {error}")),
    };
    sqlx::query("INSERT INTO job_runs (job, ok, message) VALUES ($1, $2, $3)")
        .bind(JOB)
        .bind(ok)
        .bind(&message)
        .execute(db)
        .await?;
    result.map(|_| message)
}

// ---------------------------------------------------------------------------
// Uçlar
// ---------------------------------------------------------------------------

/// Kullanıcının göreceği hal: kâr yalnızca `cost.view` iznine.
fn for_user(mut report: WeeklyReport, user: &CurrentUser) -> WeeklyReport {
    if !user.can(Permission::CostView) {
        report.profit = None;
    }
    report
}

async fn list(State(state): State<AppState>) -> Result<Json<Vec<WeeklyReportSummary>>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let today = today(&mut connection).await?;
    let current = week_of(today);
    let rows: Vec<(Date, serde_json::Value)> = sqlx::query_as(
        "SELECT week_start, content FROM weekly_reports ORDER BY week_start DESC LIMIT 260",
    )
    .fetch_all(&mut *connection)
    .await?;
    rows.into_iter()
        .map(|(week_start, content)| {
            let report: WeeklyReport = serde_json::from_value(content).map_err(internal)?;
            Ok(WeeklyReportSummary {
                week_start,
                period_start: report.period_start,
                period_end: report.period_end,
                generated_at: report.generated_at,
                is_current: week_start == current,
                sales_eur: report.sales.total_eur,
                collections_eur: report.collections.total_eur,
                overdue_count: u32::try_from(report.overdue.len()).unwrap_or_default(),
            })
        })
        .collect::<Result<_, ApiError>>()
        .map(Json)
}

async fn one(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(week_start): Path<String>,
) -> Result<Json<WeeklyReport>, ApiError> {
    let date = input::parse_iso_date(&week_start)
        .ok_or_else(|| ApiError::field("week_start", "Tarih YYYY-AA-GG biçiminde olmalı."))?;
    let content: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT content FROM weekly_reports WHERE week_start = $1")
            .bind(week_of(date))
            .fetch_optional(&state.db)
            .await?;
    let report: WeeklyReport =
        serde_json::from_value(content.ok_or(ApiError::NotFound)?).map_err(internal)?;
    Ok(Json(for_user(report, &user)))
}

/// "Şimdi üret": yönetici (firma ayarları izni) bu haftanın özetini yeniden hazırlar.
async fn generate_now(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(request): ApiJson<GenerateWeeklyReport>,
) -> Result<Json<WeeklyReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let report = generate(&state.db, request.date, state.backup_dir.as_deref()).await?;
    let mut connection = state.db.acquire().await?;
    audit::record(
        &mut connection,
        &user,
        audit::Entry {
            action: "create",
            entity_type: "weekly_report",
            entity_id: None,
            summary: format!(
                "Haftalık özet üretildi: {}–{}",
                format::date(report.period_start),
                format::date(report.period_end)
            ),
            changes: None,
        },
    )
    .await?;
    Ok(Json(for_user(report, &user)))
}

#[cfg(test)]
mod tests {
    use time::{Month, Weekday};

    use super::*;

    fn day(month: Month, day: u8) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    #[test]
    fn a_week_starts_on_monday() {
        // 24.11.2026 salı; haftası 23.11 pazartesi.
        assert_eq!(day(Month::November, 24).weekday(), Weekday::Tuesday);
        assert_eq!(week_of(day(Month::November, 24)), day(Month::November, 23));
        assert_eq!(week_of(day(Month::November, 23)), day(Month::November, 23));
        assert_eq!(week_of(day(Month::November, 29)), day(Month::November, 23));
        assert_eq!(week_of(day(Month::December, 1)), day(Month::November, 30));
    }

    #[test]
    fn the_reference_day_is_today_within_the_week() {
        let monday = day(Month::November, 23);
        assert_eq!(
            as_of(monday, day(Month::November, 25)),
            day(Month::November, 25)
        );
        assert_eq!(
            as_of(monday, day(Month::November, 29)),
            day(Month::November, 29)
        );
        // Geçmiş bir hafta yeniden üretiliyor.
        assert_eq!(as_of(monday, day(Month::December, 2)), monday);
    }

    #[test]
    fn the_newest_dump_is_the_last_backup() {
        let dir = std::env::temp_dir().join(format!("dirhem-backup-test-{}", Uuid::now_v7()));
        std::fs::create_dir_all(&dir).unwrap();
        assert_eq!(newest_backup(&dir).unwrap(), None);
        let old = dir.join("dirhem-20261122-023000.dump");
        std::fs::write(&old, b"x").unwrap();
        let older_time = SystemTime::now() - std::time::Duration::from_secs(3 * 86_400);
        std::fs::File::options()
            .write(true)
            .open(&old)
            .unwrap()
            .set_modified(older_time)
            .unwrap();
        std::fs::write(dir.join("dirhem-20261124-023000.dump"), b"x").unwrap();
        // Yarım kalan yedek ve başka dosyalar sayılmaz.
        std::fs::write(dir.join("dirhem-20261125-023000.dump.partial"), b"x").unwrap();
        std::fs::write(dir.join("files.tar.gz"), b"x").unwrap();
        let (name, _) = newest_backup(&dir).unwrap().unwrap();
        assert_eq!(name, "dirhem-20261124-023000.dump");
        std::fs::remove_dir_all(&dir).unwrap();
        assert!(newest_backup(&dir).is_err());
    }

    #[test]
    fn the_disk_space_of_a_directory_is_read() {
        let disk = disk_space(&std::env::temp_dir()).unwrap();
        assert!(disk.total_bytes > 0);
        assert!(disk.free_bytes <= disk.total_bytes);
        assert!(disk_space(FsPath::new("/boyle-bir-dizin-yok")).is_err());
    }

    #[test]
    fn an_old_backup_is_stale() {
        assert_eq!(backup_state(Some(3), true), BackupState::Ok);
        assert_eq!(backup_state(Some(36), true), BackupState::Ok);
        assert_eq!(backup_state(Some(37), true), BackupState::Stale);
        assert_eq!(backup_state(None, false), BackupState::Missing);
    }
}
