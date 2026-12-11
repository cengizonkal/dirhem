//! Muhasebe raporları (Faz 4 3.6): mizan ve KDV listesi. Müşavir paketinin döküm listeleri
//! (`package`) de bu bölümdedir; katalogda "Muhasebe" altında görünürler.
//!
//! Tutarlar TL'dir: defterin kendisi (`journal_lines.debit_try`/`credit_try`).

use std::collections::HashMap;

use dirhem_api_types::{
    Cell, Column, ColumnKind, PeriodKind, ReportGroup, ReportInfo, ReportTable, Row,
};
use dirhem_domain::format;
use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;
use uuid::Uuid;

use super::{Ctx, money, package};
use crate::error::ApiError;

pub fn catalog() -> Vec<ReportInfo> {
    let mut reports = vec![
        ReportInfo {
            key: "trial-balance".to_owned(),
            title: "Mizan".to_owned(),
            description: "Hesap bazında devir, dönem borcu ve alacağı, bakiye (TL); ana hesaplar \
                          alt hesaplarıyla."
                .to_owned(),
            group: ReportGroup::Accounting,
            period: PeriodKind::Range,
            currency_choice: false,
            breakdowns: Vec::new(),
            breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
            filters: Vec::new(),
            // Bütün hesaplar: satılan malın maliyeti ve stok da.
            needs_cost: true,
        },
        ReportInfo {
            key: "vat-list".to_owned(),
            title: "KDV listesi".to_owned(),
            description: "Hesaplanan ve indirilecek KDV, oran ve belge bazında (TL); toplamlar \
                          KDV dökümüyle aynı."
                .to_owned(),
            group: ReportGroup::Accounting,
            period: PeriodKind::Range,
            currency_choice: false,
            breakdowns: Vec::new(),
            breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
            filters: Vec::new(),
            needs_cost: false,
        },
    ];
    reports.extend(package::catalog());
    reports
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "trial-balance" => Some(trial_balance(ctx).await),
        "vat-list" => Some(vat_list(ctx).await),
        _ => package::run(key, ctx).await,
    }
}

/// Muhasebe tablolarının alt başlığı: dönem ve "TL".
pub fn subtitle(ctx: &Ctx<'_>) -> String {
    format!("{} · TL", ctx.subtitle())
}

/// Sıfırsa boş hücre (mizanda boş borç/alacak sütunları okunaklı kalsın).
pub fn amount(value: Decimal) -> Cell {
    if value.is_zero() {
        Cell::Empty
    } else {
        money(value)
    }
}

/// Net tutarı (borç artı) borç ve alacak tarafına ayırır.
pub fn split(net: Decimal) -> (Decimal, Decimal) {
    if net >= Decimal::ZERO {
        (net, Decimal::ZERO)
    } else {
        (Decimal::ZERO, -net)
    }
}

/// Mizan satırının tutarları: devir (dönem başından önceki net bakiye, borç artı), dönem borcu
/// ve alacağı.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Sums {
    pub opening: Decimal,
    pub debit: Decimal,
    pub credit: Decimal,
}

impl Sums {
    pub fn is_zero(&self) -> bool {
        self.opening.is_zero() && self.debit.is_zero() && self.credit.is_zero()
    }

    pub fn closing(&self) -> Decimal {
        self.opening + self.debit - self.credit
    }

    pub fn add(&mut self, other: Sums) {
        self.opening += other.opening;
        self.debit += other.debit;
        self.credit += other.credit;
    }

    /// Devir borç, devir alacak, dönem borç, dönem alacak, borç bakiye, alacak bakiye.
    pub fn cells(&self) -> [Cell; 6] {
        let (opening_debit, opening_credit) = split(self.opening);
        let (closing_debit, closing_credit) = split(self.closing());
        [
            amount(opening_debit),
            amount(opening_credit),
            amount(self.debit),
            amount(self.credit),
            amount(closing_debit),
            amount(closing_credit),
        ]
    }
}

