//! Dönem sonu (Faz 5 3.3 ve 3.5): kur değerlemesi ve yıl sonu kapanışı. Yalnızca dönem kilidi
//! izni olan (yönetici) görür ve yapar; ikisi de önizlemelidir, kesinleşince değişmez ve
//! değişiklik geçmişine düşer.
//!
//! **Kur değerlemesi:** seçilen günün akşamındaki dövizli parasal bakiyeler (hesap, cari ve
//! para birimi bazında) o günün kuruyla (firmanın kur türü ve günü ayarıyla, `rates::rate_for`)
//! TL'ye çevrilir; defterdeki TL ile farkı 646 / 656'ya, mali borçlarda (30/40 grubu) zararı
//! finansman giderine (780) yazılır. Hangi hesapların değerlendiği
//! ayardır (`company_settings.fx_revaluation_groups`: hesap kodu önekleri; varsayılan
//! Tekdüzen'in parasal grupları). Yeni açılan dövizli bir hesap (ör. 300 Banka Kredileri)
//! grubuna göre kendiliğinden girer.
//!
//! Değerleme fişiyle birlikte ertesi gün tarihli ters kaydı da yazılır. Tahsilat ve ödemeler
//! kur farkını belgenin (faturanın, çekin) defter değerinden hesaplar; değerleme farkı cari
//! hesapta kalsaydı sonraki tahsilatta aynı fark ikinci kez yazılırdı. Ters kayıt dönem
//! sonundaki bakiyeyi doğru gösterir, ertesi gün defteri belge değerlerine döndürür.
//!
//! **Yıl sonu kapanışı** (KKTC Tek Düzen Hesap Planı Kılavuzu, 7/A seçeneği): 7 grubundaki
//! giderler yansıtma hesaplarıyla 6 grubuna aktarılır (`cost_transfers`: 760 → 761 → 631 …) ve
//! 7 grubu kapanır; gelir ve gider hesapları 690'a, 690 692'ye, 692 de 590'a (kâr) ya da 591'e
//! (zarar) kapatılır (31.12 tarihli en çok beş fiş). Yeni yılın ilk günü 590 / 591'in bakiyesi
//! 570 Geçmiş Yıllar Kârları'na / 580 Geçmiş Yıllar Zararları'na devreder (01.01 tarihli fiş,
//! kaynağı [`CARRY_SOURCE`]): 590 yalnız dönemin kârını gösterir. Bilanço hesapları için ayrı kapanış ve açılış fişi
//! yazılmaz: bakiyeler yevmiyeden birikimli hesaplanır (cari, kasa, parti, açık kalem), yeni
//! yılın devri kapanış sonrası bakiyedir. Böylece açık kalemler, belge değerleri, ekstre devri ve
//! parti maliyetleri yıl dönümünden etkilenmez. Devreden bakiyeler önizlemede listelenir.
//! Kapanınca 31.12 ve öncesi kilitlenir; kilit kapanış gününden geriye alınamaz.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CarriedBalance, ClosingAccount, CurrentUser, Environment, PeriodEndSettings, Permission,
    RateKind, Revaluation, RevaluationInput, RevaluationLine, RevaluationPreview, RevaluationRate,
    YearEndInput, YearEndPreview,
};
use dirhem_domain::posting::{
    AccountRef, CostTransfer, ForeignBalance, FxRevaluation, JournalEntry, Post, ResultBalance,
    ResultCarryForward, RuleKey, Side, YearEndClosing,
};
use dirhem_domain::{Currency, ExchangeRate, Money, format};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::{PgConnection, PgPool};
use time::{Date, Month};
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::payments::today;
use crate::{AppState, audit, authz, input, ledger, rates, settings};

/// Değerleme fişlerinin ve ters kayıtlarının kaynağı; kaynak kimliği `fx_revaluations.id`.
pub const REVALUATION_SOURCE: &str = "fx_revaluation";
/// Kapanış fişlerinin kaynağı; kaynak kimliği `year_end_closings.id`.
pub const CLOSING_SOURCE: &str = "year_end_close";
/// Geçmiş yıllara devir fişinin kaynağı (yeni yılın ilk günü); kaynak kimliği
/// `year_end_closings.id`.
pub const CARRY_SOURCE: &str = "year_end_carry";
/// Kapanış hesaplarının kuralları (`posting_rules`): 690, 692, 590, 591, 570, 580.
const RESULT_RULE: &str = RuleKey::YearEndResult.as_str();
const NET_RULE: &str = RuleKey::YearEndNet.as_str();
const PROFIT_RULE: &str = RuleKey::YearEndProfit.as_str();
const LOSS_RULE: &str = RuleKey::YearEndLoss.as_str();
const RETAINED_PROFIT_RULE: &str = RuleKey::RetainedProfit.as_str();
const RETAINED_LOSS_RULE: &str = RuleKey::RetainedLoss.as_str();
/// Ayar satırı yoksa değerlenen gruplar (göçteki varsayılanla aynı).
const DEFAULT_GROUPS: [&str; 11] = [
    "10", "12", "13", "22", "23", "30", "32", "33", "40", "42", "43",
];

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/period-end/settings",
            get(get_settings).put(save_settings),
        )
        .route("/api/v1/period-end/revaluation", get(revaluation_preview))
        .route(
            "/api/v1/period-end/revaluations",
            get(list_revaluations).post(revalue),
        )
        .route("/api/v1/period-end/revaluations/{id}", get(one_revaluation))
        .route(
            "/api/v1/period-end/revaluations/{id}/cancel",
            post(cancel_revaluation),
        )
        .route(
            "/api/v1/period-end/year-end",
            get(year_end_preview).post(close_year),
        )
}

// ---------------------------------------------------------------------------
// Ortak yardımcılar
// ---------------------------------------------------------------------------

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

fn try_money(value: Decimal) -> String {
    format!("{} TL", format::decimal(value, 2))
}

/// En son kapanan yılın kapanış günü: bu gün ve öncesine kayıt atılamaz, dönem kilidi bu
/// günden geriye alınamaz.
pub async fn closed_through(connection: &mut PgConnection) -> Result<Option<Date>, ApiError> {
    Ok(
        sqlx::query_scalar("SELECT max(closing_date) FROM year_end_closings")
            .fetch_one(connection)
            .await?,
    )
}

