//! Kur ve nakit raporları (Faz 4 3.4): kur farkı, nakit akışı, tahsilat projeksiyonu, alacak ve
//! borç yaşlandırma.
//!
//! Açık kalemler (projeksiyon, yaşlandırma) `GET /api/v1/open-items` ile aynı tanımdır:
//! kesinleşmiş faturalar ve geçişte devralınan açık kalemler, kesinleşmiş ödemelerin
//! eşleştirmeleri düşülmüş; tutarlar belgenin kendi para birimindedir. Burada geçmiş bir gün
//! için de hesaplanır: o güne kadar kesilen belgeler, o güne kadarki ödemeler.

use std::collections::BTreeMap;

use dirhem_api_types::{
    BarChart, Cell, Choice, Column, ColumnKind, PeriodKind, ReportFilter, ReportGroup, ReportInfo,
    ReportTable, Row,
};
use dirhem_domain::format;
use dirhem_domain::posting::RuleKey;
use rust_decimal::Decimal;
use time::{Date, Duration};
use uuid::Uuid;

use super::{Ctx, column_sum, count, currency_note, money, signed_amount};
use crate::error::ApiError;

#[allow(clippy::too_many_arguments)]
fn info(
    key: &str,
    title: &str,
    description: &str,
    period: PeriodKind,
    currency_choice: bool,
    breakdowns: &[(&str, &str)],
    filters: Vec<ReportFilter>,
    needs_cost: bool,
) -> ReportInfo {
    ReportInfo {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        group: ReportGroup::Cash,
        period,
        currency_choice,
        breakdowns: breakdowns
            .iter()
            .map(|(key, label)| Choice::new(key, label))
            .collect(),
        breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
        filters,
        needs_cost,
    }
}

pub fn catalog() -> Vec<ReportInfo> {
    vec![
        info(
            "fx-differences",
            "Kur farkı",
            "Kambiyo kârı ve zararı, belge bazında; TL defterden.",
            PeriodKind::Range,
            false,
            &[("document", "Belge"), ("party", "Cari"), ("month", "Aylık")],
            vec![ReportFilter::Customer, ReportFilter::Supplier],
            // Kambiyo kârı ve zararı kâr/zarar kalemidir.
            true,
        ),
        info(
            "cash-flow",
            "Nakit akışı",
            "Kasa ve banka hesaplarının girişleri ve çıkışları; açılış ve kapanış bakiyesiyle.",
            PeriodKind::Range,
            true,
            &[
                ("account", "Hesap"),
                ("month", "Aylık"),
                ("kind", "İşlem türü"),
            ],
            Vec::new(),
            false,
        ),
        info(
            "collection-forecast",
            "Tahsilat projeksiyonu",
            "Açık alacakların vadesine göre haftalık ya da aylık dağılımı, para birimi bazında.",
            PeriodKind::AsOf,
            false,
            &[("week", "Haftalık"), ("month", "Aylık")],
            vec![ReportFilter::Customer],
            false,
        ),
        info(
            "aging",
            "Alacak yaşlandırma",
            "Açık alacaklar vadeden bu yana geçen güne göre: vadesi gelmemiş, 0–30, 31–60, 61–90, \
             90+ gün; para birimi bazında.",
            PeriodKind::AsOf,
            false,
            &[("party", "Müşteri"), ("document", "Belge")],
            vec![ReportFilter::Customer],
            false,
        ),
        info(
            "payables-aging",
            "Borç yaşlandırma",
            "Tedarikçilere açık borçlar vadeden bu yana geçen güne göre: vadesi gelmemiş, 0–30, \
             31–60, 61–90, 90+ gün; para birimi bazında.",
            PeriodKind::AsOf,
            false,
            &[("party", "Tedarikçi"), ("document", "Belge")],
            vec![ReportFilter::Supplier],
            false,
        ),
    ]
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "fx-differences" => Some(fx_differences(ctx).await),
        "cash-flow" => Some(cash_flow(ctx).await),
        "collection-forecast" => Some(collection_forecast(ctx).await),
        "aging" => Some(aging(ctx, Side::Receivable).await),
        "payables-aging" => Some(aging(ctx, Side::Payable).await),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Ortak
// ---------------------------------------------------------------------------

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// "Kasım 2026".
fn month_label(date: Date) -> String {
    let index = usize::from(u8::from(date.month())).saturating_sub(1);
    format!("{} {}", MONTHS[index], date.year())
}

fn month_start(date: Date) -> Date {
    date.replace_day(1).unwrap_or(date)
}

/// Sonraki ayın ilk günü.
fn next_month(date: Date) -> Date {
    let start = month_start(date);
    let days = i64::from(start.month().length(start.year()));
    start + Duration::days(days)
}

/// Haftanın pazartesisi.
fn week_start(date: Date) -> Date {
    date - Duration::days(i64::from(date.weekday().number_days_from_monday()))
}

/// Para birimlerinin sırası: EUR, TL, sonra diğerleri.
fn currency_rank(code: &str) -> (u8, &str) {
    match code {
        "EUR" => (0, code),
        "TRY" => (1, code),
        _ => (2, code),
    }
}

fn sorted_currencies<'a>(codes: impl Iterator<Item = &'a str>) -> Vec<String> {
    let mut list: Vec<&str> = codes.collect();
    list.sort_by_key(|c| currency_rank(c));
    list.dedup();
    list.into_iter().map(str::to_owned).collect()
}