/// Mizanın ve cari durumunun altı tutar sütunu.
pub fn balance_columns() -> [Column; 6] {
    [
        Column::new("Devir borç", ColumnKind::Money),
        Column::new("Devir alacak", ColumnKind::Money),
        Column::new("Dönem borç", ColumnKind::Money),
        Column::new("Dönem alacak", ColumnKind::Money),
        Column::new("Borç bakiye", ColumnKind::Money),
        Column::new("Alacak bakiye", ColumnKind::Money),
    ]
}

/// Ana satırların (girintisiz) toplamı, altı tutar sütunu: her satırın borç ve alacak tarafı
/// ayrı ayrı toplanır.
pub fn balance_totals(sums: impl IntoIterator<Item = Sums>) -> [Decimal; 6] {
    let mut totals = [Decimal::ZERO; 6];
    for s in sums {
        let (od, oc) = split(s.opening);
        let (cd, cc) = split(s.closing());
        for (total, value) in totals.iter_mut().zip([od, oc, s.debit, s.credit, cd, cc]) {
            *total += value;
        }
    }
    totals
}

// ---------------------------------------------------------------------------
// Mizan
// ---------------------------------------------------------------------------

struct Account {
    id: Uuid,
    code: String,
    name: String,
    parent: Option<Uuid>,
    own: Sums,
}

/// Mizan: hesap bazında devir, dönem borcu ve alacağı, dönem sonu bakiyesi. Ana hesap alt
/// hesaplarının toplamını gösterir; alt hesaplar girintili. Hareketi olmayan hesap yazılmaz.
async fn trial_balance(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        String,
        Option<Uuid>,
        Decimal,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "WITH moves AS (
                 SELECT l.account_id, e.entry_date, l.debit_try, l.credit_try
                   FROM journal_lines l JOIN journal_entries e ON e.id = l.entry_id
                  WHERE e.entry_date <= $2
                    -- Bitiş günü yıl sonuysa o yılın kapanış fişleri sayılmaz: kapanış öncesi
                    -- mizan. Sonraki dönemlerin devrinde sayılırlar.
                    AND NOT (e.source_type = $3 AND e.entry_date = $2))
             SELECT a.id, a.code, a.name, a.parent_id,
                    coalesce(sum(m.debit_try - m.credit_try) FILTER (WHERE m.entry_date < $1), 0),
                    coalesce(sum(m.debit_try) FILTER (WHERE m.entry_date >= $1), 0),
                    coalesce(sum(m.credit_try) FILTER (WHERE m.entry_date >= $1), 0)
               FROM accounts a LEFT JOIN moves m ON m.account_id = a.id
              GROUP BY a.id
              ORDER BY a.code",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .bind(crate::period_end::CLOSING_SOURCE)
    .fetch_all(ctx.db)
    .await?;
    let closing_left_out: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM journal_entries WHERE source_type = $1 AND entry_date = $2)",
    )
    .bind(crate::period_end::CLOSING_SOURCE)
    .bind(ctx.to)
    .fetch_one(ctx.db)
    .await?;
    let accounts: Vec<Account> = rows
        .into_iter()
        .map(|(id, code, name, parent, opening, debit, credit)| Account {
            id,
            code,
            name,
            parent,
            own: Sums {
                opening,
                debit,
                credit,
            },
        })
        .collect();
    let (rows, roots) = account_rows(&accounts);
    let totals = balance_totals(roots);
    let mut notes = vec![
        "Tutarlar TL'dir: defterdeki (yevmiye) tutarlar. Devir, başlangıç gününden önceki \
         bakiyedir. Hareketi olmayan hesaplar yazılmaz."
            .to_owned(),
    ];
    if closing_left_out {
        notes.push(
            "Yıl sonu kapanış fişleri (7 grubunun yansıtılması, gelir ve giderin 690'a, sonucun \
             692 üzerinden 590/591'e aktarılması) bu \
             mizana alınmadı: kapanış öncesi mizan. Sonraki dönemlerin devrinde yer alırlar."
                .to_owned(),
        );
    }
    if totals[0] != totals[1] || totals[2] != totals[3] || totals[4] != totals[5] {
        notes.push("DİKKAT: borç ve alacak toplamları tutmuyor; defteri denetleyin.".to_owned());
    }
    let mut total_cells = vec![Cell::text("Toplam"), Cell::Empty];
    total_cells.extend(totals.into_iter().map(money));
    let mut columns = vec![
        Column::new("Hesap kodu", ColumnKind::Text),
        Column::new("Hesap adı", ColumnKind::Text),
    ];
    columns.extend(balance_columns());
    Ok(ReportTable {
        title: "Mizan".to_owned(),
        subtitle: subtitle(ctx),
        columns,
        rows,
        totals: Some(total_cells),
        notes,
        segments: None,
        chart: None,
    })
}

