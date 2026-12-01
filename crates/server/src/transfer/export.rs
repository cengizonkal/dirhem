//! Dışa aktarım ("Tüm verimi indir"): Dirhem'deki veri aktarım dosyasının biçiminde.
//!
//! Dosya bugünkü durumdur; geçiş günü yarındır. Kartlar, bugünkü kasa ve banka bakiyeleri, açık
//! faturalar ve açılış kalemleri, stoktaki partiler, portföydeki çekler, devam eden krediler,
//! demirbaşlar, öteki bilanço hesaplarının bakiyeleri, müşteri fiyatları, kurlar ve arşiv
//! (satış faturaları ve tahsilat/ödemeler) dosyaya girer. Gelir ve gider hesapları girmez:
//! boş bir kuruluma yüklenince bilanço hesapları aynı çıkar, dönemin sonucu açılış hesabına
//! düşer. Dosya yalnız boş bir kuruluma yüklenir (`validate` denetler).
#![allow(clippy::type_complexity)]

use std::collections::{BTreeMap, HashMap};

use dirhem_api_types::PaymentDirection as Way;
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use super::cells::{Money, Percent, Price, Rate};
use super::model::{
    Cheque, Control, ControlItem, CustomerPrice, Direction, Employee, FixedAsset, Info, Loan,
    LoanInstallment, MoneyAccount, MoneyKind, OpenItem, OtherBalance, Party, PastInvoice,
    PastInvoiceLine, PastPayment, PastPurchase, PaymentDirection, Product, ProductKind, RateRow,
    StockLine, SupplierOrigin, Transfer, numbered,
};
use crate::error::ApiError;
use crate::payments;

/// Bilgi sayfasındaki kaynak: bu dosyanın Dirhem'in dışa aktarımı olduğunu söyler.
pub const SOURCE: &str = "Dirhem (dışa aktarım)";

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
}

fn currency(code: &str) -> Currency {
    code.parse().unwrap_or(Currency::Try)
}

/// Kaydın dosyadaki kodu: aktarımdan geldiyse o kod, yoksa kimliğinden.
fn code_of(links: &HashMap<Uuid, String>, id: Uuid) -> String {
    links.get(&id).cloned().unwrap_or_else(|| {
        let simple = id.simple().to_string();
        format!("D{}", &simple[simple.len() - 12..])
    })
}

async fn links(tx: &mut PgConnection, kind: &str) -> Result<HashMap<Uuid, String>, ApiError> {
    let rows: Vec<(Uuid, String)> =
        sqlx::query_as("SELECT target_id, key FROM import_links WHERE kind = $1 ORDER BY key")
            .bind(kind)
            .fetch_all(&mut *tx)
            .await?;
    let mut map = HashMap::new();
    for (id, key) in rows {
        map.entry(id).or_insert(key.to_uppercase());
    }
    Ok(map)
}