/// Para hücresi; sıfırsa boş (seyrek tablolarda okunur kalsın diye).
fn money_or_empty(value: Decimal) -> Cell {
    if value.is_zero() {
        Cell::Empty
    } else {
        money(value)
    }
}

fn party_cell(id: Option<Uuid>, name: Option<String>) -> Cell {
    match (id, name) {
        (Some(id), Some(name)) => Cell::link(name, format!("/cariler/{id}")),
        (_, Some(name)) => Cell::text(name),
        _ => Cell::Empty,
    }
}

/// Muhasebe kuralının (`posting_rules`) hesabı: kimlik ve kod.
async fn rule_account(ctx: &Ctx<'_>, key: RuleKey) -> Result<(Uuid, String), ApiError> {
    sqlx::query_as(
        "SELECT a.id, a.code FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          WHERE r.rule_key = $1",
    )
    .bind(key.as_str())
    .fetch_optional(ctx.db)
    .await?
    .ok_or_else(|| ApiError::internal(format!("{key} kuralına hesap eşlenmemiş")))
}

/// Yevmiye kaynağının görünen adı.
fn source_label(source_type: &str) -> &'static str {
    match source_type {
        "sales_invoice" => "Satış faturası",
        "legacy_invoice" => "Eski fatura",
        "purchase_invoice" => "Alış faturası",
        "payment" => "Ödeme",
        "payment_in" => "Tahsilat",
        "payment_out" => "Tediye",
        "payment_allocation" => "Eşleştirme",
        "cheque" => "Çek",
        "opening" | "opening_item" => "Açılış",
        "import_cost" => "İthalat masrafı",
        "expense" => "Masraf",
        "payroll_accrual" => "Yazılan maaş",
        "salary_payment" => "Maaş ödemesi",
        "money_transfer" => "Virman",
        "owner_movement" => "İşletme sahibi",
        "fx_revaluation" => "Kur değerlemesi",
        "loan_disbursement" => "Kredi kullandırımı",
        "loan_payment" => "Kredi ödemesi",
        _ => "Diğer",
    }
}

/// Belgenin arayüzdeki adresi (`money_ui::source_link` ile aynı eşleme; eşleştirme ödemeye,
/// ithalat masrafı dosyasına gider). `id` hedef belgenin kimliğidir.
pub(super) fn source_href(source_type: &str, id: Option<Uuid>) -> Option<String> {
    Some(match source_type {
        "sales_invoice" => format!("/satis/{}", id?),
        "legacy_invoice" => format!("/eski-faturalar/{}", id?),
        "purchase_invoice" => format!("/alis/{}", id?),
        "payment" | "payment_allocation" => format!("/odeme/{}", id?),
        "import_cost" => format!("/ithalat/{}", id?),
        "expense" => format!("/giderler/{}", id?),
        "cheque" => "/cekler".to_owned(),
        "money_transfer" | "owner_movement" => "/kasa-banka".to_owned(),
        "payroll_accrual" | "salary_payment" => "/personel".to_owned(),
        "fx_revaluation" => "/donem-sonu".to_owned(),
        "loan_disbursement" | "loan_payment" => "/krediler".to_owned(),
        _ => return None,
    })
}

// ---------------------------------------------------------------------------
// Kur farkı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct FxRow {
    source_type: String,
    entry_date: Date,
    description: String,
    gain: Decimal,
    loss: Decimal,
    party_id: Option<Uuid>,
    party_name: Option<String>,
    document_no: Option<String>,
    target_id: Option<Uuid>,
}