/// Değerlenen hesap grupları (kod önekleri).
async fn account_groups(connection: &mut PgConnection) -> Result<Vec<String>, ApiError> {
    let groups: Option<Vec<String>> =
        sqlx::query_scalar("SELECT fx_revaluation_groups FROM company_settings")
            .fetch_optional(connection)
            .await?;
    Ok(groups.unwrap_or_else(|| DEFAULT_GROUPS.iter().map(|g| (*g).to_owned()).collect()))
}

fn year_end(year: i32) -> Result<Date, ApiError> {
    Date::from_calendar_date(year, Month::December, 31)
        .map_err(|_| ApiError::field("year", "Geçersiz yıl."))
}

#[derive(Deserialize)]
pub struct DateQuery {
    date: Option<String>,
}

#[derive(Deserialize)]
pub struct YearQuery {
    year: Option<i32>,
}

// ---------------------------------------------------------------------------
// Ayar: değerlenen hesap grupları
// ---------------------------------------------------------------------------

async fn get_settings(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<PeriodEndSettings>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let mut connection = state.db.acquire().await?;
    Ok(Json(PeriodEndSettings {
        account_groups: account_groups(&mut connection).await?,
    }))
}

/// Grupları okur: her biri rakam ve noktadan oluşan bir hesap kodu öneki, tekrarsız.
fn clean_groups(groups: &[String]) -> Result<Vec<String>, ApiError> {
    let mut clean: Vec<String> = Vec::new();
    for group in groups {
        let group = group.trim();
        if group.is_empty() {
            continue;
        }
        let valid = group.len() <= 12
            && group.starts_with(|c: char| c.is_ascii_digit())
            && group.chars().all(|c| c.is_ascii_digit() || c == '.');
        if !valid {
            return Err(ApiError::field(
                "account_groups",
                &format!("\"{group}\" bir hesap kodu öneki değil (ör. 10, 120, 102.01)."),
            ));
        }
        if !clean.iter().any(|g| g == group) {
            clean.push(group.to_owned());
        }
    }
    if clean.len() > 40 {
        return Err(ApiError::field(
            "account_groups",
            "En çok 40 grup yazılabilir.",
        ));
    }
    clean.sort();
    Ok(clean)
}

async fn save_settings(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<PeriodEndSettings>,
) -> Result<Json<PeriodEndSettings>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let groups = clean_groups(&input.account_groups)?;
    if !settings::load(&state.db).await?.configured {
        return Err(ApiError::guided(
            "Önce firma ayarlarını kaydedin.".to_owned(),
            [crate::error::settings_action()],
        ));
    }
    let mut tx = state.db.begin().await?;
    let old = account_groups(&mut tx).await?;
    if old != groups {
        sqlx::query("UPDATE company_settings SET fx_revaluation_groups = $1")
            .bind(&groups)
            .execute(&mut *tx)
            .await?;
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "update",
                entity_type: "period_end_settings",
                entity_id: None,
                summary: format!(
                    "Kur değerlemesinin hesap grupları: {} → {}",
                    old.join(", "),
                    groups.join(", ")
                ),
                changes: Some(serde_json::json!({ "account_groups": [old, groups] })),
            },
        )
        .await?;
    }
    tx.commit().await?;
    Ok(Json(PeriodEndSettings {
        account_groups: groups,
    }))
}

// ---------------------------------------------------------------------------
// Kur değerlemesi
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct BalanceRow {
    account_id: Uuid,
    code: String,
    name: String,
    party_id: Option<Uuid>,
    party_name: Option<String>,
    currency: String,
    balance: Decimal,
    book_try: Decimal,
}

/// Hesaplanmış değerleme: önizleme ve kesinleştirme aynı yoldan geçer.
struct Computed {
    preview: RevaluationPreview,
    /// Fişin kaynağı; sorun varsa boş.
    revaluation: FxRevaluation,
    /// Satırların kurunun günü (satır sırasıyla).
    rate_dates: Vec<Date>,
    account_ids: Vec<Uuid>,
}

/// Değerlenen hesapların dövizli bakiyeleri, günün akşamı. Cari, yalnızca cari zorunlu
/// hesaplarda ayrılır (çek ve banka satırlarında cari olsa da hesap bütün olarak değerlenir).
async fn foreign_balances(
    connection: &mut PgConnection,
    date: Date,
    groups: &[String],
) -> Result<Vec<BalanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT a.id AS account_id, a.code, a.name, k.party_id, p.name AS party_name, l.currency,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
                    AS balance,
                sum(l.debit_try - l.credit_try) AS book_try
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           CROSS JOIN LATERAL (SELECT CASE WHEN a.requires_party THEN l.party_id END AS party_id) k
           LEFT JOIN parties p ON p.id = k.party_id
          WHERE e.entry_date <= $1 AND l.currency <> 'TRY'
            AND a.kind IN ('asset', 'liability')
            AND EXISTS (SELECT 1 FROM unnest($2::text[]) g WHERE a.code LIKE g || '%')
          GROUP BY a.id, k.party_id, p.name, l.currency
         HAVING sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) <> 0
             OR sum(l.debit_try - l.credit_try) <> 0
          ORDER BY a.code, p.name COLLATE \"tr-x-icu\" NULLS FIRST, l.currency",
    )
    .bind(date)
    .bind(groups)
    .fetch_all(connection)
    .await?)
}

/// Mali borç hesabı mı: Tek Düzen Hesap Planı'nın 30 (kısa vadeli) ve 40 (uzun vadeli) Mali
/// Borçlar grupları (300 Banka Kredileri …). Bunların kur zararı finansman giderine yazılır.
fn is_borrowing(code: &str) -> bool {
    code.starts_with("30") || code.starts_with("40")
}

/// Günün etkin (iptal edilmemiş) değerlemesinin kimliği.
async fn active_revaluation(
    connection: &mut PgConnection,
    date: Date,
) -> Result<Option<Uuid>, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT id FROM fx_revaluations WHERE revaluation_date = $1 AND cancelled_at IS NULL",
    )
    .bind(date)
    .fetch_optional(connection)
    .await?)
}

