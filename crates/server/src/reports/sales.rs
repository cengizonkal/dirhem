//! Satış raporları (Faz 4 3.2): ciro, müşteri yoğunlaşması, en çok satan ürünler.
//!
//! Hepsi aynı kaynaktan okur: dönemin satış kalemleri ([`sale_lines`]). Geçiş öncesi satışlar
//! (eski programın faturaları, fişin kaynağı `legacy_invoice`) da girer; kalemi olmayan eski
//! fatura tek satırdır ("Ürünü bilinmeyen eski satışlar"). Bir faturanın cirosu
//! yevmiyedeki 60x (satışlar) satırıdır; ürün ve marka kırılımı için bu tutar faturanın
//! kalemlerine KDV hariç tutarları oranında kuruşu kuruşuna dağıtılır
//! (`dirhem_domain::distribution`). Böylece kalemlerin toplamı her zaman faturanın defterdeki
//! tutarına eşittir; kalemi ayrıca kurla çevirmek kuruş farkı doğururdu. İptal edilen faturanın
//! ters kaydı aynı tarihlidir, fatura dönemin cirosundan tümüyle düşer.

use std::collections::{BTreeSet, HashMap};

use dirhem_api_types::{
    BarChart, Cell, Choice, Column, ColumnKind, PeriodKind, ReportCurrency, ReportFilter,
    ReportGroup, ReportInfo, ReportTable, Row,
};
use dirhem_domain::distribution::distribute;
use dirhem_domain::{Currency, Money, format};
use rust_decimal::Decimal;
use uuid::Uuid;

use super::{Ctx, count, currency_note, money, percent, signed_amount};
use crate::error::ApiError;

pub fn catalog() -> Vec<ReportInfo> {
    let info = |key: &str, title: &str, description: &str, breakdowns, filters| ReportInfo {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        group: ReportGroup::Sales,
        period: PeriodKind::Range,
        currency_choice: true,
        breakdowns,
        breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
        filters,
        needs_cost: false,
    };
    // Seçenekleri kırılım olmayan raporda seçeneğin kendi adı yazar.
    let labelled = |label: &str, info: ReportInfo| ReportInfo {
        breakdown_label: label.to_owned(),
        ..info
    };
    vec![
        info(
            "turnover",
            "Ciro",
            "Kesinleşmiş satış faturalarının KDV hariç tutarı; iptaller düşülmüş.",
            vec![
                Choice::new("month", "Aylık"),
                Choice::new("customer", "Müşteri"),
                Choice::new("product", "Ürün"),
                Choice::new("brand", "Marka"),
                Choice::new("currency", "Belge para birimi"),
            ],
            vec![
                ReportFilter::Customer,
                ReportFilter::Product,
                ReportFilter::Brand,
            ],
        ),
        labelled(
            "Gösterilen müşteri",
            info(
                "customer-concentration",
                "Müşteri yoğunlaşması",
                "Cironun müşterilere dağılımı: pay ve birikimli pay, en büyükten küçüğe.",
                vec![
                    Choice::new("top10", "İlk 10"),
                    Choice::new("top5", "İlk 5"),
                    Choice::new("top20", "İlk 20"),
                    Choice::new("all", "Tümü"),
                ],
                vec![ReportFilter::Product, ReportFilter::Brand],
            ),
        ),
        labelled(
            "Sıralama",
            info(
                "top-products",
                "En çok satan ürünler",
                "Ürünlerin satış adedi ve cirosu, sıralı.",
                vec![
                    Choice::new("amount", "Ciroya göre"),
                    Choice::new("quantity", "Adede göre"),
                ],
                vec![ReportFilter::Customer, ReportFilter::Brand],
            ),
        ),
    ]
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "turnover" => Some(turnover(ctx).await),
        "customer-concentration" => Some(concentration(ctx).await),
        "top-products" => Some(top_products(ctx).await),
        _ => None,
    }
}

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// "2026-11" → "Kasım 2026".
pub(super) fn month_label(key: &str) -> String {
    let (year, month) = key.split_once('-').unwrap_or((key, ""));
    month
        .parse::<usize>()
        .ok()
        .and_then(|m| MONTHS.get(m.wrapping_sub(1)))
        .map_or_else(|| key.to_owned(), |name| format!("{name} {year}"))
}