/// Kur farkı: kambiyo kârı ve zararı hesaplarının (kural `fx.gain`, `fx.loss`) satırları,
/// kaynak belge bazında. Belgenin iptali (ters fiş) ve eşleştirmenin geri alınması aynı
/// kaynağı taşıdığı için dönem içinde birbirini götürür; sıfırlanan belge listelenmez.
///
/// Mali borçların kur zararı finansman giderindedir (kural `loan.fx_loss`, 780); o hesapta faiz
/// ve masraf da vardır. Kur farkı satırı yalnızca TL'dir (orijinal tutarı TL) ve dövizli bir
/// fişte durur; faiz ve masraf satırları kredinin para birimindedir. TL kredide kur farkı yoktur.
async fn fx_differences(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let (gain_account, gain_code) = rule_account(ctx, RuleKey::FxGain).await?;
    let (loss_account, fx_loss_code) = rule_account(ctx, RuleKey::FxLoss).await?;
    let (borrowing_account, borrowing_code) = rule_account(ctx, RuleKey::LoanFxLoss).await?;
    let loss_code = if borrowing_code == fx_loss_code {
        fx_loss_code.clone()
    } else {
        format!("{fx_loss_code} / {borrowing_code}")
    };
    let rows: Vec<FxRow> = sqlx::query_as(
        "WITH g AS (
             SELECT e.source_type, e.source_id, min(e.entry_date) AS entry_date,
                    (array_agg(e.description ORDER BY e.entry_date, e.entry_no))[1] AS description,
                    sum(CASE WHEN l.account_id = $3 THEN l.credit_try - l.debit_try ELSE 0 END)
                        AS gain,
                    sum(CASE WHEN l.account_id = $4 THEN l.debit_try - l.credit_try
                             WHEN l.account_id = $7 THEN l.debit_try - l.credit_try
                             ELSE 0 END)
                        AS loss
               FROM journal_lines l
               JOIN journal_entries e ON e.id = l.entry_id
              WHERE e.entry_date BETWEEN $1 AND $2 AND e.source_type <> 'year_end_close'
                AND (l.account_id IN ($3, $4)
                     OR (l.account_id = $7 AND l.currency = 'TRY'
                         AND EXISTS (SELECT 1 FROM journal_lines o
                                      WHERE o.entry_id = e.id AND o.currency <> 'TRY')))
              GROUP BY e.source_type, e.source_id
         ), d AS (
             SELECT g.*,
                    -- Kur değerlemesi birçok cariyi birden değerler: cari yazılmaz.
                    CASE WHEN g.source_type <> 'fx_revaluation' THEN coalesce(
                        (SELECT x.party_id FROM journal_entries e2
                           JOIN journal_lines x ON x.entry_id = e2.id
                          WHERE e2.source_type = g.source_type AND e2.source_id = g.source_id
                            AND x.party_id IS NOT NULL
                          ORDER BY e2.fiscal_year, e2.entry_no, x.line_no
                          LIMIT 1),
                        CASE WHEN g.source_type = 'cheque'
                             THEN (SELECT c.party_id FROM cheques c WHERE c.id = g.source_id) END
                    ) END AS party_id,
                    CASE g.source_type
                        WHEN 'sales_invoice' THEN
                            (SELECT i.invoice_no FROM sales_invoices i WHERE i.id = g.source_id)
                        WHEN 'purchase_invoice' THEN
                            (SELECT i.supplier_invoice_no FROM purchase_invoices i
                              WHERE i.id = g.source_id)
                        WHEN 'payment' THEN
                            (SELECT p.payment_no FROM payments p WHERE p.id = g.source_id)
                        WHEN 'payment_allocation' THEN
                            (SELECT p.payment_no FROM payment_allocations a
                               JOIN payments p ON p.id = a.payment_id WHERE a.id = g.source_id)
                        WHEN 'cheque' THEN
                            (SELECT c.bank_name || ' ' || c.cheque_no FROM cheques c
                              WHERE c.id = g.source_id)
                        WHEN 'import_cost' THEN
                            (SELECT f.file_no FROM import_costs c
                               JOIN import_files f ON f.id = c.import_file_id
                              WHERE c.id = g.source_id)
                        WHEN 'expense' THEN
                            (SELECT x.document_no FROM expenses x WHERE x.id = g.source_id)
                    END AS document_no,
                    CASE g.source_type
                        WHEN 'payment_allocation' THEN
                            (SELECT a.payment_id FROM payment_allocations a WHERE a.id = g.source_id)
                        WHEN 'import_cost' THEN
                            (SELECT c.import_file_id FROM import_costs c WHERE c.id = g.source_id)
                        ELSE g.source_id
                    END AS target_id
               FROM g
              WHERE g.gain <> 0 OR g.loss <> 0
         )
         SELECT d.source_type, d.entry_date, d.description, d.gain, d.loss, d.party_id,
                p.name AS party_name, d.document_no, d.target_id
           FROM d
           LEFT JOIN parties p ON p.id = d.party_id
          WHERE ($5::uuid IS NULL OR d.party_id = $5) AND ($6::uuid IS NULL OR d.party_id = $6)
          ORDER BY d.entry_date, d.document_no NULLS LAST, d.description",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .bind(gain_account)
    .bind(loss_account)
    .bind(ctx.customer_id)
    .bind(ctx.supplier_id)
    .bind(borrowing_account)
    .fetch_all(ctx.db)
    .await?;

    let gain_label = format!("Kâr ({gain_code}, TL)");
    let loss_label = format!("Zarar ({loss_code}, TL)");
    let amounts = |gain: Decimal, loss: Decimal| [money(gain), money(loss), money(gain - loss)];
    let (columns, table_rows, net_column): (Vec<Column>, Vec<Row>, usize) = match ctx.by.as_str() {
        "party" => {
            let mut groups: BTreeMap<(String, Option<Uuid>), (i64, Decimal, Decimal)> =
                BTreeMap::new();
            for row in &rows {
                let name = row
                    .party_name
                    .clone()
                    .unwrap_or_else(|| "Carisiz".to_owned());
                let entry = groups.entry((name, row.party_id)).or_default();
                entry.0 += 1;
                entry.1 += row.gain;
                entry.2 += row.loss;
            }
            let mut groups: Vec<_> = groups.into_iter().collect();
            groups.sort_by(|a, b| {
                (b.1.1 - b.1.2)
                    .cmp(&(a.1.1 - a.1.2))
                    .then_with(|| format::turkish_cmp(&a.0.0, &b.0.0))
            });
            let rows = groups
                .into_iter()
                .map(|((name, id), (documents, gain, loss))| {
                    let mut cells = vec![party_cell(id, Some(name)), count(documents)];
                    cells.extend(amounts(gain, loss));
                    Row::new(cells)
                })
                .collect();
            (
                vec![
                    Column::new("Cari", ColumnKind::Text),
                    Column::new("Belge", ColumnKind::Integer),
                ],
                rows,
                4,
            )
        }
        "month" => {
            let mut groups: BTreeMap<Date, (i64, Decimal, Decimal)> = BTreeMap::new();
            for row in &rows {
                let entry = groups.entry(month_start(row.entry_date)).or_default();
                entry.0 += 1;
                entry.1 += row.gain;
                entry.2 += row.loss;
            }
            let rows = groups
                .into_iter()
                .map(|(month, (documents, gain, loss))| {
                    let mut cells = vec![Cell::text(month_label(month)), count(documents)];
                    cells.extend(amounts(gain, loss));
                    Row::new(cells)
                })
                .collect();
            (
                vec![
                    Column::new("Ay", ColumnKind::Text),
                    Column::new("Belge", ColumnKind::Integer),
                ],
                rows,
                4,
            )
        }
        _ => {
            let rows = rows
                .iter()
                .map(|row| {
                    let kind = source_label(&row.source_type);
                    let text = match row.document_no.as_deref().filter(|n| !n.is_empty()) {
                        Some(no) => format!("{kind} {no}"),
                        None => kind.to_owned(),
                    };
                    let document = match source_href(&row.source_type, row.target_id) {
                        Some(href) => Cell::link(text, href),
                        None => Cell::text(text),
                    };
                    let mut cells = vec![
                        Cell::Date(row.entry_date),
                        document,
                        party_cell(row.party_id, row.party_name.clone()),
                        Cell::text(row.description.clone()),
                    ];
                    cells.extend(amounts(row.gain, row.loss));
                    Row::new(cells)
                })
                .collect();
            (
                vec![
                    Column::new("Tarih", ColumnKind::Date),
                    Column::new("Belge", ColumnKind::Text),
                    Column::new("Cari", ColumnKind::Text),
                    Column::new("Açıklama", ColumnKind::Text),
                ],
                rows,
                6,
            )
        }
    };
    let gain_column = net_column - 2;
    let gain: Decimal = rows.iter().map(|r| r.gain).sum();
    let loss: Decimal = rows.iter().map(|r| r.loss).sum();
    let mut totals = vec![Cell::text("Toplam")];
    totals.resize(gain_column, Cell::Empty);
    if ctx.by != "document" {
        totals[1] = count(column_sum(&table_rows, 1));
    }
    totals.extend(amounts(gain, loss));
    let mut columns = columns;
    columns.extend([
        Column::new(&gain_label, ColumnKind::Money),
        Column::new(&loss_label, ColumnKind::Money),
        Column::new("Net (TL)", ColumnKind::Money),
    ]);
    Ok(ReportTable {
        title: format!("Kur farkı · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows: table_rows,
        totals: Some(totals),
        notes: vec![
            format!(
                "Kur farkı yalnızca TL defterde oluşur ({gain_code} kambiyo kârları, \
                 {fx_loss_code} kambiyo zararları). EUR raporlarda kur farkı yoktur: EUR \
                 karşılıkları işlem günü kuruyla sabittir."
            ),
            format!(
                "Banka kredisinin kur zararı KKTC Tek Düzen Hesap Planı gereği finansman \
                 giderine ({borrowing_code}) yazılır ve zarar sütununa dahildir."
            ),
            "İptal edilen belgenin ve geri alınan eşleştirmenin kur farkı ters kaydıyla birlikte \
             düşülür."
                .to_owned(),
        ],
        chart: (ctx.by != "document").then_some(BarChart {
            label: 0,
            value: net_column,
            limit: 12,
        }),
    })
}

// ---------------------------------------------------------------------------
// Nakit akışı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct MoneyAccountRow {
    id: Uuid,
    name: String,
    currency: String,
    is_active: bool,
}