async fn compute_revaluation(
    db: &PgPool,
    connection: &mut PgConnection,
    date: Date,
) -> Result<Computed, ApiError> {
    let reversal_date = date
        .next_day()
        .ok_or_else(|| ApiError::field("date", "Geçersiz tarih."))?;
    let settings = settings::load(db).await?;
    let rate_kind = settings.fields.rate_kind;
    let groups = account_groups(connection).await?;
    let rows = foreign_balances(connection, date, &groups).await?;
    let mut problems = Vec::new();
    let mut warnings = Vec::new();

    let existing = match active_revaluation(connection, date).await? {
        Some(id) => {
            problems.push(format!(
                "{} için kur değerlemesi yapılmış; aynı gün ikinci kez değerlenmez.",
                format::date(date)
            ));
            Some(load_revaluation(connection, id, true).await?)
        }
        None => None,
    };
    let mut locked = false;
    if let Some(lock) = settings.period_lock_date
        && date <= lock
    {
        locked = true;
        problems.push(format!(
            "Dönem kilitli: {} ve öncesine kayıt atılamaz.",
            format::date(lock)
        ));
    }
    if let Some(closed) = closed_through(connection).await?
        && date <= closed
    {
        locked = true;
        problems.push(format!("{} yılı kapanmış.", closed.year()));
    }
    if date > today(connection).await? {
        warnings.push(
            "Değerleme günü henüz gelmedi: o güne kadar girilecek kayıtlar bu değerlemeye girmez."
                .to_owned(),
        );
    }

    // Kurlar: satırlardaki her para birimi için bir kez.
    let mut rates_found: BTreeMap<&'static str, (Currency, Option<RevaluationRate>)> =
        BTreeMap::new();
    for row in &rows {
        let currency: Currency = row.currency.parse().map_err(internal)?;
        if rates_found.contains_key(currency.code()) {
            continue;
        }
        let found = match rates::rate_for(db, date, currency).await {
            Ok(rate) => Some(RevaluationRate {
                currency,
                rate: rate.rate,
                rate_date: rate.rate_date,
                stale: rate.stale,
            }),
            // Kur yok: değerleme önizlemesi bunu sorun olarak listeler.
            Err(error) => match error.conflict_message() {
                Some(message) => {
                    problems.push(message.to_owned());
                    None
                }
                None => return Err(error),
            },
        };
        rates_found.insert(currency.code(), (currency, found));
    }
    let rates_used: Vec<RevaluationRate> = rates_found
        .values()
        .filter_map(|(_, rate)| rate.clone())
        .collect();
    for rate in rates_used.iter().filter(|r| r.stale) {
        warnings.push(format!(
            "{} kuru {} tarihli: değerleme gününe ait kur yok.",
            rate.currency,
            format::date(rate.rate_date)
        ));
    }

    let mut revaluation = FxRevaluation::default();
    let mut lines = Vec::new();
    let mut rate_dates = Vec::new();
    let mut account_ids = Vec::new();
    for row in &rows {
        let currency: Currency = row.currency.parse().map_err(internal)?;
        let Some(Some(rate)) = rates_found.get(currency.code()).map(|(_, r)| r) else {
            continue;
        };
        let balance = ForeignBalance {
            account: AccountRef::Account(row.account_id),
            party_id: row.party_id,
            balance: Money::new(row.balance, currency).map_err(internal)?,
            book_try: Money::new(row.book_try, Currency::Try).map_err(internal)?,
            borrowing: is_borrowing(&row.code),
        };
        let exchange = ExchangeRate::new(currency, Currency::Try, rate.rate).map_err(internal)?;
        let item = balance.revalue(exchange).map_err(internal)?;
        lines.push(RevaluationLine {
            account_code: row.code.clone(),
            account_name: row.name.clone(),
            party_id: row.party_id,
            party_name: row.party_name.clone(),
            currency,
            balance: row.balance,
            rate: rate.rate,
            target_try: item.target_try.amount(),
            book_try: row.book_try,
            difference_try: item.difference.amount(),
        });
        rate_dates.push(rate.rate_date);
        account_ids.push(row.account_id);
        revaluation.items.push(item);
    }
    let (gain, loss) = revaluation.totals().map_err(internal)?;
    // Yapılacak bir şey yoksa sorun değil, bilgidir (arayüz kırmızı göstermez); yine de yazılmaz.
    let nothing_to_do =
        (existing.is_none() && revaluation.is_empty() && problems.is_empty()).then(|| {
            if rows.is_empty() {
                "Değerlenecek dövizli bakiye yok.".to_owned()
            } else {
                "Değerlenecek fark yok: defterdeki TL değerleri dönem sonu kuruna eşit.".to_owned()
            }
        });
    Ok(Computed {
        preview: RevaluationPreview {
            date,
            reversal_date,
            rate_kind,
            rates: rates_used,
            lines,
            gain_try: gain.amount(),
            loss_try: loss.amount(),
            account_groups: groups,
            existing,
            locked,
            problems,
            warnings,
            nothing_to_do,
        },
        revaluation,
        rate_dates,
        account_ids,
    })
}

fn parse_date(text: Option<&str>) -> Result<Date, ApiError> {
    text.map(str::trim)
        .and_then(input::parse_iso_date)
        .ok_or_else(|| ApiError::field("date", "Tarih YYYY-AA-GG biçiminde olmalı."))
}

async fn revaluation_preview(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<DateQuery>,
) -> Result<Json<RevaluationPreview>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let date = parse_date(query.date.as_deref())?;
    let mut connection = state.db.acquire().await?;
    Ok(Json(
        compute_revaluation(&state.db, &mut connection, date)
            .await?
            .preview,
    ))
}

#[derive(sqlx::FromRow)]
struct RevaluationRow {
    id: Uuid,
    revaluation_date: Date,
    reversal_date: Date,
    rate_kind: String,
    gain_try: Decimal,
    loss_try: Decimal,
    created_at: String,
    created_by: String,
    cancelled_at: Option<String>,
    cancelled_by: Option<String>,
}

