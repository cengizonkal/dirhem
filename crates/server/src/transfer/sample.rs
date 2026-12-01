//! Örnek aktarım dosyası: sahte bir firmanın verisi. "Örnek dosyayı indir" bunu verir; testler
//! de aynı veriyi kullanır. Gerçek firma verisi buraya yazılmaz.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use rust_decimal::dec;
use time::{Date, Month};

use super::cells::{Money, Percent, Period, Price, Rate};
use super::model::{
    Cheque, Control, ControlItem, CustomerPrice, Direction, Employee, ExpenseKind, FixedAsset,
    Info, Loan, LoanInstallment, MoneyAccount, MoneyKind, OpenItem, OtherBalance, Party,
    PastExpense, PastInvoice, PastInvoiceLine, PastPayment, PastPurchase, PaymentDirection,
    Product, ProductKind, RateRow, StockLine, SupplierOrigin, Transfer, numbered,
};

fn day(year: i32, month: u8, day: u8) -> Date {
    Month::try_from(month)
        .ok()
        .and_then(|month| Date::from_calendar_date(year, month, day).ok())
        .unwrap_or(Date::MIN)
}

fn text(value: &str) -> Option<String> {
    Some(value.to_owned())
}

fn money(value: Decimal) -> Money {
    Money(value)
}

fn product(code: &str, name: &str, vat: Decimal, currency: Currency, price: Decimal) -> Product {
    Product {
        row: 0,
        code: code.to_owned(),
        name: name.to_owned(),
        brand: None,
        kind: None,
        category: None,
        vat: Percent(vat),
        currency,
        list_price: Some(Price(price)),
        expiry_tracked: Some(false),
        units_per_box: None,
        reorder_level: None,
        active: None,
    }
}

fn party(code: &str, name: &str, customer: bool) -> Party {
    Party {
        row: 0,
        code: text(code),
        name: name.to_owned(),
        customer: Some(customer),
        supplier: Some(!customer),
        tax_office: None,
        tax_no: None,
        address: None,
        phone: None,
        email: None,
        currency: None,
        term_days: None,
        discount: None,
        origin: None,
        iban: None,
        swift: None,
        note: None,
    }
}

fn stock(product: &str, quantity: u32, cost: Option<Decimal>) -> StockLine {
    StockLine {
        row: 0,
        product: product.to_owned(),
        expiry: None,
        lot_no: None,
        quantity,
        unit_cost: cost.map(Price),
        cost_currency: None,
        estimated: None,
        typical_price: None,
    }
}

fn invoice(
    doc_no: &str,
    form_no: u32,
    party: &str,
    date: Date,
    currency: Currency,
    net: Decimal,
    vat: Decimal,
) -> PastInvoice {
    PastInvoice {
        row: 0,
        doc_no: doc_no.to_owned(),
        form_no: Some(form_no),
        party: party.to_owned(),
        date,
        currency,
        net: money(net),
        vat: money(vat),
        gross: Some(money(net + vat)),
        cancelled: None,
        cancel_reason: None,
    }
}

fn line(
    doc_no: &str,
    product: &str,
    name: &str,
    quantity: i32,
    price: Decimal,
    cost: Option<Decimal>,
) -> PastInvoiceLine {
    PastInvoiceLine {
        row: 0,
        doc_no: doc_no.to_owned(),
        product: text(product),
        product_name: name.to_owned(),
        quantity,
        unit_price: Some(Price(price)),
        vat: Some(Percent(dec!(16))),
        unit_cost: cost.map(Price),
    }
}

fn open_item(
    party: &str,
    direction: Direction,
    doc_no: &str,
    dates: (Date, Date),
    currency: Currency,
    amount: Decimal,
    doc_amount: Decimal,
) -> OpenItem {
    OpenItem {
        row: 0,
        party: party.to_owned(),
        direction,
        doc_no: text(doc_no),
        doc_date: dates.0,
        due_date: dates.1,
        currency,
        amount: money(amount),
        doc_amount: Some(money(doc_amount)),
    }
}