/// Hesap ağacının satırları (ana hesap, altında girintili alt hesaplar) ve kök hesapların
/// toplamları. Ana hesabın tutarı kendisinin ve bütün alt hesaplarının toplamıdır.
fn account_rows(accounts: &[Account]) -> (Vec<Row>, Vec<Sums>) {
    let index: HashMap<Uuid, usize> = accounts
        .iter()
        .enumerate()
        .map(|(i, a)| (a.id, i))
        .collect();
    let mut children: Vec<Vec<usize>> = vec![Vec::new(); accounts.len()];
    let mut roots = Vec::new();
    for (i, account) in accounts.iter().enumerate() {
        match account.parent.and_then(|p| index.get(&p)) {
            Some(&parent) if parent != i => children[parent].push(i),
            _ => roots.push(i),
        }
    }
    // Alt hesaplar koda göre sıralı gelir (sorgu sırası).
    let mut totals: Vec<Option<Sums>> = vec![None; accounts.len()];
    fn subtotal(
        i: usize,
        depth: u8,
        accounts: &[Account],
        children: &[Vec<usize>],
        totals: &mut [Option<Sums>],
    ) -> Sums {
        if let Some(done) = totals[i] {
            return done;
        }
        let mut sums = accounts[i].own;
        // Döngülü bir hesap planına karşı derinlik sınırı.
        if depth < 8 {
            for &child in &children[i] {
                sums.add(subtotal(child, depth + 1, accounts, children, totals));
            }
        }
        totals[i] = Some(sums);
        sums
    }
    fn emit(
        i: usize,
        level: u8,
        accounts: &[Account],
        children: &[Vec<usize>],
        totals: &[Option<Sums>],
        rows: &mut Vec<Row>,
    ) {
        let sums = totals[i].unwrap_or_default();
        if sums.is_zero() || level > 8 {
            return;
        }
        let has_children = children[i]
            .iter()
            .any(|&c| totals[c].is_some_and(|s| !s.is_zero()));
        let mut cells = vec![Cell::text(&accounts[i].code), Cell::text(&accounts[i].name)];
        cells.extend(sums.cells());
        rows.push(Row {
            cells,
            level,
            emphasis: has_children,
        });
        for &child in &children[i] {
            emit(child, level + 1, accounts, children, totals, rows);
        }
    }
    let root_sums: Vec<Sums> = roots
        .iter()
        .map(|&r| subtotal(r, 0, accounts, &children, &mut totals))
        .collect();
    let mut rows = Vec::new();
    for &root in &roots {
        emit(root, 0, accounts, &children, &totals, &mut rows);
    }
    (rows, root_sums)
}

// ---------------------------------------------------------------------------
// KDV listesi
// ---------------------------------------------------------------------------

/// İndirilecek KDV'nin kaynağı, okunur adıyla (KDV dökümü sayfasındakiyle aynı).
fn source_label(source: &str) -> &str {
    match source {
        "purchase_invoice" => "Alış faturaları",
        "import_cost" => "İthalat masrafları",
        "expense" => "Masraflar",
        "payment" => "Ödemeler",
        other => other,
    }
}