const REVALUATION_SELECT: &str = "WITH zone AS (
         SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
     )
     SELECT r.id, r.revaluation_date, r.reversal_date, r.rate_kind, r.gain_try, r.loss_try,
            to_char(r.created_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI') AS created_at,
            cu.display_name AS created_by,
            to_char(r.cancelled_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI') AS cancelled_at,
            xu.display_name AS cancelled_by
       FROM fx_revaluations r CROSS JOIN zone
       JOIN users cu ON cu.id = r.created_by
       LEFT JOIN users xu ON xu.id = r.cancelled_by";

fn revaluation_of(
    row: RevaluationRow,
    lines: Vec<RevaluationLine>,
) -> Result<Revaluation, ApiError> {
    Ok(Revaluation {
        id: row.id,
        date: row.revaluation_date,
        reversal_date: row.reversal_date,
        rate_kind: RateKind::from_db(&row.rate_kind)
            .ok_or_else(|| internal(format!("bilinmeyen kur türü: {}", row.rate_kind)))?,
        gain_try: row.gain_try,
        loss_try: row.loss_try,
        lines,
        created_at: row.created_at,
        created_by: row.created_by,
        cancelled_at: row.cancelled_at,
        cancelled_by: row.cancelled_by,
    })
}

async fn load_revaluation(
    connection: &mut PgConnection,
    id: Uuid,
    with_lines: bool,
) -> Result<Revaluation, ApiError> {
    let row: RevaluationRow = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{REVALUATION_SELECT} WHERE r.id = $1"
    )))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?
    .ok_or(ApiError::NotFound)?;
    let lines = if with_lines {
        #[allow(clippy::type_complexity)]
        let rows: Vec<(
            String,
            String,
            Option<Uuid>,
            Option<String>,
            String,
            Decimal,
            Decimal,
            Decimal,
            Decimal,
            Decimal,
        )> = sqlx::query_as(
            "SELECT a.code, a.name, l.party_id, p.name, l.currency, l.balance, l.rate,
                    l.target_try, l.book_try, l.difference_try
               FROM fx_revaluation_lines l
               JOIN accounts a ON a.id = l.account_id
               LEFT JOIN parties p ON p.id = l.party_id
              WHERE l.revaluation_id = $1
              ORDER BY l.line_no",
        )
        .bind(id)
        .fetch_all(&mut *connection)
        .await?;
        rows.into_iter()
            .map(
                |(
                    code,
                    name,
                    party_id,
                    party_name,
                    currency,
                    balance,
                    rate,
                    target,
                    book,
                    diff,
                )| {
                    Ok(RevaluationLine {
                        account_code: code,
                        account_name: name,
                        party_id,
                        party_name,
                        currency: currency.parse().map_err(internal)?,
                        balance,
                        rate: rate.normalize(),
                        target_try: target,
                        book_try: book,
                        difference_try: diff,
                    })
                },
            )
            .collect::<Result<_, ApiError>>()?
    } else {
        Vec::new()
    };
    revaluation_of(row, lines)
}

async fn list_revaluations(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<Revaluation>>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let rows: Vec<RevaluationRow> = sqlx::query_as(sqlx::AssertSqlSafe(format!(
        "{REVALUATION_SELECT} ORDER BY r.revaluation_date DESC, r.created_at DESC"
    )))
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|row| revaluation_of(row, Vec::new()))
            .collect::<Result<_, _>>()?,
    ))
}

async fn one_revaluation(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Revaluation>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let mut connection = state.db.acquire().await?;
    Ok(Json(load_revaluation(&mut connection, id, true).await?))
}

/// Değerlemeyi kesinleştirir: dönem sonu günü değerleme fişi, ertesi gün ters kaydı.
async fn revalue(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<RevaluationInput>,
) -> Result<Json<Revaluation>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let date = input.date;
    let mut tx = state.db.begin().await?;
    let computed = compute_revaluation(&state.db, &mut tx, date).await?;
    if !computed.preview.problems.is_empty() {
        return Err(ApiError::Conflict(computed.preview.problems.join(" ")));
    }
    if let Some(text) = &computed.preview.nothing_to_do {
        return Err(ApiError::Conflict(text.clone()));
    }
    let preview = &computed.preview;
    let entry = computed.revaluation.post().map_err(internal)?;
    let id = Uuid::now_v7();
    let day = format::date(date);
    let description = format!("Kur değerlemesi · {day}");
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date,
            description: &description,
            source_type: REVALUATION_SOURCE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    let reversal_description = format!("Kur değerlemesinin ters kaydı · {day}");
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: preview.reversal_date,
            description: &reversal_description,
            source_type: REVALUATION_SOURCE,
            source_id: id,
        },
        &entry.reversal(),
    )
    .await?;
    sqlx::query(
        "INSERT INTO fx_revaluations (id, revaluation_date, reversal_date, rate_kind, gain_try,
                                      loss_try, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7)",
    )
    .bind(id)
    .bind(date)
    .bind(preview.reversal_date)
    .bind(preview.rate_kind.as_str())
    .bind(preview.gain_try)
    .bind(preview.loss_try)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    for (index, line) in preview.lines.iter().enumerate() {
        sqlx::query(
            "INSERT INTO fx_revaluation_lines (revaluation_id, line_no, account_id, party_id,
                                               currency, balance, rate, rate_date, target_try,
                                               book_try, difference_try)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
        )
        .bind(id)
        .bind(index as i32 + 1)
        .bind(computed.account_ids[index])
        .bind(line.party_id)
        .bind(line.currency.code())
        .bind(line.balance)
        .bind(line.rate)
        .bind(computed.rate_dates[index])
        .bind(line.target_try)
        .bind(line.book_try)
        .bind(line.difference_try)
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "revalue",
            entity_type: "fx_revaluation",
            entity_id: Some(id),
            summary: format!(
                "Kur değerlemesi {day}: kâr {}, zarar {}; ters kaydı {}",
                try_money(preview.gain_try),
                try_money(preview.loss_try),
                format::date(preview.reversal_date)
            ),
            changes: None,
        },
    )
    .await?;
    let revaluation = load_revaluation(&mut tx, id, true).await?;
    tx.commit().await?;
    Ok(Json(revaluation))
}