fn expense(
    record_no: &str,
    date: Date,
    kind: ExpenseKind,
    who: (Option<&str>, Option<&str>),
    amount: Decimal,
    vat: Option<Decimal>,
) -> PastExpense {
    let (category, employee) = who;
    PastExpense {
        row: 0,
        record_no: text(record_no),
        date,
        kind,
        category: category.map(str::to_owned),
        employee: employee.map(str::to_owned),
        period: employee.map(|_| Period(day(2026, 10, 1))),
        description: None,
        currency: Currency::Try,
        amount: money(amount),
        vat: vat.map(money),
    }
}

fn control(item: ControlItem, currency: Currency, amount: Decimal) -> Control {
    Control {
        row: 0,
        item,
        currency,
        amount: money(amount),
    }
}

/// Örnek firmanın dosyası. Dirhem'in boş bir kurulumunda hatasız denetlenir.
pub fn sample() -> Transfer {
    let (eur, tl, usd) = (Currency::Eur, Currency::Try, Currency::Usd);
    let mut products = vec![
        product("KH-100", "Kağıt havlu", dec!(16), eur, dec!(2.5)),
        product("DZ-500", "El dezenfektanı 500 ml", dec!(16), eur, dec!(5.4)),
        product("A4-80", "A4 fotokopi kâğıdı 80 g", dec!(16), eur, dec!(3.9)),
        product("TN-12", "Toner", dec!(16), eur, dec!(45)),
        product("HZ-KUR", "Kurulum hizmeti", dec!(16), tl, dec!(1500)),
    ];
    products[0].brand = text("Örnek");
    products[0].category = text("Temizlik");
    products[0].units_per_box = Some(12);
    products[0].reorder_level = Some(24);
    products[1].expiry_tracked = Some(true);
    products[1].units_per_box = Some(20);
    products[4].kind = Some(ProductKind::Service);
    products[4].active = Some(true);

    let mut parties = vec![
        party("C001", "Deniz Otel Ltd.", true),
        party("C002", "Mavi Klinik Ltd.", true),
        party("T001", "Örnek Kağıt A.Ş.", false),
        party("T002", "Euro Supplies GmbH", false),
    ];
    parties[0].tax_office = text("Girne");
    parties[0].tax_no = text("MŞ 000001");
    parties[0].phone = text("0392 000 00 01");
    parties[0].email = text("muhasebe@deniz-otel.example");
    parties[0].currency = Some(eur);
    parties[0].term_days = Some(30);
    parties[1].currency = Some(tl);
    parties[1].term_days = Some(60);
    parties[1].discount = Some(Percent(dec!(5)));
    parties[2].origin = Some(SupplierOrigin::Turkey);
    parties[2].iban = text("TR33 0006 1005 1978 6457 8413 26");
    parties[3].origin = Some(SupplierOrigin::Abroad);
    parties[3].swift = text("EXAMDEFF");
    parties[3].currency = Some(eur);

    let employees = vec![
        Employee {
            row: 0,
            code: text("P01"),
            name: "Ayşe Yılmaz".to_owned(),
            national_id: None,
            title: text("Satış"),
            hired_on: Some(day(2025, 3, 1)),
            net_salary: money(dec!(35000)),
            salary_currency: Some(tl),
        },
        Employee {
            row: 0,
            code: text("P02"),
            name: "Mehmet Kaya".to_owned(),
            national_id: None,
            title: text("Depo"),
            hired_on: None,
            net_salary: money(dec!(30000)),
            salary_currency: None,
        },
    ];

    let account = |name: &str, kind, currency, balance| MoneyAccount {
        row: 0,
        name: name.to_owned(),
        kind,
        currency,
        iban: None,
        opening_balance: Some(money(balance)),
    };
    let money_accounts = vec![
        account("Kasa TL", MoneyKind::Cash, tl, dec!(12500)),
        account("Kasa EUR", MoneyKind::Cash, eur, dec!(850)),
        account("Örnek Bank EUR", MoneyKind::Bank, eur, dec!(23400)),
        account("Örnek Bank TL", MoneyKind::Bank, tl, dec!(-1250)),
    ];

    let open_items = vec![
        open_item(
            "C001",
            Direction::Receivable,
            "INV-2026-0098",
            (day(2026, 10, 15), day(2026, 11, 14)),
            eur,
            dec!(1032.40),
            dec!(1032.40),
        ),
        open_item(
            "Deniz Otel Ltd.",
            Direction::Receivable,
            "INV-2026-0110",
            (day(2026, 11, 20), day(2026, 12, 20)),
            eur,
            dec!(639.60),
            dec!(939.60),
        ),
        open_item(
            "C002",
            Direction::Receivable,
            "INV-2026-0105",
            (day(2026, 11, 5), day(2027, 1, 4)),
            tl,
            dec!(17400),
            dec!(17400),
        ),
        open_item(
            "T001",
            Direction::Payable,
            "A-5512",
            (day(2026, 11, 10), day(2026, 12, 10)),
            eur,
            dec!(2300),
            dec!(2300),
        ),
    ];

    let mut stock_lines = vec![
        stock("KH-100", 240, Some(dec!(1.4))),
        stock("DZ-500", 60, Some(dec!(2.1))),
        stock("DZ-500", 40, Some(dec!(2.25))),
        stock("A4-80", 150, None),
        stock("TN-12", 8, Some(dec!(28))),
    ];
    stock_lines[1].expiry = Some(day(2027, 6, 30));
    stock_lines[1].lot_no = text("L2405");
    stock_lines[2].expiry = Some(day(2027, 11, 30));
    stock_lines[3].typical_price = Some(Price(dec!(3.9)));
    stock_lines[4].cost_currency = Some(usd);
    stock_lines[4].estimated = Some(true);

    let cheques = vec![Cheque {
        row: 0,
        party: "C002".to_owned(),
        cheque_no: "1234567".to_owned(),
        bank: "Örnek Bank".to_owned(),
        drawer: None,
        due_date: day(2027, 1, 15),
        currency: tl,
        amount: money(dec!(10000)),
    }];

    let loan_name = "Örnek Bank işletme kredisi";
    let loans = vec![Loan {
        row: 0,
        name: loan_name.to_owned(),
        lender: "Örnek Bank".to_owned(),
        reference: text("KR-778"),
        account: "Örnek Bank EUR".to_owned(),
        currency: eur,
        principal: money(dec!(20000)),
        remaining: money(dec!(12000)),
        interest_rate: Some(Percent(dec!(6.5))),
        disbursed_on: day(2025, 12, 15),
    }];
    let installment = |due, interest| LoanInstallment {
        row: 0,
        loan: loan_name.to_owned(),
        due_date: due,
        principal: money(dec!(4000)),
        interest: money(interest),
        charges: None,
    };
    let installments = vec![
        installment(day(2026, 12, 15), dec!(65)),
        installment(day(2027, 1, 15), dec!(43.33)),
        installment(day(2027, 2, 15), dec!(21.67)),
    ];

    let fixed_assets = vec![
        FixedAsset {
            row: 0,
            code: text("DB-01"),
            name: "Dizüstü bilgisayar".to_owned(),
            acquired_on: day(2025, 6, 10),
            currency: eur,
            cost: money(dec!(900)),
            supplier: text("T002"),
            doc_no: text("F-221"),
            serial: text("SN-0001"),
            location: text("Ofis"),
            note: None,
        },
        FixedAsset {
            row: 0,
            code: text("DB-02"),
            name: "Ofis masası".to_owned(),
            acquired_on: day(2025, 2, 1),
            currency: tl,
            cost: money(dec!(12000)),
            supplier: None,
            doc_no: None,
            serial: None,
            location: None,
            note: None,
        },
    ];

    let other_balances = vec![
        OtherBalance {
            row: 0,
            account: "191".to_owned(),
            account_name: text("İndirilecek KDV"),
            debit: Some(money(dec!(3250))),
            credit: None,
            currency: None,
            description: None,
        },
        OtherBalance {
            row: 0,
            account: "360".to_owned(),
            account_name: text("Ödenecek Vergi ve Fonlar"),
            debit: None,
            credit: Some(money(dec!(4100))),
            currency: Some(tl),
            description: text("Kasım stopajı"),
        },
    ];

    let customer_prices = vec![
        CustomerPrice {
            row: 0,
            party: "C001".to_owned(),
            product: "KH-100".to_owned(),
            currency: eur,
            price: Price(dec!(2.3)),
        },
        CustomerPrice {
            row: 0,
            party: "C002".to_owned(),
            product: "HZ-KUR".to_owned(),
            currency: tl,
            price: Price(dec!(1400)),
        },
    ];

    let mut past_invoices = vec![
        invoice(
            "INV-2026-0090",
            325,
            "C001",
            day(2026, 9, 2),
            eur,
            dec!(90),
            dec!(14.40),
        ),
        invoice(
            "INV-2026-0098",
            331,
            "C001",
            day(2026, 10, 15),
            eur,
            dec!(890),
            dec!(142.40),
        ),
        invoice(
            "INV-2026-0105",
            335,
            "C002",
            day(2026, 11, 5),
            tl,
            dec!(15000),
            dec!(2400),
        ),
        invoice(
            "INV-2026-0110",
            338,
            "C001",
            day(2026, 11, 20),
            eur,
            dec!(810),
            dec!(129.60),
        ),
    ];
    past_invoices[0].cancelled = Some(true);
    past_invoices[0].cancel_reason = text("Yanlış fiyat");
    let past_lines = vec![
        line(
            "INV-2026-0090",
            "TN-12",
            "Toner",
            2,
            dec!(45),
            Some(dec!(26)),
        ),
        line(
            "INV-2026-0098",
            "KH-100",
            "Kağıt havlu",
            200,
            dec!(2.5),
            Some(dec!(1.4)),
        ),
        line(
            "INV-2026-0098",
            "A4-80",
            "A4 fotokopi kâğıdı 80 g",
            100,
            dec!(3.9),
            Some(dec!(2.2)),
        ),
        line(
            "INV-2026-0105",
            "HZ-KUR",
            "Kurulum hizmeti",
            10,
            dec!(1500),
            None,
        ),
        line(
            "INV-2026-0110",
            "DZ-500",
            "El dezenfektanı 500 ml",
            150,
            dec!(5.4),
            Some(dec!(2.1)),
        ),
    ];

    let past_expenses = vec![
        expense(
            "R-1",
            day(2026, 10, 31),
            ExpenseKind::Expense,
            (Some("Kira"), None),
            dec!(25000),
            None,
        ),
        expense(
            "R-2",
            day(2026, 10, 31),
            ExpenseKind::Expense,
            (Some("Elektrik"), None),
            dec!(3200),
            Some(dec!(512)),
        ),
        expense(
            "R-3",
            day(2026, 10, 31),
            ExpenseKind::Salary,
            (None, Some("P01")),
            dec!(35000),
            None,
        ),
        expense(
            "R-4",
            day(2026, 11, 5),
            ExpenseKind::SocialSecurity,
            (None, Some("Ayşe Yılmaz")),
            dec!(9800),
            None,
        ),
    ];

    let past_purchases = vec![
        PastPurchase {
            row: 0,
            party: "T001".to_owned(),
            doc_no: text("A-4411"),
            date: day(2026, 10, 2),
            currency: tl,
            net: money(dec!(12000)),
            vat: Some(money(dec!(1920))),
            gross: Some(money(dec!(13920))),
            description: text("Kağıt ve kırtasiye"),
        },
        PastPurchase {
            row: 0,
            party: "T002".to_owned(),
            doc_no: text("ES-2026-118"),
            date: day(2026, 11, 14),
            currency: eur,
            net: money(dec!(2400)),
            vat: None,
            gross: None,
            description: None,
        },
    ];

    let past_payments = vec![
        PastPayment {
            row: 0,
            party: "C001".to_owned(),
            date: day(2026, 11, 25),
            direction: PaymentDirection::Collection,
            currency: eur,
            amount: money(dec!(300)),
            doc_no: text("TH-77"),
            description: text("INV-2026-0110 için kısmi"),
        },
        PastPayment {
            row: 0,
            party: "T001".to_owned(),
            date: day(2026, 10, 20),
            direction: PaymentDirection::Payment,
            currency: eur,
            amount: money(dec!(1500)),
            doc_no: None,
            description: None,
        },
    ];

    let controls = vec![
        control(ControlItem::Receivables, eur, dec!(1672)),
        control(ControlItem::Receivables, tl, dec!(17400)),
        control(ControlItem::Payables, eur, dec!(2300)),
        control(ControlItem::Money, tl, dec!(11250)),
        control(ControlItem::Money, eur, dec!(24250)),
        control(ControlItem::Cheques, tl, dec!(10000)),
        control(ControlItem::Loans, eur, dec!(12000)),
    ];

    let rate = |date, currency, value| RateRow {
        row: 0,
        date,
        currency,
        rate: Rate(value),
    };
    let rates = vec![
        rate(day(2025, 2, 1), eur, dec!(36.5)),
        rate(day(2025, 6, 10), eur, dec!(39.1)),
        rate(day(2026, 9, 1), eur, dec!(47.05)),
        rate(day(2026, 10, 15), eur, dec!(48.2)),
        rate(day(2026, 11, 1), eur, dec!(48.9)),
        rate(day(2026, 11, 20), eur, dec!(49.3)),
        rate(day(2026, 12, 1), eur, dec!(49.6)),
        rate(day(2026, 12, 1), usd, dec!(42.4)),
    ];

    Transfer {
        info: Info {
            transition_day: Some(day(2026, 12, 1)),
            source: text("Örnek program"),
            company: None,
            last_invoice_no: Some(120),
            last_form_no: Some(340),
            stock_cost_eur: Some(Price(dec!(330))),
            post_past_sales: Some(true),
            cost_ratio: Some(Percent(dec!(60))),
            prepared_by: text("Muhasebe"),
            note: None,
        },
        products: numbered(products),
        parties: numbered(parties),
        employees: numbered(employees),
        money_accounts: numbered(money_accounts),
        open_items: numbered(open_items),
        stock: numbered(stock_lines),
        cheques: numbered(cheques),
        loans: numbered(loans),
        installments: numbered(installments),
        fixed_assets: numbered(fixed_assets),
        other_balances: numbered(other_balances),
        customer_prices: numbered(customer_prices),
        past_invoices: numbered(past_invoices),
        past_lines: numbered(past_lines),
        past_purchases: numbered(past_purchases),
        past_expenses: numbered(past_expenses),
        past_payments: numbered(past_payments),
        controls: numbered(controls),
        rates: numbered(rates),
    }
}

#[cfg(test)]
mod tests {
    use super::super::problems::Problems;
    use super::super::validate::{Known, KnownAccount, validate};
    use super::*;

    #[test]
    fn the_sample_passes_the_check_on_an_empty_install() {
        let known = Known {
            tax_rates: vec![dec!(0), dec!(5), dec!(16)],
            accounts: [
                (
                    "191".to_owned(),
                    KnownAccount {
                        postable: true,
                        requires_party: false,
                    },
                ),
                (
                    "360".to_owned(),
                    KnownAccount {
                        postable: true,
                        requires_party: false,
                    },
                ),
            ]
            .into(),
            ..Known::default()
        };
        let mut problems = Problems::default();
        validate(&sample(), &known, &mut problems);
        assert!(problems.list().is_empty(), "{:?}", problems.list());
    }
}