/// Markası olmayan ürünlerin satırı.
pub(super) const NO_BRAND: &str = "Markasız";

/// Raporun para birimi, tutar türü olarak.
pub(super) fn report_currency(currency: ReportCurrency) -> Currency {
    match currency {
        ReportCurrency::Eur => Currency::Eur,
        ReportCurrency::Try => Currency::Try,
    }
}

/// Eski faturanın ürünü bilinmeyen kaleminin ürün kırılımındaki adı.
pub(super) const UNKNOWN_PRODUCT: &str = "Ürünü bilinmeyen eski satışlar";

/// Dönemdeki bir satış kalemi: kesinleşmiş ve iptal edilmemiş faturadan.
pub(super) struct SaleLine {
    pub invoice_id: Uuid,
    /// Faturanın ayı: "2026-11".
    pub month: String,
    pub customer_id: Uuid,
    pub customer: String,
    /// Belgenin para birimi.
    pub currency: String,
    pub line_id: Uuid,
    pub product_id: Uuid,
    /// "Ad · Kod".
    pub product: String,
    pub brand: Option<String>,
    /// Hizmet: stoktan düşmez, maliyeti yoktur.
    pub service: bool,
    pub quantity: i64,
    /// KDV hariç tutar, belgenin para biriminde.
    pub net_orig: Decimal,
    /// KDV hariç tutar, raporun para biriminde: faturanın 60x tutarından dağıtılan pay.
    pub amount: Decimal,
    /// Geçiş öncesi satış (eski programın faturası); ürünü bilinmiyorsa `product_id` boştur.
    pub legacy: bool,
}

impl SaleLine {
    pub fn brand_label(&self) -> &str {
        self.brand.as_deref().unwrap_or(NO_BRAND)
    }
}

#[derive(sqlx::FromRow)]
struct LineRow {
    invoice_id: Uuid,
    month: String,
    customer_id: Uuid,
    customer: String,
    currency: String,
    invoice_amount: Decimal,
    line_id: Uuid,
    product_id: Uuid,
    product: String,
    brand: Option<String>,
    service: bool,
    quantity: i64,
    net_amount: Decimal,
    /// Ürün ve marka süzgecinden geçiyor mu (dağıtım bütün kalemlerle yapılır, süzme sonra).
    selected: bool,
    legacy: bool,
}

