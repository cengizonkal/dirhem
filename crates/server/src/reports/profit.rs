//! Kârlılık raporları (Faz 4 3.3): kâr/zarar, brüt kâr marjı, gider dağılımı, gider dökümü,
//! personel maliyeti. Hepsi maliyet içerir: `cost.view` izni ister.
//!
//! - Kâr/zarar yevmiyeden okunur (gelir tablosu düzeni: 60 satışlar, 61 indirimler, 62 satışların
//!   maliyeti, 63 ve 7 faaliyet giderleri (760, 770), 64/65 diğer faaliyet gelir ve giderleri
//!   (kur farkı 646/656), 66 ve 78 finansman, 67/68 olağandışı (imha 689); ayrıca sayım
//!   farkları (197/397)). Düzen KKTC Tek Düzen Hesap Planı Kılavuzu'nun gelir tablosudur.
//!   EUR tutarlar satırların işlem günü kuruyla sabitlenmiş karşılıklarıdır; satılan malın EUR
//!   maliyeti partinin EUR maliyetidir. Bu yüzden EUR ile alınıp EUR ile satılan malın EUR kârı
//!   alış ile satış arasındaki kur değişiminden etkilenmez.
//! - Brüt kâr marjı kalem düzeyindedir: kalemin cirosu satış raporlarındaki gibi faturanın
//!   defterdeki tutarından dağıtılır; maliyeti kalemin düştüğü partilerin satış anındaki birim
//!   maliyetidir (`stock_movements`, yevmiyedeki 621 satırıyla aynı tutar). Tahmini maliyetli
//!   partilerden (`lots.cost_is_estimated`: açılış stoğu, ödünç) yapılan satışlar ayrı satırda.
//! - Gider dağılımının her satırı gider dökümüne bağlantıdır: döküm aynı satırları belge belge
//!   listeler, toplamı dağılımdaki tutara eşittir.

use std::collections::HashMap;

use dirhem_api_types::{
    BarChart, Cell, Choice, Column, ColumnKind, PeriodKind, Permission, ReportCurrency,
    ReportFilter, ReportGroup, ReportInfo, ReportTable, Row,
};
use dirhem_domain::format;
use rust_decimal::Decimal;
use time::{Date, Month};
use uuid::Uuid;

use super::cash::source_href;
use super::sales::{self, SaleLine, by_amount_desc, month_label, report_currency, split};
use super::{Ctx, count, currency_note, money, percent, signed_amount};
use crate::error::ApiError;

pub fn catalog() -> Vec<ReportInfo> {
    let info = |key: &str, title: &str, description: &str, breakdowns, filters| ReportInfo {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        group: ReportGroup::Profit,
        period: PeriodKind::Range,
        currency_choice: true,
        breakdowns,
        breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
        filters,
        needs_cost: true,
    };
    vec![
        info(
            "profit-loss",
            "Kâr/zarar",
            "Satışlar − satılan malın maliyeti = brüt kâr; giderler, kur farkı ve diğer \
             kalemlerle dönem kârı.",
            Vec::new(),
            Vec::new(),
        ),
        info(
            "gross-margin",
            "Brüt kâr marjı",
            "Satış, satılan partilerin maliyeti ve brüt kâr; tahmini maliyetli açılış stoğundan \
             yapılan satışlar ayrı satırda.",
            vec![
                Choice::new("product", "Ürün"),
                Choice::new("customer", "Müşteri"),
                Choice::new("brand", "Marka"),
            ],
            vec![
                ReportFilter::Customer,
                ReportFilter::Product,
                ReportFilter::Brand,
            ],
        ),
        info(
            "expense-breakdown",
            "Gider dağılımı",
            "Faaliyet giderleri kategori, hesap ya da ay bazında. Bir satırın belgelerini görmek \
             için satırın adına basın.",
            vec![
                Choice::new("category", "Kategori"),
                Choice::new("account", "Hesap"),
                Choice::new("month", "Aylık"),
            ],
            Vec::new(),
        ),
        ReportInfo {
            breakdown_label: "Sıralama".to_owned(),
            ..info(
                EXPENSE_DETAIL,
                "Gider dökümü",
                "Giderler belge belge: tarih, açıklama, belge no, kategori, hesap ve tutar. \
                 Belgeyi açmak için açıklamasına basın.",
                vec![
                    Choice::new("date", "Tarihe göre"),
                    Choice::new("amount", "Tutara göre"),
                ],
                vec![ReportFilter::ExpenseCategory, ReportFilter::ExpenseAccount],
            )
        },
        info(
            "personnel-cost",
            "Personel maliyeti",
            "Yazılan maaşlar ile sosyal sigorta ve vergi giderleri.",
            vec![Choice::new("kind", "Kalem"), Choice::new("month", "Aylık")],
            Vec::new(),
        ),
    ]
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "profit-loss" => Some(profit_loss(ctx).await),
        "gross-margin" => Some(gross_margin(ctx).await),
        "expense-breakdown" => Some(expense_breakdown(ctx).await),
        EXPENSE_DETAIL => Some(expense_detail(ctx).await),
        "personnel-cost" => Some(personnel_cost(ctx).await),
        _ => None,
    }
}

const EUR_COST_NOTE: &str = "Satılan malın EUR maliyeti partinin EUR maliyetidir (EUR alışta \
                             alış belgesindeki tutar): EUR ile alınıp EUR ile satılan malın EUR \
                             kârı kur değişiminden etkilenmez.";

const ESTIMATED_NOTE: &str = "Tahmini maliyetli partiler: açılış stoğuna dağıtılan maliyet ve \
                              ödünç alınan malın geçici maliyeti. Bu satışların kârı maliyet \
                              kesinleşince değişebilir.";

const BEFORE_OPENING_NOTE: &str = "Dönemde eski programdan aktarılan geçiş öncesi maaş, prim ve \
                                   giderler var. Geçiş öncesi satışlar ve satılan malın maliyeti \
                                   henüz deftere girmedi: bu aylar için kâr/zarar eksiktir.";

/// Eski satışların fişinin kaynak türü (`old_program::history`).
const LEGACY_SALE: &str = "legacy_invoice";

/// Dönemin geçiş öncesi kayıtları.
struct BeforeOpening {
    /// Eski programdan aktarılan masraf ya da maaş var.
    costs: bool,
    /// Dönemdeki eski satışların satışı ve tahmini maliyeti (raporun para biriminde).
    sales: Option<(Decimal, Decimal)>,
    /// Eski satışlar deftere yazıldı (herhangi bir dönemde).
    sales_posted: bool,
}