#[derive(sqlx::FromRow)]
struct FlowRow {
    money_account_id: Uuid,
    /// Dönemden önce mi (açılış bakiyesine girer).
    before: bool,
    month: Date,
    kind: String,
    money_in: Decimal,
    money_out: Decimal,
    net: Decimal,
    /// Hesabın kendi para biriminde, işaretli.
    own: Decimal,
}

/// Bir hesabın ya da ayın dökümü.
#[derive(Default, Clone, Copy)]
struct Flow {
    opening: Decimal,
    money_in: Decimal,
    money_out: Decimal,
}

impl Flow {
    fn closing(&self) -> Decimal {
        self.opening + self.money_in - self.money_out
    }

    fn cells(&self) -> [Cell; 4] {
        [
            money(self.opening),
            money(self.money_in),
            money(self.money_out),
            money(self.closing()),
        ]
    }
}

/// Nakit akışı: kasa ve banka hesaplarının (`money_accounts`) defter satırları. Giriş ve çıkış
/// kaynak belge bazında netleştirilir (iptal edilen ödeme ters kaydıyla birlikte düşer).
/// Geçişteki açılış fişi giriş sayılmaz; açılış bakiyesine eklenir.
async fn cash_flow(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let accounts: Vec<MoneyAccountRow> = sqlx::query_as(
        "SELECT m.id, m.name, m.currency, m.is_active FROM money_accounts m
          ORDER BY m.is_active DESC, m.kind DESC, m.currency, m.name COLLATE \"tr-x-icu\"",
    )
    .fetch_all(ctx.db)
    .await?;
    let sql = format!(
        "WITH moves AS (
             SELECT m.id AS money_account_id, e.entry_date < $1 AS before,
                    e.entry_date - (extract(day FROM e.entry_date)::int - 1) AS month,
                    CASE WHEN pay.id IS NOT NULL THEN 'payment_' || pay.direction
                         ELSE e.source_type END AS kind,
                    sum({amount}) AS amount,
                    sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
                        AS own
               FROM journal_lines l
               JOIN journal_entries e ON e.id = l.entry_id
               JOIN money_accounts m ON m.account_id = l.account_id
               LEFT JOIN payments pay ON e.source_type = 'payment' AND pay.id = e.source_id
              WHERE e.entry_date <= $2
              GROUP BY m.id, e.source_type, e.source_id, pay.id, 2, 3
         )
         SELECT money_account_id, before, month, kind,
                coalesce(sum(amount) FILTER (WHERE amount > 0), 0) AS money_in,
                coalesce(-sum(amount) FILTER (WHERE amount < 0), 0) AS money_out,
                sum(amount) AS net, sum(own) AS own
           FROM moves
          GROUP BY 1, 2, 3, 4",
        amount = signed_amount(ctx.currency),
    );
    let flows: Vec<FlowRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_all(ctx.db)
        .await?;

    // Açılış bakiyesine giren satır: dönemden önceki her şey ve dönem içindeki açılış fişi.
    let is_opening = |f: &FlowRow| f.before || f.kind == "opening";
    let mut total = Flow::default();
    for flow in &flows {
        if is_opening(flow) {
            total.opening += flow.net;
        } else {
            total.money_in += flow.money_in;
            total.money_out += flow.money_out;
        }
    }
    let code = ctx.currency.code();
    let amount_columns = [
        Column::new(&format!("Açılış ({code})"), ColumnKind::Money),
        Column::new(&format!("Giriş ({code})"), ColumnKind::Money),
        Column::new(&format!("Çıkış ({code})"), ColumnKind::Money),
        Column::new(&format!("Kapanış ({code})"), ColumnKind::Money),
    ];
    let mut chart = None;
    let (mut columns, rows, label_columns) = match ctx.by.as_str() {
        "month" => {
            let mut months: BTreeMap<Date, Flow> = BTreeMap::new();
            let mut month = month_start(ctx.from);
            while month <= ctx.to {
                months.insert(month, Flow::default());
                month = next_month(month);
            }
            let mut before = Decimal::ZERO;
            for flow in &flows {
                if flow.before {
                    before += flow.net;
                    continue;
                }
                let entry = months.entry(flow.month).or_default();
                if flow.kind == "opening" {
                    entry.opening += flow.net;
                } else {
                    entry.money_in += flow.money_in;
                    entry.money_out += flow.money_out;
                }
            }
            let mut running = before;
            let rows = months
                .into_iter()
                .map(|(month, mut flow)| {
                    flow.opening += running;
                    running = flow.closing();
                    let mut cells = vec![Cell::text(month_label(month))];
                    cells.extend(flow.cells());
                    Row::new(cells)
                })
                .collect();
            (vec![Column::new("Ay", ColumnKind::Text)], rows, 1)
        }
        "kind" => {
            let mut kinds: BTreeMap<&str, (Decimal, Decimal)> = BTreeMap::new();
            for flow in flows.iter().filter(|f| !is_opening(f)) {
                let entry = kinds.entry(source_label(&flow.kind)).or_default();
                entry.0 += flow.money_in;
                entry.1 += flow.money_out;
            }
            let mut kinds: Vec<_> = kinds.into_iter().collect();
            kinds.sort_by(|a, b| format::turkish_cmp(a.0, b.0));
            let rows = kinds
                .into_iter()
                .map(|(label, (money_in, money_out))| {
                    Row::new(vec![
                        Cell::text(label),
                        Cell::Empty,
                        money_or_empty(money_in),
                        money_or_empty(money_out),
                        Cell::Empty,
                    ])
                })
                .collect();
            (vec![Column::new("İşlem türü", ColumnKind::Text)], rows, 1)
        }
        _ => {
            let mut by_account: BTreeMap<Uuid, (Flow, Decimal, bool)> = BTreeMap::new();
            for flow in &flows {
                let entry = by_account.entry(flow.money_account_id).or_default();
                entry.2 = true;
                entry.1 += flow.own;
                if is_opening(flow) {
                    entry.0.opening += flow.net;
                } else {
                    entry.0.money_in += flow.money_in;
                    entry.0.money_out += flow.money_out;
                }
            }
            let rows = accounts
                .iter()
                .filter_map(|account| {
                    let (flow, own, seen) =
                        by_account.get(&account.id).copied().unwrap_or_default();
                    // Pasif ve hareketsiz hesaplar listelenmez.
                    if !account.is_active && !seen {
                        return None;
                    }
                    let mut cells = vec![
                        Cell::link(
                            account.name.clone(),
                            format!("/hesap-hareketleri/{}", account.id),
                        ),
                        Cell::text(account.currency.clone()),
                    ];
                    cells.extend(flow.cells());
                    cells.push(money(own));
                    Some(Row::new(cells))
                })
                .collect();
            chart = Some(BarChart {
                label: 0,
                value: 5,
                limit: 12,
            });
            (
                vec![
                    Column::new("Hesap", ColumnKind::Text),
                    Column::new("Para birimi", ColumnKind::Text),
                ],
                rows,
                2,
            )
        }
    };
    columns.extend(amount_columns);
    let mut totals = vec![Cell::text("Toplam")];
    totals.resize(label_columns, Cell::Empty);
    totals.extend(total.cells());
    if ctx.by == "account" {
        columns.push(Column::new(
            "Bakiye (hesabın para biriminde)",
            ColumnKind::Money,
        ));
        totals.push(Cell::Empty);
    }
    Ok(ReportTable {
        title: format!("Nakit akışı · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: Some(totals),
        notes: vec![
            currency_note(ctx.currency),
            "Geçişteki açılış fişi giriş sayılmaz; açılış bakiyesine eklenir. İptal edilen \
             belgeler ters kaydıyla birlikte düşülür."
                .to_owned(),
            "Hesaplar arası virman iki hesapta da görünür (birinde çıkış, ötekinde giriş). \
             Müşteriden alınan çek bankada tahsil edildiği gün giriş olur."
                .to_owned(),
        ],
        chart,
    })
}