/// Dönemin satış kalemleri, ciroları raporun para biriminde. Süzgeçler: müşteri, ürün, marka
/// (marka büyük/küçük harf ayırmadan, tam eşleşme).
pub(super) async fn sale_lines(ctx: &Ctx<'_>) -> Result<Vec<SaleLine>, ApiError> {
    let sql = format!(
        "WITH revenue AS (
             SELECT e.source_type, e.source_id AS invoice_id, -sum({amount}) AS amount
               FROM journal_lines l
               JOIN journal_entries e ON e.id = l.entry_id
               JOIN accounts a ON a.id = l.account_id
              WHERE e.source_type IN ('sales_invoice', 'legacy_invoice') AND a.code LIKE '60%'
                AND e.entry_date BETWEEN $1 AND $2
              GROUP BY e.source_type, e.source_id
             HAVING count(*) FILTER (WHERE l.credit_try > 0)
                  > count(*) FILTER (WHERE l.debit_try > 0)
         )
         SELECT i.id AS invoice_id, i.invoice_date, to_char(i.invoice_date, 'YYYY-MM') AS month,
                i.customer_id, p.name AS customer, i.currency, r.amount AS invoice_amount,
                sl.id AS line_id, sl.line_no, sl.product_id,
                pr.name || ' · ' || pr.code AS product, pr.brand,
                pr.kind = 'service' AS service, sl.quantity::bigint AS quantity, sl.net_amount,
                ($4::uuid IS NULL OR sl.product_id = $4)
                AND ($5::text IS NULL OR lower(coalesce(pr.brand, '')) = lower($5)) AS selected,
                false AS legacy
           FROM revenue r
           JOIN sales_invoices i ON r.source_type = 'sales_invoice' AND i.id = r.invoice_id
           JOIN parties p ON p.id = i.customer_id
           JOIN sales_invoice_lines sl ON sl.invoice_id = i.id
           JOIN products pr ON pr.id = sl.product_id
          WHERE $3::uuid IS NULL OR i.customer_id = $3
         UNION ALL
         SELECT li.id, li.invoice_date, to_char(li.invoice_date, 'YYYY-MM'),
                coalesce(li.customer_id, '00000000-0000-0000-0000-000000000000'::uuid),
                coalesce(p.name, li.customer_name), li.currency, r.amount,
                coalesce(l.id, li.id), (row_number() OVER (PARTITION BY li.id ORDER BY l.id))::int,
                coalesce(pr.id, '00000000-0000-0000-0000-000000000000'::uuid),
                coalesce(pr.name || ' · ' || pr.code, '{unknown}'), pr.brand,
                coalesce(pr.kind = 'service', false), coalesce(l.quantity, 0)::bigint,
                CASE WHEN l.id IS NULL
                     THEN coalesce(li.net_amount, li.gross_amount - coalesce(li.vat_amount, 0))
                     ELSE coalesce(round(l.quantity * l.unit_price, 2), 0) END,
                ($4::uuid IS NULL OR pr.id = $4)
                AND ($5::text IS NULL OR lower(coalesce(pr.brand, '')) = lower($5)),
                true
           FROM revenue r
           JOIN legacy_invoices li ON r.source_type = 'legacy_invoice' AND li.id = r.invoice_id
           LEFT JOIN parties p ON p.id = li.customer_id
           LEFT JOIN legacy_invoice_lines l ON l.invoice_id = li.id
           LEFT JOIN products pr ON pr.id = l.product_id
          WHERE $3::uuid IS NULL OR li.customer_id = $3
          ORDER BY invoice_date, invoice_id, line_no",
        amount = signed_amount(ctx.currency),
        unknown = UNKNOWN_PRODUCT,
    );
    let rows: Vec<LineRow> = sqlx::query_as(sqlx::AssertSqlSafe(sql))
        .bind(ctx.from)
        .bind(ctx.to)
        .bind(ctx.customer_id)
        .bind(ctx.product_id)
        .bind(ctx.brand.as_deref())
        .fetch_all(ctx.db)
        .await?;
    let currency = report_currency(ctx.currency);
    let mut lines = Vec::with_capacity(rows.len());
    for invoice in rows.chunk_by(|a, b| a.invoice_id == b.invoice_id) {
        // Tutarı ve adedi olmayan kalemler (kalemsiz eski fatura) eşit pay alır.
        let mut fallback: Vec<Decimal> =
            invoice.iter().map(|r| Decimal::from(r.quantity)).collect();
        if fallback.iter().all(Decimal::is_zero) {
            fallback = vec![Decimal::ONE; invoice.len()];
        }
        let shares = split(
            invoice[0].invoice_amount,
            currency,
            &invoice.iter().map(|r| r.net_amount).collect::<Vec<_>>(),
            &fallback,
        )?;
        for (row, amount) in invoice.iter().zip(shares) {
            if !row.selected {
                continue;
            }
            lines.push(SaleLine {
                invoice_id: row.invoice_id,
                month: row.month.clone(),
                customer_id: row.customer_id,
                customer: row.customer.clone(),
                currency: row.currency.clone(),
                line_id: row.line_id,
                product_id: row.product_id,
                product: row.product.clone(),
                brand: row.brand.clone(),
                service: row.service,
                quantity: row.quantity,
                net_orig: row.net_amount,
                amount,
                legacy: row.legacy,
            });
        }
    }
    Ok(lines)
}

/// `total`'ı `weights` oranında kuruşu kuruşuna böler; ağırlıkların hepsi sıfırsa `fallback`
/// oranında (ör. tutarı sıfır kalemlerde miktar). Tutar sıfırsa paylar sıfırdır.
pub(super) fn split(
    total: Decimal,
    currency: Currency,
    weights: &[Decimal],
    fallback: &[Decimal],
) -> Result<Vec<Decimal>, ApiError> {
    if total.is_zero() || weights.is_empty() {
        return Ok(vec![Decimal::ZERO; weights.len()]);
    }
    let weights = if weights.iter().all(Decimal::is_zero) {
        fallback
    } else {
        weights
    };
    let total = Money::new(total, currency).map_err(ApiError::internal)?;
    Ok(distribute(total, weights)
        .map_err(ApiError::internal)?
        .into_iter()
        .map(Money::amount)
        .collect())
}