impl BeforeOpening {
    /// Kâr/zarar raporunun notu.
    fn note(&self) -> Option<String> {
        if let Some((revenue, cost)) = self.sales {
            let mut text = "Dönemde eski programdan aktarılan geçiş öncesi satışlar var: \
                            karşı hesap 500, cari ve stok bakiyeleri değişmez."
                .to_owned();
            if cost.is_zero() {
                text.push_str(" Bu satışların maliyeti bilinmiyor: kâr fazla görünür.");
            } else if !revenue.is_zero() {
                text.push_str(&format!(
                    " Satılan malın maliyeti tahminidir: satış × %{}.",
                    format::decimal((cost / revenue * Decimal::ONE_HUNDRED).round_dp(1), 1)
                ));
            }
            return Some(text);
        }
        (self.costs && !self.sales_posted).then(|| BEFORE_OPENING_NOTE.to_owned())
    }
}

/// Dönemde eski programdan aktarılan geçiş öncesi masraf, maaş ya da satış var mı.
async fn before_opening(ctx: &Ctx<'_>) -> Result<BeforeOpening, ApiError> {
    let costs: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM journal_entries e
                         WHERE e.entry_date BETWEEN $1 AND $2 AND e.reverses_id IS NULL
                           AND ((e.source_type = 'expense'
                                 AND e.source_id IN (SELECT id FROM expenses WHERE before_opening))
                             OR (e.source_type = 'payroll_accrual'
                                 AND e.source_id IN (SELECT id FROM payroll_accruals
                                                      WHERE before_opening))))",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_one(ctx.db)
    .await?;
    let sql = format!(
        "SELECT count(*) > 0,
                coalesce(-sum({amount}) FILTER (WHERE r.rule_key = 'sales.revenue'), 0),
                coalesce(sum({amount}) FILTER (WHERE r.rule_key = 'cogs'), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN posting_rules r ON r.account_id = l.account_id
          WHERE e.source_type = $3 AND e.entry_date BETWEEN $1 AND $2",
        amount = signed_amount(ctx.currency),
    );
    let (any, revenue, cost): (bool, Decimal, Decimal) = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .bind(LEGACY_SALE)
        .fetch_one(ctx.db)
        .await?;
    let sales_posted: bool =
        sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM journal_entries WHERE source_type = $1)")
            .bind(LEGACY_SALE)
            .fetch_one(ctx.db)
            .await?;
    Ok(BeforeOpening {
        costs,
        sales: (any && !revenue.is_zero()).then_some((revenue, cost)),
        sales_posted,
    })
}

/// Yevmiye kaynağının görünen adı (gider kategorisi olmayan satırlar için).
fn source_label(source_type: &str) -> &'static str {
    match source_type {
        "payroll_accrual" => "Yazılan maaşlar",
        "stock_issue" => "Stoktan çıkış (hediye, imha)",
        "stock_count" => "Sayım",
        "sales_invoice" => "Satış faturaları",
        "legacy_invoice" => "Geçiş öncesi satışlar (eski program)",
        "purchase_invoice" => "Alış faturaları",
        "import_cost" => "İthalat masrafları",
        "payment" => "Tahsilat ve ödemeler",
        "cheque" => "Çekler",
        "production" => "Üretim",
        "opening" | "opening_item" => "Açılış",
        "salary_payment" => "Maaş ödemeleri",
        "fx_revaluation" => "Kur değerlemesi",
        _ => "Diğer",
    }
}

// ---------------------------------------------------------------------------
// Kâr/zarar
// ---------------------------------------------------------------------------

/// Gelir tablosunun bölümü; sıra tablodaki sıradır.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
enum Section {
    GrossSales,
    Deductions,
    Cogs,
    Operating,
    OtherIncome,
    OtherExpense,
    Finance,
    ExtraIncome,
    ExtraExpense,
    Count,
    Other,
}

impl Section {
    const ALL: [Section; 11] = [
        Section::GrossSales,
        Section::Deductions,
        Section::Cogs,
        Section::Operating,
        Section::OtherIncome,
        Section::OtherExpense,
        Section::Finance,
        Section::ExtraIncome,
        Section::ExtraExpense,
        Section::Count,
        Section::Other,
    ];

    /// Hesap kodundan bölüm. Sayım farkı hesapları (197/397) gelir tablosu hesabı değilse ayrı
    /// bölümdedir. 7 grubu (7/A) yıl sonunda 6 grubuna yansıtılır; rapor kapanış fişlerini
    /// saymadığı için 7 grubunu yansıtılacağı yerde gösterir: 78 finansman giderleri 66 ile,
    /// kalanı faaliyet giderleriyle (kılavuzun gelir tablosu: finansman giderleri faaliyet
    /// kârından sonra gelir).
    fn of(code: &str, count_account: bool) -> Section {
        match code.get(..2) {
            Some("60") => Section::GrossSales,
            Some("61") => Section::Deductions,
            Some("62") => Section::Cogs,
            Some("63") => Section::Operating,
            Some("64") => Section::OtherIncome,
            Some("65") => Section::OtherExpense,
            Some("66" | "78") => Section::Finance,
            Some("67") => Section::ExtraIncome,
            Some("68") => Section::ExtraExpense,
            _ if code.starts_with('7') => Section::Operating,
            _ if count_account => Section::Count,
            _ => Section::Other,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Section::GrossSales => "Brüt satışlar",
            Section::Deductions => "Satış indirimleri",
            Section::Cogs => "Satılan malın maliyeti",
            Section::Operating => "Faaliyet giderleri",
            Section::OtherIncome => "Diğer faaliyetlerden gelir ve kârlar",
            Section::OtherExpense => "Diğer faaliyetlerden gider ve zararlar",
            Section::Finance => "Finansman giderleri",
            Section::ExtraIncome => "Olağandışı gelir ve kârlar",
            Section::ExtraExpense => "Olağandışı gider ve zararlar",
            Section::Count => "Sayım farkları",
            Section::Other => "Diğer gelir ve giderler",
        }
    }

    /// Boşken de gösterilen bölümler.
    fn always_shown(self) -> bool {
        matches!(
            self,
            Section::GrossSales | Section::Cogs | Section::Operating
        )
    }

    /// Bölümden sonra gelen ara toplam.
    fn subtotal(self) -> Option<&'static str> {
        match self {
            Section::Deductions => Some("Net satışlar"),
            Section::Cogs => Some("Brüt satış kârı"),
            Section::Operating => Some("Faaliyet kârı"),
            _ => None,
        }
    }
}

#[derive(sqlx::FromRow)]
struct LedgerRow {
    code: String,
    name: String,
    count_account: bool,
    category: Option<String>,
    source_type: String,
    /// Borç artı, alacak eksi.
    amount: Decimal,
}