fn try_round(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// KDV listesi: KDV dökümünün (`month_end::vat_totals`) oran ve kaynak satırları, altlarında
/// belgeler. Hesaplanan KDV fatura ve oran başına kurla çevrilip yuvarlanır (dökümle ve
/// yevmiyedeki 391 satırlarıyla aynı yol); indirilecek KDV 191 hesabından, belge bazında.
async fn vat_list(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    let report = crate::month_end::vat_totals(ctx.db, ctx.from, ctx.to).await?;
    #[allow(clippy::type_complexity)]
    let invoices: Vec<(
        Uuid,
        String,
        Date,
        String,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT i.id, i.invoice_no, i.invoice_date, p.name, l.vat_percent, i.rate_try,
                    sum(l.net_amount), sum(l.vat_amount)
               FROM sales_invoices i
               JOIN sales_invoice_lines l ON l.invoice_id = i.id
               JOIN parties p ON p.id = i.customer_id
              WHERE i.status = 'posted' AND i.invoice_date BETWEEN $1 AND $2
              GROUP BY i.id, p.id, l.vat_percent
              ORDER BY l.vat_percent, i.invoice_date, i.invoice_no",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    #[allow(clippy::type_complexity)]
    let inputs: Vec<(String, Uuid, Date, String, Option<String>, Decimal)> = sqlx::query_as(
        "SELECT e.source_type, e.source_id, min(e.entry_date),
                (array_agg(e.description ORDER BY e.entry_no))[1],
                (SELECT p.name FROM journal_entries xe
                   JOIN journal_lines x ON x.entry_id = xe.id
                   JOIN parties p ON p.id = x.party_id
                  WHERE xe.source_type = e.source_type AND xe.source_id = e.source_id
                  ORDER BY xe.entry_no, x.line_no LIMIT 1),
                sum(l.debit_try - l.credit_try)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
          WHERE l.account_id IN (SELECT account_id FROM posting_rules WHERE rule_key = 'vat.input')
            AND e.entry_date BETWEEN $1 AND $2
          GROUP BY e.source_type, e.source_id
         HAVING sum(l.debit_try - l.credit_try) <> 0
          ORDER BY e.source_type, 3, 4",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;

    let mut rows = Vec::new();
    for output in &report.output {
        rows.push(Row {
            cells: vec![
                Cell::text(format!(
                    "Hesaplanan KDV · %{}",
                    format::percent(output.percent)
                )),
                Cell::Empty,
                Cell::Empty,
                Cell::Number(output.percent),
                money(output.base_try),
                money(output.vat_try),
                Cell::Empty,
            ],
            level: 0,
            emphasis: true,
        });
        for (id, no, date, customer, percent, rate, net, vat) in &invoices {
            if percent.normalize() != output.percent {
                continue;
            }
            rows.push(Row {
                cells: vec![
                    Cell::link(no, format!("/satis/{id}")),
                    Cell::Date(*date),
                    Cell::text(customer),
                    Cell::Number(percent.normalize()),
                    money(try_round(*net * *rate)),
                    money(try_round(*vat * *rate)),
                    Cell::Empty,
                ],
                level: 1,
                emphasis: false,
            });
        }
    }
    for input in &report.input {
        rows.push(Row {
            cells: vec![
                Cell::text(format!("İndirilecek KDV · {}", source_label(&input.source))),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                money(input.vat_try),
            ],
            level: 0,
            emphasis: true,
        });
        for (source, id, date, description, party, vat) in &inputs {
            if *source != input.source {
                continue;
            }
            let document = match source.as_str() {
                "purchase_invoice" => Cell::link(description, format!("/alis/{id}")),
                _ => Cell::text(description),
            };
            rows.push(Row {
                cells: vec![
                    document,
                    Cell::Date(*date),
                    party.clone().map_or(Cell::Empty, Cell::Text),
                    Cell::Empty,
                    Cell::Empty,
                    Cell::Empty,
                    money(*vat),
                ],
                level: 1,
                emphasis: false,
            });
        }
    }
    let base_total: Decimal = report.output.iter().map(|r| r.base_try).sum();
    let payable = if report.payable_try >= Decimal::ZERO {
        format!(
            "Ödenecek KDV: {} TL (hesaplanan − indirilecek).",
            format::decimal(report.payable_try, 2)
        )
    } else {
        format!(
            "Devreden KDV: {} TL (indirilecek KDV hesaplanandan fazla).",
            format::decimal(-report.payable_try, 2)
        )
    };
    Ok(ReportTable {
        title: "KDV listesi".to_owned(),
        subtitle: subtitle(ctx),
        columns: vec![
            Column::new("Belge", ColumnKind::Text),
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Cari", ColumnKind::Text),
            Column::new("Oran", ColumnKind::Percent),
            Column::new("Matrah (TL)", ColumnKind::Money),
            Column::new("Hesaplanan KDV (TL)", ColumnKind::Money),
            Column::new("İndirilecek KDV (TL)", ColumnKind::Money),
        ],
        rows,
        totals: Some(vec![
            Cell::text("Toplam"),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            money(base_total),
            money(report.output_total_try),
            money(report.input_total_try),
        ]),
        notes: vec![
            payable,
            "Hesaplanan KDV kesilmiş (iptal edilmemiş) satış faturalarından, fatura ve oran \
             başına kurla çevrilerek; indirilecek KDV alış, ithalat ve masraf kayıtlarının 191 \
             hesabından gelir. Toplamlar KDV dökümüyle aynıdır."
                .to_owned(),
        ],
        segments: None,
        chart: None,
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn account(code: &str, id: u128, parent: Option<u128>, own: (i64, i64, i64)) -> Account {
        Account {
            id: Uuid::from_u128(id),
            code: code.to_owned(),
            name: code.to_owned(),
            parent: parent.map(Uuid::from_u128),
            own: Sums {
                opening: Decimal::from(own.0),
                debit: Decimal::from(own.1),
                credit: Decimal::from(own.2),
            },
        }
    }

    #[test]
    fn parents_sum_their_children_and_quiet_accounts_are_skipped() {
        let accounts = [
            account("100", 1, None, (0, 0, 0)),
            account("102", 2, None, (0, 0, 0)),
            account("102.01", 3, Some(2), (100, 50, 20)),
            account("102.02", 4, Some(2), (-30, 0, 10)),
            account("500", 5, None, (-70, 0, 20)),
        ];
        let (rows, roots) = account_rows(&accounts);
        let codes: Vec<(&str, u8, bool)> = rows
            .iter()
            .map(|r| (r.cells[0].label().unwrap(), r.level, r.emphasis))
            .collect();
        assert_eq!(
            codes,
            [
                ("102", 0, true),
                ("102.01", 1, false),
                ("102.02", 1, false),
                ("500", 0, false)
            ]
        );
        // 102: devir 70 borç, dönem 50 / 30, bakiye 90 borç.
        assert_eq!(rows[0].cells[2], money(dec!(70)));
        assert_eq!(rows[0].cells[3], Cell::Empty);
        assert_eq!(rows[0].cells[6], money(dec!(90)));
        // 102.02 alacak bakiyeli.
        assert_eq!(rows[2].cells[7], money(dec!(40)));
        let totals = balance_totals(roots);
        assert_eq!(totals[0], totals[1]);
        assert_eq!(totals[2], totals[3]);
        assert_eq!(totals[4], totals[5]);
    }

    #[test]
    fn net_amounts_split_into_sides() {
        assert_eq!(split(dec!(5)), (dec!(5), Decimal::ZERO));
        assert_eq!(split(dec!(-5)), (Decimal::ZERO, dec!(5)));
        assert_eq!(amount(Decimal::ZERO), Cell::Empty);
    }
}