/// Alt başlık: dönem, para birimi ve seçilen süzgeçler.
pub(super) async fn subtitle(ctx: &Ctx<'_>) -> Result<String, ApiError> {
    let mut parts = vec![ctx.subtitle()];
    if let Some(id) = ctx.customer_id {
        let name: Option<String> = sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
            .bind(id)
            .fetch_optional(ctx.db)
            .await?;
        parts.push(format!("Müşteri: {}", name.unwrap_or_default()));
    }
    if let Some(id) = ctx.product_id {
        let name: Option<String> =
            sqlx::query_scalar("SELECT name || ' · ' || code FROM products WHERE id = $1")
                .bind(id)
                .fetch_optional(ctx.db)
                .await?;
        parts.push(format!("Ürün: {}", name.unwrap_or_default()));
    }
    if let Some(brand) = &ctx.brand {
        parts.push(format!("Marka: {brand}"));
    }
    Ok(parts.join(" · "))
}

/// Bir kırılımın satırı: kalemlerin toplamı.
pub(super) struct Group {
    pub key: String,
    /// İlk sütun: ad ya da karta bağlantı.
    pub label: Cell,
    /// Ürün kırılımında markası.
    pub brand: String,
    pub invoices: BTreeSet<Uuid>,
    pub quantity: i64,
    pub amount: Decimal,
    /// Belgenin para birimindeki tutar (para birimi kırılımında).
    pub original: Decimal,
}

impl Group {
    pub fn name(&self) -> &str {
        self.label.label().unwrap_or_default()
    }
}

/// Kalemleri `key` ile gruplar; sıra ilk görülüşe göredir.
pub(super) fn group_lines<'a>(
    lines: impl IntoIterator<Item = &'a SaleLine>,
    key: impl Fn(&SaleLine) -> (String, Cell),
) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    let mut index: HashMap<String, usize> = HashMap::new();
    for line in lines {
        let (k, label) = key(line);
        let at = *index.entry(k.clone()).or_insert_with(|| {
            groups.push(Group {
                key: k,
                label,
                brand: line.brand_label().to_owned(),
                invoices: BTreeSet::new(),
                quantity: 0,
                amount: Decimal::ZERO,
                original: Decimal::ZERO,
            });
            groups.len() - 1
        });
        let group = &mut groups[at];
        group.invoices.insert(line.invoice_id);
        group.quantity += line.quantity;
        group.amount += line.amount;
        group.original += line.net_orig;
    }
    groups
}

/// Kırılımın anahtarı ve ilk sütunu.
pub(super) fn breakdown_key(by: &str) -> impl Fn(&SaleLine) -> (String, Cell) + '_ {
    move |line: &SaleLine| match by {
        "customer" => (
            line.customer_id.to_string(),
            if line.customer_id.is_nil() {
                Cell::text(&line.customer)
            } else {
                Cell::link(&line.customer, format!("/cariler/{}", line.customer_id))
            },
        ),
        "product" => (
            line.product_id.to_string(),
            if line.product_id.is_nil() {
                Cell::text(&line.product)
            } else {
                Cell::link(&line.product, format!("/urunler/{}", line.product_id))
            },
        ),
        "brand" => (
            line.brand_label().to_lowercase(),
            Cell::text(line.brand_label()),
        ),
        "currency" => (line.currency.clone(), Cell::text(&line.currency)),
        _ => (line.month.clone(), Cell::text(month_label(&line.month))),
    }
}

/// Büyükten küçüğe; eşitlikte ada göre.
pub(super) fn by_amount_desc(groups: &mut [Group]) {
    groups.sort_by(|a, b| b.amount.cmp(&a.amount).then_with(|| a.name().cmp(b.name())));
}

fn amount_column(ctx: &Ctx<'_>) -> Column {
    Column::new(
        &format!("Ciro (KDV hariç, {})", ctx.currency.code()),
        ColumnKind::Money,
    )
}

