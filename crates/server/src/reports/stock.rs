//! Stok raporları (Faz 4 3.5): stok değeri, devir hızı, ölü stok. Üçü de maliyet içerir
//! (`cost.view`).
//!
//! Değer, parti miktarı × partinin birim maliyetidir (ithalat masrafları dahil; `lots`).
//! Geçmiş bir gün için miktar stok hareketlerinden (`stock_movements`, o güne kadar) geri
//! hesaplanır; birim maliyet partinin bugünkü maliyetidir.

use std::collections::{BTreeMap, BTreeSet};

use dirhem_api_types::{
    BarChart, Cell, Choice, Column, ColumnKind, PeriodKind, ReportCurrency, ReportFilter,
    ReportGroup, ReportInfo, ReportTable, Row,
};
use dirhem_domain::format;
use dirhem_domain::posting::RuleKey;
use rust_decimal::{Decimal, RoundingStrategy};
use time::{Date, Duration};
use uuid::Uuid;

use super::{Ctx, column_sum, count, money, percent};
use crate::error::ApiError;

fn info(
    key: &str,
    title: &str,
    description: &str,
    period: PeriodKind,
    currency_choice: bool,
    breakdowns: &[(&str, &str)],
    filters: Vec<ReportFilter>,
) -> ReportInfo {
    ReportInfo {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        group: ReportGroup::Stock,
        period,
        currency_choice,
        breakdowns: breakdowns
            .iter()
            .map(|(key, label)| Choice::new(key, label))
            .collect(),
        breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
        filters,
        needs_cost: true,
    }
}

pub fn catalog() -> Vec<ReportInfo> {
    vec![
        info(
            "stock-value",
            "Stok değeri",
            "Eldeki stoğun parti maliyetiyle değeri, EUR ve TL; ürün, marka ya da parti bazında.",
            PeriodKind::AsOf,
            false,
            &[("product", "Ürün"), ("brand", "Marka"), ("lot", "Parti")],
            vec![ReportFilter::Product, ReportFilter::Brand],
        ),
        info(
            "stock-turnover",
            "Stok devir hızı",
            "Dönemdeki satılan malın maliyetinin ortalama stok değerine oranı ve stokta kalma \
             süresi (gün).",
            PeriodKind::Range,
            true,
            &[("product", "Ürün"), ("brand", "Marka")],
            vec![ReportFilter::Product, ReportFilter::Brand],
        ),
        // Seçenek kırılım değil, gün eşiğidir.
        ReportInfo {
            breakdown_label: "Çıkışsız geçen süre".to_owned(),
            ..info(
                "dead-stock",
                "Ölü stok",
                "Elinde stok olup belirli bir süredir çıkışı (satış, hediye, üretim) olmayan \
                 ürünler.",
                PeriodKind::AsOf,
                false,
                &[("180", "180 gün"), ("90", "90 gün"), ("365", "365 gün")],
                vec![ReportFilter::Brand],
            )
        },
    ]
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "stock-value" => Some(stock_value(ctx).await),
        "stock-turnover" => Some(stock_turnover(ctx).await),
        "dead-stock" => Some(dead_stock(ctx).await),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Ortak
// ---------------------------------------------------------------------------

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Bir gün akşamı eldeki parti.
#[derive(sqlx::FromRow)]
struct LotRow {
    product_id: Uuid,
    code: String,
    name: String,
    brand: Option<String>,
    expiry_date: Option<Date>,
    lot_no: Option<String>,
    received_on: Date,
    cost_is_estimated: bool,
    unit_cost_eur: Decimal,
    unit_cost_try: Decimal,
    quantity: i64,
}

impl LotRow {
    /// Partinin değeri: miktar × birim maliyet, kuruşa yuvarlanmış (satırların toplamı tabloyla
    /// aynı olsun diye parti başına yuvarlanır).
    fn value(&self, currency: ReportCurrency) -> Decimal {
        let cost = match currency {
            ReportCurrency::Eur => self.unit_cost_eur,
            ReportCurrency::Try => self.unit_cost_try,
        };
        round2(Decimal::from(self.quantity) * cost)
    }

    fn product(&self) -> Product<'_> {
        Product {
            id: self.product_id,
            code: &self.code,
            name: &self.name,
            brand: self.brand.as_deref(),
        }
    }
}