// ---------------------------------------------------------------------------
// Açık kalemler: tahsilat projeksiyonu ve yaşlandırma
// ---------------------------------------------------------------------------

#[derive(Clone, Copy, PartialEq, Eq)]
enum Side {
    /// Müşterilerden alacaklar (satış faturaları).
    Receivable,
    /// Tedarikçilere borçlar (alış faturaları).
    Payable,
}

#[derive(sqlx::FromRow)]
struct OpenDoc {
    /// `invoice` ya da `opening` (geçişte devralınan açık kalem).
    kind: String,
    id: Uuid,
    party_id: Uuid,
    party_name: String,
    document_no: String,
    due_date: Date,
    currency: String,
    open_amount: Decimal,
}

impl OpenDoc {
    fn cell(&self, side: Side) -> Cell {
        if self.kind == "opening" {
            return Cell::link(
                format!("Açılış kalemi {}", self.document_no),
                format!("/acilis-kalemi/{}", self.id),
            );
        }
        let path = match side {
            Side::Receivable => "satis",
            Side::Payable => "alis",
        };
        Cell::link(self.document_no.clone(), format!("/{path}/{}", self.id))
    }
}

/// `as_of` günü açık olan belgeler: o güne kadar kesilmiş kesinleşmiş faturalar ve açılış
/// kalemleri; o güne kadarki kesinleşmiş ödemelerin (geri alınmamış) eşleştirmeleri düşülmüş.
/// İptal edilen fatura hiç sayılmaz (iptal ters fişi faturanın tarihini taşır).
async fn open_documents(
    ctx: &Ctx<'_>,
    side: Side,
    party: Option<Uuid>,
) -> Result<Vec<OpenDoc>, ApiError> {
    let (table, party_column, number, link, direction) = match side {
        Side::Receivable => (
            "sales_invoices",
            "customer_id",
            "invoice_no",
            "sales_invoice_id",
            "receivable",
        ),
        Side::Payable => (
            "purchase_invoices",
            "supplier_id",
            "supplier_invoice_no",
            "purchase_invoice_id",
            "payable",
        ),
    };
    let settled = |column: &str, id: &str| {
        format!(
            "coalesce((SELECT sum(a.settled_amount) FROM payment_allocations a
                         JOIN payments pay ON pay.id = a.payment_id
                        WHERE a.{column} = {id} AND a.voided_at IS NULL
                          AND pay.status = 'posted' AND pay.payment_date <= $1), 0)"
        )
    };
    let sql = format!(
        "SELECT d.kind, d.id, d.party_id, p.name AS party_name, d.document_no, d.due_date,
                d.currency, d.gross - d.settled AS open_amount
           FROM (SELECT 'invoice' AS kind, i.id, i.{party_column} AS party_id,
                        coalesce(i.{number}, '') AS document_no, i.due_date, i.currency,
                        i.gross_amount AS gross, {invoice_settled} AS settled
                   FROM {table} i
                  WHERE i.status = 'posted' AND i.invoice_date <= $1
                 UNION ALL
                 SELECT 'opening', o.id, o.party_id, coalesce(o.doc_no, ''), o.due_date,
                        o.currency, o.amount, {opening_settled}
                   FROM opening_items o
                  WHERE o.direction = $2 AND o.doc_date <= $1) d
           JOIN parties p ON p.id = d.party_id
          WHERE d.gross - d.settled > 0 AND ($3::uuid IS NULL OR d.party_id = $3)
          ORDER BY d.due_date, d.document_no",
        invoice_settled = settled(link, "i.id"),
        opening_settled = settled("opening_item_id", "o.id"),
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.as_of)
        .bind(direction)
        .bind(party)
        .fetch_all(ctx.db)
        .await?)
}