/// Değerlemeyi iptal eder: iki fişin de ters fişi kendi gününe yazılır (dönem kilitliyse
/// veritabanı reddeder). Sonra aynı gün yeniden değerlenebilir.
async fn cancel_revaluation(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<Revaluation>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let mut tx = state.db.begin().await?;
    let current: Option<(Date, bool)> = sqlx::query_as(
        "SELECT revaluation_date, cancelled_at IS NOT NULL FROM fx_revaluations
          WHERE id = $1 FOR UPDATE",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let (date, cancelled) = current.ok_or(ApiError::NotFound)?;
    if cancelled {
        return Err(ApiError::Conflict(
            "Bu değerleme zaten iptal edilmiş.".to_owned(),
        ));
    }
    let day = format::date(date);
    ledger::reverse_source(
        &mut tx,
        &user,
        REVALUATION_SOURCE,
        id,
        &format!("Kur değerlemesinin iptali · {day}"),
    )
    .await?;
    sqlx::query("UPDATE fx_revaluations SET cancelled_at = now(), cancelled_by = $2 WHERE id = $1")
        .bind(id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "cancel",
            entity_type: "fx_revaluation",
            entity_id: Some(id),
            summary: format!("Kur değerlemesi iptal edildi: {day}"),
            changes: None,
        },
    )
    .await?;
    let revaluation = load_revaluation(&mut tx, id, true).await?;
    tx.commit().await?;
    Ok(Json(revaluation))
}

// ---------------------------------------------------------------------------
// Yıl sonu kapanışı
// ---------------------------------------------------------------------------

/// Kapanış hesabı: kimlik, kod ve ad.
#[derive(Clone)]
struct RuleAccount {
    id: Uuid,
    code: String,
    name: String,
}

impl RuleAccount {
    fn label(&self) -> String {
        format!("{} {}", self.code, self.name)
    }
}

/// Kapanışın hesapları: 690, 692, 590, 591 ve devrin hedefleri 570, 580.
struct ClosingAccounts {
    result: RuleAccount,
    net: RuleAccount,
    profit: RuleAccount,
    loss: RuleAccount,
    retained_profit: RuleAccount,
    retained_loss: RuleAccount,
}

async fn rule_accounts(connection: &mut PgConnection) -> Result<Option<ClosingAccounts>, ApiError> {
    let rows: Vec<(String, Uuid, String, String)> = sqlx::query_as(
        "SELECT r.rule_key, a.id, a.code, a.name
           FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          WHERE r.rule_key = ANY($1)",
    )
    .bind(
        &[
            RESULT_RULE,
            NET_RULE,
            PROFIT_RULE,
            LOSS_RULE,
            RETAINED_PROFIT_RULE,
            RETAINED_LOSS_RULE,
        ][..],
    )
    .fetch_all(connection)
    .await?;
    let find = |key: &str| {
        rows.iter()
            .find(|(rule, ..)| rule == key)
            .map(|(_, id, code, name)| RuleAccount {
                id: *id,
                code: code.clone(),
                name: name.clone(),
            })
    };
    Ok(
        match (
            find(RESULT_RULE),
            find(NET_RULE),
            find(PROFIT_RULE),
            find(LOSS_RULE),
            find(RETAINED_PROFIT_RULE),
            find(RETAINED_LOSS_RULE),
        ) {
            (
                Some(result),
                Some(net),
                Some(profit),
                Some(loss),
                Some(retained_profit),
                Some(retained_loss),
            ) => Some(ClosingAccounts {
                result,
                net,
                profit,
                loss,
                retained_profit,
                retained_loss,
            }),
            _ => None,
        },
    )
}

/// 7 grubunun yıl sonu aktarımları (`cost_transfers`: 760 → 761 → 631 …).
async fn cost_transfers(connection: &mut PgConnection) -> Result<Vec<CostTransfer>, ApiError> {
    let rows: Vec<(Uuid, Uuid, Uuid)> = sqlx::query_as(
        "SELECT t.cost_account_id, t.reflection_account_id, t.target_account_id
           FROM cost_transfers t JOIN accounts a ON a.id = t.cost_account_id
          ORDER BY a.code",
    )
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(|(cost, reflection, target)| CostTransfer {
            cost: AccountRef::Account(cost),
            reflection: AccountRef::Account(reflection),
            target: AccountRef::Account(target),
        })
        .collect())
}

#[derive(sqlx::FromRow)]
struct ResultRow {
    id: Uuid,
    code: String,
    name: String,
    balance_try: Decimal,
    balance_eur: Decimal,
}

/// Gelir, gider ve maliyet hesaplarının yıl sonu bakiyeleri (690 ve 692 hariç), o yılın
/// kapanış fişleri sayılmadan: kapanmamış yılda kapatılacak tutarlar, kapanmış yılda
/// kapatılanlar. Önceki yılların kapanış fişleri sayılır (o yılların gelir ve giderini
/// sıfırlarlar).
async fn result_balances(
    connection: &mut PgConnection,
    year: i32,
    closing_accounts: &[Uuid],
) -> Result<Vec<ResultRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT a.id, a.code, a.name,
                sum(l.debit_try - l.credit_try) AS balance_try,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END)
                    AS balance_eur
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE e.entry_date <= $1 AND a.kind IN ('income', 'expense') AND a.id <> ALL($3)
            AND NOT (e.source_type = $2 AND e.fiscal_year = $4)
          GROUP BY a.id
         HAVING sum(l.debit_try - l.credit_try) <> 0
          ORDER BY a.code",
    )
    .bind(year_end(year)?)
    .bind(CLOSING_SOURCE)
    .bind(closing_accounts)
    .bind(year)
    .fetch_all(connection)
    .await?)
}

fn closing_of(
    rows: &[ResultRow],
    transfers: Vec<CostTransfer>,
    accounts: &ClosingAccounts,
) -> Result<YearEndClosing, ApiError> {
    Ok(YearEndClosing {
        balances: rows
            .iter()
            .map(|row| {
                Ok(ResultBalance {
                    account: AccountRef::Account(row.id),
                    try_balance: Money::new(row.balance_try, Currency::Try).map_err(internal)?,
                    eur_balance: Money::new(row.balance_eur, Currency::Eur).map_err(internal)?,
                })
            })
            .collect::<Result<_, ApiError>>()?,
        transfers,
        result_account: AccountRef::Account(accounts.result.id),
        net_account: AccountRef::Account(accounts.net.id),
        profit_account: AccountRef::Account(accounts.profit.id),
        loss_account: AccountRef::Account(accounts.loss.id),
    })
}