/// Ciro: ay, müşteri, ürün, marka ya da belge para birimi kırılımıyla.
async fn turnover(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let lines = sale_lines(ctx).await?;
    let by = ctx.by.as_str();
    let mut groups = group_lines(&lines, breakdown_key(by));
    if by == "month" {
        groups.sort_by(|a, b| a.key.cmp(&b.key));
    } else {
        by_amount_desc(&mut groups);
    }
    let total: Decimal = lines.iter().map(|l| l.amount).sum();
    let invoices = lines.iter().map(|l| l.invoice_id).collect::<BTreeSet<_>>();
    let quantity: i64 = lines.iter().map(|l| l.quantity).sum();
    let first = match by {
        "customer" => "Müşteri",
        "product" => "Ürün",
        "brand" => "Marka",
        "currency" => "Para birimi",
        _ => "Ay",
    };
    let mut columns = vec![Column::new(first, ColumnKind::Text)];
    if by == "product" {
        columns.push(Column::new("Marka", ColumnKind::Text));
    }
    columns.push(Column::new("Fatura", ColumnKind::Integer));
    if matches!(by, "product" | "brand") {
        columns.push(Column::new("Adet", ColumnKind::Integer));
    }
    if by == "currency" {
        columns.push(Column::new(
            "Tutar (KDV hariç, belgenin para birimiyle)",
            ColumnKind::Money,
        ));
    }
    columns.push(amount_column(ctx));
    columns.push(Column::new("Pay", ColumnKind::Percent));

    let row = |label: Cell,
               brand: Option<&str>,
               invoices: usize,
               qty: i64,
               original: Cell,
               amount: Decimal| {
        let mut cells = vec![label];
        if by == "product" {
            cells.push(brand.map_or(Cell::Empty, Cell::text));
        }
        cells.push(count(invoices as i64));
        if matches!(by, "product" | "brand") {
            cells.push(count(qty));
        }
        if by == "currency" {
            cells.push(original);
        }
        cells.push(money(amount));
        cells
    };
    let rows: Vec<Row> = groups
        .into_iter()
        .map(|g| {
            let mut cells = row(
                g.label.clone(),
                Some(&g.brand),
                g.invoices.len(),
                g.quantity,
                money(g.original),
                g.amount,
            );
            cells.push(percent(g.amount, total));
            Row::new(cells)
        })
        .collect();
    let mut totals = row(
        Cell::text("Toplam"),
        None,
        invoices.len(),
        quantity,
        Cell::Empty,
        total,
    );
    totals.push(Cell::Empty);
    let value = columns.len() - 2;
    let mut notes = vec![currency_note(ctx.currency)];
    if by == "currency" {
        notes.push(
            "Belge para birimi: faturanın kesildiği para birimi; tutar sütunu o para birimiyledir."
                .to_owned(),
        );
    }
    if matches!(by, "product" | "brand") || ctx.product_id.is_some() || ctx.brand.is_some() {
        notes.push(
            "Kalem tutarları faturanın defterdeki tutarının kalemlere KDV hariç tutarları oranında \
             dağıtılmasıyla bulunur; kalemlerin toplamı faturanın tutarına eşittir. Fatura sütunu \
             bir faturayı her satırda bir kez sayar."
                .to_owned(),
        );
    }
    Ok(ReportTable {
        title: format!("Ciro · {}", ctx.by_label()),
        subtitle: subtitle(ctx).await?,
        columns,
        rows,
        totals: Some(totals),
        notes,
        segments: None,
        chart: Some(BarChart {
            label: 0,
            value,
            limit: 12,
        }),
    })
}

