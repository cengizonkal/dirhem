//! Geçiş günü açılışı (PLAN.md 4.4; Faz 2 3.13). Yalnızca `settings.edit` izni olan yapar.
//!
//! - Stok: geçiş günü sayımı. Birim maliyeti bilinen satır (ör. eski programdaki alıştan) o
//!   maliyetle girer; bilinmeyenlere toplu alımın tahmini bedeli (ör. 10.000 EUR) "miktar ×
//!   tipik satış fiyatı" oranında dağıtılır ve partileri "tahmini maliyet" işaretlenir.
//! - Açık kalemler: eski programdaki ödenmemiş faturalar ve borçlar (`opening_items`).
//! - Kasa ve banka bakiyeleri.
//!
//! Her biri ayrı bir açılış fişidir; karşı hesap `opening.equity`. İsteğin kimliği fişin
//! kaynağıdır: aynı istek ikinci kez gelirse ikinci fiş yazılmaz.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, InvoiceSeriesInput, OpeningAmount, OpeningDirection, OpeningEntry,
    OpeningItemDetail, OpeningItemEdit, OpeningItemPayment, OpeningItemsInput, OpeningKind,
    OpeningMoneyInput, OpeningMovementCount, OpeningStatus, OpeningStockCost, OpeningStockInput,
    OpeningStockPreview, Permission,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::distribution::{OpeningItem, opening_costs};
use dirhem_domain::posting::{
    OpeningBalance, OpeningBalances, OpeningItemChange, Post, RuleKey, Side,
};
use dirhem_domain::{Currency, Money, Quantity, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, ledger, rates, settings};

const SOURCE: &str = "opening";
/// Yazılmış açık kalemin düzeltme fişinin kaynağı; kaynak kimliği kalemin kimliğidir. Değişiklik
/// geçmişindeki kayıt türü de budur.
pub(crate) const ITEM_SOURCE: &str = "opening_item";
/// Numara devrinin değişiklik geçmişindeki kayıt türü; durum, devrin yapıldığı günü buradan okur.
const SERIES_ENTITY: &str = "document_series";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/opening", get(status))
        .route("/api/v1/opening/stock/preview", post(preview_stock))
        .route("/api/v1/opening/stock", post(open_stock))
        .route("/api/v1/opening/items", post(open_items))
        .route(
            "/api/v1/opening/items/{id}",
            get(item).put(edit_item).delete(remove_item),
        )
        .route("/api/v1/opening/money", post(open_money))
        .route("/api/v1/opening/money-movements", get(money_movements))
        .route("/api/v1/opening/series", put(set_series))
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

fn money(amount: Decimal, currency: Currency) -> Result<Money, ApiError> {
    Money::new(amount, currency).map_err(internal)
}