/// Satırın ürünü (gruplamak için).
struct Product<'a> {
    id: Uuid,
    code: &'a str,
    name: &'a str,
    brand: Option<&'a str>,
}

/// `date` günü akşamı eldeki partiler (miktar hareketlerden), ürün ve marka süzgeçleriyle.
async fn lots_on(ctx: &Ctx<'_>, date: Date) -> Result<Vec<LotRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id AS product_id, p.code, p.name, p.brand, l.expiry_date,
                l.lot_no, l.received_on, l.cost_is_estimated, l.unit_cost_eur, l.unit_cost_try,
                sum(m.quantity)::int8 AS quantity
           FROM stock_movements m
           JOIN lots l ON l.id = m.lot_id
           JOIN products p ON p.id = l.product_id
          WHERE m.moved_on <= $1
            AND ($2::uuid IS NULL OR p.id = $2)
            AND ($3::text IS NULL
                 OR strpos(search_fold(coalesce(p.brand, '')), search_fold($3)) > 0)
          GROUP BY l.id, p.id
         HAVING sum(m.quantity) <> 0
          ORDER BY p.name COLLATE \"tr-x-icu\", p.code, l.expiry_date NULLS LAST, l.received_on",
    )
    .bind(date)
    .bind(ctx.product_id)
    .bind(ctx.brand.as_deref())
    .fetch_all(ctx.db)
    .await?)
}

fn product_cell(id: Uuid, name: &str) -> Cell {
    Cell::link(name.to_owned(), format!("/urunler/{id}"))
}

fn brand_label(brand: Option<&str>) -> String {
    brand
        .map(str::trim)
        .filter(|b| !b.is_empty())
        .map_or_else(|| "Markasız".to_owned(), str::to_owned)
}

/// Ürün ya da marka bazında toplam.
#[derive(Default)]
struct Group {
    product_id: Option<Uuid>,
    label: String,
    code: String,
    brand: String,
    products: BTreeSet<Uuid>,
    quantity: i64,
    value_eur: Decimal,
    value_try: Decimal,
}

/// Grubun anahtarı: ürün kimliği ya da marka adı.
fn group_key(by_brand: bool, product: &Product<'_>) -> String {
    if by_brand {
        brand_label(product.brand)
    } else {
        product.id.to_string()
    }
}

fn new_group(by_brand: bool, product: &Product<'_>) -> Group {
    let mut products = BTreeSet::new();
    products.insert(product.id);
    Group {
        product_id: (!by_brand).then_some(product.id),
        label: if by_brand {
            brand_label(product.brand)
        } else {
            product.name.to_owned()
        },
        code: product.code.to_owned(),
        brand: brand_label(product.brand),
        products,
        ..Group::default()
    }
}

/// Ürün ya da marka grubu taşıyan satır.
trait Grouped: From<Group> {
    fn group(&mut self) -> &mut Group;
}

impl Grouped for Group {
    fn group(&mut self) -> &mut Group {
        self
    }
}

/// Ürünün (ya da markasının) grubu; yoksa açılır.
fn group_of<'a, T: Grouped>(
    groups: &'a mut BTreeMap<String, T>,
    by_brand: bool,
    product: &Product<'_>,
) -> &'a mut T {
    let entry = groups
        .entry(group_key(by_brand, product))
        .or_insert_with(|| T::from(new_group(by_brand, product)));
    entry.group().products.insert(product.id);
    entry
}

fn group_cell(group: &Group) -> Cell {
    match group.product_id {
        Some(id) => product_cell(id, &group.label),
        None => Cell::text(group.label.clone()),
    }
}