/// Müşteri yoğunlaşması: müşteriler cirolarına göre sıralı; ilk N müşteri ayrı, kalanı tek
/// satırda.
async fn concentration(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let lines = sale_lines(ctx).await?;
    let mut groups = group_lines(&lines, breakdown_key("customer"));
    by_amount_desc(&mut groups);
    let total: Decimal = lines.iter().map(|l| l.amount).sum();
    let limit = match ctx.by.as_str() {
        "top5" => 5,
        "top20" => 20,
        "all" => usize::MAX,
        _ => 10,
    };
    let rows = concentration_rows(&groups, total, limit);
    let invoices = lines.iter().map(|l| l.invoice_id).collect::<BTreeSet<_>>();
    let mut notes = Vec::new();
    let shares: Vec<String> = [1, 2, 5, 10]
        .into_iter()
        .filter(|n| *n <= groups.len())
        .map(|n| {
            let part: Decimal = groups.iter().take(n).map(|g| g.amount).sum();
            match percent(part, total) {
                Cell::Number(p) => format!("ilk {n} müşteri %{}", format::decimal(p, 1)),
                _ => format!("ilk {n} müşteri –"),
            }
        })
        .collect();
    if !shares.is_empty() {
        notes.push(format!("Cironun payı: {}.", shares.join(", ")));
    }
    notes.push(currency_note(ctx.currency));
    Ok(ReportTable {
        title: format!("Müşteri yoğunlaşması · {}", ctx.by_label()),
        subtitle: subtitle(ctx).await?,
        columns: vec![
            Column::new("Sıra", ColumnKind::Integer),
            Column::new("Müşteri", ColumnKind::Text),
            Column::new("Fatura", ColumnKind::Integer),
            amount_column(ctx),
            Column::new("Pay", ColumnKind::Percent),
            Column::new("Birikimli pay", ColumnKind::Percent),
        ],
        rows,
        totals: Some(vec![
            Cell::Empty,
            Cell::text(format!("Toplam ({} müşteri)", groups.len())),
            count(invoices.len() as i64),
            money(total),
            Cell::Empty,
            Cell::Empty,
        ]),
        notes,
        segments: None,
        chart: Some(BarChart {
            label: 1,
            value: 4,
            limit: 10,
        }),
    })
}

/// Sıralı müşterilerden ilk `limit` tanesi birer satır, kalanı tek satır ("Diğer N müşteri").
fn concentration_rows(groups: &[Group], total: Decimal, limit: usize) -> Vec<Row> {
    let mut rows = Vec::new();
    let mut cumulative = Decimal::ZERO;
    for (rank, group) in groups.iter().enumerate().take(limit) {
        cumulative += group.amount;
        rows.push(Row::new(vec![
            count(rank as i64 + 1),
            group.label.clone(),
            count(group.invoices.len() as i64),
            money(group.amount),
            percent(group.amount, total),
            percent(cumulative, total),
        ]));
    }
    let rest = groups.get(limit..).unwrap_or_default();
    if !rest.is_empty() {
        let amount: Decimal = rest.iter().map(|g| g.amount).sum();
        let invoices: BTreeSet<Uuid> = rest.iter().flat_map(|g| g.invoices.clone()).collect();
        rows.push(Row::new(vec![
            Cell::Empty,
            Cell::text(format!("Diğer {} müşteri", rest.len())),
            count(invoices.len() as i64),
            money(amount),
            percent(amount, total),
            percent(cumulative + amount, total),
        ]));
    }
    rows
}