async fn status(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<OpeningStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    // Tür fişin satırlarından okunur: stok satırı parti, açık kalem satırı cari taşır; kasa ve
    // banka satırlarında ikisi de yoktur.
    #[allow(clippy::type_complexity)]
    let entries: Vec<(Uuid, Date, String, Decimal, String, Date, String)> = sqlx::query_as(
        "WITH zone AS (
             SELECT coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia') AS tz
         )
         SELECT e.source_id, e.entry_date, e.description, sum(l.debit_try),
                CASE WHEN bool_or(l.lot_id IS NOT NULL) THEN 'stock'
                     WHEN bool_or(l.party_id IS NOT NULL) THEN 'items'
                     WHEN bool_or(m.is_money) THEN 'money'
                     ELSE 'other' END,
                (e.created_at AT TIME ZONE zone.tz)::date, u.display_name
           FROM journal_entries e
           JOIN journal_lines l ON l.entry_id = e.id
           LEFT JOIN LATERAL (SELECT true AS is_money FROM money_accounts
                               WHERE account_id = l.account_id LIMIT 1) m ON true
           JOIN users u ON u.id = e.created_by
          CROSS JOIN zone
          WHERE e.source_type = $1 AND e.reverses_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)
          GROUP BY e.id, zone.tz, u.display_name ORDER BY e.fiscal_year, e.entry_no",
    )
    .bind(SOURCE)
    .fetch_all(&state.db)
    .await?;
    let (last, legacy, series_set_on): (Option<i32>, Option<i32>, Option<Date>) = sqlx::query_as(
        "SELECT (SELECT last_number FROM document_series
                  WHERE doc_type = 'sales_invoice'
                    AND year = extract(year FROM now() AT TIME ZONE 'Europe/Nicosia')::int),
                (SELECT max(form_no) FROM legacy_invoices),
                (SELECT (max(occurred_at) AT TIME ZONE coalesce(
                            (SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date
                   FROM audit_log WHERE entity_type = $1)",
    )
    .bind(SERIES_ENTITY)
    .fetch_one(&state.db)
    .await?;
    // Yazılan tutarlar kendi para birimlerinde (ekranda TL toplamı yalnız ikincil bilgidir):
    // kasa ve banka satırı hesabın adıyla, açık kalem yönüyle, stok EUR bedeliyle.
    let amounts: Vec<(Uuid, String, Option<Uuid>, String, Decimal)> = sqlx::query_as(
        "SELECT e.source_id,
                CASE WHEN l.lot_id IS NOT NULL THEN 'Stok'
                     WHEN l.party_id IS NOT NULL AND l.debit_try > 0 THEN 'Alacak'
                     WHEN l.party_id IS NOT NULL THEN 'Borç'
                     ELSE m.name END,
                m.id,
                CASE WHEN l.lot_id IS NOT NULL THEN 'EUR' ELSE l.currency END,
                sum(CASE WHEN l.lot_id IS NOT NULL THEN l.amount_eur
                         WHEN l.party_id IS NOT NULL OR l.debit_try > 0 THEN l.amount_orig
                         ELSE -l.amount_orig END)
           FROM journal_entries e
           JOIN journal_lines l ON l.entry_id = e.id
           LEFT JOIN money_accounts m
                  ON m.account_id = l.account_id AND l.party_id IS NULL AND l.lot_id IS NULL
          WHERE e.source_type = $1 AND e.reverses_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)
            AND (l.lot_id IS NOT NULL OR l.party_id IS NOT NULL OR m.id IS NOT NULL)
          GROUP BY 1, 2, 3, 4 ORDER BY 1, 2, 4",
    )
    .bind(SOURCE)
    .fetch_all(&state.db)
    .await?;
    let amounts_of = |id: Uuid| -> Result<Vec<OpeningAmount>, ApiError> {
        amounts
            .iter()
            .filter(|(entry, ..)| *entry == id)
            .map(|(_, label, account, currency, amount)| {
                Ok(OpeningAmount {
                    label: label.clone(),
                    money_account_id: *account,
                    currency: currency.parse().map_err(internal)?,
                    amount: *amount,
                })
            })
            .collect()
    };
    Ok(Json(OpeningStatus {
        entries: entries
            .into_iter()
            .map(
                |(id, date, description, total, kind, created_on, created_by)| {
                    Ok(OpeningEntry {
                        id,
                        kind: match kind.as_str() {
                            "stock" => OpeningKind::Stock,
                            "items" => OpeningKind::Items,
                            "money" => OpeningKind::Money,
                            _ => OpeningKind::Other,
                        },
                        date,
                        description,
                        total_try: total,
                        amounts: amounts_of(id)?,
                        created_on,
                        created_by,
                    })
                },
            )
            .collect::<Result<_, ApiError>>()?,
        last_invoice_number: last.unwrap_or(0),
        legacy_max_form_no: legacy,
        series_set_on,
        invoice_prefix: settings::invoice_prefix(&mut *state.db.acquire().await?).await?,
    }))
}

/// Bu kaynaktan bir fiş yazılmış mı (tekrar eden istek)?
async fn already_done(connection: &mut PgConnection, id: Uuid) -> Result<bool, ApiError> {
    Ok(sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM journal_entries WHERE source_type = $1 AND source_id = $2)",
    )
    .bind(SOURCE)
    .bind(id)
    .fetch_one(connection)
    .await?)
}