#[derive(sqlx::FromRow)]
struct CarriedRow {
    account_id: Uuid,
    code: String,
    name: String,
    party_id: Option<Uuid>,
    party_name: Option<String>,
    currency: String,
    balance: Decimal,
    balance_try: Decimal,
    balance_eur: Decimal,
}

/// Bilanço hesaplarının gün akşamı bakiyeleri: hesap, cari (cari zorunlu hesaplarda) ve para
/// birimi bazında; yeni yıla devreden tutarlar.
async fn carried_balances(
    connection: &mut PgConnection,
    date: Date,
) -> Result<Vec<CarriedRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT a.id AS account_id, a.code, a.name, k.party_id, p.name AS party_name, l.currency,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
                    AS balance,
                sum(l.debit_try - l.credit_try) AS balance_try,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_eur ELSE -l.amount_eur END)
                    AS balance_eur
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           CROSS JOIN LATERAL (SELECT CASE WHEN a.requires_party THEN l.party_id END AS party_id) k
           LEFT JOIN parties p ON p.id = k.party_id
          WHERE e.entry_date <= $1 AND a.kind IN ('asset', 'liability', 'equity')
          GROUP BY a.id, k.party_id, p.name, l.currency
         HAVING sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) <> 0
             OR sum(l.debit_try - l.credit_try) <> 0
          ORDER BY a.code, p.name COLLATE \"tr-x-icu\" NULLS FIRST, l.currency",
    )
    .bind(date)
    .fetch_all(connection)
    .await?)
}

/// Kapanış fişlerinin bilanço hesaplarına (590 / 591) etkisini devreden bakiyelere ekler
/// (kapanmamış yılın önizlemesi).
fn apply_closing(
    carried: &mut Vec<CarriedRow>,
    entries: &[&JournalEntry],
    accounts: &[&RuleAccount],
) {
    for line in entries.iter().flat_map(|entry| entry.lines()) {
        let AccountRef::Account(id) = line.account() else {
            continue;
        };
        let Some(account) = accounts.iter().find(|a| a.id == id) else {
            continue;
        };
        let sign = match line.side() {
            Side::Debit => Decimal::ONE,
            Side::Credit => -Decimal::ONE,
        };
        let amounts = line.amounts();
        let position = carried.iter().position(|row| {
            row.account_id == id && row.party_id.is_none() && row.currency == "TRY"
        });
        let row = match position {
            Some(index) => &mut carried[index],
            None => {
                let index = carried
                    .iter()
                    .position(|row| row.code > account.code)
                    .unwrap_or(carried.len());
                carried.insert(
                    index,
                    CarriedRow {
                        account_id: id,
                        code: account.code.clone(),
                        name: account.name.clone(),
                        party_id: None,
                        party_name: None,
                        currency: "TRY".to_owned(),
                        balance: Decimal::ZERO,
                        balance_try: Decimal::ZERO,
                        balance_eur: Decimal::ZERO,
                    },
                );
                &mut carried[index]
            }
        };
        row.balance += sign * amounts.original.amount();
        row.balance_try += sign * amounts.try_amount.amount();
        row.balance_eur += sign * amounts.eur_amount.amount();
    }
}

async fn load_closing(
    connection: &mut PgConnection,
    year: i32,
) -> Result<Option<dirhem_api_types::YearEndClosing>, ApiError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(Uuid, Date, Decimal, Decimal, Decimal, String, String)> = sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
         )
         SELECT c.id, c.closing_date, c.income_try, c.expense_try, c.net_try,
                to_char(c.created_at AT TIME ZONE zone.tz, 'DD.MM.YYYY HH24:MI'), u.display_name
           FROM year_end_closings c CROSS JOIN zone
           JOIN users u ON u.id = c.created_by
          WHERE c.fiscal_year = $1",
    )
    .bind(year)
    .fetch_optional(connection)
    .await?;
    Ok(row.map(
        |(id, closing_date, income_try, expense_try, net_try, created_at, created_by)| {
            dirhem_api_types::YearEndClosing {
                id,
                year,
                closing_date,
                income_try,
                expense_try,
                net_try,
                created_at,
                created_by,
            }
        },
    ))
}

/// Kapanış önizlemesi ve kesinleştirmenin ortak hesabı.
struct ClosingPlan {
    preview: YearEndPreview,
    closing: YearEndClosing,
    /// Yeni yılın ilk günü 590 / 591'in geçmiş yıllara devri.
    carry: ResultCarryForward,
    /// 690'ın devredildiği hesap (692), "kod ad".
    net_account: String,
}

/// Geçmiş yıllara devir: 590 / 591'in kapanış sonrası bakiyesi (devreden satırlardan, bütün
/// para birimleri; TL ve EUR, borç artı) ve devrin önizleme cümleleri ("590 Dönem Net Kârı →
/// 570 Geçmiş Yıllar Kârları: 47.116,00 TL"). Kurallar [`ResultCarryForward::entry`] ile aynı.
fn result_carry(
    carried: &[CarriedRow],
    accounts: &ClosingAccounts,
) -> Result<(ResultCarryForward, Vec<String>), ApiError> {
    let balance = |id: Uuid| -> Result<(Money, Money), ApiError> {
        let (try_balance, eur_balance) = carried
            .iter()
            .filter(|row| row.account_id == id)
            .fold((Decimal::ZERO, Decimal::ZERO), |(t, e), row| {
                (t + row.balance_try, e + row.balance_eur)
            });
        Ok((
            Money::new(try_balance, Currency::Try).map_err(internal)?,
            Money::new(eur_balance, Currency::Eur).map_err(internal)?,
        ))
    };
    let profit = balance(accounts.profit.id)?;
    let loss = balance(accounts.loss.id)?;
    let mut texts = Vec::new();
    for (from, to, amount, skip) in [
        (&accounts.profit, &accounts.retained_profit, profit.0, false),
        (
            &accounts.loss,
            &accounts.retained_loss,
            loss.0,
            accounts.loss.id == accounts.profit.id,
        ),
    ] {
        if !skip && from.id != to.id && !amount.is_zero() {
            texts.push(format!(
                "{} → {}: {}",
                from.label(),
                to.label(),
                try_money(amount.amount().abs())
            ));
        }
    }
    let carry = ResultCarryForward {
        profit: (AccountRef::Account(accounts.profit.id), profit.0, profit.1),
        loss: (AccountRef::Account(accounts.loss.id), loss.0, loss.1),
        retained_profit: AccountRef::Account(accounts.retained_profit.id),
        retained_loss: AccountRef::Account(accounts.retained_loss.id),
    };
    Ok((carry, texts))
}