/// Dönemin gelir ve gider satırları (ve sayım farkı hesapları): hesap, gider kategorisi ve
/// kaynak bazında.
async fn ledger_rows(ctx: &Ctx<'_>) -> Result<Vec<LedgerRow>, ApiError> {
    let sql = format!(
        "WITH counted AS (
             SELECT account_id FROM posting_rules
              WHERE rule_key IN ('stock.count_shortage', 'stock.count_surplus')
         )
         SELECT a.code, a.name, a.id IN (SELECT account_id FROM counted) AS count_account,
                c.name AS category, e.source_type, sum({amount}) AS amount
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           LEFT JOIN expenses x ON e.source_type = 'expense' AND x.id = e.source_id
           LEFT JOIN expense_categories c ON c.id = x.category_id
          WHERE e.entry_date BETWEEN $1 AND $2 AND e.source_type <> 'year_end_close'
            AND (a.kind IN ('income', 'expense') OR a.id IN (SELECT account_id FROM counted))
          GROUP BY a.code, a.name, a.id, c.name, e.source_type
          ORDER BY a.code",
        amount = signed_amount(ctx.currency),
    );
    Ok(sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_all(ctx.db)
        .await?)
}

/// Bir hesabın satırları: kategori ya da kaynak bazında.
struct AccountSum {
    code: String,
    name: String,
    /// Kârı artıran artı (gelir), azaltan eksi (gider).
    effect: Decimal,
    parts: Vec<(String, Decimal)>,
}

fn add_part(parts: &mut Vec<(String, Decimal)>, label: String, amount: Decimal) {
    match parts.iter_mut().find(|(l, _)| *l == label) {
        Some((_, sum)) => *sum += amount,
        None => parts.push((label, amount)),
    }
}