pub(crate) async fn write_opening(
    connection: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
    date: Date,
    description: &str,
    balances: &OpeningBalances,
) -> Result<(), ApiError> {
    let entry = balances.post().map_err(internal)?;
    ledger::write(
        connection,
        user,
        ledger::Header {
            date,
            description,
            source_type: SOURCE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    audit::record(
        connection,
        user,
        audit::Entry {
            action: "post",
            entity_type: SOURCE,
            entity_id: Some(id),
            summary: description.to_owned(),
            changes: None,
        },
    )
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Stok
// ---------------------------------------------------------------------------

/// Satırların maliyetini hesaplar; ürün adını ve tipik fiyatını doldurur. Birim maliyeti
/// girilen satır o maliyetle girer; girilmeyenler toplu alımın bedelini "miktar × tipik
/// fiyat" oranında paylaşır. Sonuç girdinin satır sırasıyladır.
pub(crate) async fn plan_stock(
    connection: &mut PgConnection,
    input: &OpeningStockInput,
) -> Result<Vec<OpeningStockCost>, ApiError> {
    let mut errors = input::Errors::default();
    if input.lines.is_empty() {
        errors.add("lines", "Açılış stoğunda satır yok.");
    }
    errors.decimal(
        "total_cost_eur",
        input.total_cost_eur,
        "Bedel",
        2,
        input::amount_limit(),
    );
    errors.finish()?;
    let mut errors = input::Errors::default();
    let ids: Vec<Uuid> = input.lines.iter().map(|l| l.product_id).collect();
    #[allow(clippy::type_complexity)]
    let products: Vec<(Uuid, String, Option<Decimal>, String, bool, String)> = sqlx::query_as(
        "SELECT id, name || coalesce(' · ' || brand, '') || ' · ' || code, list_price,
                default_currency, expiry_tracked, kind
           FROM products WHERE id = ANY($1)",
    )
    .bind(&ids)
    .fetch_all(&mut *connection)
    .await?;
    // Dağıtıma girecek satırlar: (sıra, kalem).
    let mut shared = Vec::new();
    let mut rows = Vec::with_capacity(input.lines.len());
    for (index, line) in input.lines.iter().enumerate() {
        let field = format!("lines[{index}]");
        let Some((_, label, list, currency, tracked, kind)) =
            products.iter().find(|p| p.0 == line.product_id)
        else {
            errors.add(&field, "Ürün bulunamadı.");
            continue;
        };
        if kind == "service" {
            errors.add(&field, format!("{label}: hizmetin stoğu olmaz."));
            continue;
        }
        // Satırın bütün sorunları tek cümlede: kullanıcı birini düzeltince ötekini görmez.
        let mut problems = Vec::new();
        if *tracked && line.expiry_date.is_none() {
            problems.push("SKT takip ediliyor; SKT'yi girin.");
        }
        let quantity = Quantity::new(line.quantity).ok();
        if quantity.is_none() {
            problems.push("Miktar sıfırdan büyük olmalı.");
        }
        // Tipik fiyat EUR'dur; liste fiyatı yalnızca EUR ise varsayılan olur.
        let typical = line
            .typical_price
            .or_else(|| list.filter(|_| currency == "EUR"))
            .filter(|p| *p > Decimal::ZERO);
        match line.unit_cost_eur {
            Some(cost) if cost <= Decimal::ZERO || cost.normalize().scale() > 4 => {
                problems.push("Birim maliyet sıfırdan büyük, en çok dört ondalık olmalı.");
            }
            None if typical.is_none() => problems.push(
                "Birim maliyeti ya da tipik satış fiyatını (EUR) girin; ürünün EUR liste fiyatı \
                 yok.",
            ),
            _ => {}
        }
        let Some(quantity) = quantity.filter(|_| problems.is_empty()) else {
            errors.add(&field, format!("{label}: {}", problems.join(" ")));
            continue;
        };
        match (line.unit_cost_eur, typical) {
            (Some(cost), _) => rows.push((
                line.product_id,
                label.clone(),
                line.quantity,
                typical,
                Some(cost),
            )),
            (None, Some(typical)) => {
                shared.push((
                    rows.len(),
                    OpeningItem {
                        quantity,
                        typical_price: typical,
                    },
                ));
                rows.push((
                    line.product_id,
                    label.clone(),
                    line.quantity,
                    Some(typical),
                    None,
                ));
            }
            // Yukarıda sorun olarak yazıldı.
            (None, None) => {}
        }
    }
    // Toplam bedel, hatalı satırlara bakılmadan denetlenir: hepsi bir seferde görünsün.
    let needs_total = input.lines.iter().any(|line| line.unit_cost_eur.is_none());
    if !needs_total && !input.total_cost_eur.is_zero() {
        errors.add(
            "total_cost_eur",
            "Bütün satırların birim maliyeti girildi: toplam bedeli boş bırakın.",
        );
    }
    if needs_total && input.total_cost_eur.is_zero() {
        errors.add(
            "total_cost_eur",
            "Birim maliyeti girilmeyen satırlar var: toplu alımın bedelini (EUR) yazın.",
        );
    }
    errors.finish()?;
    let items: Vec<OpeningItem> = shared.iter().map(|(_, item)| *item).collect();
    let mut costs: Vec<Option<(Decimal, Decimal)>> = vec![None; rows.len()];
    if !items.is_empty() {
        let distributed =
            opening_costs(money(input.total_cost_eur, Currency::Eur)?, &items).map_err(internal)?;
        for ((index, _), cost) in shared.iter().zip(distributed) {
            costs[*index] = Some((cost.share.amount(), cost.unit_cost.amount().normalize()));
        }
    }
    Ok(rows
        .into_iter()
        .zip(input.lines.iter())
        .zip(costs)
        .map(
            |(((product_id, product, quantity, typical, known), line), distributed)| {
                let (share_eur, unit_cost_eur, estimated) = match (known, distributed) {
                    (Some(cost), _) => (
                        (Decimal::from(quantity) * cost)
                            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero),
                        cost.normalize(),
                        line.cost_is_estimated,
                    ),
                    (None, Some((share, unit))) => (share, unit, true),
                    (None, None) => (Decimal::ZERO, Decimal::ZERO, true),
                };
                OpeningStockCost {
                    product_id,
                    product,
                    quantity,
                    typical_price: typical.unwrap_or_default().normalize(),
                    share_eur,
                    unit_cost_eur,
                    estimated,
                }
            },
        )
        .collect())
}

async fn eur_rate(db: &sqlx::PgPool, date: Date) -> Result<Decimal, ApiError> {
    Ok(rates::rate_for(db, date, Currency::Eur).await?.rate)
}

async fn preview_stock(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<OpeningStockInput>,
) -> Result<Json<OpeningStockPreview>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut connection = state.db.acquire().await?;
    let lines = plan_stock(&mut connection, &input).await?;
    let rate = eur_rate(&state.db, input.counted_on).await?;
    let total_eur: Decimal = lines.iter().map(|line| line.share_eur).sum();
    Ok(Json(OpeningStockPreview {
        total_try: money(total_eur * rate, Currency::Try)?.amount(),
        eur_rate_try: rate,
        lines,
    }))
}

async fn open_stock(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<OpeningStockInput>,
) -> Result<Json<OpeningStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let lock = settings::load(&state.db).await?.period_lock_date;
    let rate = eur_rate(&state.db, input.counted_on).await?;
    let mut tx = state.db.begin().await?;
    if !already_done(&mut tx, input.id).await? {
        if lock.is_some_and(|lock| input.counted_on <= lock) {
            return Err(ApiError::guided(
                "Dönem kilitli.".to_owned(),
                [crate::error::period_lock_action()],
            ));
        }
        let plan = plan_stock(&mut tx, &input).await?;
        sqlx::query(
            "INSERT INTO stock_counts (id, kind, counted_on, created_by)
             VALUES ($1, 'opening', $2, $3)",
        )
        .bind(input.id)
        .bind(input.counted_on)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        let mut stock = Vec::with_capacity(plan.len());
        for (line, cost) in input.lines.iter().zip(&plan) {
            let unit_try = (cost.unit_cost_eur * rate)
                .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
            let lot_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO lots (id, product_id, expiry_date, source_type, source_id, received_on,
                                   cost_currency, unit_cost_orig, unit_cost_try, unit_cost_eur,
                                   cost_is_estimated)
                 VALUES ($1, $2, $3, 'opening', $4, $5, 'EUR', $6, $7, $6, $8)",
            )
            .bind(lot_id)
            .bind(line.product_id)
            .bind(line.expiry_date)
            .bind(input.id)
            .bind(input.counted_on)
            .bind(cost.unit_cost_eur)
            .bind(unit_try)
            .bind(cost.estimated)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_count_lines (id, count_id, product_id, lot_id, expiry_date,
                                                expected_quantity, counted_quantity, unit_cost_try,
                                                unit_cost_eur)
                 VALUES ($1, $2, $3, $4, $5, 0, $6, $7, $8)",
            )
            .bind(Uuid::now_v7())
            .bind(input.id)
            .bind(line.product_id)
            .bind(lot_id)
            .bind(line.expiry_date)
            .bind(line.quantity as i32)
            .bind(unit_try)
            .bind(cost.unit_cost_eur)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                              unit_cost_eur, source_type, source_id, moved_on, created_by)
                 VALUES ($1, $2, 'opening', $3, $4, $5, $6, $7, $8, $9)",
            )
            .bind(Uuid::now_v7())
            .bind(lot_id)
            .bind(line.quantity as i32)
            .bind(unit_try)
            .bind(cost.unit_cost_eur)
            .bind(SOURCE)
            .bind(input.id)
            .bind(input.counted_on)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
            let share = money(cost.share_eur, Currency::Eur)?;
            stock.push(OpeningBalance {
                id: lot_id,
                amounts: Amounts {
                    original: share,
                    try_amount: money(cost.share_eur * rate, Currency::Try)?,
                    eur_amount: share,
                },
            });
        }
        sqlx::query(
            "UPDATE stock_counts SET status = 'posted', posted_at = now(), posted_by = $2 WHERE id = $1",
        )
        .bind(input.id)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        let total_eur: Decimal = plan.iter().map(|cost| cost.share_eur).sum();
        let estimated_eur: Decimal = plan
            .iter()
            .filter(|cost| cost.estimated)
            .map(|cost| cost.share_eur)
            .sum();
        let description = if estimated_eur == total_eur {
            format!(
                "Açılış stoğu {}: {} kalem, tahmini bedel {} EUR",
                format::date(input.counted_on),
                plan.len(),
                format::decimal(total_eur, 2)
            )
        } else {
            format!(
                "Açılış stoğu {}: {} kalem, bedel {} EUR (tahmini {} EUR)",
                format::date(input.counted_on),
                plan.len(),
                format::decimal(total_eur, 2),
                format::decimal(estimated_eur, 2)
            )
        };
        write_opening(
            &mut tx,
            &user,
            input.id,
            input.counted_on,
            &description,
            &OpeningBalances {
                stock,
                ..OpeningBalances::default()
            },
        )
        .await?;
    }
    tx.commit().await?;
    status(State(state), Extension(user)).await
}

