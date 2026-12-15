//! Müşavir paketi (Faz 4 3.8): aylık dökümler, TL ile, tek Excel dosyasında.
//!
//! - `GET /api/v1/accountant-package?month=2026-11`: paket (`cost.view` ister; mizan içerir).
//!   İlk sayfa içindekiler, sonra `ACCOUNTANT_PACKAGE_REPORTS` sırasıyla birer sayfa.
//!
//! Paketin listeleri rapor kataloğunda da durur ("Muhasebe"); ekranda açılır, tek tek Excel'e
//! aktarılır ve yazdırılır: firma bazında ödemeler, aylık firma durumu (cari bakiyeler), fatura
//! listesi, alış ve ithalat listesi, gider listesi. KDV listesi ve mizan `accounting`'dedir.
//!
//! Listeler müşavire yöneliktir: tutarlar TL'dir ve mümkün olduğunca yevmiyeden okunur (ör.
//! faturanın matrahı 600, KDV'si 391 satırından); iptal edilen belge listede kalır, tutarı
//! toplama girmez (ters fiş asıl fişin tarihini taşır, ikisi aynı dönemde sıfırlanır).

use std::collections::BTreeMap;

use axum::extract::{Query, State};
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Router};
use dirhem_api_types::{
    ACCOUNTANT_PACKAGE_REPORTS, Cell, Column, ColumnKind, CurrentUser, PeriodKind, Permission,
    ReportGroup, ReportInfo, ReportTable, Row,
};
use dirhem_domain::format;
use rust_decimal::Decimal;
use serde::Deserialize;
use time::Date;
use uuid::Uuid;

use super::accounting::{Sums, amount, balance_columns, balance_totals, subtitle};
use super::{Ctx, RawQuery, column_sum, count, excel, money};
use crate::error::ApiError;
use crate::{AppState, authz, input, settings};

pub fn protected_routes() -> axum::Router<AppState> {
    Router::new().route("/api/v1/accountant-package", get(download))
}

fn info(key: &str, title: &str, description: &str, needs_cost: bool) -> ReportInfo {
    ReportInfo {
        key: key.to_owned(),
        title: title.to_owned(),
        description: description.to_owned(),
        group: ReportGroup::Accounting,
        period: PeriodKind::Range,
        currency_choice: false,
        breakdowns: Vec::new(),
        breakdown_label: dirhem_api_types::BREAKDOWN_LABEL.to_owned(),
        filters: Vec::new(),
        needs_cost,
    }
}

pub fn catalog() -> Vec<ReportInfo> {
    vec![
        info(
            "party-payments",
            "Firma bazında ödemeler",
            "Kesinleşmiş tahsilat ve tediyeler, cari bazında (TL); müşavir paketi için.",
            false,
        ),
        info(
            "party-balances",
            "Aylık firma durumu",
            "Cari hesapların devri, dönem hareketi ve bakiyesi (TL), döviz bakiyesiyle.",
            false,
        ),
        info(
            "invoice-list",
            "Fatura listesi",
            "Dönemin satış faturaları: matrah, KDV ve toplam (TL); iptaller ayrıca belirtilir.",
            false,
        ),
        info(
            "purchase-list",
            "Alış ve ithalat listesi",
            "Alış faturaları ve ithalat masrafları: belge tutarı, matrah ve indirilecek KDV (TL).",
            // Alış tutarları malın maliyetidir.
            true,
        ),
        info(
            "expense-list",
            "Gider listesi",
            "Masraf fişleri: kategori, gider hesabı, gider ve indirilecek KDV (TL).",
            false,
        ),
    ]
}

pub async fn run(key: &str, ctx: &Ctx<'_>) -> Option<Result<ReportTable, ApiError>> {
    match key {
        "party-payments" => Some(party_payments(ctx).await),
        "party-balances" => Some(party_balances(ctx).await),
        "invoice-list" => Some(invoice_list(ctx).await),
        "purchase-list" => Some(purchase_list(ctx).await),
        "expense-list" => Some(expense_list(ctx).await),
        _ => None,
    }
}

/// Personel kartları ayrı izinle görülür: izni olmayana personel satırları tek satırda, adsız.
const STAFF: &str = "Personel (toplu)";

fn sees_staff(ctx: &Ctx<'_>) -> bool {
    ctx.user.can(Permission::PayrollManage)
}

fn party_cell(id: Option<Uuid>, name: &str) -> Cell {
    match id {
        Some(id) => Cell::link(name, format!("/cariler/{id}")),
        None => Cell::text(name),
    }
}