async fn plan_closing(
    state: &AppState,
    connection: &mut PgConnection,
    year: i32,
) -> Result<ClosingPlan, ApiError> {
    if !(2000..=2998).contains(&year) {
        return Err(ApiError::field("year", "Geçersiz yıl."));
    }
    let closing_date = year_end(year)?;
    let opening_date = closing_date
        .next_day()
        .ok_or_else(|| ApiError::field("year", "Geçersiz yıl."))?;
    let closed = load_closing(connection, year).await?;
    let mut problems = Vec::new();
    let mut warnings = Vec::new();
    // Yılda kayıt yoksa sorun değil, bilgidir; yine de kapatılmaz.
    let mut nothing_to_do = None;
    let Some(rule_accounts) = rule_accounts(connection).await? else {
        return Err(ApiError::Conflict(
            "Yıl sonu kapanış hesapları (690, 692, 590, 591, 570, 580) eşlenmemiş; hesap \
             eşlemelerini kontrol edin."
                .to_owned(),
        ));
    };
    let rows = result_balances(
        connection,
        year,
        &[rule_accounts.result.id, rule_accounts.net.id],
    )
    .await?;
    let transfers = cost_transfers(connection).await?;
    let closing = closing_of(&rows, transfers, &rule_accounts)?;
    let entries = closing.entries().map_err(internal)?;
    let mut carried = carried_balances(connection, closing_date).await?;

    if closed.is_some() {
        problems.push(format!("{year} yılı kapatılmış."));
    } else {
        apply_closing(
            &mut carried,
            &entries.written(),
            &[&rule_accounts.profit, &rule_accounts.loss],
        );
        let (has_entries, earlier): (bool, Option<i32>) = sqlx::query_as(
            "SELECT EXISTS (SELECT 1 FROM journal_entries WHERE fiscal_year = $1),
                    (SELECT min(e.fiscal_year) FROM journal_entries e
                      WHERE e.fiscal_year < $1
                        AND NOT EXISTS (SELECT 1 FROM year_end_closings c
                                         WHERE c.fiscal_year = e.fiscal_year))",
        )
        .bind(year)
        .fetch_one(&mut *connection)
        .await?;
        if let Some(earlier) = earlier {
            problems.push(format!("Önce {earlier} yılı kapatılmalı."));
        }
        if !has_entries {
            nothing_to_do = Some(format!(
                "{year} yılında kayıt yok; kapatılacak bir şey yok."
            ));
        }
        let today = today(connection).await?;
        if today <= closing_date {
            let text = format!(
                "{year} yılı henüz bitmedi; kapanış {} tarihinden sonra yapılır.",
                format::date(opening_date)
            );
            if state.environment == Environment::Test {
                warnings.push(format!("{text} Test ortamında deneme için kapatılabilir."));
            } else {
                problems.push(text);
            }
        }
        let settings = settings::load(&state.db).await?;
        if !settings.configured {
            problems.push("Önce firma ayarlarını kaydedin.".to_owned());
        }
        if let Some(lock) = settings.period_lock_date
            && lock >= closing_date
        {
            problems.push(format!(
                "Dönem {} tarihine kadar kilitli: kapanış fişleri {} tarihine yazılamaz. Önce \
                 kilidi kapanış gününün öncesine alın.",
                format::date(lock),
                format::date(closing_date)
            ));
        }
        if active_revaluation(connection, closing_date)
            .await?
            .is_none()
        {
            let groups = account_groups(connection).await?;
            if !foreign_balances(connection, closing_date, &groups)
                .await?
                .is_empty()
            {
                warnings.push(format!(
                    "{} için kur değerlemesi yapılmamış. Müşavir değerleme istiyorsa önce \
                     değerlemeyi yapın; kapanıştan sonra o güne kayıt atılamaz.",
                    format::date(closing_date)
                ));
            }
        }
        let drafts: (i64, i64, i64, i64) = sqlx::query_as(
            "SELECT (SELECT count(*) FROM sales_invoices
                      WHERE status = 'draft' AND invoice_date <= $1),
                    (SELECT count(*) FROM purchase_invoices
                      WHERE status = 'draft' AND invoice_date <= $1),
                    (SELECT count(*) FROM payments WHERE status = 'draft' AND payment_date <= $1),
                    (SELECT count(*) FROM expenses WHERE status = 'draft' AND expense_date <= $1)",
        )
        .bind(closing_date)
        .fetch_one(&mut *connection)
        .await?;
        let parts: Vec<String> = [
            (drafts.0, "satış faturası"),
            (drafts.1, "alış faturası"),
            (drafts.2, "tahsilat/ödeme"),
            (drafts.3, "masraf"),
        ]
        .into_iter()
        .filter(|(count, _)| *count > 0)
        .map(|(count, what)| format!("{count} {what}"))
        .collect();
        if !parts.is_empty() {
            warnings.push(format!(
                "Tarihi {} ve öncesi olan taslaklar var ({}); kapanıştan sonra bu tarihlerle \
                 kesinleştirilemez.",
                format::date(closing_date),
                parts.join(", ")
            ));
        }
    }

    let (carry, carry_forward) = result_carry(&carried, &rule_accounts)?;
    let net = closed.as_ref().map_or(entries.net.amount(), |c| c.net_try);
    let result_account = if net < Decimal::ZERO {
        rule_accounts.loss.label()
    } else {
        rule_accounts.profit.label()
    };
    let carried = carried
        .into_iter()
        .filter(|row| {
            !(row.balance.is_zero() && row.balance_try.is_zero() && row.balance_eur.is_zero())
        })
        .map(|row| {
            Ok(CarriedBalance {
                code: row.code,
                name: row.name,
                party_id: row.party_id,
                party_name: row.party_name,
                currency: row.currency.parse().map_err(internal)?,
                balance: row.balance,
                balance_try: row.balance_try,
                balance_eur: row.balance_eur,
            })
        })
        .collect::<Result<_, ApiError>>()?;
    let preview = YearEndPreview {
        year,
        closing_date,
        opening_date,
        accounts: rows
            .iter()
            .map(|row| ClosingAccount {
                code: row.code.clone(),
                name: row.name.clone(),
                balance_try: row.balance_try,
            })
            .collect(),
        income_try: closed
            .as_ref()
            .map_or(entries.income.amount(), |c| c.income_try),
        expense_try: closed
            .as_ref()
            .map_or(entries.expense.amount(), |c| c.expense_try),
        net_try: net,
        result_account,
        carried,
        carry_forward,
        closed,
        problems,
        warnings,
        nothing_to_do,
    };
    Ok(ClosingPlan {
        preview,
        closing,
        carry,
        net_account: rule_accounts.net.label(),
    })
}