// ---------------------------------------------------------------------------
// Açık kalemler ve kasa/banka
// ---------------------------------------------------------------------------

async fn open_items(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<OpeningItemsInput>,
) -> Result<Json<OpeningStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut errors = input::Errors::default();
    if input.items.is_empty() {
        errors.add("items", "Açık kalem yok.");
    }
    for (index, item) in input.items.iter().enumerate() {
        let field = format!("items[{index}]");
        if item.amount <= Decimal::ZERO || item.amount.normalize().scale() > 2 {
            errors.add(&field, "Tutar sıfırdan büyük, en çok iki ondalık olmalı.");
        }
        if item.due_date < item.doc_date {
            errors.add(&field, "Vade belge tarihinden önce olamaz.");
        }
    }
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    if !already_done(&mut tx, input.id).await? {
        let mut balances = OpeningBalances::default();
        for item in &input.items {
            let (doc_rates, rate_try, _) =
                rates::document_rates_in(&mut tx, input.as_of, item.currency).await?;
            let amounts = doc_rates
                .amounts(money(item.amount, item.currency)?)
                .map_err(internal)?;
            let party_ok: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1
                                 AND CASE WHEN $2 = 'receivable' THEN is_customer ELSE is_supplier END)",
            )
            .bind(item.party_id)
            .bind(match item.direction {
                OpeningDirection::Receivable => "receivable",
                OpeningDirection::Payable => "payable",
            })
            .fetch_one(&mut *tx)
            .await?;
            if !party_ok {
                return Err(ApiError::field(
                    "items",
                    "Alacak için müşteri, borç için tedarikçi seçin.",
                ));
            }
            sqlx::query(
                "INSERT INTO opening_items (id, party_id, direction, doc_no, doc_date, due_date,
                                            currency, amount, rate_try, created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
            )
            .bind(item.id)
            .bind(item.party_id)
            .bind(match item.direction {
                OpeningDirection::Receivable => "receivable",
                OpeningDirection::Payable => "payable",
            })
            .bind(input::optional(item.doc_no.clone()))
            .bind(item.doc_date)
            .bind(item.due_date)
            .bind(item.currency.code())
            .bind(item.amount)
            .bind(rate_try)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
            let balance = OpeningBalance {
                id: item.party_id,
                amounts,
            };
            match item.direction {
                OpeningDirection::Receivable => balances.receivables.push(balance),
                OpeningDirection::Payable => balances.payables.push(balance),
            }
        }
        let description = format!(
            "Açılış: {} açık kalem ({})",
            input.items.len(),
            format::date(input.as_of)
        );
        write_opening(
            &mut tx,
            &user,
            input.id,
            input.as_of,
            &description,
            &balances,
        )
        .await?;
    }
    tx.commit().await?;
    status(State(state), Extension(user)).await
}