async fn profit_loss(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let rows = ledger_rows(ctx).await?;
    let mut sections: HashMap<Section, Vec<AccountSum>> = HashMap::new();
    for row in rows {
        let effect = -row.amount;
        let accounts = sections
            .entry(Section::of(&row.code, row.count_account))
            .or_default();
        let at = match accounts.iter().position(|a| a.code == row.code) {
            Some(at) => at,
            None => {
                accounts.push(AccountSum {
                    code: row.code.clone(),
                    name: row.name.clone(),
                    effect: Decimal::ZERO,
                    parts: Vec::new(),
                });
                accounts.len() - 1
            }
        };
        let account = &mut accounts[at];
        account.effect += effect;
        let label = row
            .category
            .unwrap_or_else(|| source_label(&row.source_type).to_owned());
        add_part(&mut account.parts, label, effect);
    }

    // Satılan malın maliyetinin tahmini maliyetli partilerden gelen kısmı: satış fişlerinin
    // partili (153) satırları.
    let sql = format!(
        "SELECT coalesce(sum({amount}), 0)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN lots lo ON lo.id = l.lot_id
          WHERE e.source_type = 'sales_invoice' AND lo.cost_is_estimated
            AND e.entry_date BETWEEN $1 AND $2",
        amount = signed_amount(ctx.currency),
    );
    let estimated_cost: Decimal = sqlx::query_scalar(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_one(ctx.db)
        .await?;

    let total_of = |section: Section| -> Decimal {
        sections
            .get(&section)
            .map_or(Decimal::ZERO, |a| a.iter().map(|a| a.effect).sum())
    };
    let net_sales = total_of(Section::GrossSales) + total_of(Section::Deductions);
    let mut running = Decimal::ZERO;
    let mut out: Vec<Row> = Vec::new();
    let line = |label: String, amount: Decimal, level: u8, emphasis: bool| Row {
        cells: vec![Cell::text(label), money(amount), percent(amount, net_sales)],
        level,
        emphasis,
    };
    for section in Section::ALL {
        let accounts = sections.get(&section);
        let total = total_of(section);
        running += total;
        if accounts.is_some() || section.always_shown() {
            out.push(line(section.label().to_owned(), total, 0, false));
            if section == Section::Cogs {
                if !estimated_cost.is_zero() {
                    out.push(line(
                        "Tahmini maliyetli partilerden".to_owned(),
                        estimated_cost,
                        1,
                        false,
                    ));
                    out.push(line(
                        "Kesin maliyetli partilerden".to_owned(),
                        total - estimated_cost,
                        1,
                        false,
                    ));
                }
            } else {
                for account in accounts.into_iter().flatten() {
                    out.push(line(
                        format!("{} {}", account.code, account.name),
                        account.effect,
                        1,
                        false,
                    ));
                    if section == Section::Operating {
                        for (label, amount) in &account.parts {
                            out.push(line(label.clone(), *amount, 2, false));
                        }
                    }
                }
            }
        }
        if let Some(label) = section.subtotal() {
            out.push(line(label.to_owned(), running, 0, true));
        }
    }
    let mut notes = vec![currency_note(ctx.currency)];
    if ctx.currency == ReportCurrency::Eur {
        notes.push(EUR_COST_NOTE.to_owned());
        notes.push(
            "Kur farkı (646/656) TL defterde oluşur; EUR alacağın EUR ile tahsilinde EUR \
             raporunda kur farkı yoktur."
                .to_owned(),
        );
    }
    if !estimated_cost.is_zero() {
        notes.push(ESTIMATED_NOTE.to_owned());
    }
    if sections.contains_key(&Section::Count) {
        notes.push(
            "Sayım farkları (197/397) müşavir kapatana kadar bilanço hesabında durur; burada \
             dönemin zararı ya da kârı olarak gösterilir."
                .to_owned(),
        );
    }
    if let Some(note) = before_opening(ctx).await?.note() {
        notes.push(note);
    }
    notes.push(
        "Tutarlar kâra etkisiyle: gelir artı, gider eksi. Oran net satışlara göredir.".to_owned(),
    );
    Ok(ReportTable {
        title: "Kâr/zarar".to_owned(),
        subtitle: ctx.subtitle(),
        columns: vec![
            Column::new("Kalem", ColumnKind::Text),
            Column::new(
                &format!("Tutar ({})", ctx.currency.code()),
                ColumnKind::Money,
            ),
            Column::new("Net satışlara oranı", ColumnKind::Percent),
        ],
        rows: out,
        totals: Some(vec![
            Cell::text("Dönem kârı (vergi öncesi)"),
            money(running),
            percent(running, net_sales),
        ]),
        notes,
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Brüt kâr marjı
// ---------------------------------------------------------------------------

/// Satışın maliyet kaynağına göre bir parçası.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct Part {
    quantity: i64,
    revenue: Decimal,
    cost: Decimal,
}

impl Part {
    /// Adedi ve tutarı yok (kalemsiz eski faturanın adedi sıfırdır, tutarı vardır).
    fn is_empty(&self) -> bool {
        self.quantity == 0 && self.revenue.is_zero()
    }

    fn add(&mut self, other: Part) {
        self.quantity += other.quantity;
        self.revenue += other.revenue;
        self.cost += other.cost;
    }
}

/// Bir kalemin ya da grubun parçaları: kesin maliyetli, tahmini maliyetli ve maliyeti henüz
/// yazılmamış (stoğu bekleyen satış).
#[derive(Debug, Clone, Copy, Default)]
struct Margin {
    actual: Part,
    estimated: Part,
    pending: Part,
}

impl Margin {
    fn add(&mut self, other: &Margin) {
        self.actual.add(other.actual);
        self.estimated.add(other.estimated);
        self.pending.add(other.pending);
    }

    fn total(&self) -> Part {
        let mut total = self.actual;
        total.add(self.estimated);
        total.add(self.pending);
        total
    }
}

/// Kalemlerin maliyet parçaları: partilerden düşülen miktar ve satış anındaki maliyet.
async fn line_margins(ctx: &Ctx<'_>, lines: &[SaleLine]) -> Result<Vec<Margin>, ApiError> {
    let ids: Vec<Uuid> = lines.iter().map(|l| l.line_id).collect();
    let column = match ctx.currency {
        ReportCurrency::Eur => "m.unit_cost_eur",
        ReportCurrency::Try => "m.unit_cost_try",
    };
    // Her hareketin maliyeti yevmiyedeki gibi kuruşa yuvarlanır (621 satırı hareket başınadır).
    let sql = format!(
        "SELECT m.source_line_id, lo.cost_is_estimated, -sum(m.quantity)::bigint,
                -sum(round(m.quantity * {column}, 2))
           FROM stock_movements m
           JOIN lots lo ON lo.id = m.lot_id
          WHERE m.source_type = 'sales_invoice' AND m.movement_type IN ('sale', 'sale_cancel')
            AND m.source_line_id = ANY($1)
          GROUP BY 1, 2"
    );
    let issued: Vec<(Uuid, bool, i64, Decimal)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(&ids)
        .fetch_all(ctx.db)
        .await?;
    // Eski satışın maliyeti faturanın fişindedir (satış × oran): kalem payına göre bölünür.
    let legacy_ids: Vec<Uuid> = lines
        .iter()
        .filter(|l| l.legacy)
        .map(|l| l.invoice_id)
        .collect();
    // Maliyet yalnız malın payına yazılmıştır (`old_program::history`): malın kalemine
    // maliyet / (satış × malın payı) oranında düşer, hizmetin maliyeti yoktur.
    let sql = format!(
        "SELECT e.source_id,
                coalesce(-sum({amount}) FILTER (WHERE r.rule_key = 'sales.revenue'), 0),
                coalesce(sum({amount}) FILTER (WHERE r.rule_key = 'cogs'), 0),
                coalesce((SELECT coalesce(sum(il.quantity * il.unit_price)
                                              FILTER (WHERE pr.kind IS DISTINCT FROM 'service'), 0)
                                 / nullif(sum(il.quantity * il.unit_price), 0)
                            FROM legacy_invoice_lines il
                            LEFT JOIN products pr ON pr.id = il.product_id
                           WHERE il.invoice_id = e.source_id), 1)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN posting_rules r ON r.account_id = l.account_id
          WHERE e.source_type = 'legacy_invoice' AND e.source_id = ANY($1)
          GROUP BY e.source_id",
        amount = signed_amount(ctx.currency),
    );
    let legacy: HashMap<Uuid, Decimal> = if legacy_ids.is_empty() {
        HashMap::new()
    } else {
        sqlx::query_as::<_, (Uuid, Decimal, Decimal, Decimal)>(sqlx::AssertSqlSafe(sql))
            .bind(&legacy_ids)
            .fetch_all(ctx.db)
            .await?
            .into_iter()
            .filter(|(_, revenue, cost, share)| {
                !revenue.is_zero() && !cost.is_zero() && !share.is_zero()
            })
            .map(|(id, revenue, cost, share)| (id, cost / (revenue * share)))
            .collect()
    };
    let mut by_line: HashMap<Uuid, (Part, Part)> = HashMap::new();
    for (line_id, estimated, quantity, cost) in issued {
        let entry = by_line.entry(line_id).or_default();
        let part = if estimated {
            &mut entry.1
        } else {
            &mut entry.0
        };
        part.quantity += quantity;
        part.cost += cost;
    }
    let currency = report_currency(ctx.currency);
    let mut margins = Vec::with_capacity(lines.len());
    for line in lines {
        if line.legacy {
            let part = Part {
                quantity: line.quantity,
                revenue: line.amount,
                cost: Decimal::ZERO,
            };
            margins.push(match legacy.get(&line.invoice_id) {
                // Hizmet stoktan düşmez; maliyeti yoktur.
                _ if line.service => Margin {
                    actual: part,
                    ..Margin::default()
                },
                Some(ratio) => Margin {
                    estimated: Part {
                        cost: (line.amount * ratio).round_dp(2),
                        ..part
                    },
                    ..Margin::default()
                },
                None => Margin {
                    pending: part,
                    ..Margin::default()
                },
            });
            continue;
        }
        let (mut actual, mut estimated) = by_line.get(&line.line_id).copied().unwrap_or_default();
        if line.service {
            // Hizmet stoktan düşmez; maliyeti yoktur.
            actual.quantity = line.quantity;
        }
        let pending = (line.quantity - actual.quantity - estimated.quantity).max(0);
        let shares = split(
            line.amount,
            currency,
            &[
                Decimal::from(actual.quantity),
                Decimal::from(estimated.quantity),
                Decimal::from(pending),
            ],
            &[Decimal::ONE, Decimal::ZERO, Decimal::ZERO],
        )?;
        actual.revenue = shares[0];
        estimated.revenue = shares[1];
        margins.push(Margin {
            actual,
            estimated,
            pending: Part {
                quantity: pending,
                revenue: shares[2],
                cost: Decimal::ZERO,
            },
        });
    }
    Ok(margins)
}

fn margin_cells(label: Cell, part: Part, cost_known: bool) -> Vec<Cell> {
    let profit = part.revenue - part.cost;
    vec![
        label,
        count(part.quantity),
        money(part.revenue),
        if cost_known {
            money(part.cost)
        } else {
            Cell::Empty
        },
        if cost_known {
            money(profit)
        } else {
            Cell::Empty
        },
        if cost_known {
            percent(profit, part.revenue)
        } else {
            Cell::Empty
        },
    ]
}

async fn gross_margin(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let lines = sales::sale_lines(ctx).await?;
    let margins = line_margins(ctx, &lines).await?;
    let by = ctx.by.as_str();
    let key = sales::breakdown_key(by);
    let mut groups = sales::group_lines(&lines, &key);
    let mut group_margins: HashMap<String, Margin> = HashMap::new();
    for (line, margin) in lines.iter().zip(&margins) {
        group_margins.entry(key(line).0).or_default().add(margin);
    }
    by_amount_desc(&mut groups);

    let mut rows = Vec::new();
    let mut all = Margin::default();
    for group in &groups {
        let margin = group_margins.get(&group.key).copied().unwrap_or_default();
        all.add(&margin);
        rows.push(Row::new(margin_cells(
            group.label.clone(),
            margin.total(),
            true,
        )));
        if !margin.estimated.is_empty() {
            rows.push(Row {
                cells: margin_cells(
                    Cell::text("Tahmini maliyetli partilerden"),
                    margin.estimated,
                    true,
                ),
                level: 1,
                emphasis: false,
            });
        }
        if !margin.pending.is_empty() {
            rows.push(Row {
                cells: margin_cells(
                    Cell::text("Maliyeti henüz yazılmamış (stoğu bekleyen)"),
                    margin.pending,
                    false,
                ),
                level: 1,
                emphasis: false,
            });
        }
    }
    if !all.estimated.is_empty() || !all.pending.is_empty() {
        let summary = |label: &str, part: Part, cost_known: bool| Row {
            cells: margin_cells(Cell::text(label), part, cost_known),
            level: 0,
            emphasis: true,
        };
        rows.push(summary(
            "Kesin maliyetli partilerden yapılan satışlar",
            all.actual,
            true,
        ));
        rows.push(summary(
            "Tahmini maliyetli partilerden yapılan satışlar",
            all.estimated,
            true,
        ));
        if !all.pending.is_empty() {
            rows.push(summary(
                "Maliyeti henüz yazılmamış satışlar (stoğu bekleyen)",
                all.pending,
                false,
            ));
        }
    }
    let first = match by {
        "customer" => "Müşteri",
        "brand" => "Marka",
        _ => "Ürün",
    };
    let code = ctx.currency.code();
    let mut notes = Vec::new();
    if ctx.currency == ReportCurrency::Eur {
        notes.push(EUR_COST_NOTE.to_owned());
    }
    if !all.estimated.is_empty() {
        notes.push(ESTIMATED_NOTE.to_owned());
    }
    if lines.iter().any(|line| line.legacy) {
        notes.push(format!(
            "Geçiş öncesi satışların (eski program) maliyeti tahminidir: satış × oran. Kalemi \
             olmayan eski faturalar \"{}\" satırındadır.",
            sales::UNKNOWN_PRODUCT
        ));
    }
    if !all.pending.is_empty() {
        notes.push(
            "Stoğu bekleyen satışın maliyeti mal eşlenince yazılır; o zamana kadar bu kısmın kârı \
             gösterilmez ve satırın brüt kârı maliyetsiz kısmı da içerir."
                .to_owned(),
        );
    }
    notes.push(
        "Maliyet satışın düştüğü partilerin satış anındaki birim maliyetidir. Satıştan sonra \
         eklenen ithalat masrafının satılan kısma düşen payı kâr/zarar raporunda satılan malın \
         maliyetine girer, bu raporda görünmez."
            .to_owned(),
    );
    notes.push(currency_note(ctx.currency));
    Ok(ReportTable {
        title: format!("Brüt kâr marjı · {}", ctx.by_label()),
        subtitle: sales::subtitle(ctx).await?,
        columns: vec![
            Column::new(first, ColumnKind::Text),
            Column::new("Adet", ColumnKind::Integer),
            Column::new(&format!("Satış (KDV hariç, {code})"), ColumnKind::Money),
            Column::new(&format!("Maliyet ({code})"), ColumnKind::Money),
            Column::new(&format!("Brüt kâr ({code})"), ColumnKind::Money),
            Column::new("Marj", ColumnKind::Percent),
        ],
        rows,
        totals: Some(margin_cells(Cell::text("Toplam"), all.total(), true)),
        notes,
        segments: None,
        chart: Some(BarChart {
            label: 0,
            value: 4,
            limit: 12,
        }),
    })
}

// ---------------------------------------------------------------------------
// Gider dağılımı
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct ExpenseRow {
    code: String,
    name: String,
    category: Option<String>,
    source_type: String,
    month: String,
    /// Gider artı (borç), gider azaltan eksi (alacak).
    amount: Decimal,
}

/// Bir satır ve alt satırları.
struct Bucket {
    key: String,
    label: String,
    /// Kategori kırılımında kategorinin hesapları.
    accounts: Vec<String>,
    amount: Decimal,
    parts: Vec<(String, Decimal)>,
}

fn bucket<'a>(buckets: &'a mut Vec<Bucket>, key: &str, label: &str) -> &'a mut Bucket {
    let at = match buckets.iter().position(|b| b.key == key) {
        Some(at) => at,
        None => {
            buckets.push(Bucket {
                key: key.to_owned(),
                label: label.to_owned(),
                accounts: Vec::new(),
                amount: Decimal::ZERO,
                parts: Vec::new(),
            });
            buckets.len() - 1
        }
    };
    &mut buckets[at]
}

/// Gider dağılımının ve gider dökümünün satırları (`l` yevmiye satırı, `e` fişi, `a` hesabı;
/// `$1`–`$2` dönem): faaliyet giderleri (63 ve 78 dışındaki 7 grubu) ile bir gider kategorisine
/// bağlı başka gider hesapları. İki rapor aynı koşulu kullanır: dökümün toplamı dağılımdaki
/// tutara eşittir.
const EXPENSE_SCOPE: &str = "e.entry_date BETWEEN $1 AND $2 AND a.kind = 'expense'
            AND e.source_type <> 'year_end_close'
            AND (a.code LIKE '63%' OR (a.code LIKE '7%' AND a.code NOT LIKE '78%')
                 OR a.id IN (SELECT account_id FROM expense_categories))";

/// Gider dökümünün adresteki adı.
const EXPENSE_DETAIL: &str = "expense-detail";

/// Adres parametresinin yüzde kodlaması (RFC 3986'nın ayrılmamış karakterleri dışındakiler).
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => out.push_str(&format!("%{byte:02X}")),
        }
    }
    out
}