/// Dirhem'in bugünkü durumu, aktarım dosyası olarak. `notes`: dosyaya giremeyenler (Bilgi
/// sayfasının notunda).
pub async fn export(tx: &mut PgConnection, prepared_by: &str) -> Result<Transfer, ApiError> {
    let today = payments::today(tx).await?;
    let day = today + Duration::days(1);
    let mut notes: Vec<String> = Vec::new();
    let party_links = links(tx, "party").await?;
    let employee_links = links(tx, "employee").await?;
    let asset_links = links(tx, "fixed_asset").await?;

    // Ürünler.
    let products: Vec<Product> = sqlx::query_as::<
        _,
        (
            String,
            String,
            Option<String>,
            String,
            Option<String>,
            Decimal,
            String,
            Option<Decimal>,
            bool,
            Option<i32>,
            Option<i32>,
            bool,
        ),
    >(
        "SELECT p.code, p.name, p.brand, p.kind, p.category, t.percent, p.default_currency,
                p.list_price, p.expiry_tracked, p.units_per_box, p.reorder_level, p.is_active
           FROM products p JOIN tax_rates t ON t.id = p.tax_rate_id ORDER BY p.code",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(
        |(code, name, brand, kind, category, vat, cur, list, tracked, per_box, reorder, active)| {
            Product {
                row: 0,
                code,
                name,
                brand,
                kind: Some(if kind == "service" {
                    ProductKind::Service
                } else {
                    ProductKind::Goods
                }),
                category,
                vat: Percent(vat),
                currency: currency(&cur),
                list_price: list.map(Price),
                expiry_tracked: Some(tracked),
                units_per_box: per_box.and_then(|n| u32::try_from(n).ok()),
                reorder_level: reorder.and_then(|n| u32::try_from(n).ok()),
                active: Some(active),
            }
        },
    )
    .collect();
    let product_codes: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, code FROM products")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();

    // Cariler.
    #[derive(sqlx::FromRow)]
    struct PartyRow {
        id: Uuid,
        name: String,
        is_customer: bool,
        is_supplier: bool,
        tax_office: Option<String>,
        tax_no: Option<String>,
        address: Option<String>,
        phone: Option<String>,
        email: Option<String>,
        default_currency: Option<String>,
        payment_term_days: Option<i32>,
        default_discount_percent: Decimal,
        supplier_origin: Option<String>,
        iban: Option<String>,
        swift: Option<String>,
        notes: Option<String>,
    }
    let party_rows: Vec<PartyRow> = sqlx::query_as(
        "SELECT id, name, is_customer, is_supplier, tax_office, tax_no, address, phone, email,
                default_currency, payment_term_days, default_discount_percent, supplier_origin,
                iban, swift, notes
           FROM parties WHERE is_customer OR is_supplier ORDER BY name, id",
    )
    .fetch_all(&mut *tx)
    .await?;
    // Öteki sayfalar cariyi koduyla söyler; personel kartı da cari olabilir.
    let mut party_code: HashMap<Uuid, String> = HashMap::new();
    let parties: Vec<Party> = party_rows
        .into_iter()
        .map(|row| {
            let code = code_of(&party_links, row.id);
            party_code.insert(row.id, code.clone());
            Party {
                row: 0,
                code: Some(code),
                name: row.name,
                customer: Some(row.is_customer),
                supplier: Some(row.is_supplier),
                tax_office: row.tax_office,
                tax_no: row.tax_no,
                address: row.address,
                phone: row.phone,
                email: row.email,
                currency: row.default_currency.as_deref().map(currency),
                term_days: row.payment_term_days.and_then(|d| u32::try_from(d).ok()),
                discount: (!row.default_discount_percent.is_zero())
                    .then_some(Percent(row.default_discount_percent)),
                origin: row.supplier_origin.as_deref().map(|origin| match origin {
                    "abroad" => SupplierOrigin::Abroad,
                    "turkey" => SupplierOrigin::Turkey,
                    _ => SupplierOrigin::Trnc,
                }),
                iban: row.iban,
                swift: row.swift,
                note: row.notes,
            }
        })
        .collect();
    let all_names: HashMap<Uuid, String> =
        sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM parties")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
    let party_ref = |id: Uuid| -> String {
        party_code
            .get(&id)
            .cloned()
            .or_else(|| all_names.get(&id).cloned())
            .unwrap_or_default()
    };

    // Personel.
    let employees: Vec<Employee> = sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            Option<String>,
            Option<String>,
            Option<Date>,
            Decimal,
            String,
        ),
    >(
        "SELECT p.id, p.name, d.national_id, d.job_title, d.hired_on, d.net_salary,
                d.salary_currency
           FROM parties p JOIN employee_details d ON d.party_id = p.id
          WHERE p.is_employee ORDER BY p.name",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(
        |(id, name, national_id, title, hired_on, salary, cur)| Employee {
            row: 0,
            code: Some(code_of(&employee_links, id)),
            name,
            national_id,
            title,
            hired_on,
            net_salary: Money(salary),
            salary_currency: Some(currency(&cur)),
        },
    )
    .collect();

    // Kasa ve banka: bugünkü bakiye, hesabın para biriminde.
    let money_accounts: Vec<MoneyAccount> = sqlx::query_as::<_, (String, String, String, Option<String>, Decimal)>(
        "SELECT m.name, m.kind, m.currency, m.iban,
                coalesce((SELECT sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
                            FROM journal_lines l WHERE l.account_id = m.account_id
                             AND l.currency = m.currency), 0)
           FROM money_accounts m ORDER BY m.kind, m.name",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(name, kind, cur, iban, balance)| MoneyAccount {
        row: 0,
        name,
        kind: if kind == "bank" { MoneyKind::Bank } else { MoneyKind::Cash },
        currency: currency(&cur),
        iban,
        opening_balance: (!balance.is_zero()).then_some(Money(balance)),
    })
    .collect();

    // Açık kalemler: açık faturalar ve açılış kalemleri. Eşlenmemiş tahsilat ve ödeme (avans)
    // açık kalem olamaz: notta söylenir.
    let mut open_items = Vec::new();
    let mut open_sums: BTreeMap<(Uuid, Currency, bool), Decimal> = BTreeMap::new();
    for (way, direction) in [
        (Way::In, Direction::Receivable),
        (Way::Out, Direction::Payable),
    ] {
        for document in payments::open_documents(tx, way, None, None, false).await? {
            let amount = document.open.original.amount();
            if amount <= Decimal::ZERO {
                continue;
            }
            *open_sums
                .entry((
                    document.party_id,
                    document.currency,
                    direction == Direction::Receivable,
                ))
                .or_default() += amount;
            open_items.push(OpenItem {
                row: 0,
                party: party_ref(document.party_id),
                direction,
                doc_no: Some(document.document_no),
                doc_date: document.document_date,
                due_date: document.due_date.max(document.document_date),
                currency: document.currency,
                amount: Money(amount),
                doc_amount: Some(Money(document.gross)),
            });
        }
    }
    let ledger: Vec<(Uuid, String, String, Decimal)> = sqlx::query_as(
        "SELECT l.party_id, r.rule_key, l.currency,
                sum(CASE WHEN l.debit_try > 0 THEN l.amount_orig ELSE -l.amount_orig END)
           FROM journal_lines l JOIN posting_rules r ON r.account_id = l.account_id
          WHERE r.rule_key IN ('sales.receivable', 'purchase.payable') AND l.party_id IS NOT NULL
          GROUP BY 1, 2, 3",
    )
    .fetch_all(&mut *tx)
    .await?;
    for (party, rule, cur, balance) in ledger {
        let receivable = rule == "sales.receivable";
        let balance = if receivable { balance } else { -balance };
        let open = open_sums
            .get(&(party, currency(&cur), receivable))
            .copied()
            .unwrap_or_default();
        if (balance - open).abs() >= Decimal::new(1, 2) {
            notes.push(format!(
                "{} ({cur}, {}): bakiye {}, açık kalemler {}; fark (eşlenmemiş tahsilat ya da ödeme) dosyada yok.",
                all_names.get(&party).cloned().unwrap_or_default(),
                if receivable { "alacak" } else { "borç" },
                format::decimal(balance, 2),
                format::decimal(open, 2)
            ));
        }
    }

    // Stok: bugün stoktaki partiler, EUR maliyetiyle.
    let stock: Vec<StockLine> =
        sqlx::query_as::<_, (Uuid, Option<Date>, Option<String>, i32, Decimal, bool)>(
            "SELECT l.product_id, l.expiry_date, l.lot_no, b.quantity, l.unit_cost_eur,
                l.cost_is_estimated
           FROM lots l JOIN lot_balances b ON b.lot_id = l.id
          WHERE b.quantity > 0
          ORDER BY l.product_id, l.expiry_date NULLS FIRST, l.received_on",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(
            |(product, expiry, lot_no, quantity, cost, estimated)| StockLine {
                row: 0,
                product: product_codes.get(&product).cloned().unwrap_or_default(),
                expiry,
                lot_no,
                quantity: u32::try_from(quantity).unwrap_or(0),
                unit_cost: Some(Price(cost.normalize())),
                cost_currency: Some(Currency::Eur),
                estimated: estimated.then_some(true),
                typical_price: None,
            },
        )
        .collect();

    // Portföydeki çekler.
    let cheques: Vec<Cheque> =
        sqlx::query_as::<_, (Uuid, String, String, Option<String>, Date, String, Decimal)>(
            "SELECT party_id, cheque_no, bank_name, drawer, due_date, currency, amount
           FROM cheques WHERE status = 'portfolio' ORDER BY due_date, bank_name, cheque_no",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .map(|(party, no, bank, drawer, due, cur, amount)| Cheque {
            row: 0,
            party: party_ref(party),
            cheque_no: no,
            bank,
            drawer,
            due_date: due,
            currency: currency(&cur),
            amount: Money(amount),
        })
        .collect();

    // Krediler: kullandırılmış ve kalan anaparası olan; ödenmemiş taksitleriyle.
    let loan_rows: Vec<(
        Uuid,
        String,
        String,
        Option<String>,
        String,
        String,
        Decimal,
        Option<Decimal>,
        Date,
        Decimal,
    )> = sqlx::query_as(
        "SELECT l.id, l.name, l.lender_name, l.reference, m.name, l.currency, l.principal,
                    l.interest_rate, l.disbursed_on,
                    d.principal - coalesce((SELECT sum(p.principal) FROM loan_payments p
                                             WHERE p.loan_id = l.id AND p.status = 'posted'), 0)
               FROM loans l
               JOIN loan_disbursements d ON d.loan_id = l.id AND d.status = 'posted'
               JOIN money_accounts m ON m.id = l.money_account_id
              ORDER BY l.name",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut loans = Vec::new();
    let mut installments = Vec::new();
    for (id, name, lender, reference, account, cur, principal, rate, disbursed, remaining) in
        loan_rows
    {
        if remaining <= Decimal::ZERO {
            continue;
        }
        let plan: Vec<(Date, Decimal, Decimal, Decimal)> = sqlx::query_as(
            "SELECT i.due_date, i.principal, i.interest, i.charges FROM loan_installments i
              WHERE i.loan_id = $1
                AND NOT EXISTS (SELECT 1 FROM loan_payments p
                                 WHERE p.installment_id = i.id AND p.status = 'posted')
              ORDER BY i.seq",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        let planned: Decimal = plan.iter().map(|(_, p, _, _)| *p).sum();
        if planned != remaining {
            notes.push(format!(
                "Kredi {name}: kalan anapara {}, ödenmemiş taksitlerin anaparası {}. Taksitleri dosyada düzeltin.",
                format::decimal(remaining, 2),
                format::decimal(planned, 2)
            ));
        }
        for (due, p, interest, charges) in plan {
            installments.push(LoanInstallment {
                row: 0,
                loan: name.clone(),
                due_date: due.max(day),
                principal: Money(p),
                interest: Money(interest),
                charges: (!charges.is_zero()).then_some(Money(charges)),
            });
        }
        loans.push(Loan {
            row: 0,
            name,
            lender,
            reference,
            account,
            currency: currency(&cur),
            principal: Money(principal.max(remaining)),
            remaining: Money(remaining),
            interest_rate: rate.map(Percent),
            disbursed_on: disbursed.min(today),
        });
    }

    // Demirbaşlar.
    let fixed_assets: Vec<FixedAsset> = sqlx::query_as::<
        _,
        (
            Uuid,
            String,
            Date,
            String,
            Decimal,
            Option<Uuid>,
            Option<String>,
            Option<String>,
        ),
    >(
        "SELECT id, name, acquired_on, currency, cost, supplier_id, document_no, notes
           FROM fixed_assets WHERE disposed_on IS NULL ORDER BY acquired_on, name",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(
        |(id, name, acquired, cur, cost, supplier, doc_no, note)| FixedAsset {
            row: 0,
            code: Some(code_of(&asset_links, id)),
            name,
            acquired_on: acquired,
            currency: currency(&cur),
            cost: Money(cost),
            supplier: supplier.map(&party_ref),
            doc_no,
            serial: None,
            location: None,
            note,
        },
    )
    .collect();

    // Öteki bilanço hesapları: kendi sayfası olmayan, cari istemeyen hesapların TL bakiyesi.
    let other: Vec<(String, String, bool, Decimal)> = sqlx::query_as(
        "SELECT a.code, a.name, a.requires_party, sum(l.debit_try - l.credit_try)
           FROM journal_lines l JOIN accounts a ON a.id = l.account_id
          WHERE a.kind IN ('asset', 'liability')
            AND a.id NOT IN (SELECT account_id FROM money_accounts)
            AND a.id NOT IN (SELECT account_id FROM posting_rules
                              WHERE rule_key IN ('cheques.received', 'stock.goods',
                                                 'sales.receivable', 'purchase.payable',
                                                 'loan.principal'))
          GROUP BY a.code, a.name, a.requires_party
         HAVING sum(l.debit_try - l.credit_try) <> 0
          ORDER BY a.code",
    )
    .fetch_all(&mut *tx)
    .await?;
    let mut other_balances = Vec::new();
    for (code, name, requires_party, balance) in other {
        if requires_party || super::validate::own_sheet_account(&code) {
            notes.push(format!(
                "{code} {name}: bakiye {} TL dosyada yok (cari isteyen hesap). Yeni kurulumda elle girin.",
                format::decimal(balance, 2)
            ));
            continue;
        }
        other_balances.push(OtherBalance {
            row: 0,
            account: code,
            account_name: Some(name),
            debit: (balance > Decimal::ZERO).then_some(Money(balance)),
            credit: (balance < Decimal::ZERO).then_some(Money(-balance)),
            currency: Some(Currency::Try),
            description: None,
        });
    }

    // Müşteri fiyatları.
    let customer_prices: Vec<CustomerPrice> = sqlx::query_as::<_, (Uuid, Uuid, String, Decimal)>(
        "SELECT customer_id, product_id, currency, unit_price FROM customer_prices
          ORDER BY customer_id, product_id",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(party, product, cur, price)| CustomerPrice {
        row: 0,
        party: party_ref(party),
        product: product_codes.get(&product).cloned().unwrap_or_default(),
        currency: currency(&cur),
        price: Price(price.normalize()),
    })
    .collect();

    // Arşiv: eski faturalar ve Dirhem'in satış faturaları.
    let mut past_invoices = Vec::new();
    let mut past_lines = Vec::new();
    let legacy: Vec<(
        Uuid,
        String,
        Option<i32>,
        Option<Uuid>,
        String,
        Date,
        String,
        Option<Decimal>,
        Option<Decimal>,
        Decimal,
        bool,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT id, legacy_no, form_no, customer_id, customer_name, invoice_date, currency,
                    net_amount, vat_amount, gross_amount, is_cancelled, cancel_reason
               FROM legacy_invoices WHERE invoice_date < $1 ORDER BY invoice_date, legacy_no",
    )
    .bind(day)
    .fetch_all(&mut *tx)
    .await?;
    for (id, no, form, customer, name, date, cur, net, vat, gross, cancelled, reason) in legacy {
        let vat = vat.unwrap_or_default();
        let net = net.unwrap_or(gross - vat);
        past_invoices.push(PastInvoice {
            row: 0,
            doc_no: no.clone(),
            form_no: form.and_then(|n| u32::try_from(n).ok()),
            party: customer.map(&party_ref).unwrap_or(name),
            date,
            currency: currency(&cur),
            net: Money(net),
            vat: Money(vat),
            gross: Some(Money(gross)),
            cancelled: cancelled.then_some(true),
            cancel_reason: reason,
        });
        let lines: Vec<(
            Option<Uuid>,
            String,
            i32,
            Option<Decimal>,
            Option<Decimal>,
            Option<Decimal>,
        )> = sqlx::query_as(
            "SELECT product_id, product_name, quantity, unit_price, vat_percent, unit_cost
                   FROM legacy_invoice_lines WHERE invoice_id = $1 ORDER BY id",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for (product, product_name, quantity, price, vat, cost) in lines {
            past_lines.push(PastInvoiceLine {
                row: 0,
                doc_no: no.clone(),
                product: product.and_then(|p| product_codes.get(&p).cloned()),
                product_name,
                quantity,
                unit_price: price.map(Price),
                vat: vat.map(Percent),
                unit_cost: cost.map(Price),
            });
        }
    }
    let sales: Vec<(
        Uuid,
        String,
        Option<i32>,
        Uuid,
        Date,
        String,
        Decimal,
        Decimal,
        Decimal,
        bool,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT id, invoice_no, form_no, customer_id, invoice_date, currency, net_amount,
                    vat_amount, gross_amount, status = 'cancelled', cancel_reason
               FROM sales_invoices
              WHERE status IN ('posted', 'cancelled') AND invoice_no IS NOT NULL
                AND invoice_date < $1
              ORDER BY invoice_date, invoice_no",
    )
    .bind(day)
    .fetch_all(&mut *tx)
    .await?;
    for (id, no, form, customer, date, cur, net, vat, gross, cancelled, reason) in sales {
        past_invoices.push(PastInvoice {
            row: 0,
            doc_no: no.clone(),
            form_no: form.and_then(|n| u32::try_from(n).ok()),
            party: party_ref(customer),
            date,
            currency: currency(&cur),
            net: Money(net),
            vat: Money(vat),
            gross: Some(Money(gross)),
            cancelled: cancelled.then_some(true),
            cancel_reason: reason,
        });
        let lines: Vec<(Uuid, String, i32, Decimal, Decimal)> = sqlx::query_as(
            "SELECT product_id, description, quantity, net_amount, vat_percent
               FROM sales_invoice_lines WHERE invoice_id = $1 ORDER BY line_no",
        )
        .bind(id)
        .fetch_all(&mut *tx)
        .await?;
        for (product, description, quantity, line_net, vat) in lines {
            past_lines.push(PastInvoiceLine {
                row: 0,
                doc_no: no.clone(),
                product: product_codes.get(&product).cloned(),
                product_name: description,
                quantity,
                unit_price: (quantity > 0)
                    .then(|| Price((line_net / Decimal::from(quantity)).round_dp(4))),
                vat: Some(Percent(vat)),
                unit_cost: None,
            });
        }
    }

    // Arşiv: alışlar (Dirhem'de kesinleşenler ve eski programdan gelenler).
    type PurchaseRow = (
        Option<Uuid>,
        String,
        Option<String>,
        Date,
        String,
        Decimal,
        Decimal,
        Option<String>,
    );
    let mut past_purchases: Vec<PastPurchase> = Vec::new();
    let purchases: Vec<PurchaseRow> = sqlx::query_as(
        "SELECT p.supplier_id, s.name, NULLIF(btrim(p.supplier_invoice_no), ''), p.invoice_date,
                p.currency, p.net_amount, p.vat_amount, p.notes
           FROM purchase_invoices p JOIN parties s ON s.id = p.supplier_id
          WHERE p.status = 'posted' AND p.invoice_date < $1
         UNION ALL
         SELECT party_id, party_name, doc_no, purchase_date, currency, net_amount, vat_amount,
                description
           FROM legacy_purchases
          ORDER BY 4, 2",
    )
    .bind(day)
    .fetch_all(&mut *tx)
    .await?;
    for (party, name, doc_no, date, cur, net, vat, description) in purchases {
        past_purchases.push(PastPurchase {
            row: 0,
            party: party.map(&party_ref).unwrap_or(name),
            doc_no,
            date,
            currency: currency(&cur),
            net: Money(net),
            vat: (!vat.is_zero()).then_some(Money(vat)),
            gross: None,
            description,
        });
    }

    // Arşiv: tahsilat ve ödemeler.
    let mut past_payments: Vec<PastPayment> = sqlx::query_as::<
        _,
        (
            Uuid,
            Date,
            String,
            String,
            Decimal,
            Option<String>,
            Option<String>,
        ),
    >(
        "SELECT party_id, payment_date, direction, currency, amount, payment_no, notes
           FROM payments WHERE status = 'posted' AND payment_date < $1
          ORDER BY payment_date, payment_no",
    )
    .bind(day)
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(
        |(party, date, direction, cur, amount, no, note)| PastPayment {
            row: 0,
            party: party_ref(party),
            date,
            direction: if direction == "in" {
                PaymentDirection::Collection
            } else {
                PaymentDirection::Payment
            },
            currency: currency(&cur),
            amount: Money(amount),
            doc_no: no,
            description: note,
        },
    )
    .collect();
    let legacy_payments: Vec<(
        Option<Uuid>,
        String,
        Date,
        String,
        String,
        Decimal,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT party_id, party_name, payment_date, direction, currency, amount, doc_no,
                    description
               FROM legacy_payments ORDER BY payment_date",
    )
    .fetch_all(&mut *tx)
    .await?;
    for (party, name, date, direction, cur, amount, no, description) in legacy_payments {
        past_payments.push(PastPayment {
            row: 0,
            party: party.map(&party_ref).unwrap_or(name),
            date,
            direction: if direction == "in" {
                PaymentDirection::Collection
            } else {
                PaymentDirection::Payment
            },
            currency: currency(&cur),
            amount: Money(amount),
            doc_no: no,
            description,
        });
    }
    past_payments.sort_by_key(|payment| payment.date);

    // Kurlar: firmanın kur türüyle.
    let rates: Vec<RateRow> = sqlx::query_as::<_, (Date, String, Decimal)>(
        "SELECT r.rate_date, r.currency, r.rate FROM exchange_rates r
          WHERE r.rate_kind = coalesce((SELECT rate_kind FROM company_settings), 'buying')
          ORDER BY r.rate_date, r.currency",
    )
    .fetch_all(&mut *tx)
    .await?
    .into_iter()
    .map(|(date, cur, rate)| RateRow {
        row: 0,
        date,
        currency: currency(&cur),
        rate: Rate(rate.normalize()),
    })
    .collect();

    // Kontrol: dosyanın kendi toplamları (yeni kurulumda karşılaştırılır).
    let mut controls = Vec::new();
    let mut sum = |item: ControlItem, values: Vec<(Currency, Decimal)>| {
        let mut totals: BTreeMap<Currency, Decimal> = BTreeMap::new();
        for (cur, value) in values {
            *totals.entry(cur).or_default() += value;
        }
        for (cur, total) in totals {
            controls.push(Control {
                row: 0,
                item,
                currency: cur,
                amount: Money(total),
            });
        }
    };
    sum(
        ControlItem::Receivables,
        open_items
            .iter()
            .filter(|i| i.direction == Direction::Receivable)
            .map(|i| (i.currency, i.amount.0))
            .collect(),
    );
    sum(
        ControlItem::Payables,
        open_items
            .iter()
            .filter(|i| i.direction == Direction::Payable)
            .map(|i| (i.currency, i.amount.0))
            .collect(),
    );
    sum(
        ControlItem::Money,
        money_accounts
            .iter()
            .filter_map(|a| Some((a.currency, a.opening_balance?.0)))
            .collect(),
    );
    sum(
        ControlItem::Stock,
        stock
            .iter()
            .map(|line| {
                let cost = line.unit_cost.map_or(Decimal::ZERO, |c| c.0);
                (Currency::Eur, round2(Decimal::from(line.quantity) * cost))
            })
            .collect(),
    );
    sum(
        ControlItem::Cheques,
        cheques.iter().map(|c| (c.currency, c.amount.0)).collect(),
    );
    sum(
        ControlItem::Loans,
        loans.iter().map(|l| (l.currency, l.remaining.0)).collect(),
    );

    let (last_invoice_no, last_form_no): (Option<i32>, Option<i32>) = sqlx::query_as(
        "SELECT (SELECT last_number FROM document_series
                  WHERE doc_type = 'sales_invoice' AND year = $1),
                (SELECT max(n) FROM (SELECT max(form_no) AS n FROM legacy_invoices
                                     UNION ALL SELECT max(form_no) FROM sales_invoices) t)",
    )
    .bind(day.year())
    .fetch_one(&mut *tx)
    .await?;
    let company: Option<String> = sqlx::query_scalar("SELECT legal_name FROM company_settings")
        .fetch_optional(&mut *tx)
        .await?;
    let mut note = format!(
        "Dirhem'in {} tarihli dışa aktarımı. Bu dosya yalnız boş bir kuruluma yüklenir.",
        format::date(today)
    );
    if !notes.is_empty() {
        note.push_str(" Dosyada olmayanlar: ");
        note.push_str(&notes.join(" "));
    }
    Ok(Transfer {
        info: Info {
            transition_day: Some(day),
            source: Some(SOURCE.to_owned()),
            company: company.filter(|name| !name.trim().is_empty()),
            last_invoice_no: last_invoice_no.and_then(|n| u32::try_from(n).ok()),
            last_form_no: last_form_no.and_then(|n| u32::try_from(n).ok()),
            stock_cost_eur: None,
            post_past_sales: None,
            cost_ratio: None,
            prepared_by: Some(prepared_by.to_owned()),
            note: Some(note),
        },
        products: numbered(products),
        parties: numbered(parties),
        employees: numbered(employees),
        money_accounts: numbered(money_accounts),
        open_items: numbered(open_items),
        stock: numbered(stock),
        cheques: numbered(cheques),
        loans: numbered(loans),
        installments: numbered(installments),
        fixed_assets: numbered(fixed_assets),
        other_balances: numbered(other_balances),
        customer_prices: numbered(customer_prices),
        past_invoices: numbered(past_invoices),
        past_lines: numbered(past_lines),
        past_purchases: numbered(past_purchases),
        past_expenses: Vec::new(),
        past_payments: numbered(past_payments),
        controls: numbered(controls),
        rates: numbered(rates),
    })
}