// ---------------------------------------------------------------------------
// Yazılmış açık kalem: bakma, düzeltme, silme
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ItemRow {
    party_id: Uuid,
    party_name: String,
    direction: String,
    doc_no: Option<String>,
    doc_date: Date,
    due_date: Date,
    currency: String,
    amount: Decimal,
}

impl ItemRow {
    fn receivable(&self) -> bool {
        self.direction == "receivable"
    }

    fn currency(&self) -> Result<Currency, ApiError> {
        self.currency.parse().map_err(internal)
    }

    /// "GEC-0042 · Lab Tedarik": fişin ve geçmişin cümlesindeki ad.
    fn label(&self) -> String {
        match &self.doc_no {
            Some(no) => format!("{no} · {}", self.party_name),
            None => self.party_name.clone(),
        }
    }
}

/// Kalemi okur; `lock` verilirse satırı kilitler (ödeme eşlemesi de aynı kilidi alır).
async fn load_item(
    connection: &mut PgConnection,
    id: Uuid,
    lock: bool,
) -> Result<ItemRow, ApiError> {
    let sql = format!(
        "SELECT o.party_id, p.name AS party_name, o.direction, o.doc_no, o.doc_date, o.due_date,
                o.currency, o.amount
           FROM opening_items o JOIN parties p ON p.id = o.party_id
          WHERE o.id = $1{}",
        if lock { " FOR UPDATE OF o" } else { "" }
    );
    sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(id)
        .fetch_optional(connection)
        .await?
        .ok_or(ApiError::NotFound)
}