/// "2026-11" ayının ilk ve son günü.
fn month_bounds(key: &str) -> Option<(Date, Date)> {
    let (year, month) = key.split_once('-')?;
    let year: i32 = year.parse().ok()?;
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    let first = Date::from_calendar_date(year, month, 1).ok()?;
    let last = Date::from_calendar_date(year, month, month.length(year)).ok()?;
    Some((first, last))
}

/// Gider dökümünün süzgeçleri: gider dağılımındaki bir satırın karşılığı.
#[derive(Default, Clone, Copy)]
struct DetailFilter<'a> {
    /// Ay ("2026-11"); yoksa raporun dönemi.
    month: Option<&'a str>,
    category: Option<&'a str>,
    account: Option<&'a str>,
}

/// Gider dökümünün arayüzdeki adresi: raporun para birimi, dönemi (ay verilmişse dönemin o aya
/// düşen kısmı) ve süzgeçler.
fn detail_href(ctx: &Ctx<'_>, filter: DetailFilter<'_>) -> String {
    let (from, to) = match filter.month.and_then(month_bounds) {
        Some((first, last)) => (first.max(ctx.from), last.min(ctx.to)),
        None => (ctx.from, ctx.to),
    };
    let iso = |date: Date| {
        format!(
            "{:04}-{:02}-{:02}",
            date.year(),
            u8::from(date.month()),
            date.day()
        )
    };
    let mut href = format!(
        "/raporlar/{EXPENSE_DETAIL}?from={}&to={}&currency={}",
        iso(from),
        iso(to),
        ctx.currency.code()
    );
    if let Some(category) = filter.category {
        href.push_str(&format!("&category={}", encode(category)));
    }
    if let Some(account) = filter.account {
        href.push_str(&format!("&account={}", encode(account)));
    }
    href
}