/// Açık kalemlerin ortak açıklamaları.
fn open_item_notes(side: Side) -> Vec<String> {
    let mut notes = vec![
        "Tutarlar belgenin kendi para birimindedir; farklı para birimleri toplanmaz.".to_owned(),
        "Geçişte devralınan açık kalemler dahildir. Belgeye eşlenmemiş ödemeler düşülmez; cari \
         bakiyeden farkı buradan gelir."
            .to_owned(),
    ];
    if side == Side::Payable {
        notes.push(
            "İthalat masrafları (nakliyeci, gümrükçü) ve veresiye giderler belge olarak \
             izlenmez; bu tabloda yoktur, cari bakiyede görünür."
                .to_owned(),
        );
    }
    notes
}

/// Bir dilimin para birimi bazında tutarları ve belge sayısı.
#[derive(Default)]
struct Bucket {
    documents: i64,
    amounts: BTreeMap<String, Decimal>,
}

impl Bucket {
    fn add(&mut self, doc: &OpenDoc) {
        self.documents += 1;
        *self.amounts.entry(doc.currency.clone()).or_default() += doc.open_amount;
    }

    fn cells(&self, label: Cell, currencies: &[String]) -> Vec<Cell> {
        let mut cells = vec![label, count(self.documents)];
        cells.extend(currencies.iter().map(|c| {
            self.amounts
                .get(c)
                .copied()
                .map_or(Cell::Empty, money_or_empty)
        }));
        cells
    }
}