/// Kesinleşmiş belgede yevmiyeden gelen tutar; iptal edilende boş (ters fişle sıfırlanmıştır).
fn posted_amount(posted: bool, value: Decimal) -> Cell {
    if posted { money(value) } else { Cell::Empty }
}

fn status_text(status: &str, reason: Option<&str>) -> String {
    match (status, reason) {
        ("posted", _) => "Kesinleşti".to_owned(),
        ("cancelled", Some(reason)) => format!("İptal: {reason}"),
        ("cancelled", None) => "İptal".to_owned(),
        (other, _) => other.to_owned(),
    }
}

// ---------------------------------------------------------------------------
// Firma bazında ödemeler
// ---------------------------------------------------------------------------

/// Bir carinin ödemeleri: cari satırının toplamları ve altındaki satırlar. Personelin toplu
/// satırında `party` boştur.
struct PaymentGroup {
    party: Option<Uuid>,
    name: String,
    incoming: Decimal,
    outgoing: Decimal,
    payments: Vec<Row>,
}

/// Tahsilat ve tediyeler, cari bazında: cari satırı (toplamlar) ve altında ödemeleri.
async fn party_payments(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let payments: Vec<(
        Uuid,
        String,
        bool,
        Uuid,
        Date,
        Option<String>,
        String,
        String,
        Option<String>,
        String,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT p.id, p.name, p.is_employee, y.id, y.payment_date, y.payment_no, y.direction,
                y.method, coalesce(m.name, c.bank_name || ' · ' || c.cheque_no), y.currency,
                y.amount, y.amount_try
           FROM payments y
           JOIN parties p ON p.id = y.party_id
           LEFT JOIN money_accounts m ON m.id = y.money_account_id
           LEFT JOIN cheques c ON c.id = y.cheque_id
          WHERE y.status = 'posted' AND y.payment_date BETWEEN $1 AND $2
          ORDER BY p.name COLLATE \"tr-x-icu\", p.id, y.payment_date, y.payment_no",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    let staff_visible = sees_staff(ctx);
    let mut groups: Vec<PaymentGroup> = Vec::new();
    let mut staff: Option<(Decimal, Decimal)> = None;
    for (party, name, employee, id, date, no, direction, method, via, currency, amt, amt_try) in
        payments
    {
        let (incoming, outgoing) = if direction == "in" {
            (amt_try, Decimal::ZERO)
        } else {
            (Decimal::ZERO, amt_try)
        };
        if employee && !staff_visible {
            let totals = staff.get_or_insert((Decimal::ZERO, Decimal::ZERO));
            totals.0 += incoming;
            totals.1 += outgoing;
            continue;
        }
        if groups.last().is_none_or(|g| g.party != Some(party)) {
            groups.push(PaymentGroup {
                party: Some(party),
                name,
                incoming: Decimal::ZERO,
                outgoing: Decimal::ZERO,
                payments: Vec::new(),
            });
        }
        let Some(group) = groups.last_mut() else {
            continue;
        };
        group.incoming += incoming;
        group.outgoing += outgoing;
        let href = if direction == "in" {
            "tahsilat"
        } else {
            "odemeler"
        };
        group.payments.push(Row {
            cells: vec![
                Cell::Empty,
                Cell::Date(date),
                match no {
                    Some(no) => Cell::link(no, format!("/{href}/{id}")),
                    None => Cell::Empty,
                },
                Cell::text(match method.as_str() {
                    "transfer" => "Havale",
                    "cash" => "Nakit",
                    "cheque" => "Çek",
                    other => other,
                }),
                via.map_or(Cell::Empty, Cell::Text),
                money(amt),
                Cell::text(currency),
                amount(incoming),
                amount(outgoing),
            ],
            level: 1,
            emphasis: false,
        });
    }
    if let Some((incoming, outgoing)) = staff {
        groups.push(PaymentGroup {
            party: None,
            name: STAFF.to_owned(),
            incoming,
            outgoing,
            payments: Vec::new(),
        });
    }
    let (total_in, total_out) = groups
        .iter()
        .fold((Decimal::ZERO, Decimal::ZERO), |(i, o), g| {
            (i + g.incoming, o + g.outgoing)
        });
    let mut rows = Vec::new();
    for group in groups {
        rows.push(Row {
            cells: vec![
                party_cell(group.party, &group.name),
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                Cell::Empty,
                money(group.incoming),
                money(group.outgoing),
            ],
            level: 0,
            emphasis: true,
        });
        rows.extend(group.payments);
    }
    let mut notes = vec![
        "Kesinleşmiş (iptal edilmemiş) tahsilat ve tediyeler. TL tutar ödemenin deftere giren \
         değeridir (çek, kapattığı alacağın değeriyle; kur farkı tahsil günü); döviz ödemelerde \
         belgenin kendi tutarı da yazılır."
            .to_owned(),
    ];
    if staff.is_some() {
        notes.push(format!(
            "Personel ödemeleri \"{STAFF}\" satırındadır (personel ve maaş izni gerekir)."
        ));
    }
    Ok(ReportTable {
        title: "Firma bazında ödemeler".to_owned(),
        subtitle: subtitle(ctx),
        columns: vec![
            Column::new("Cari", ColumnKind::Text),
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Belge no", ColumnKind::Text),
            Column::new("Şekil", ColumnKind::Text),
            Column::new("Hesap / çek", ColumnKind::Text),
            Column::new("Tutar", ColumnKind::Money),
            Column::new("Para birimi", ColumnKind::Text),
            Column::new("Tahsilat (TL)", ColumnKind::Money),
            Column::new("Tediye (TL)", ColumnKind::Money),
        ],
        rows,
        totals: Some(vec![
            Cell::text("Toplam"),
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            Cell::Empty,
            money(total_in),
            money(total_out),
        ]),
        notes,
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Aylık firma durumu
// ---------------------------------------------------------------------------

/// Cari durumunda bir hesap (120, 320 …) ve altındaki cariler.
struct AccountGroup {
    code: String,
    name: String,
    parties: Vec<PartyLine>,
}

/// Carinin satırı; personelin toplu satırında `party` boştur.
struct PartyLine {
    party: Option<Uuid>,
    name: String,
    sums: Sums,
}

/// Cari hesapların (120, 159, 320, 335 …) durumu: hesap satırı ve altında cariler; devir,
/// dönem borcu ve alacağı, bakiye (TL) ve dönem sonundaki döviz bakiyesi.
async fn party_balances(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let lines: Vec<(
        String,
        String,
        Uuid,
        String,
        bool,
        Decimal,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT a.code, a.name, p.id, p.name, p.is_employee,
                    coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE e.entry_date < $1), 0),
                    coalesce(sum(l.debit_try) FILTER (WHERE e.entry_date >= $1), 0),
                    coalesce(sum(l.credit_try) FILTER (WHERE e.entry_date >= $1), 0)
               FROM journal_lines l
               JOIN journal_entries e ON e.id = l.entry_id
               JOIN accounts a ON a.id = l.account_id
               JOIN parties p ON p.id = l.party_id
              WHERE e.entry_date <= $2
              GROUP BY a.code, a.name, p.id
              ORDER BY a.code, p.name COLLATE \"tr-x-icu\", p.id",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    let foreign: Vec<(String, Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT a.code, l.party_id, l.currency,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
           FROM journal_lines l
           JOIN journal_entries e ON e.id = l.entry_id
           JOIN accounts a ON a.id = l.account_id
          WHERE l.party_id IS NOT NULL AND l.currency <> 'TRY' AND e.entry_date <= $1
          GROUP BY 1, 2, 3
         HAVING sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END) <> 0
          ORDER BY 1, 2, 3",
    )
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    let staff_visible = sees_staff(ctx);
    let hidden: Vec<Uuid> = lines
        .iter()
        .filter(|l| l.4 && !staff_visible)
        .map(|l| l.2)
        .collect();
    // (hesap kodu, cari; personel toplu satırı `None`) → para birimi → bakiye.
    let mut fx: BTreeMap<(String, Option<Uuid>), BTreeMap<String, Decimal>> = BTreeMap::new();
    for (code, party, currency, balance) in foreign {
        let key = (code, (!hidden.contains(&party)).then_some(party));
        *fx.entry(key).or_default().entry(currency).or_default() += balance;
    }
    let fx_text = |code: &str, party: Option<Uuid>| -> Cell {
        let text = fx
            .get(&(code.to_owned(), party))
            .map(|by| {
                by.iter()
                    .filter(|(_, v)| !v.is_zero())
                    .map(|(c, v)| format!("{} {c}", format::decimal(*v, 2)))
                    .collect::<Vec<_>>()
                    .join(" + ")
            })
            .unwrap_or_default();
        if text.is_empty() {
            Cell::Empty
        } else {
            Cell::Text(text)
        }
    };

    // Hesap → cariler; personel toplu satırı hesabın sonunda.
    let mut accounts: Vec<AccountGroup> = Vec::new();
    for (code, account_name, party, name, employee, opening, debit, credit) in lines {
        let sums = Sums {
            opening,
            debit,
            credit,
        };
        if sums.is_zero() {
            continue;
        }
        if accounts.last().is_none_or(|a| a.code != code) {
            accounts.push(AccountGroup {
                code: code.clone(),
                name: account_name,
                parties: Vec::new(),
            });
        }
        let Some(account) = accounts.last_mut() else {
            continue;
        };
        if employee && !staff_visible {
            match account.parties.iter_mut().find(|p| p.party.is_none()) {
                Some(staff) => staff.sums.add(sums),
                None => account.parties.push(PartyLine {
                    party: None,
                    name: STAFF.to_owned(),
                    sums,
                }),
            }
        } else {
            account.parties.push(PartyLine {
                party: Some(party),
                name,
                sums,
            });
        }
    }
    let mut rows = Vec::new();
    let mut heads = Vec::new();
    for account in &mut accounts {
        account.parties.sort_by_key(|p| p.party.is_none());
        let head = account.parties.iter().fold(Sums::default(), |mut s, p| {
            s.add(p.sums);
            s
        });
        heads.push(head);
        let mut cells = vec![Cell::text(format!("{} {}", account.code, account.name))];
        cells.extend(head.cells());
        cells.push(Cell::Empty);
        rows.push(Row {
            cells,
            level: 0,
            emphasis: true,
        });
        for line in &account.parties {
            let mut cells = vec![party_cell(line.party, &line.name)];
            cells.extend(line.sums.cells());
            cells.push(fx_text(&account.code, line.party));
            rows.push(Row {
                cells,
                level: 1,
                emphasis: false,
            });
        }
    }
    let mut totals = vec![Cell::text("Toplam")];
    totals.extend(balance_totals(heads).into_iter().map(money));
    totals.push(Cell::Empty);
    let mut columns = vec![Column::new("Hesap / cari", ColumnKind::Text)];
    columns.extend(balance_columns());
    columns.push(Column::new("Döviz bakiyesi", ColumnKind::Text));
    let mut notes = vec![
        "Cari hesapların dönem başı devri, dönem hareketi ve dönem sonu bakiyesi (TL, \
         yevmiyeden). Döviz bakiyesi carinin dönem sonundaki döviz cinsinden bakiyesidir; \
         artı cari bize borçlu."
            .to_owned(),
    ];
    if !hidden.is_empty() {
        notes.push(format!(
            "Personel cari hesapları \"{STAFF}\" satırındadır (personel ve maaş izni gerekir)."
        ));
    }
    Ok(ReportTable {
        title: "Aylık firma durumu".to_owned(),
        subtitle: subtitle(ctx),
        columns,
        rows,
        totals: Some(totals),
        notes,
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Fatura listesi
// ---------------------------------------------------------------------------

/// Satış faturaları (kesinleşmiş ve iptal edilmiş), fatura tarihine göre. TL tutarlar
/// yevmiyeden: matrah satış hasılatı (600), KDV hesaplanan KDV (391), toplam alıcılar (120).
async fn invoice_list(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let invoices: Vec<(
        Uuid,
        Date,
        Option<String>,
        Option<String>,
        Uuid,
        String,
        String,
        Decimal,
        Decimal,
        String,
        Option<String>,
        Decimal,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT i.id, i.invoice_date, i.invoice_no,
                coalesce(i.form_no::text,
                         (SELECT e.number FROM e_invoices e
                           WHERE e.invoice_id = i.id AND e.environment = 'production'
                             AND e.status <> 'failed')),
                p.id, p.name, i.currency,
                i.rate_try, i.gross_amount, i.status, i.cancel_reason,
                coalesce(sum(l.credit_try - l.debit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'sales.revenue')), 0),
                coalesce(sum(l.credit_try - l.debit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'vat.output')), 0),
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'sales.receivable')), 0)
           FROM sales_invoices i
           JOIN parties p ON p.id = i.customer_id
           LEFT JOIN journal_entries e ON e.source_type = 'sales_invoice' AND e.source_id = i.id
           LEFT JOIN journal_lines l ON l.entry_id = e.id
          WHERE i.status <> 'draft' AND i.invoice_date BETWEEN $1 AND $2
          GROUP BY i.id, p.id
          ORDER BY i.invoice_date, i.invoice_no",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    let posted_count = invoices.iter().filter(|i| i.9 == "posted").count();
    let rows: Vec<Row> = invoices
        .into_iter()
        .map(
            |(
                id,
                date,
                no,
                form_no,
                customer_id,
                customer,
                currency,
                rate,
                gross,
                status,
                reason,
                base,
                vat,
                total,
            )| {
                let posted = status == "posted";
                Row::new(vec![
                    Cell::Date(date),
                    Cell::link(no.unwrap_or_default(), format!("/satis/{id}")),
                    form_no.map_or(Cell::Empty, Cell::text),
                    party_cell(Some(customer_id), &customer),
                    Cell::text(currency),
                    Cell::Number(rate.normalize()),
                    money(gross),
                    posted_amount(posted, base),
                    posted_amount(posted, vat),
                    posted_amount(posted, total),
                    Cell::text(status_text(&status, reason.as_deref())),
                ])
            },
        )
        .collect();
    let totals = vec![
        Cell::text("Toplam"),
        Cell::text(format!("{posted_count} fatura")),
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        money(column_sum(&rows, 7)),
        money(column_sum(&rows, 8)),
        money(column_sum(&rows, 9)),
        Cell::Empty,
    ];
    Ok(ReportTable {
        title: "Fatura listesi".to_owned(),
        subtitle: subtitle(ctx),
        columns: vec![
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Fatura no", ColumnKind::Text),
            Column::new("Matbu / e-Fatura no", ColumnKind::Text),
            Column::new("Müşteri", ColumnKind::Text),
            Column::new("Para birimi", ColumnKind::Text),
            Column::new("Kur", ColumnKind::Rate),
            Column::new("Toplam (belge)", ColumnKind::Money),
            Column::new("Matrah (TL)", ColumnKind::Money),
            Column::new("KDV (TL)", ColumnKind::Money),
            Column::new("Toplam (TL)", ColumnKind::Money),
            Column::new("Durum", ColumnKind::Text),
        ],
        rows,
        totals: Some(totals),
        notes: vec![
            "TL tutarlar yevmiyeden: matrah 600, KDV 391, toplam 120 hesabı. İptal edilen \
             faturalar matbu numara denetimi için listede durur; tutarları toplama girmez."
                .to_owned(),
        ],
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Alış ve ithalat listesi
// ---------------------------------------------------------------------------

/// Alış faturaları (fatura tarihine göre) ve kesinleşmiş ithalat masrafları (masraf tarihine
/// göre). Matrah (TL) alışta yevmiyedeki ticari mal (153) satırları, masrafta masrafın TL
/// tutarı; indirilecek KDV belgenin 191 satırlarından.
async fn purchase_list(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let invoices: Vec<(
        Uuid,
        Date,
        String,
        Uuid,
        String,
        Option<Uuid>,
        Option<String>,
        String,
        Decimal,
        Decimal,
        Decimal,
        Decimal,
        String,
        Option<String>,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT i.id, i.invoice_date, i.supplier_invoice_no, p.id, p.name, f.id, f.file_no,
                i.currency, i.rate_try, i.net_amount, i.vat_amount, i.gross_amount, i.status,
                i.cancel_reason,
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'stock.goods')), 0),
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'vat.input')), 0)
           FROM purchase_invoices i
           JOIN parties p ON p.id = i.supplier_id
           LEFT JOIN import_files f ON f.id = i.import_file_id
           LEFT JOIN journal_entries e ON e.source_type = 'purchase_invoice' AND e.source_id = i.id
           LEFT JOIN journal_lines l ON l.entry_id = e.id
          WHERE i.status <> 'draft' AND i.invoice_date BETWEEN $1 AND $2
          GROUP BY i.id, p.id, f.id",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    #[allow(clippy::type_complexity)]
    let costs: Vec<(
        Date,
        String,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        Uuid,
        String,
        String,
        Decimal,
        Decimal,
        Decimal,
        String,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT c.cost_date, c.kind, c.description, p.id, coalesce(p.name, m.name), f.id,
                f.file_no, c.currency, c.rate_try, c.amount, c.vat_amount, c.status,
                c.amount_try,
                coalesce((SELECT sum(l.debit_try - l.credit_try)
                            FROM journal_entries e JOIN journal_lines l ON l.entry_id = e.id
                           WHERE e.source_type = 'import_cost' AND e.source_id = c.id
                             AND l.account_id = (SELECT account_id FROM posting_rules
                                                  WHERE rule_key = 'vat.input')), 0)
           FROM import_costs c
           JOIN import_files f ON f.id = c.import_file_id
           LEFT JOIN parties p ON p.id = c.payee_id
           LEFT JOIN money_accounts m ON m.id = c.money_account_id
          WHERE c.status <> 'draft' AND c.cost_date BETWEEN $1 AND $2",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;

    let file_cell = |id: Option<Uuid>, no: Option<String>| match (id, no) {
        (Some(id), Some(no)) => Cell::link(no, format!("/ithalat/{id}")),
        _ => Cell::text("Yerel alış"),
    };
    // (tarih, sıra: alış önce, satır)
    let mut lines: Vec<(Date, u8, String, Row)> = Vec::new();
    for (
        id,
        date,
        no,
        supplier_id,
        supplier,
        file_id,
        file_no,
        currency,
        rate,
        net,
        vat,
        gross,
        status,
        reason,
        base_try,
        vat_try,
    ) in invoices
    {
        let posted = status == "posted";
        lines.push((
            date,
            0,
            no.clone(),
            Row::new(vec![
                Cell::Date(date),
                Cell::link(format!("Alış faturası {no}"), format!("/alis/{id}")),
                party_cell(Some(supplier_id), &supplier),
                file_cell(file_id, file_no),
                Cell::text(currency),
                Cell::Number(rate.normalize()),
                money(net),
                money(vat),
                money(gross),
                posted_amount(posted, base_try),
                posted_amount(posted, vat_try),
                Cell::text(status_text(&status, reason.as_deref())),
            ]),
        ));
    }
    for (
        date,
        kind,
        description,
        payee_id,
        payee,
        file_id,
        file_no,
        currency,
        rate,
        net,
        vat,
        status,
        net_try,
        vat_try,
    ) in costs
    {
        let posted = status == "posted";
        let kind = match kind.as_str() {
            "freight" => "navlun",
            "customs" => "gümrük",
            "transport" => "nakliye",
            "broker" => "gümrükçü",
            "bank" => "banka masrafı",
            "lump_sum" => "toplu masraf",
            _ => "diğer masraf",
        };
        let label = match description
            .as_deref()
            .map(str::trim)
            .filter(|d| !d.is_empty())
        {
            Some(text) => format!("İthalat masrafı: {kind} · {text}"),
            None => format!("İthalat masrafı: {kind}"),
        };
        lines.push((
            date,
            1,
            label.clone(),
            Row::new(vec![
                Cell::Date(date),
                Cell::text(label),
                match payee_id {
                    Some(id) => party_cell(Some(id), payee.as_deref().unwrap_or_default()),
                    None => payee.map_or(Cell::Empty, Cell::Text),
                },
                file_cell(Some(file_id), Some(file_no)),
                Cell::text(currency),
                Cell::Number(rate.normalize()),
                money(net),
                money(vat),
                money(net + vat),
                posted_amount(posted, net_try),
                posted_amount(posted, vat_try),
                Cell::text(status_text(&status, None)),
            ]),
        ));
    }
    lines.sort_by(|a, b| (a.0, a.1, &a.2).cmp(&(b.0, b.1, &b.2)));
    let rows: Vec<Row> = lines.into_iter().map(|l| l.3).collect();
    let totals = vec![
        Cell::text("Toplam"),
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        money(column_sum(&rows, 9)),
        money(column_sum(&rows, 10)),
        Cell::Empty,
    ];
    Ok(ReportTable {
        title: "Alış ve ithalat listesi".to_owned(),
        subtitle: subtitle(ctx),
        columns: vec![
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Belge", ColumnKind::Text),
            Column::new("Tedarikçi / ödenen", ColumnKind::Text),
            Column::new("İthalat dosyası", ColumnKind::Text),
            Column::new("Para birimi", ColumnKind::Text),
            Column::new("Kur", ColumnKind::Rate),
            Column::new("Matrah (belge)", ColumnKind::Money),
            Column::new("KDV (belge)", ColumnKind::Money),
            Column::new("Toplam (belge)", ColumnKind::Money),
            Column::new("Matrah (TL)", ColumnKind::Money),
            Column::new("İndirilecek KDV (TL)", ColumnKind::Money),
            Column::new("Durum", ColumnKind::Text),
        ],
        rows,
        totals: Some(totals),
        notes: vec![
            "Matrah (TL) alışta yevmiyedeki ticari mal (153) tutarı, ithalat masrafında \
             masrafın TL tutarıdır; indirilecek KDV belgenin 191 satırlarından. Mal gelmeden \
             girilen (taslak) masraflar listede yoktur."
                .to_owned(),
        ],
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Gider listesi
// ---------------------------------------------------------------------------

/// Masraf fişleri, masraf tarihine göre. Gider (TL) gider hesabına, indirilecek KDV 191'e
/// yazılan tutardır (yevmiyeden); KDV'si indirilemeyen masrafta KDV gidere girer.
async fn expense_list(ctx: &Ctx<'_>) -> Result<ReportTable, ApiError> {
    #[allow(clippy::type_complexity)]
    let expenses: Vec<(
        Date,
        String,
        String,
        String,
        Option<String>,
        Option<Uuid>,
        Option<String>,
        String,
        Decimal,
        Decimal,
        String,
        Option<String>,
        Decimal,
        Decimal,
    )> = sqlx::query_as(
        "SELECT x.expense_date, k.name, a.code, x.description, x.document_no, p.id,
                coalesce(p.name, m.name), x.currency, x.rate_try, x.gross_amount, x.status,
                x.cancel_reason,
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE l.account_id = k.account_id), 0),
                coalesce(sum(l.debit_try - l.credit_try) FILTER (WHERE l.account_id =
                    (SELECT account_id FROM posting_rules WHERE rule_key = 'vat.input')), 0)
           FROM expenses x
           JOIN expense_categories k ON k.id = x.category_id
           JOIN accounts a ON a.id = k.account_id
           LEFT JOIN parties p ON p.id = x.payee_id
           LEFT JOIN money_accounts m ON m.id = x.money_account_id
           LEFT JOIN journal_entries e ON e.source_type = 'expense' AND e.source_id = x.id
           LEFT JOIN journal_lines l ON l.entry_id = e.id
          WHERE x.status <> 'draft' AND x.expense_date BETWEEN $1 AND $2
          GROUP BY x.id, k.id, a.id, p.id, m.id
          ORDER BY x.expense_date, x.created_at",
    )
    .bind(ctx.from)
    .bind(ctx.to)
    .fetch_all(ctx.db)
    .await?;
    let rows: Vec<Row> = expenses
        .into_iter()
        .map(
            |(
                date,
                category,
                code,
                description,
                document_no,
                payee_id,
                payee,
                currency,
                rate,
                gross,
                status,
                reason,
                expense_try,
                vat_try,
            )| {
                let posted = status == "posted";
                Row::new(vec![
                    Cell::Date(date),
                    Cell::text(category),
                    Cell::text(code),
                    Cell::text(description),
                    document_no.map_or(Cell::Empty, Cell::Text),
                    match payee_id {
                        Some(id) => party_cell(Some(id), payee.as_deref().unwrap_or_default()),
                        None => payee.map_or(Cell::Empty, Cell::Text),
                    },
                    Cell::text(currency),
                    Cell::Number(rate.normalize()),
                    money(gross),
                    posted_amount(posted, expense_try),
                    posted_amount(posted, vat_try),
                    posted_amount(posted, expense_try + vat_try),
                    Cell::text(status_text(&status, reason.as_deref())),
                ])
            },
        )
        .collect();
    let totals = vec![
        Cell::text("Toplam"),
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        Cell::Empty,
        money(column_sum(&rows, 9)),
        money(column_sum(&rows, 10)),
        money(column_sum(&rows, 11)),
        Cell::Empty,
    ];
    Ok(ReportTable {
        title: "Gider listesi".to_owned(),
        subtitle: subtitle(ctx),
        columns: vec![
            Column::new("Tarih", ColumnKind::Date),
            Column::new("Kategori", ColumnKind::Text),
            Column::new("Hesap", ColumnKind::Text),
            Column::new("Açıklama", ColumnKind::Text),
            Column::new("Belge no", ColumnKind::Text),
            Column::new("Cari / ödenen hesap", ColumnKind::Text),
            Column::new("Para birimi", ColumnKind::Text),
            Column::new("Kur", ColumnKind::Rate),
            Column::new("Toplam (belge)", ColumnKind::Money),
            Column::new("Gider (TL)", ColumnKind::Money),
            Column::new("İndirilecek KDV (TL)", ColumnKind::Money),
            Column::new("Toplam (TL)", ColumnKind::Money),
            Column::new("Durum", ColumnKind::Text),
        ],
        rows,
        totals: Some(totals),
        notes: vec![
            "Gider (TL) gider hesabına, indirilecek KDV 191 hesabına yazılan tutardır \
             (yevmiyeden). Maaş tahakkukları bu listede değil, mizanda (770 / 335) görünür."
                .to_owned(),
        ],
        segments: None,
        chart: None,
    })
}

// ---------------------------------------------------------------------------
// Paket
// ---------------------------------------------------------------------------

#[derive(Debug, Default, Deserialize)]
struct PackageQuery {
    month: Option<String>,
}

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// "2026-11" → ayın ilk ve son günü.
pub fn month_range(text: &str) -> Option<(Date, Date)> {
    let text = text.trim();
    if text.len() != 7 {
        return None;
    }
    let first = input::parse_iso_date(&format!("{text}-01"))?;
    let last = first.replace_day(first.month().length(first.year())).ok()?;
    Some((first, last))
}

fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

/// Paketin ilk sayfası: firma, dönem ve sayfaların listesi.
async fn contents(
    db: &sqlx::PgPool,
    user: &CurrentUser,
    first: Date,
    last: Date,
    tables: &[ReportTable],
) -> Result<ReportTable, ApiError> {
    let settings = settings::load(db).await?;
    let prepared_at: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings),
                                                    'Europe/Nicosia'), 'DD.MM.YYYY HH24:MI')",
    )
    .fetch_one(db)
    .await?;
    let catalog = super::catalog();
    let month = MONTHS
        .get(usize::from(u8::from(first.month())) - 1)
        .copied()
        .unwrap_or_default();
    let firm = [
        Some(settings.fields.legal_name.clone()),
        settings
            .fields
            .tax_no
            .as_ref()
            .map(|no| format!("VKN {no}")),
    ]
    .into_iter()
    .flatten()
    .filter(|t| !t.trim().is_empty())
    .collect::<Vec<_>>()
    .join(" · ");
    let rows = ACCOUNTANT_PACKAGE_REPORTS
        .iter()
        .zip(tables)
        .map(|(key, table)| {
            let description = catalog
                .iter()
                .find(|i| i.key == *key)
                .map(|i| i.description.clone())
                .unwrap_or_default();
            Row::new(vec![
                Cell::text(&table.title),
                Cell::text(description),
                count(Decimal::from(table.rows.len())),
            ])
        })
        .collect();
    let lock = match settings.period_lock_date {
        Some(date) => format!("Dönem kilidi: {} ve öncesi kilitli.", format::date(date)),
        None => "Dönem kilidi yok.".to_owned(),
    };
    let period = format!(
        "{month} {} · {} – {} · TL",
        first.year(),
        format::date(first),
        format::date(last)
    );
    Ok(ReportTable {
        title: "Müşavir paketi".to_owned(),
        subtitle: if firm.is_empty() {
            period
        } else {
            format!("{firm} · {period}")
        },
        columns: vec![
            Column::new("Sayfa", ColumnKind::Text),
            Column::new("İçerik", ColumnKind::Text),
            Column::new("Satır", ColumnKind::Integer),
        ],
        rows,
        totals: None,
        notes: vec![
            format!("Hazırlayan: {} · {prepared_at}", user.display_name),
            "Tutarlar TL'dir: defterdeki (yevmiye) tutarlar.".to_owned(),
            lock,
        ],
        segments: None,
        chart: None,
    })
}