/// Faaliyet giderleri (63 ve 78 dışındaki 7 grubu) ile bir gider kategorisine bağlı başka gider
/// hesapları; kategori, hesap ya da ay bazında. Finansman giderleri (66, 78) faaliyet gideri
/// değildir. Her satırın adı o satırın gider dökümüne bağlantıdır.
async fn expense_breakdown(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let sql = format!(
        "SELECT a.code, a.name, c.name AS category, e.source_type,
                to_char(e.entry_date, 'YYYY-MM') AS month, sum({amount}) AS amount
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           LEFT JOIN expenses x ON e.source_type = 'expense' AND x.id = e.source_id
           LEFT JOIN expense_categories c ON c.id = x.category_id
          WHERE {EXPENSE_SCOPE}
          GROUP BY 1, 2, 3, 4, 5
          ORDER BY 1",
        amount = signed_amount(ctx.currency),
    );
    let rows: Vec<ExpenseRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_all(ctx.db)
        .await?;
    let by = ctx.by.as_str();
    let mut buckets: Vec<Bucket> = Vec::new();
    for row in &rows {
        let category = row
            .category
            .clone()
            .unwrap_or_else(|| source_label(&row.source_type).to_owned());
        let account = format!("{} {}", row.code, row.name);
        let b = match by {
            "account" => bucket(&mut buckets, &row.code, &account),
            "month" => bucket(&mut buckets, &row.month, &month_label(&row.month)),
            _ => {
                let b = bucket(&mut buckets, &category, &category);
                if !b.accounts.contains(&row.code) {
                    b.accounts.push(row.code.clone());
                }
                b
            }
        };
        b.amount += row.amount;
        if by != "category" {
            add_part(&mut b.parts, category, row.amount);
        }
    }
    if by == "month" {
        buckets.sort_by(|a, b| a.key.cmp(&b.key));
    } else if by == "category" {
        buckets.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.label.cmp(&b.label)));
    }
    let total: Decimal = buckets.iter().map(|b| b.amount).sum();
    // Satırın gider dökümündeki karşılığı: ana satır kırılımın anahtarıyla, alt satır ayrıca
    // kategorisiyle süzülür.
    let filter_of = |key: &'_ str, category: Option<&'_ str>| -> String {
        let filter = match by {
            "account" => DetailFilter {
                account: Some(key),
                category,
                ..DetailFilter::default()
            },
            "month" => DetailFilter {
                month: Some(key),
                category,
                ..DetailFilter::default()
            },
            _ => DetailFilter {
                category: Some(key),
                ..DetailFilter::default()
            },
        };
        detail_href(ctx, filter)
    };
    let mut out = Vec::new();
    for b in &mut buckets {
        let mut cells = vec![Cell::link(&b.label, filter_of(&b.key, None))];
        if by == "category" {
            cells.push(Cell::text(b.accounts.join(", ")));
        }
        cells.push(money(b.amount));
        cells.push(percent(b.amount, total));
        out.push(Row::new(cells));
        b.parts
            .sort_by(|x, y| y.1.cmp(&x.1).then_with(|| x.0.cmp(&y.0)));
        for (label, amount) in &b.parts {
            out.push(Row {
                cells: vec![
                    Cell::link(label, filter_of(&b.key, Some(label))),
                    money(*amount),
                    percent(*amount, total),
                ],
                level: 1,
                emphasis: false,
            });
        }
    }
    let first = match by {
        "account" => "Hesap",
        "month" => "Ay",
        _ => "Kategori",
    };
    let mut columns = vec![Column::new(first, ColumnKind::Text)];
    let mut totals = vec![Cell::text("Toplam")];
    if by == "category" {
        columns.push(Column::new("Hesap", ColumnKind::Text));
        totals.push(Cell::Empty);
    }
    columns.push(Column::new(
        &format!("Tutar ({})", ctx.currency.code()),
        ColumnKind::Money,
    ));
    columns.push(Column::new("Pay", ColumnKind::Percent));
    totals.push(money(total));
    totals.push(Cell::Empty);
    let value = columns.len() - 2;
    Ok(ReportTable {
        title: format!("Gider dağılımı · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows: out,
        totals: Some(totals),
        notes: vec![
            "Faaliyet giderleri (63 ve 7 grubu hesaplar) ile gider kategorilerine bağlı diğer \
             gider hesapları; KDV'si indirilemeyen masrafta KDV dahil. Satılan malın maliyeti, \
             kur farkı ve imha kâr/zarar raporundadır."
                .to_owned(),
            currency_note(ctx.currency),
        ],
        segments: None,
        chart: Some(BarChart {
            label: 0,
            value,
            limit: 12,
        }),
    })
}

// ---------------------------------------------------------------------------
// Gider dökümü
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct DetailRow {
    source_type: String,
    source_id: Uuid,
    code: String,
    category: Option<String>,
    entry_date: Date,
    /// Belgenin ilk fişinin açıklaması.
    description: String,
    amount: Decimal,
    expense_description: Option<String>,
    document_no: Option<String>,
    employee_id: Option<Uuid>,
    employee_name: Option<String>,
    period: Option<Date>,
}

/// Dökümün satırı.
struct DetailLine {
    date: Date,
    text: String,
    href: Option<String>,
    document_no: Option<String>,
    category: String,
    code: String,
    amount: Decimal,
}

/// "2026-11": tarihin ayı (`month_label`'ın beklediği biçimde).
fn month_key(date: Date) -> String {
    format!("{:04}-{:02}", date.year(), u8::from(date.month()))
}