/// Projeksiyonun bir vade dilimi ve dilimdeki müşteriler (ad, kimlik).
type ForecastBucket = (Bucket, BTreeMap<(String, Uuid), Bucket>);

/// Tahsilat projeksiyonu: açık alacaklar vadesine göre haftalara (pazartesi–pazar) ya da aylara
/// dağıtılır; günden önce vadesi gelenler "Vadesi geçmiş" satırındadır. Her dilimin altında
/// müşteriler.
async fn collection_forecast(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let docs = open_documents(ctx, Side::Receivable, ctx.customer_id).await?;
    let monthly = ctx.by == "month";
    let currencies = sorted_currencies(docs.iter().map(|d| d.currency.as_str()));
    // Anahtar: dilimin ilk günü; `None` vadesi geçmiş.
    let mut buckets: BTreeMap<Option<Date>, ForecastBucket> = BTreeMap::new();
    for doc in &docs {
        let key = (doc.due_date >= ctx.as_of).then(|| {
            if monthly {
                month_start(doc.due_date)
            } else {
                week_start(doc.due_date)
            }
        });
        let (bucket, parties) = buckets.entry(key).or_default();
        bucket.add(doc);
        parties
            .entry((doc.party_name.clone(), doc.party_id))
            .or_default()
            .add(doc);
    }
    let label = |key: Option<Date>| match key {
        None => "Vadesi geçmiş".to_owned(),
        Some(start) if monthly => month_label(start),
        Some(start) => format!(
            "{} – {}",
            format::date(start.max(ctx.as_of)),
            format::date(start + Duration::days(6))
        ),
    };
    let mut total = Bucket::default();
    let mut rows = Vec::new();
    for (key, (bucket, parties)) in &buckets {
        rows.push(Row::new(bucket.cells(Cell::text(label(*key)), &currencies)));
        let mut parties: Vec<_> = parties.iter().collect();
        parties.sort_by(|a, b| format::turkish_cmp(&a.0.0, &b.0.0));
        for ((name, id), party) in parties {
            rows.push(Row {
                level: 1,
                ..Row::new(party.cells(
                    Cell::link(name.clone(), format!("/cariler/{id}")),
                    &currencies,
                ))
            });
        }
        total.documents += bucket.documents;
        for (code, amount) in &bucket.amounts {
            *total.amounts.entry(code.clone()).or_default() += amount;
        }
    }
    let mut columns = vec![
        Column::new("Vade", ColumnKind::Text),
        Column::new("Belge", ColumnKind::Integer),
    ];
    columns.extend(
        currencies
            .iter()
            .map(|c| Column::new(&format!("Tutar ({c})"), ColumnKind::Money)),
    );
    let mut notes = vec![format!(
        "Vadesi geçmiş: {} öncesinde vadesi gelmiş, henüz kapanmamış kalemler. Portföydeki \
         çekler dahil değildir (çekle kapanan alacak açık değildir).",
        format::date(ctx.as_of)
    )];
    notes.extend(open_item_notes(Side::Receivable));
    Ok(ReportTable {
        title: format!("Tahsilat projeksiyonu · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: Some(total.cells(Cell::text("Toplam"), &currencies)),
        notes,
        chart: (currencies.len() == 1).then_some(BarChart {
            label: 0,
            value: 2,
            limit: 12,
        }),
    })
}

const AGE_BUCKETS: [&str; 5] = [
    "Vadesi gelmemiş",
    "0–30 gün",
    "31–60 gün",
    "61–90 gün",
    "90+ gün",
];

/// Vadeden bu yana geçen güne göre dilim: eksi gün vadesi gelmemiştir; vade günü 0'dır.
fn age_bucket(days: i64) -> usize {
    match days {
        ..0 => 0,
        0..=30 => 1,
        31..=60 => 2,
        61..=90 => 3,
        _ => 4,
    }
}

/// Yaşlandırma: açık kalemler cari (ya da belge) bazında, para birimine göre gruplu; her para
/// biriminin sonunda ara toplam satırı. Farklı para birimleri toplanmadığı için genel toplam
/// satırı yoktur.
async fn aging(ctx: &Ctx<'_>, side: Side) -> Result<ReportTable, ApiError> {
    let party = match side {
        Side::Receivable => ctx.customer_id,
        Side::Payable => ctx.supplier_id,
    };
    let docs = open_documents(ctx, side, party).await?;
    let by_document = ctx.by == "document";
    let currencies = sorted_currencies(docs.iter().map(|d| d.currency.as_str()));
    let days_of = |doc: &OpenDoc| (ctx.as_of - doc.due_date).whole_days();
    let buckets_of = |amounts: &[Decimal; 5]| amounts.map(money_or_empty);
    let mut rows = Vec::new();
    for currency in &currencies {
        let in_currency = docs.iter().filter(|d| &d.currency == currency);
        let mut subtotal = [Decimal::ZERO; 5];
        if by_document {
            let mut list: Vec<&OpenDoc> = in_currency.collect();
            list.sort_by_key(|d| (d.due_date, d.document_no.clone()));
            for doc in list {
                let days = days_of(doc);
                let mut amounts = [Decimal::ZERO; 5];
                amounts[age_bucket(days)] = doc.open_amount;
                subtotal[age_bucket(days)] += doc.open_amount;
                let mut cells = vec![
                    doc.cell(side),
                    party_cell(Some(doc.party_id), Some(doc.party_name.clone())),
                    Cell::Date(doc.due_date),
                    count(days),
                    Cell::text(currency.clone()),
                ];
                cells.extend(buckets_of(&amounts));
                cells.push(money(doc.open_amount));
                rows.push(Row::new(cells));
            }
        } else {
            let mut parties: BTreeMap<(String, Uuid), [Decimal; 5]> = BTreeMap::new();
            for doc in in_currency {
                let bucket = age_bucket(days_of(doc));
                parties
                    .entry((doc.party_name.clone(), doc.party_id))
                    .or_default()[bucket] += doc.open_amount;
                subtotal[bucket] += doc.open_amount;
            }
            let mut parties: Vec<_> = parties.into_iter().collect();
            parties.sort_by(|a, b| {
                let total = |x: &[Decimal; 5]| x.iter().copied().sum::<Decimal>();
                total(&b.1)
                    .cmp(&total(&a.1))
                    .then_with(|| format::turkish_cmp(&a.0.0, &b.0.0))
            });
            for ((name, id), amounts) in parties {
                let mut cells = vec![
                    party_cell(Some(id), Some(name)),
                    Cell::text(currency.clone()),
                ];
                cells.extend(buckets_of(&amounts));
                cells.push(money(amounts.iter().copied().sum()));
                rows.push(Row::new(cells));
            }
        }
        let mut cells = vec![Cell::text(format!("Toplam {currency}"))];
        if by_document {
            cells.extend([Cell::Empty, Cell::Empty, Cell::Empty]);
        }
        cells.push(Cell::text(currency.clone()));
        cells.extend(subtotal.map(money));
        cells.push(money(subtotal.iter().copied().sum()));
        rows.push(Row {
            emphasis: true,
            ..Row::new(cells)
        });
    }
    let (title, party_label) = match side {
        Side::Receivable => ("Alacak yaşlandırma", "Müşteri"),
        Side::Payable => ("Borç yaşlandırma", "Tedarikçi"),
    };
    let mut columns = if by_document {
        vec![
            Column::new("Belge", ColumnKind::Text),
            Column::new(party_label, ColumnKind::Text),
            Column::new("Vade", ColumnKind::Date),
            Column::new("Gün", ColumnKind::Integer),
        ]
    } else {
        vec![Column::new(party_label, ColumnKind::Text)]
    };
    columns.push(Column::new("Para birimi", ColumnKind::Text));
    columns.extend(
        AGE_BUCKETS
            .iter()
            .map(|label| Column::new(label, ColumnKind::Money)),
    );
    columns.push(Column::new("Toplam", ColumnKind::Money));
    let mut notes = vec![format!(
        "Gün: vadeden {} gününe kadar geçen gün; vade günü 0, eksi değer vadesi gelmemiş.",
        format::date(ctx.as_of)
    )];
    notes.extend(open_item_notes(side));
    Ok(ReportTable {
        title: format!("{title} · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: None,
        notes,
        chart: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use time::Month;

    fn day(month: Month, day: u8) -> Date {
        Date::from_calendar_date(2026, month, day).unwrap()
    }

    #[test]
    fn age_buckets_follow_the_plan() {
        assert_eq!(age_bucket(-1), 0);
        assert_eq!(age_bucket(0), 1);
        assert_eq!(age_bucket(30), 1);
        assert_eq!(age_bucket(31), 2);
        assert_eq!(age_bucket(60), 2);
        assert_eq!(age_bucket(61), 3);
        assert_eq!(age_bucket(90), 3);
        assert_eq!(age_bucket(91), 4);
    }

    #[test]
    fn weeks_start_on_monday_and_months_roll_over() {
        // 30 Kasım 2026 pazartesi.
        assert_eq!(
            week_start(day(Month::December, 3)),
            day(Month::November, 30)
        );
        assert_eq!(
            week_start(day(Month::November, 30)),
            day(Month::November, 30)
        );
        assert_eq!(
            next_month(day(Month::December, 15)),
            Date::from_calendar_date(2027, Month::January, 1).unwrap()
        );
        assert_eq!(month_label(day(Month::November, 5)), "Kasım 2026");
        assert_eq!(
            sorted_currencies(["TRY", "USD", "EUR", "TRY"].into_iter()),
            ["EUR", "TRY", "USD"]
        );
    }
}