/// Kalemin defterdeki cari satırı: açılış fişinde, kalem düzeltildiyse son düzeltme fişinde
/// (aynı cari, para birimi, tutar ve taraf). Günü, TL ve EUR değeri.
async fn book_line(
    connection: &mut PgConnection,
    item: &ItemRow,
) -> Result<Option<(Date, Decimal, Decimal)>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT e.entry_date, l.debit_try + l.credit_try, l.amount_eur
           FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
          WHERE e.source_type IN ($1, $2) AND e.reverses_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)
            AND l.party_id = $3 AND l.currency = $4 AND l.amount_orig = $5
            AND CASE WHEN $6 THEN l.debit_try > 0 ELSE l.credit_try > 0 END
          ORDER BY e.entry_date DESC, e.entry_no DESC
          LIMIT 1",
    )
    .bind(SOURCE)
    .bind(ITEM_SOURCE)
    .bind(item.party_id)
    .bind(&item.currency)
    .bind(item.amount)
    .bind(item.receivable())
    .fetch_optional(connection)
    .await?)
}

/// Kalemi kapatan kesinleşmiş kayıtlar (geri alınmamış eşleştirmeler).
async fn item_payments(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<Vec<OpeningItemPayment>, ApiError> {
    let rows: Vec<(Uuid, Option<String>, Date, Decimal)> = sqlx::query_as(
        "SELECT pay.id, pay.payment_no, pay.payment_date, sum(a.settled_amount)
           FROM payment_allocations a JOIN payments pay ON pay.id = a.payment_id
          WHERE a.opening_item_id = $1 AND a.voided_at IS NULL AND pay.status = 'posted'
          GROUP BY pay.id ORDER BY pay.payment_date, pay.payment_no",
    )
    .bind(id)
    .fetch_all(connection)
    .await?;
    Ok(rows
        .into_iter()
        .map(
            |(payment_id, payment_no, payment_date, settled_amount)| OpeningItemPayment {
                payment_id,
                payment_no,
                payment_date,
                settled_amount,
            },
        )
        .collect())
}

async fn item_detail(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<OpeningItemDetail, ApiError> {
    let row = load_item(connection, id, false).await?;
    let payments = item_payments(connection, id).await?;
    let opened_on = book_line(connection, &row).await?.map(|(date, ..)| date);
    let settled: Decimal = payments.iter().map(|p| p.settled_amount).sum();
    Ok(OpeningItemDetail {
        id,
        party_id: row.party_id,
        direction: if row.receivable() {
            OpeningDirection::Receivable
        } else {
            OpeningDirection::Payable
        },
        currency: row.currency()?,
        open_amount: row.amount - settled,
        amount: row.amount,
        party_name: row.party_name,
        doc_no: row.doc_no,
        doc_date: row.doc_date,
        due_date: row.due_date,
        opened_on,
        payments,
    })
}

/// Yazılmış açık kalem. Cari sayfasını gören herkes görür.
async fn item(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<OpeningItemDetail>, ApiError> {
    let mut connection = state.db.acquire().await?;
    item_detail(&mut connection, id).await.map(Json)
}

/// Kalemin düzeltme fişi: eski cari satırı geri alınır, yeni değer (varsa) yazılır; fark açılış
/// hesabına gider. Fiş açılışın gününü taşır; yeni değer o günün kuruyla hesaplanır.
async fn write_item_change(
    connection: &mut PgConnection,
    user: &CurrentUser,
    id: Uuid,
    row: &ItemRow,
    new: Option<(Currency, Decimal)>,
    description: &str,
) -> Result<Option<Decimal>, ApiError> {
    let (date, book_try, book_eur) = book_line(connection, row).await?.ok_or_else(|| {
        ApiError::Conflict(
            "Bu kalemin açılış kaydı defterde bulunamadı. Kalem değiştirilemez.".to_owned(),
        )
    })?;
    crate::payments::ensure_open_period_in(connection, date).await?;
    let (new, rate_try) = match new {
        Some((currency, amount)) => {
            let (rates, rate_try, _) = rates::document_rates_in(connection, date, currency).await?;
            let amounts = rates.amounts(money(amount, currency)?).map_err(internal)?;
            (Some(amounts), Some(rate_try))
        }
        None => (None, None),
    };
    let entry = OpeningItemChange {
        party_id: row.party_id,
        account: if row.receivable() {
            RuleKey::SalesReceivable
        } else {
            RuleKey::PurchasePayable
        },
        side: if row.receivable() {
            Side::Debit
        } else {
            Side::Credit
        },
        old: Amounts {
            original: money(row.amount, row.currency()?)?,
            try_amount: money(book_try, Currency::Try)?,
            eur_amount: money(book_eur, Currency::Eur)?,
        },
        new,
    }
    .post()
    .map_err(internal)?;
    ledger::write(
        connection,
        user,
        ledger::Header {
            date,
            description,
            source_type: ITEM_SOURCE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    Ok(rate_try)
}

/// Kalemi düzeltir. Belge no, tarih ve vade her zaman değişir. Para birimi ve tutar, kaleme
/// tahsilat ya da ödeme eşlenmemişse değişir: fark açılış günü tarihli fişle açılış hesabına
/// yazılır. Cari ve yön değişmez.
async fn edit_item(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<OpeningItemEdit>,
) -> Result<Json<OpeningItemDetail>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut errors = input::Errors::default();
    if input.amount <= Decimal::ZERO || input.amount.normalize().scale() > 2 {
        errors.add("amount", "Tutar sıfırdan büyük, en çok iki ondalık olmalı.");
    } else if input.amount >= input::amount_limit() {
        errors.add("amount", "Tutar çok büyük.");
    }
    if input.due_date < input.doc_date {
        errors.add("due_date", "Vade belge tarihinden önce olamaz.");
    }
    errors.finish()?;
    let doc_no = input::optional(input.doc_no.clone());
    let mut tx = state.db.begin().await?;
    let row = load_item(&mut tx, id, true).await?;
    let old_currency = row.currency()?;
    let money_changed = old_currency != input.currency || row.amount != input.amount;
    let before = OpeningItemEdit {
        doc_no: row.doc_no.clone(),
        doc_date: row.doc_date,
        due_date: row.due_date,
        currency: old_currency,
        amount: row.amount,
    };
    let after = OpeningItemEdit {
        doc_no: doc_no.clone(),
        ..input.clone()
    };
    if before == after {
        return item_detail(&mut tx, id).await.map(Json);
    }
    let mut rate_try = None;
    let summary = if money_changed {
        if let Some(payment) = item_payments(&mut tx, id).await?.first() {
            return Err(ApiError::field(
                "amount",
                &format!(
                    "Bu kalem {} kapatılmış: para birimi ve tutar değişmez. Önce o kaydın \
                     eşleştirmesini geri alın ya da kaydı iptal edin.",
                    match &payment.payment_no {
                        Some(no) => format!("{no} numaralı kayıtla"),
                        None => "bir kayıtla".to_owned(),
                    }
                ),
            ));
        }
        let summary = format!(
            "Açılış kalemi düzeltildi: {} · {} {} → {} {}",
            row.label(),
            format::decimal(row.amount, 2),
            old_currency,
            format::decimal(input.amount, 2),
            input.currency
        );
        rate_try = write_item_change(
            &mut tx,
            &user,
            id,
            &row,
            Some((input.currency, input.amount)),
            &summary,
        )
        .await?;
        summary
    } else {
        format!("Açılış kalemi düzeltildi: {}", row.label())
    };
    sqlx::query(
        "UPDATE opening_items
            SET doc_no = $2, doc_date = $3, due_date = $4, currency = $5, amount = $6,
                rate_try = coalesce($7, rate_try)
          WHERE id = $1",
    )
    .bind(id)
    .bind(&doc_no)
    .bind(input.doc_date)
    .bind(input.due_date)
    .bind(input.currency.code())
    .bind(input.amount)
    .bind(rate_try)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: ITEM_SOURCE,
            entity_id: Some(id),
            summary,
            changes: audit::diff(&before, &after),
        },
    )
    .await?;
    let detail = item_detail(&mut tx, id).await?;
    tx.commit().await?;
    Ok(Json(detail))
}

/// Kalemi siler (ör. borç geçişten önce ödenmiş): cari satırı açılış günü tarihli fişle geri
/// alınır. Bir tahsilat ya da ödeme kaydında geçen kalem silinmez.
async fn remove_item(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    let row = load_item(&mut tx, id, true).await?;
    // Geri alınmış eşleştirme ve taslak da kalemi gösterir: kayıt geçmişi bozulmasın.
    let used: Option<(Option<String>,)> = sqlx::query_as(
        "SELECT pay.payment_no
           FROM payment_allocations a JOIN payments pay ON pay.id = a.payment_id
          WHERE a.opening_item_id = $1
          ORDER BY (pay.status = 'posted' AND a.voided_at IS NULL) DESC, pay.payment_no
          LIMIT 1",
    )
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    if let Some((payment_no,)) = used {
        return Err(ApiError::Conflict(format!(
            "Bu kalem {} geçiyor: silinemez. Kalem yanlışsa para birimini ya da tutarını düzeltin.",
            match payment_no {
                Some(no) => format!("{no} numaralı kayıtta"),
                None => "bir taslak tahsilat ya da ödemede".to_owned(),
            }
        )));
    }
    let summary = format!(
        "Açılış kalemi silindi: {} · {} {}",
        row.label(),
        format::decimal(row.amount, 2),
        row.currency
    );
    write_item_change(&mut tx, &user, id, &row, None, &summary).await?;
    sqlx::query("DELETE FROM opening_items WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: ITEM_SOURCE,
            entity_id: Some(id),
            summary,
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

async fn open_money(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<OpeningMoneyInput>,
) -> Result<Json<OpeningStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    if !already_done(&mut tx, input.id).await? {
        let mut balances = OpeningBalances::default();
        for balance in &input.balances {
            let currency: String =
                sqlx::query_scalar("SELECT currency FROM money_accounts WHERE id = $1")
                    .bind(balance.money_account_id)
                    .fetch_optional(&mut *tx)
                    .await?
                    .ok_or_else(|| ApiError::field("balances", "Kasa/banka hesabı bulunamadı."))?;
            let currency: Currency = currency.parse().map_err(internal)?;
            let (doc_rates, ..) = rates::document_rates_in(&mut tx, input.as_of, currency).await?;
            if balance.amount.is_zero() {
                continue;
            }
            balances.money.push(OpeningBalance {
                id: balance.money_account_id,
                amounts: doc_rates
                    .amounts(money(balance.amount, currency)?)
                    .map_err(internal)?,
            });
        }
        if balances.money.is_empty() {
            return Err(ApiError::field("balances", "Bakiye girilmedi."));
        }
        let description = format!(
            "Açılış: kasa ve banka bakiyeleri ({})",
            format::date(input.as_of)
        );
        write_opening(
            &mut tx,
            &user,
            input.id,
            input.as_of,
            &description,
            &balances,
        )
        .await?;
    }
    tx.commit().await?;
    status(State(state), Extension(user)).await
}

#[derive(Deserialize)]
struct MovementQuery {
    as_of: Option<String>,
}

/// Geçiş gününde ve öncesinde hareketi olan kasa/banka hesapları. Açılış bakiyesi bu
/// hareketlerden önceki bakiyedir; onay penceresi bunu söyler. Açılış kayıtları ve iptal edilen
/// (ters kayıtla geri alınan) kayıtlar sayılmaz.
async fn money_movements(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<MovementQuery>,
) -> Result<Json<Vec<OpeningMovementCount>>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut errors = input::Errors::default();
    let as_of = crate::cash::date_param(&mut errors, "as_of", query.as_of.as_deref());
    if as_of.is_none() && !errors.has("as_of") {
        errors.add("as_of", "Geçiş gününü seçin.");
    }
    errors.finish()?;
    let rows: Vec<(Uuid, i64)> = sqlx::query_as(
        "SELECT m.id, count(DISTINCT e.id)
           FROM money_accounts m
           JOIN journal_lines l ON l.account_id = m.account_id
           JOIN journal_entries e ON e.id = l.entry_id
          WHERE e.entry_date <= $1 AND e.source_type <> $2 AND e.reverses_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)
          GROUP BY m.id",
    )
    .bind(as_of)
    .bind(SOURCE)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(money_account_id, count)| OpeningMovementCount {
                money_account_id,
                count: u32::try_from(count).unwrap_or(u32::MAX),
            })
            .collect(),
    ))
}

/// Program fatura numarasının devri: eski programın son numarası. Geri alınamaz (numara
/// küçültülemez); kesilmiş faturaların numarasıyla çakışmaz.
async fn set_series(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<InvoiceSeriesInput>,
) -> Result<Json<OpeningStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    if input.last_number < 0 || !(2000..=2999).contains(&input.year) {
        return Err(ApiError::field("last_number", "Geçersiz numara ya da yıl."));
    }
    let mut tx = state.db.begin().await?;
    let prefix = settings::invoice_prefix(&mut tx).await?;
    sqlx::query(
        "INSERT INTO document_series (doc_type, year, prefix, last_number)
         VALUES ('sales_invoice', $1, $3, $2)
         ON CONFLICT (doc_type, year) DO UPDATE
            SET last_number = greatest(document_series.last_number, EXCLUDED.last_number)",
    )
    .bind(input.year)
    .bind(input.last_number)
    .bind(&prefix)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: SERIES_ENTITY,
            entity_id: None,
            summary: format!(
                "Fatura numarası devralındı: sıradaki {prefix}-{}-{:05}",
                input.year,
                input.last_number + 1
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    status(State(state), Extension(user)).await
}