/// Paketi üretir: her sayfa rapor çatısından, ayın ilk ve son günüyle, TL.
async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<PackageQuery>,
) -> Result<Response, ApiError> {
    authz::require(&user, Permission::CostView)?;
    let month = query.month.unwrap_or_default();
    let (first, last) = month_range(&month)
        .ok_or_else(|| ApiError::field("month", "Ay YYYY-AA biçiminde olmalı (2026-11)."))?;
    let raw = RawQuery {
        from: Some(iso(first)),
        to: Some(iso(last)),
        currency: Some("TRY".to_owned()),
        ..RawQuery::default()
    };
    let mut tables = Vec::with_capacity(ACCOUNTANT_PACKAGE_REPORTS.len() + 1);
    for key in ACCOUNTANT_PACKAGE_REPORTS {
        tables.push(super::run(&state.db, &user, key, &raw).await?);
    }
    let cover = contents(&state.db, &user, first, last, &tables).await?;
    tables.insert(0, cover);
    let bytes = tokio::task::spawn_blocking(move || {
        let refs: Vec<&ReportTable> = tables.iter().collect();
        excel::workbook(&refs)
    })
    .await
    .map_err(ApiError::internal)??;
    Ok(excel::response(
        bytes,
        &format!("musavir-paketi-{}.xlsx", month.trim()),
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn months_become_ranges() {
        let (first, last) = month_range("2026-11").unwrap();
        assert_eq!(
            (iso(first), iso(last)),
            ("2026-11-01".into(), "2026-11-30".into())
        );
        let (_, feb) = month_range("2028-02").unwrap();
        assert_eq!(iso(feb), "2028-02-29");
        assert_eq!(month_range("2026-13"), None);
        assert_eq!(month_range("2026-1"), None);
        assert_eq!(month_range("bozuk"), None);
    }
}