async fn year_end_preview(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<YearQuery>,
) -> Result<Json<YearEndPreview>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let mut connection = state.db.acquire().await?;
    let year = match query.year {
        Some(year) => year,
        None => today(&mut connection).await?.year() - 1,
    };
    Ok(Json(
        plan_closing(&state, &mut connection, year).await?.preview,
    ))
}

/// Yılı kapatır: kapanış fişleri, yeni yılın numara serileri ve dönem kilidi tek işlemde.
async fn close_year(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<YearEndInput>,
) -> Result<Json<YearEndPreview>, ApiError> {
    authz::require(&user, Permission::PeriodLock)?;
    let year = input.year;
    let mut tx = state.db.begin().await?;
    // Ayar satırı kilitlenir: aynı anda iki kapanış ya da kilit değişikliği olmaz.
    let previous_lock: Option<Option<Date>> =
        sqlx::query_scalar("SELECT period_lock_date FROM company_settings FOR UPDATE")
            .fetch_optional(&mut *tx)
            .await?;
    let plan = plan_closing(&state, &mut tx, year).await?;
    if !plan.preview.problems.is_empty() {
        return Err(ApiError::Conflict(plan.preview.problems.join(" ")));
    }
    if let Some(text) = &plan.preview.nothing_to_do {
        return Err(ApiError::Conflict(text.clone()));
    }
    let previous_lock = previous_lock.flatten();
    let entries = plan.closing.entries().map_err(internal)?;
    let closing_date = plan.preview.closing_date;
    let id = Uuid::now_v7();
    let outcome = if entries.net.is_negative() {
        "zararı"
    } else {
        "kârı"
    };
    let written = [
        (
            &entries.cost_transfer,
            format!("{year} yıl sonu: 7 grubu giderlerinin gelir tablosuna yansıtılması"),
        ),
        (
            &entries.cost_close,
            format!("{year} yıl sonu: 7 grubu hesaplarının kapanışı"),
        ),
        (
            &entries.income_statement,
            format!("{year} yıl sonu: gelir ve gider hesaplarının kapanışı"),
        ),
        (
            &entries.result,
            format!(
                "{year} yıl sonu: dönem {outcome} {} hesabına",
                plan.net_account
            ),
        ),
        (
            &entries.net_result,
            format!(
                "{year} yıl sonu: dönem net {outcome} {} hesabına",
                plan.preview.result_account
            ),
        ),
    ];
    for (entry, description) in written {
        let Some(entry) = entry else {
            continue;
        };
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date: closing_date,
                description: &description,
                source_type: CLOSING_SOURCE,
                source_id: id,
            },
            entry,
        )
        .await?;
    }
    // Yeni yılın ilk günü: dönemin sonucu (ve devredilmemiş eski sonuç) geçmiş yıllara.
    if let Some(entry) = plan.carry.entry().map_err(internal)? {
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date: plan.preview.opening_date,
                description: &format!("{year} yılının sonucu geçmiş yıllar hesabına"),
                source_type: CARRY_SOURCE,
                source_id: id,
            },
            &entry,
        )
        .await?;
    }
    // Kapanış kaydı fişlerden sonra: o andan sonra yıla kayıt atılamaz (veritabanı denetler).
    sqlx::query(
        "INSERT INTO year_end_closings (id, fiscal_year, closing_date, income_try, expense_try,
                                        net_try, previous_lock_date, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(year)
    .bind(closing_date)
    .bind(entries.income.amount())
    .bind(entries.expense.amount())
    .bind(entries.net.amount())
    .bind(previous_lock)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    // Yeni yılın numara serileri kapanan yılınkilerin önekiyle, 1'den (açılmamışsa).
    sqlx::query(
        "INSERT INTO document_series (doc_type, year, prefix, last_number)
         SELECT doc_type, $1 + 1, prefix, 0 FROM document_series WHERE year = $1
         ON CONFLICT (doc_type, year) DO NOTHING",
    )
    .bind(year)
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE company_settings SET period_lock_date = greatest(period_lock_date, $1::date)",
    )
    .bind(closing_date)
    .execute(&mut *tx)
    .await?;
    let lock_text = |date: Option<Date>| date.map_or_else(|| "yok".to_owned(), format::date);
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "close",
            entity_type: "year_end_closing",
            entity_id: Some(id),
            summary: format!(
                "{year} yılı kapatıldı: gelir {}, gider {}, dönem {} {} ({}). Dönem kilidi: {} → {}",
                try_money(entries.income.amount()),
                try_money(entries.expense.amount()),
                if entries.net.is_negative() {
                    "zararı"
                } else {
                    "kârı"
                },
                try_money(entries.net.amount().abs()),
                plan.preview.result_account,
                lock_text(previous_lock),
                lock_text(Some(previous_lock.map_or(closing_date, |l| l.max(closing_date)))),
            ),
            changes: None,
        },
    )
    .await?;
    let preview = plan_closing(&state, &mut tx, year).await?.preview;
    tx.commit().await?;
    Ok(Json(preview))
}