// ---------------------------------------------------------------------------
// Stok değeri
// ---------------------------------------------------------------------------

/// Stok değeri: gün akşamı eldeki partiler × parti maliyeti, EUR (partinin EUR maliyeti) ve TL
/// (defterdeki maliyet). Kırılım ürün, marka ya da parti.
async fn stock_value(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let lots = lots_on(ctx, ctx.as_of).await?;
    let total_eur: Decimal = lots.iter().map(|l| l.value(ReportCurrency::Eur)).sum();
    let total_try: Decimal = lots.iter().map(|l| l.value(ReportCurrency::Try)).sum();
    let total_quantity: i64 = lots.iter().map(|l| l.quantity).sum();
    let estimated_eur: Decimal = lots
        .iter()
        .filter(|l| l.cost_is_estimated)
        .map(|l| l.value(ReportCurrency::Eur))
        .sum();
    let value_columns = [
        Column::new("Değer (EUR)", ColumnKind::Money),
        Column::new("Değer (TL)", ColumnKind::Money),
    ];
    let (columns, rows, totals, chart) = if ctx.by == "lot" {
        let rows = lots
            .iter()
            .map(|lot| {
                Row::new(vec![
                    product_cell(lot.product_id, &lot.name),
                    lot.lot_no
                        .clone()
                        .filter(|n| !n.trim().is_empty())
                        .map_or(Cell::Empty, Cell::Text),
                    Cell::Date(lot.received_on),
                    lot.expiry_date.map_or(Cell::Empty, Cell::Date),
                    count(lot.quantity),
                    Cell::Number(lot.unit_cost_eur),
                    Cell::Number(lot.unit_cost_try),
                    money(lot.value(ReportCurrency::Eur)),
                    money(lot.value(ReportCurrency::Try)),
                    if lot.cost_is_estimated {
                        Cell::text("Tahmini maliyet")
                    } else {
                        Cell::Empty
                    },
                ])
            })
            .collect();
        let mut columns = vec![
            Column::new("Ürün", ColumnKind::Text),
            Column::new("Parti no", ColumnKind::Text),
            Column::new("Giriş", ColumnKind::Date),
            Column::new("SKT", ColumnKind::Date),
            Column::new("Miktar", ColumnKind::Integer),
            Column::new("Birim maliyet (EUR)", ColumnKind::Rate),
            Column::new("Birim maliyet (TL)", ColumnKind::Rate),
        ];
        columns.extend(value_columns);
        columns.push(Column::new("Not", ColumnKind::Text));
        let totals = vec![
            Cell::text("Toplam"),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            count(total_quantity),
            Cell::Empty,
            Cell::Empty,
            money(total_eur),
            money(total_try),
            Cell::Empty,
        ];
        (columns, rows, totals, None)
    } else {
        let by_brand = ctx.by == "brand";
        let mut groups: BTreeMap<String, Group> = BTreeMap::new();
        for lot in &lots {
            let group = group_of(&mut groups, by_brand, &lot.product());
            group.quantity += lot.quantity;
            group.value_eur += lot.value(ReportCurrency::Eur);
            group.value_try += lot.value(ReportCurrency::Try);
        }
        let mut groups: Vec<Group> = groups.into_values().collect();
        groups.sort_by(|a, b| {
            b.value_eur
                .cmp(&a.value_eur)
                .then_with(|| format::turkish_cmp(&a.label, &b.label))
        });
        let rows = groups
            .iter()
            .map(|g| {
                let mut cells = vec![group_cell(g)];
                if by_brand {
                    cells.push(count(g.products.len()));
                } else {
                    cells.push(Cell::text(g.code.clone()));
                    cells.push(Cell::text(g.brand.clone()));
                }
                cells.extend([
                    count(g.quantity),
                    money(g.value_eur),
                    money(g.value_try),
                    percent(g.value_eur, total_eur),
                ]);
                Row::new(cells)
            })
            .collect::<Vec<_>>();
        let mut columns = if by_brand {
            vec![
                Column::new("Marka", ColumnKind::Text),
                Column::new("Ürün", ColumnKind::Integer),
            ]
        } else {
            vec![
                Column::new("Ürün", ColumnKind::Text),
                Column::new("Kod", ColumnKind::Text),
                Column::new("Marka", ColumnKind::Text),
            ]
        };
        let quantity_column = columns.len();
        columns.push(Column::new("Miktar", ColumnKind::Integer));
        columns.extend(value_columns);
        columns.push(Column::new("Pay (EUR)", ColumnKind::Percent));
        let mut totals = vec![Cell::text("Toplam")];
        totals.resize(quantity_column, Cell::Empty);
        if by_brand {
            totals[1] = count(column_sum(&rows, 1));
        }
        totals.extend([
            count(total_quantity),
            money(total_eur),
            money(total_try),
            Cell::Empty,
        ]);
        let chart = BarChart {
            label: 0,
            value: quantity_column + 1,
            limit: 12,
        };
        (columns, rows, totals, Some(chart))
    };

    let mut notes = vec![
        "Değer = parti miktarı × partinin birim maliyeti (ithalat masrafları dahil). EUR değer \
         partinin EUR maliyetiyle (alış günü kuru), TL değer defterdeki maliyetle."
            .to_owned(),
    ];
    if ctx.as_of < ctx.today {
        notes.push(
            "Geçmiş gün: miktarlar stok hareketlerinden geri hesaplanır; birim maliyet \
             partinin bugünkü maliyetidir (o günden sonra eklenen ithalat masrafı varsa dahil)."
                .to_owned(),
        );
    }
    if !estimated_eur.is_zero() {
        notes.push(format!(
            "Tahmini maliyetli partiler (açılış dağıtımı, ödünç): {} EUR.",
            format::decimal(estimated_eur, 2)
        ));
    }
    if ctx.product_id.is_none() && ctx.brand.is_none() {
        let ledger = stock_ledger_balance(ctx).await?;
        notes.push(format!(
            "Defterde ticari mallar ({}) bakiyesi aynı gün: {} TL.",
            ledger.0,
            format::decimal(ledger.1, 2)
        ));
    }
    Ok(ReportTable {
        title: format!("Stok değeri · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: Some(totals),
        notes,
        segments: None,
        chart,
    })
}

/// Ticari mallar hesabının (kural `stock.goods`) gün akşamı TL bakiyesi: hesap kodu ve tutar.
async fn stock_ledger_balance(ctx: &Ctx<'_>) -> Result<(String, Decimal), ApiError> {
    Ok(sqlx::query_as(
        "SELECT a.code,
                coalesce((SELECT sum(l.debit_try - l.credit_try)
                            FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
                           WHERE l.account_id = a.id AND e.entry_date <= $2), 0)
           FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          WHERE r.rule_key = $1",
    )
    .bind(RuleKey::StockGoods.as_str())
    .bind(ctx.as_of)
    .fetch_optional(ctx.db)
    .await?
    .unwrap_or_else(|| ("153".to_owned(), Decimal::ZERO)))
}

// ---------------------------------------------------------------------------
// Stok devir hızı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct CogsRow {
    product_id: Uuid,
    code: String,
    name: String,
    brand: Option<String>,
    sold: i64,
    cogs: Decimal,
}