/// En çok satan ürünler: adet ve ciro; sıra ciroya ya da adede göre.
async fn top_products(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let lines = sale_lines(ctx).await?;
    let mut groups = group_lines(&lines, breakdown_key("product"));
    let by_quantity = ctx.by == "quantity";
    if by_quantity {
        groups.sort_by(|a, b| {
            b.quantity
                .cmp(&a.quantity)
                .then_with(|| b.amount.cmp(&a.amount))
                .then_with(|| a.name().cmp(b.name()))
        });
    } else {
        by_amount_desc(&mut groups);
    }
    let total: Decimal = lines.iter().map(|l| l.amount).sum();
    let quantity: i64 = lines.iter().map(|l| l.quantity).sum();
    let rows: Vec<Row> = groups
        .iter()
        .enumerate()
        .map(|(rank, g)| {
            Row::new(vec![
                count(rank as i64 + 1),
                g.label.clone(),
                Cell::text(&g.brand),
                count(g.quantity),
                count(g.invoices.len() as i64),
                money(g.amount),
                percent(g.amount, total),
            ])
        })
        .collect();
    let invoices = lines.iter().map(|l| l.invoice_id).collect::<BTreeSet<_>>();
    Ok(ReportTable {
        title: format!("En çok satan ürünler · {}", ctx.by_label()),
        subtitle: subtitle(ctx).await?,
        columns: vec![
            Column::new("Sıra", ColumnKind::Integer),
            Column::new("Ürün", ColumnKind::Text),
            Column::new("Marka", ColumnKind::Text),
            Column::new("Adet", ColumnKind::Integer),
            Column::new("Fatura", ColumnKind::Integer),
            amount_column(ctx),
            Column::new("Pay", ColumnKind::Percent),
        ],
        rows,
        totals: Some(vec![
            Cell::Empty,
            Cell::text(format!("Toplam ({} ürün)", groups.len())),
            Cell::Empty,
            count(quantity),
            count(invoices.len() as i64),
            money(total),
            Cell::Empty,
        ]),
        notes: vec![
            "Adetler iptal edilmemiş faturalardandır; ciro faturanın defterdeki tutarının \
             kalemlere dağıtılmasıyla bulunur."
                .to_owned(),
            currency_note(ctx.currency),
        ],
        segments: None,
        chart: Some(BarChart {
            label: 1,
            value: if by_quantity { 3 } else { 5 },
            limit: 10,
        }),
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn month_keys_get_turkish_names() {
        assert_eq!(month_label("2026-11"), "Kasım 2026");
        assert_eq!(month_label("2027-01"), "Ocak 2027");
        assert_eq!(month_label("bozuk"), "bozuk");
    }

    #[test]
    fn customers_after_the_first_n_share_one_row() {
        let group = |name: &str, amount: Decimal, invoices: u128| Group {
            key: name.to_owned(),
            label: Cell::text(name),
            brand: String::new(),
            invoices: (0..invoices).map(Uuid::from_u128).collect(),
            quantity: 0,
            amount,
            original: Decimal::ZERO,
        };
        let groups = [
            group("X", dec!(500), 2),
            group("Y", dec!(300), 1),
            group("Z", dec!(150), 1),
            group("W", dec!(50), 3),
        ];
        let rows = concentration_rows(&groups, dec!(1000), 2);
        let cells: Vec<Vec<Cell>> = rows.into_iter().map(|r| r.cells).collect();
        assert_eq!(
            cells,
            [
                vec![
                    Cell::Number(dec!(1)),
                    Cell::text("X"),
                    Cell::Number(dec!(2)),
                    Cell::Number(dec!(500.00)),
                    Cell::Number(dec!(50.0)),
                    Cell::Number(dec!(50.0)),
                ],
                vec![
                    Cell::Number(dec!(2)),
                    Cell::text("Y"),
                    Cell::Number(dec!(1)),
                    Cell::Number(dec!(300.00)),
                    Cell::Number(dec!(30.0)),
                    Cell::Number(dec!(80.0)),
                ],
                // Z ve W: faturalar (kimlik 0, 1, 2) bir kez sayılır.
                vec![
                    Cell::Empty,
                    Cell::text("Diğer 2 müşteri"),
                    Cell::Number(dec!(3)),
                    Cell::Number(dec!(200.00)),
                    Cell::Number(dec!(20.0)),
                    Cell::Number(dec!(100.0)),
                ],
            ]
        );
        assert_eq!(concentration_rows(&groups, dec!(1000), usize::MAX).len(), 4);
    }

    #[test]
    fn an_invoice_amount_is_split_to_the_cent() {
        // 100,00 TL'lik fatura, üç eşit kalem: 33,34 + 33,33 + 33,33.
        let shares = split(
            dec!(100.00),
            Currency::Try,
            &[dec!(10), dec!(10), dec!(10)],
            &[],
        )
        .unwrap();
        assert_eq!(shares, [dec!(33.34), dec!(33.33), dec!(33.33)]);
        assert_eq!(shares.iter().sum::<Decimal>(), dec!(100.00));
        // Tutarları sıfır kalemler miktara göre bölünür; sıfır tutar sıfır paylar.
        assert_eq!(
            split(
                dec!(9),
                Currency::Eur,
                &[dec!(0), dec!(0)],
                &[dec!(1), dec!(2)]
            )
            .unwrap(),
            [dec!(3.00), dec!(6.00)]
        );
        assert_eq!(
            split(Decimal::ZERO, Currency::Eur, &[dec!(1)], &[dec!(1)]).unwrap(),
            [Decimal::ZERO]
        );
    }
}