/// Gider dağılımındaki tutarların belgeleri: her belgenin gider hesabına yazılan tutarı.
/// `category` ve `account` süzgeçleri dağılımdaki satırlarla aynı anahtarlardır (kategorinin
/// adı ya da kategorisiz giderde kaynağın adı; hesabın kodu). Belgenin iptali (ters fiş) aynı
/// kaynağı ve tarihi taşır: iptal edilen belge sıfırlanır ve listelenmez.
///
/// Yazılan maaşlar kişi bazında yalnızca maaşları görebilene (`payroll.manage`); ötekilere
/// ayın toplamı tek satırdır.
async fn expense_detail(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let sql = format!(
        "WITH d AS (
             SELECT e.source_type, e.source_id, a.code, c.name AS category,
                    min(e.entry_date) AS entry_date,
                    (array_agg(e.description ORDER BY e.fiscal_year, e.entry_no))[1]
                        AS description,
                    sum({amount}) AS amount
               FROM journal_lines l
               JOIN journal_entries e ON e.id = l.entry_id
               JOIN accounts a ON a.id = l.account_id
               LEFT JOIN expenses x ON e.source_type = 'expense' AND x.id = e.source_id
               LEFT JOIN expense_categories c ON c.id = x.category_id
              WHERE {EXPENSE_SCOPE} AND ($3::text IS NULL OR a.code = $3)
              GROUP BY e.source_type, e.source_id, a.code, c.name
         )
         SELECT d.source_type, d.source_id, d.code, d.category, d.entry_date, d.description,
                d.amount, x.description AS expense_description, x.document_no,
                pa.employee_id, p.name AS employee_name, pa.period
           FROM d
           LEFT JOIN expenses x ON d.source_type = 'expense' AND x.id = d.source_id
           LEFT JOIN payroll_accruals pa
                  ON d.source_type = 'payroll_accrual' AND pa.id = d.source_id
           LEFT JOIN parties p ON p.id = pa.employee_id
          WHERE d.amount <> 0
          ORDER BY d.entry_date, d.description, d.source_id",
        amount = signed_amount(ctx.currency),
    );
    let rows: Vec<DetailRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .bind(ctx.account.as_deref())
        .fetch_all(ctx.db)
        .await?;

    let sees_salaries = ctx.user.can(Permission::PayrollManage);
    let mut salaries_folded = false;
    let mut lines: Vec<DetailLine> = Vec::new();
    for row in rows {
        let category = row
            .category
            .unwrap_or_else(|| source_label(&row.source_type).to_owned());
        if ctx.category.as_deref().is_some_and(|c| c != category) {
            continue;
        }
        let present = |text: Option<String>| text.filter(|t| !t.trim().is_empty());
        if row.source_type == "payroll_accrual" && !sees_salaries {
            salaries_folded = true;
            let text = format!("{} maaşları", month_label(&month_key(row.entry_date)));
            match lines
                .iter_mut()
                .find(|l| l.href.is_none() && l.text == text && l.code == row.code)
            {
                Some(line) => {
                    line.amount += row.amount;
                    line.date = line.date.max(row.entry_date);
                }
                None => lines.push(DetailLine {
                    date: row.entry_date,
                    text,
                    href: None,
                    document_no: None,
                    category,
                    code: row.code,
                    amount: row.amount,
                }),
            }
            continue;
        }
        let (text, href) = match (row.source_type.as_str(), row.employee_id) {
            ("expense", _) => (
                present(row.expense_description).unwrap_or_else(|| "Masraf fişi".to_owned()),
                Some(format!("/giderler/{}", row.source_id)),
            ),
            ("payroll_accrual", Some(employee)) => {
                let month = month_label(&month_key(row.period.unwrap_or(row.entry_date)));
                let text = match present(row.employee_name) {
                    Some(name) => format!("{month} maaşı · {name}"),
                    None => format!("{month} maaşı"),
                };
                (text, Some(format!("/personel/{employee}")))
            }
            (source, _) => {
                // Eşleştirme ve ithalat masrafı başka bir belgenin sayfasında durur: kimliği
                // burada yok, bağlantı verilmez.
                let target = (!matches!(source, "payment_allocation" | "import_cost"))
                    .then_some(row.source_id);
                (row.description, source_href(source, target))
            }
        };
        lines.push(DetailLine {
            date: row.entry_date,
            text,
            href,
            document_no: present(row.document_no),
            category,
            code: row.code,
            amount: row.amount,
        });
    }
    if ctx.by == "amount" {
        lines.sort_by(|a, b| {
            b.amount
                .cmp(&a.amount)
                .then_with(|| a.date.cmp(&b.date))
                .then_with(|| format::turkish_cmp(&a.text, &b.text))
        });
    } else {
        lines.sort_by(|a, b| {
            a.date
                .cmp(&b.date)
                .then_with(|| format::turkish_cmp(&a.text, &b.text))
        });
    }

    let total: Decimal = lines.iter().map(|l| l.amount).sum();
    let count = lines.len();
    let rows = lines
        .into_iter()
        .map(|line| {
            let document = match line.href {
                Some(href) => Cell::link(line.text, href),
                None => Cell::text(line.text),
            };
            Row::new(vec![
                Cell::Date(line.date),
                document,
                line.document_no.map_or(Cell::Empty, Cell::Text),
                Cell::text(line.category),
                Cell::text(line.code),
                money(line.amount),
            ])
        })
        .collect();

    let filters: Vec<String> = [
        ctx.account.as_ref().map(|a| format!("Hesap: {a}")),
        ctx.category.as_ref().map(|c| format!("Kategori: {c}")),
    ]
    .into_iter()
    .flatten()
    .collect();
    let mut subtitle = vec![ctx.subtitle()];
    subtitle.extend(filters);
    let title = match &ctx.category {
        Some(category) => format!("Gider dökümü · {category}"),
        None => "Gider dökümü".to_owned(),
    };
    let mut notes = vec![
        "Her satır bir belgenin gider hesabına yazılan tutarıdır; KDV'si indirilemeyen masrafta \
         KDV dahil. İptal edilen belge listelenmez. Toplam, gider dağılımı raporundaki tutara \
         eşittir."
            .to_owned(),
    ];
    if salaries_folded {
        notes.push(
            "Yazılan maaşlar ayın toplamı olarak gösterilir: kişi bazında maaşı \
             \"Personel ve maaş\" izni olanlar görür."
                .to_owned(),
        );
    }
    notes.push(currency_note(ctx.currency));
    Ok(ReportTable {
        title,
        subtitle: subtitle.join(" · "),
        columns: vec![
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Açıklama", ColumnKind::Text),
            Column::new("Belge no", ColumnKind::Text),
            Column::new("Kategori", ColumnKind::Text),
            Column::new("Hesap", ColumnKind::Text),
            Column::new(
                &format!("Tutar ({})", ctx.currency.code()),
                ColumnKind::Money,
            ),
        ],
        rows,
        totals: Some(vec![
            Cell::text("Toplam"),
            Cell::text(format!("{count} satır")),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            money(total),
        ]),
        notes,
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Personel maliyeti
// ---------------------------------------------------------------------------

/// Maaş tahakkukları (gider tarafı) ve personel maliyetine sayılan kategorilerin giderleri.
async fn personnel_cost(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let amount = signed_amount(ctx.currency);
    let sql = format!(
        "SELECT pa.employee_id, p.name, to_char(e.entry_date, 'YYYY-MM'), sum({amount})
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           JOIN payroll_accruals pa ON pa.id = e.source_id
           JOIN parties p ON p.id = pa.employee_id
          WHERE e.source_type = 'payroll_accrual' AND a.kind = 'expense'
            AND e.entry_date BETWEEN $1 AND $2
          GROUP BY 1, 2, 3
          ORDER BY p.name COLLATE \"tr-x-icu\", 3"
    );
    let salaries: Vec<(Uuid, String, String, Decimal)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_all(ctx.db)
        .await?;
    let sql = format!(
        "SELECT c.name, to_char(e.entry_date, 'YYYY-MM'), sum({amount})
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
           JOIN expenses x ON x.id = e.source_id
           JOIN expense_categories c ON c.id = x.category_id
          WHERE e.source_type = 'expense' AND c.personnel_cost AND a.kind = 'expense'
            AND e.entry_date BETWEEN $1 AND $2
          GROUP BY 1, 2
          ORDER BY c.name COLLATE \"tr-x-icu\", 2"
    );
    let others: Vec<(String, String, Decimal)> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .fetch_all(ctx.db)
        .await?;
    let categories: Vec<String> = sqlx::query_scalar(
        "SELECT name FROM expense_categories WHERE personnel_cost
          ORDER BY name COLLATE \"tr-x-icu\"",
    )
    .fetch_all(ctx.db)
    .await?;

    let salary_total: Decimal = salaries.iter().map(|s| s.3).sum();
    let other_total: Decimal = others.iter().map(|o| o.2).sum();
    let total = salary_total + other_total;
    let code = ctx.currency.code();
    let (columns, rows, totals) = if ctx.by == "month" {
        let mut months: Vec<(String, Decimal, Decimal)> = Vec::new();
        let mut add = |month: &str, salary: Decimal, other: Decimal| match months
            .iter_mut()
            .find(|m| m.0 == month)
        {
            Some(m) => {
                m.1 += salary;
                m.2 += other;
            }
            None => months.push((month.to_owned(), salary, other)),
        };
        for (_, _, month, amount) in &salaries {
            add(month, *amount, Decimal::ZERO);
        }
        for (_, month, amount) in &others {
            add(month, Decimal::ZERO, *amount);
        }
        months.sort_by(|a, b| a.0.cmp(&b.0));
        let rows = months
            .into_iter()
            .map(|(month, salary, other)| {
                Row::new(vec![
                    Cell::text(month_label(&month)),
                    money(salary),
                    money(other),
                    money(salary + other),
                ])
            })
            .collect();
        (
            vec![
                Column::new("Ay", ColumnKind::Text),
                Column::new(&format!("Maaş ({code})"), ColumnKind::Money),
                Column::new(&format!("Sigorta ve vergi ({code})"), ColumnKind::Money),
                Column::new(&format!("Toplam ({code})"), ColumnKind::Money),
            ],
            rows,
            vec![
                Cell::text("Toplam"),
                money(salary_total),
                money(other_total),
                money(total),
            ],
        )
    } else {
        let mut rows = vec![Row::new(vec![
            Cell::text("Yazılan maaşlar"),
            money(salary_total),
            percent(salary_total, total),
        ])];
        // Kişi bazında maaş yalnızca maaşları görebilene (`payroll.manage`).
        if ctx.user.can(Permission::PayrollManage) {
            let mut people: Vec<(Uuid, String, Decimal)> = Vec::new();
            for (id, name, _, amount) in &salaries {
                match people.iter_mut().find(|p| p.0 == *id) {
                    Some(p) => p.2 += *amount,
                    None => people.push((*id, name.clone(), *amount)),
                }
            }
            for (_, name, amount) in people {
                rows.push(Row {
                    cells: vec![Cell::text(name), money(amount), percent(amount, total)],
                    level: 1,
                    emphasis: false,
                });
            }
        }
        let mut by_category: Vec<(String, Decimal)> = Vec::new();
        for (name, _, amount) in &others {
            add_part(&mut by_category, name.clone(), *amount);
        }
        for (name, amount) in by_category {
            rows.push(Row::new(vec![
                Cell::text(name),
                money(amount),
                percent(amount, total),
            ]));
        }
        (
            vec![
                Column::new("Kalem", ColumnKind::Text),
                Column::new(&format!("Tutar ({code})"), ColumnKind::Money),
                Column::new("Pay", ColumnKind::Percent),
            ],
            rows,
            vec![Cell::text("Toplam"), money(total), Cell::Empty],
        )
    };
    let mut notes =
        vec!["Ayın maaşı ayın son günü yazılır: net maaş ve ekler (prim, fazla mesai).".to_owned()];
    notes.push(if categories.is_empty() {
        "Personel maliyetine sayılan gider kategorisi yok.".to_owned()
    } else {
        format!(
            "Personel maliyetine sayılan gider kategorileri: {}.",
            categories.join(", ")
        )
    });
    notes.push(currency_note(ctx.currency));
    Ok(ReportTable {
        title: format!("Personel maliyeti · {}", ctx.by_label()),
        subtitle: ctx.subtitle(),
        columns,
        rows,
        totals: Some(totals),
        notes,
        segments: None,
        chart: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn account_codes_fall_into_income_statement_sections() {
        assert_eq!(Section::of("600", false), Section::GrossSales);
        assert_eq!(Section::of("600.01", false), Section::GrossSales);
        assert_eq!(Section::of("610", false), Section::Deductions);
        assert_eq!(Section::of("621", false), Section::Cogs);
        assert_eq!(Section::of("632", false), Section::Operating);
        assert_eq!(Section::of("731", false), Section::Operating);
        assert_eq!(Section::of("760", false), Section::Operating);
        assert_eq!(Section::of("770", false), Section::Operating);
        assert_eq!(Section::of("660", false), Section::Finance);
        assert_eq!(Section::of("780", false), Section::Finance);
        assert_eq!(Section::of("646", false), Section::OtherIncome);
        assert_eq!(Section::of("656", false), Section::OtherExpense);
        assert_eq!(Section::of("689", false), Section::ExtraExpense);
        assert_eq!(Section::of("197", true), Section::Count);
        // Sayım farkı doğrudan gelir tablosu hesabına eşlenmişse o hesabın bölümünde kalır.
        assert_eq!(Section::of("689", true), Section::ExtraExpense);
        assert_eq!(Section::of("999", false), Section::Other);
    }
}