impl CogsRow {
    fn product(&self) -> Product<'_> {
        Product {
            id: self.product_id,
            code: &self.code,
            name: &self.name,
            brand: self.brand.as_deref(),
        }
    }
}

/// Devir hızının bir satırı.
#[derive(Default)]
struct Turnover {
    group: Group,
    sold: i64,
    cogs: Decimal,
    opening: Decimal,
    closing: Decimal,
}

impl From<Group> for Turnover {
    fn from(group: Group) -> Self {
        Turnover {
            group,
            ..Turnover::default()
        }
    }
}

impl Grouped for Turnover {
    fn group(&mut self) -> &mut Group {
        &mut self.group
    }
}

impl Turnover {
    fn average(&self) -> Decimal {
        (self.opening + self.closing) / Decimal::TWO
    }

    /// SMM ÷ ortalama stok, iki ondalık; ortalama stok sıfırsa boş.
    fn ratio(&self) -> Cell {
        let average = self.average();
        if average.is_zero() {
            return Cell::Empty;
        }
        Cell::Number(round2(self.cogs / average))
    }

    /// Stokta kalma: ortalama stok × gün ÷ SMM, tam gün; SMM sıfırsa boş.
    fn days(&self, period_days: i64) -> Cell {
        if self.cogs <= Decimal::ZERO {
            return Cell::Empty;
        }
        Cell::Number(
            (self.average() * Decimal::from(period_days) / self.cogs)
                .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero),
        )
    }

    fn cells(&self, period_days: i64) -> [Cell; 7] {
        [
            count(self.sold),
            money(self.cogs),
            money(self.opening),
            money(self.closing),
            money(self.average()),
            self.ratio(),
            self.days(period_days),
        ]
    }
}

/// Stok devir hızı (varsayılan tanım): dönemdeki satılan malın maliyeti ÷ ortalama stok değeri,
/// ortalama = (dönem başı + dönem sonu) ÷ 2. Stokta kalma süresi = ortalama stok × dönemin gün
/// sayısı ÷ SMM. SMM satış hareketlerinin parti maliyetidir (iptal ve iade düşülmüş).
async fn stock_turnover(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let currency = ctx.currency;
    let start = ctx.from.previous_day().unwrap_or(ctx.from);
    let opening = lots_on(ctx, start).await?;
    let closing = lots_on(ctx, ctx.to).await?;
    let sql = format!(
        "SELECT p.id AS product_id, p.code, p.name, p.brand, -sum(m.quantity)::int8 AS sold,
                -sum(m.quantity * m.{cost}) AS cogs
           FROM stock_movements m
           JOIN lots l ON l.id = m.lot_id
           JOIN products p ON p.id = l.product_id
          WHERE m.movement_type IN ('sale', 'sale_cancel', 'sale_return')
            AND m.moved_on BETWEEN $1 AND $2
            AND ($3::uuid IS NULL OR p.id = $3)
            AND ($4::text IS NULL
                 OR strpos(search_fold(coalesce(p.brand, '')), search_fold($4)) > 0)
          GROUP BY p.id",
        cost = match currency {
            ReportCurrency::Eur => "unit_cost_eur",
            ReportCurrency::Try => "unit_cost_try",
        },
    );
    let cogs: Vec<CogsRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .bind(ctx.product_id)
        .bind(ctx.brand.as_deref())
        .fetch_all(ctx.db)
        .await?;

    let by_brand = ctx.by == "brand";
    let mut groups: BTreeMap<String, Turnover> = BTreeMap::new();
    for lot in &opening {
        group_of(&mut groups, by_brand, &lot.product()).opening += lot.value(currency);
    }
    for lot in &closing {
        group_of(&mut groups, by_brand, &lot.product()).closing += lot.value(currency);
    }
    for sold in &cogs {
        let row = group_of(&mut groups, by_brand, &sold.product());
        row.sold += sold.sold;
        row.cogs += sold.cogs;
    }
    let mut groups: Vec<Turnover> = groups
        .into_values()
        .filter(|t| {
            t.sold != 0 || !t.cogs.is_zero() || !t.opening.is_zero() || !t.closing.is_zero()
        })
        .map(|mut t| {
            t.cogs = round2(t.cogs);
            t
        })
        .collect();
    groups.sort_by(|a, b| {
        b.cogs
            .cmp(&a.cogs)
            .then_with(|| format::turkish_cmp(&a.group.label, &b.group.label))
    });
    let period_days = (ctx.to - ctx.from).whole_days() + 1;
    let mut total = Turnover::default();
    let rows: Vec<Row> = groups
        .iter()
        .map(|t| {
            total.sold += t.sold;
            total.cogs += t.cogs;
            total.opening += t.opening;
            total.closing += t.closing;
            let mut cells = vec![group_cell(&t.group)];
            if !by_brand {
                cells.push(Cell::text(t.group.brand.clone()));
            }
            cells.extend(t.cells(period_days));
            Row::new(cells)
        })
        .collect();
    let code = currency.code();
    let mut columns = if by_brand {
        vec![Column::new("Marka", ColumnKind::Text)]
    } else {
        vec![
            Column::new("Ürün", ColumnKind::Text),
            Column::new("Marka", ColumnKind::Text),
        ]
    };
    let first_value = columns.len();
    columns.extend([
        Column::new("Satılan (adet)", ColumnKind::Integer),
        Column::new(
            &format!("Satılan malın maliyeti ({code})"),
            ColumnKind::Money,
        ),
        Column::new(&format!("Dönem başı stok ({code})"), ColumnKind::Money),
        Column::new(&format!("Dönem sonu stok ({code})"), ColumnKind::Money),
        Column::new(&format!("Ortalama stok ({code})"), ColumnKind::Money),
        Column::new("Devir hızı (kat)", ColumnKind::Rate),
        Column::new("Stokta kalma (gün)", ColumnKind::Integer),
    ]);
    let mut totals = vec![Cell::text("Toplam")];
    totals.resize(first_value, Cell::Empty);
    totals.extend(total.cells(period_days));
    Ok(ReportTable {
        title: format!("Stok devir hızı · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: Some(totals),
        notes: vec![
            "Devir hızı = dönemdeki satılan malın maliyeti ÷ ortalama stok değeri; \
             ortalama stok = (dönem başı + dönem sonu) ÷ 2. Stokta kalma (gün) = ortalama stok \
             × dönemin gün sayısı ÷ satılan malın maliyeti."
                .to_owned(),
            format!(
                "Dönem başı stoğu {} akşamı, dönem sonu stoğu {} akşamı itibarıyladır; değer \
                 parti maliyetiyle.",
                format::date(start),
                format::date(ctx.to)
            ),
            "Satılan malın maliyeti: satışların parti maliyeti, iptal ve iadeler düşülmüş. Hediye, imha ve sayım \
             farkı dahil değildir."
                .to_owned(),
            match currency {
                ReportCurrency::Eur => "EUR: partilerin EUR maliyetiyle (alış günü kuru).",
                ReportCurrency::Try => "TL: defterdeki maliyetle.",
            }
            .to_owned(),
        ],
        segments: None,
        chart: Some(BarChart {
            label: 0,
            value: first_value + 1,
            limit: 12,
        }),
    })
}

// ---------------------------------------------------------------------------
// Ölü stok
// ---------------------------------------------------------------------------

/// Ölü stok (varsayılan tanım): gün akşamı elinde stok olan ve en az N gündür çıkışı olmayan
/// ürünler. Çıkış: satış, hediye, üretimde kullanım (iptal edilenler sayılmaz); imha, sayım
/// farkı ve iade çıkış sayılmaz. Bekleme son çıkıştan sayılır; eldeki partilerin hepsi son
/// çıkıştan sonra geldiyse (ya da hiç çıkış yoksa) eldeki en eski partinin giriş gününden.
async fn dead_stock(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let days: i64 = ctx.by.parse().unwrap_or(180);
    let lots = lots_on(ctx, ctx.as_of).await?;
    let last_outflows: Vec<(Uuid, Date)> = sqlx::query_as(
        "SELECT l.product_id, max(m.moved_on)
           FROM stock_movements m
           JOIN lots l ON l.id = m.lot_id
          WHERE m.quantity < 0 AND m.moved_on <= $1
            AND m.movement_type IN ('sale', 'giveaway', 'production_use')
            AND NOT EXISTS (
                SELECT 1 FROM stock_movements r
                 WHERE r.source_id = m.source_id AND r.lot_id = m.lot_id AND r.quantity > 0
                   AND r.movement_type IN ('sale_cancel', 'giveaway', 'production_use'))
          GROUP BY l.product_id",
    )
    .bind(ctx.as_of)
    .fetch_all(ctx.db)
    .await?;
    let last_outflows: BTreeMap<Uuid, Date> = last_outflows.into_iter().collect();

    struct Idle {
        group: Group,
        oldest: Date,
    }
    let mut products: BTreeMap<Uuid, Idle> = BTreeMap::new();
    for lot in lots.iter().filter(|l| l.quantity > 0) {
        let idle = products.entry(lot.product_id).or_insert_with(|| Idle {
            group: new_group(false, &lot.product()),
            oldest: lot.received_on,
        });
        idle.oldest = idle.oldest.min(lot.received_on);
        idle.group.quantity += lot.quantity;
        idle.group.value_eur += lot.value(ReportCurrency::Eur);
        idle.group.value_try += lot.value(ReportCurrency::Try);
    }
    let mut dead: Vec<(Idle, Option<Date>, i64)> = products
        .into_iter()
        .filter_map(|(id, idle)| {
            let last = last_outflows.get(&id).copied();
            let since = last.map_or(idle.oldest, |last| last.max(idle.oldest));
            let waited = (ctx.as_of - since).whole_days();
            (waited >= days).then_some((idle, last, waited))
        })
        .collect();
    dead.sort_by(|a, b| {
        b.0.group
            .value_eur
            .cmp(&a.0.group.value_eur)
            .then_with(|| format::turkish_cmp(&a.0.group.label, &b.0.group.label))
    });
    let rows: Vec<Row> = dead
        .iter()
        .map(|(idle, last, waited)| {
            let g = &idle.group;
            Row::new(vec![
                group_cell(g),
                Cell::text(g.brand.clone()),
                last.map_or(Cell::Empty, Cell::Date),
                count(*waited),
                count(g.quantity),
                money(g.value_eur),
                money(g.value_try),
            ])
        })
        .collect();
    let totals = vec![
        Cell::text("Toplam"),
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        count(column_sum(&rows, 4)),
        money(column_sum(&rows, 5)),
        money(column_sum(&rows, 6)),
    ];
    let threshold = ctx.as_of - Duration::days(days);
    Ok(ReportTable {
        title: format!("Ölü stok · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns: vec![
            Column::new("Ürün", ColumnKind::Text),
            Column::new("Marka", ColumnKind::Text),
            Column::new("Son çıkış", ColumnKind::Date),
            Column::new("Bekleme (gün)", ColumnKind::Integer),
            Column::new("Miktar", ColumnKind::Integer),
            Column::new("Değer (EUR)", ColumnKind::Money),
            Column::new("Değer (TL)", ColumnKind::Money),
        ],
        rows,
        totals: Some(totals),
        notes: vec![
            format!(
                "Elinde stok olup en az {days} gündür ({} ve öncesinden beri) çıkışı olmayan \
                 ürünler.",
                format::date(threshold)
            ),
            "Çıkış: satış, hediye ve üretimde kullanım (iptal edilenler sayılmaz); imha, sayım \
             farkı ve iade sayılmaz."
                .to_owned(),
            "Bekleme son çıkıştan sayılır; eldeki partilerin hepsi son çıkıştan sonra geldiyse \
             ya da hiç çıkış olmadıysa eldeki en eski partinin giriş gününden."
                .to_owned(),
        ],
        segments: None,
        chart: Some(BarChart {
            label: 0,
            value: 5,
            limit: 12,
        }),
    })
}
