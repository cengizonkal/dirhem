//! Dosyanın denetimi: zorunlu alanlar, tekrarlar, sayfalar arası bağlar ve Dirhem'deki
//! kayıtlarla uyum. Hiçbir şey yazmaz; [`Known`] Dirhem'den okunan durumdur.

use std::collections::{HashMap, HashSet};

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use time::Date;

use super::model::{
    Cheque, Control, CustomerPrice, Direction, Employee, ExpenseKind, FixedAsset, Info, Loan,
    LoanInstallment, MoneyAccount, OpenItem, OtherBalance, Party, PastExpense, PastInvoice,
    PastInvoiceLine, PastPayment, PastPurchase, Product, ProductKind, RateRow, SheetRow, StockLine,
    Transfer,
};
use super::problems::{At, Problems};
use crate::old_program::fold;

/// Dirhem'deki ürün.
#[derive(Debug, Clone, Default)]
pub struct KnownProduct {
    pub expiry_tracked: bool,
    pub service: bool,
    /// Liste fiyatı, yalnız EUR ise (açılış stoğunda tipik satış fiyatı yerine geçer).
    pub eur_list_price: Option<Decimal>,
}

/// Dirhem'deki cari.
#[derive(Debug, Clone, Default)]
pub struct KnownParty {
    pub customer: bool,
    pub supplier: bool,
    pub employee: bool,
}

/// Dirhem'deki hesap planı satırı.
#[derive(Debug, Clone, Copy, Default)]
pub struct KnownAccount {
    pub postable: bool,
    pub requires_party: bool,
}

/// Denetim için Dirhem'den okunanlar.
#[derive(Debug, Clone, Default)]
pub struct Known {
    /// Firma ayarlarındaki unvan.
    pub company: Option<String>,
    /// Dönem kilidi: bu gün ve öncesine kayıt yazılamaz.
    pub period_lock: Option<Date>,
    /// Defterde kayıt var mı (Dirhem kullanılıyor mu).
    pub has_records: bool,
    /// Stok koduyla.
    pub products: HashMap<String, KnownProduct>,
    /// `fold` edilmiş adla. Aynı adlı iki cari varsa ikisi de bir arada (ad belirsizdir).
    pub parties: HashMap<String, Vec<KnownParty>>,
    /// Kasa ve banka hesapları, `fold` edilmiş adla.
    pub money_accounts: HashMap<String, Currency>,
    pub tax_rates: Vec<Decimal>,
    /// Hesap koduyla.
    pub accounts: HashMap<String, KnownAccount>,
}

/// Açılışı kendi sayfasından yazılan hesaplar: Diğer bakiyelerde yazılamaz.
const OWN_SHEET_ACCOUNTS: [(&str, &str); 8] = [
    ("100", "Kasa ve banka"),
    ("101", "Çekler"),
    ("102", "Kasa ve banka"),
    ("120", "Açık kalemler"),
    ("153", "Stok"),
    ("300", "Krediler"),
    ("320", "Açık kalemler"),
    ("400", "Krediler"),
];

/// Hesabın açılışı kendi sayfasından mı yazılır (kasa, banka, çek, cari, stok, kredi).
pub fn own_sheet_account(code: &str) -> bool {
    own_sheet(code).is_some()
}

fn own_sheet(code: &str) -> Option<&'static str> {
    OWN_SHEET_ACCOUNTS
        .iter()
        .find(|(root, _)| code == *root || code.starts_with(&format!("{root}.")))
        .map(|(_, sheet)| *sheet)
}

/// Bir carinin bilinen rolleri (dosyadan ya da Dirhem'den).
#[derive(Debug, Clone, Copy, Default)]
struct Roles {
    customer: bool,
    supplier: bool,
}

/// Dosyanın sayfalarının dizinleri: öteki sayfaların bağlarını çözmek için.
struct Index<'a> {
    known: &'a Known,
    products: HashMap<String, &'a Product>,
    party_codes: HashMap<String, Roles>,
    /// Dosyadaki cari kodu → unvanı (`fold`): aynı cariyi kodla ve unvanla eşlemek için.
    code_names: HashMap<String, String>,
    party_names: HashMap<String, Roles>,
    employees: HashSet<String>,
    money_accounts: HashMap<String, Currency>,
    loans: HashMap<String, &'a Loan>,
    invoices: HashMap<&'a str, &'a PastInvoice>,
}

impl<'a> Index<'a> {
    fn new(transfer: &'a Transfer, known: &'a Known) -> Self {
        let roles = |party: &Party| Roles {
            customer: party.customer.unwrap_or(false),
            supplier: party.supplier.unwrap_or(false),
        };
        Self {
            known,
            products: transfer
                .products
                .iter()
                .map(|product| (product.code.clone(), product))
                .collect(),
            party_codes: transfer
                .parties
                .iter()
                .filter_map(|party| Some((fold(party.code.as_ref()?), roles(party))))
                .collect(),
            party_names: transfer
                .parties
                .iter()
                .map(|party| (fold(&party.name), roles(party)))
                .collect(),
            code_names: transfer
                .parties
                .iter()
                .filter_map(|party| Some((fold(party.code.as_ref()?), fold(&party.name))))
                .collect(),
            employees: transfer
                .employees
                .iter()
                .flat_map(|employee| {
                    [
                        Some(fold(&employee.name)),
                        employee.code.as_deref().map(fold),
                    ]
                })
                .flatten()
                .collect(),
            money_accounts: transfer
                .money_accounts
                .iter()
                .map(|account| (fold(&account.name), account.currency))
                .collect(),
            loans: transfer
                .loans
                .iter()
                .map(|loan| (fold(&loan.name), loan))
                .collect(),
            invoices: transfer
                .past_invoices
                .iter()
                .map(|invoice| (invoice.doc_no.as_str(), invoice))
                .collect(),
        }
    }

    /// Cari kodu ya da unvanı: önce dosyanın kodları, sonra dosyanın ve Dirhem'in unvanları.
    fn party(&self, text: &str) -> Option<Roles> {
        let key = fold(text);
        if let Some(roles) = self.party_codes.get(&key).or(self.party_names.get(&key)) {
            return Some(*roles);
        }
        self.known.parties.get(&key).map(|found| Roles {
            customer: found.iter().any(|party| party.customer),
            supplier: found.iter().any(|party| party.supplier),
        })
    }

    /// Carinin dosyadaki kimliği: kod yazıldıysa o carinin unvanı (`fold`).
    fn party_key(&self, text: &str) -> String {
        let key = fold(text);
        self.code_names.get(&key).cloned().unwrap_or(key)
    }

    fn employee(&self, text: &str) -> bool {
        let key = fold(text);
        self.employees.contains(&key)
            || self
                .known
                .parties
                .get(&key)
                .is_some_and(|found| found.iter().any(|party| party.employee))
    }

    /// Ürünün SKT takibi ve EUR liste fiyatı (dosyadan ya da Dirhem'den). Ürün yoksa `None`.
    fn product(&self, code: &str) -> Option<(bool, Option<Decimal>)> {
        if let Some(product) = self.products.get(code) {
            let service = product.kind == Some(ProductKind::Service);
            return Some((
                product.expiry_tracked.unwrap_or(!service),
                product
                    .list_price
                    .filter(|_| product.currency == Currency::Eur)
                    .map(|price| price.0),
            ));
        }
        self.known
            .products
            .get(code)
            .map(|product| (product.expiry_tracked, product.eur_list_price))
    }

    fn money_account(&self, name: &str) -> Option<Currency> {
        let key = fold(name);
        self.money_accounts
            .get(&key)
            .or_else(|| self.known.money_accounts.get(&key))
            .copied()
    }
}

/// Dosyayı denetler; sorunları `problems`e ekler.
pub fn validate(transfer: &Transfer, known: &Known, problems: &mut Problems) {
    let index = Index::new(transfer, known);
    let day = transfer.info.transition_day;
    info(transfer, known, problems);
    products(&transfer.products, known, problems);
    parties(&transfer.parties, problems);
    employees(&transfer.employees, problems);
    money_accounts(&transfer.money_accounts, known, problems);
    open_items(&transfer.open_items, &index, day, problems);
    stock(&transfer.stock, &transfer.info, &index, problems);
    cheques(&transfer.cheques, &index, day, problems);
    loans(
        &transfer.loans,
        &transfer.installments,
        &index,
        day,
        problems,
    );
    installments(&transfer.installments, &index, day, problems);
    fixed_assets(&transfer.fixed_assets, &index, problems);
    other_balances(&transfer.other_balances, known, problems);
    customer_prices(&transfer.customer_prices, &index, problems);
    past_invoices(&transfer.past_invoices, &index, day, problems);
    past_lines(&transfer.past_lines, &index, problems);
    past_purchases(&transfer.past_purchases, &index, day, problems);
    past_expenses(&transfer.past_expenses, &index, day, problems);
    past_payments(&transfer.past_payments, &index, day, problems);
    history_balances(transfer, &index, problems);
    controls(&transfer.controls, problems);
    rates(&transfer.rates, problems);
}

/// Aynı anahtar ikinci kez geçiyorsa hata: "Bu kod 5. satırda da var."
fn unique<'r, T: SheetRow + 'r>(
    rows: impl IntoIterator<Item = &'r T>,
    column: &'static str,
    key: impl Fn(&T) -> Option<String>,
    what: &str,
    problems: &mut Problems,
) {
    let mut seen: HashMap<String, u32> = HashMap::new();
    for row in rows {
        let Some(value) = key(row) else { continue };
        if let Some(first) = seen.get(&value) {
            problems.error(
                At::cell(T::TITLE, row.row(), column),
                format!("Bu {what} {first}. satırda da var. Her {what} bir kez yazılır."),
            );
        } else {
            seen.insert(value, row.row());
        }
    }
}

fn positive(amount: Decimal, at: At<'_>, problems: &mut Problems) {
    if amount <= Decimal::ZERO {
        problems.error(at, "Sıfırdan büyük bir tutar yazın.");
    }
}

/// Satır geçiş gününden önce olmalı (geçmiş belgeler).
fn before_day(date: Date, day: Option<Date>, at: At<'_>, problems: &mut Problems) {
    if let Some(day) = day
        && date >= day
    {
        problems.error(
            at,
            format!(
                "Tarih geçiş gününden ({}) önce olmalı. Geçiş günü ve sonrası Dirhem'e yazılır.",
                dirhem_domain::format::date(day)
            ),
        );
    }
}

fn info(transfer: &Transfer, known: &Known, problems: &mut Problems) {
    let has_data = transfer.counts().iter().any(|count| *count > 0);
    if transfer.info.transition_day.is_none() && has_data {
        problems.error(
            At::sheet(Info::TITLE),
            "Geçiş günü yok. Bilgi sayfasında \"Geçiş günü\" satırına açılış gününü yazın.",
        );
    }
    if transfer.info.source.as_deref() == Some(super::export::SOURCE) && known.has_records {
        problems.error(
            At::sheet(Info::TITLE),
            "Bu dosya Dirhem'in dışa aktarımıdır ve yalnız boş bir kuruluma yüklenir. Bu kurulumda \
             kayıt var: bakiyeler iki kez yazılırdı.",
        );
    }
    if let (Some(day), Some(lock)) = (transfer.info.transition_day, known.period_lock)
        && day <= lock
    {
        problems.error(
            At::sheet(Info::TITLE),
            format!(
                "Dönem {} gününe kadar kilitli. Geçiş günü kilitten sonra olmalı.",
                dirhem_domain::format::date(lock)
            ),
        );
    }
    if let (Some(company), Some(settings)) = (&transfer.info.company, &known.company)
        && fold(company) != fold(settings)
    {
        problems.warning(
            At::sheet(Info::TITLE).with_value(company),
            format!(
                "Firma unvanı firma ayarlarındakinden ({settings}) farklı. Dosyanın bu firmaya ait \
                 olduğunu kontrol edin."
            ),
        );
    }
}

fn products(rows: &[Product], known: &Known, problems: &mut Problems) {
    unique(rows, "Kod", |row| Some(row.code.clone()), "kod", problems);
    for product in rows {
        let at = |column| At::cell(Product::TITLE, product.row, column);
        if !known.tax_rates.is_empty() && !known.tax_rates.contains(&product.vat.0) {
            let rates: Vec<String> = known
                .tax_rates
                .iter()
                .map(|rate| rate.to_string())
                .collect();
            problems.error(
                at("KDV %"),
                format!(
                    "Dirhem'de bu KDV oranı yok. Şunlardan birini yazın: {}.",
                    rates.join(", ")
                ),
            );
        }
        if product.kind == Some(ProductKind::Service) && product.expiry_tracked == Some(true) {
            problems.error(
                at("SKT takibi"),
                "Hizmette SKT takibi olmaz. \"hayır\" yazın.",
            );
        }
    }
}

fn parties(rows: &[Party], problems: &mut Problems) {
    unique(
        rows,
        "Cari kodu",
        |row| row.code.as_deref().map(fold),
        "kod",
        problems,
    );
    // Kodu olmayan cari unvanıyla bulunur: unvan tekrar edemez. Kodlu cariler koduyla bulunur;
    // aynı unvan uyarıdır.
    unique(
        rows.iter().filter(|row| row.code.is_none()),
        "Unvan",
        |row| Some(fold(&row.name)),
        "unvan",
        problems,
    );
    let mut names: HashMap<String, u32> = HashMap::new();
    for party in rows.iter().filter(|row| row.code.is_some()) {
        if let Some(first) = names.insert(fold(&party.name), party.row) {
            problems.warning(
                At::cell(Party::TITLE, party.row, "Unvan").with_value(&party.name),
                format!(
                    "Bu unvan {first}. satırda da var. Öteki sayfalarda bu cariyi koduyla yazın."
                ),
            );
        }
    }
    for party in rows {
        if !party.customer.unwrap_or(false) && !party.supplier.unwrap_or(false) {
            problems.error(
                At::row(Party::TITLE, party.row),
                "Müşteri ya da Tedarikçi sütunundan birine \"evet\" yazın.",
            );
        }
    }
}

fn employees(rows: &[Employee], problems: &mut Problems) {
    unique(
        rows,
        "Personel kodu",
        |row| row.code.as_deref().map(fold),
        "kod",
        problems,
    );
    unique(
        rows,
        "Ad soyad",
        |row| Some(fold(&row.name)),
        "ad",
        problems,
    );
}

fn money_accounts(rows: &[MoneyAccount], known: &Known, problems: &mut Problems) {
    unique(
        rows,
        "Ad",
        |row| Some(fold(&row.name)),
        "hesap adı",
        problems,
    );
    for account in rows {
        if let Some(currency) = known.money_accounts.get(&fold(&account.name))
            && *currency != account.currency
        {
            problems.error(
                At::cell(MoneyAccount::TITLE, account.row, "Para birimi"),
                format!(
                    "Dirhem'de bu adlı hesabın para birimi {}. Hesabın para birimi değişmez: \
                     başka bir ad yazın.",
                    currency.code()
                ),
            );
        }
    }
}

fn unknown_party(
    sheet: &'static str,
    row: u32,
    column: &'static str,
    text: &str,
    problems: &mut Problems,
) {
    problems.error(
        At::cell(sheet, row, column).with_value(text),
        "Bu cari Cariler sayfasında ve Dirhem'de yok. Cariyi Cariler sayfasına ekleyin.",
    );
}

fn open_items(rows: &[OpenItem], index: &Index, day: Option<Date>, problems: &mut Problems) {
    for item in rows {
        let at = |column| At::cell(OpenItem::TITLE, item.row, column);
        match index.party(&item.party) {
            None => unknown_party(OpenItem::TITLE, item.row, "Cari", &item.party, problems),
            Some(roles) => {
                let (fits, role) = match item.direction {
                    Direction::Receivable => (roles.customer, "müşteri"),
                    Direction::Payable => (roles.supplier, "tedarikçi"),
                };
                if !fits {
                    problems.warning(
                        at("Cari").with_value(&item.party),
                        format!("Cari {role} değil. Aktarım cariyi {role} olarak işaretler."),
                    );
                }
            }
        }
        positive(item.amount.0, at("Kalan tutar"), problems);
        if let Some(day) = day
            && item.doc_date > day
        {
            problems.error(
                at("Belge tarihi"),
                "Belge geçiş gününden sonra. Geçiş gününden sonraki belgeler Dirhem'de kesilir.",
            );
        }
        if item.due_date < item.doc_date {
            problems.warning(at("Vade"), "Vade belge tarihinden önce.");
        }
        if let Some(total) = item.doc_amount
            && total.0 < item.amount.0
        {
            problems.error(
                at("Belge tutarı"),
                "Belge tutarı kalan tutardan küçük olamaz.",
            );
        }
    }
}

fn stock(rows: &[StockLine], info: &Info, index: &Index, problems: &mut Problems) {
    let mut without_cost = 0;
    for line in rows {
        let at = |column| At::cell(StockLine::TITLE, line.row, column);
        let Some((tracked, list_price)) = index.product(&line.product) else {
            problems.error(
                at("Ürün kodu").with_value(&line.product),
                "Bu ürün kodu Ürünler sayfasında ve Dirhem'de yok.",
            );
            continue;
        };
        if tracked && line.expiry.is_none() {
            problems.error(
                at("SKT"),
                "Bu üründe SKT takibi var. Sayımdaki SKT'yi yazın.",
            );
        }
        if line.quantity == 0 {
            problems.error(at("Miktar"), "Sıfırdan büyük bir adet yazın.");
        }
        if line.unit_cost.is_none() {
            without_cost += 1;
            if line.typical_price.is_none() && list_price.is_none() {
                problems.error(
                    at("Birim maliyet"),
                    "Birim maliyet de tipik satış fiyatı da yok. Toplu bedel ürünlere EUR satış \
                     fiyatıyla dağıtılır: birini yazın.",
                );
            }
        }
    }
    if without_cost > 0 && info.stock_cost_eur.is_none() {
        problems.error(
            At::sheet(StockLine::TITLE),
            format!(
                "{without_cost} satırın birim maliyeti boş. Maliyetleri yazın ya da Bilgi \
                 sayfasına \"Toplu stok bedeli (EUR)\" yazın."
            ),
        );
    }
}

fn cheques(rows: &[Cheque], index: &Index, day: Option<Date>, problems: &mut Problems) {
    unique(
        rows,
        "Çek no",
        |row| Some(format!("{}\u{1f}{}", fold(&row.bank), fold(&row.cheque_no))),
        "çek",
        problems,
    );
    for cheque in rows {
        let at = |column| At::cell(Cheque::TITLE, cheque.row, column);
        if index.party(&cheque.party).is_none() {
            unknown_party(Cheque::TITLE, cheque.row, "Cari", &cheque.party, problems);
        }
        positive(cheque.amount.0, at("Tutar"), problems);
        if let Some(day) = day
            && cheque.due_date < day
        {
            problems.warning(
                at("Vade"),
                "Çekin vadesi geçiş gününden önce. Çek hâlâ portföyde mi?",
            );
        }
    }
}

fn loans(
    rows: &[Loan],
    installments: &[LoanInstallment],
    index: &Index,
    day: Option<Date>,
    problems: &mut Problems,
) {
    unique(
        rows,
        "Kredi adı",
        |row| Some(fold(&row.name)),
        "kredi adı",
        problems,
    );
    for loan in rows {
        let at = |column| At::cell(Loan::TITLE, loan.row, column);
        match index.money_account(&loan.account) {
            None => problems.error(
                at("Hesap").with_value(&loan.account),
                "Bu hesap Kasa ve banka sayfasında ve Dirhem'de yok.",
            ),
            Some(currency) if currency != loan.currency => problems.error(
                at("Hesap").with_value(&loan.account),
                format!(
                    "Hesabın para birimi {}, kredininki {}. Aynı para birimindeki hesabı yazın.",
                    currency.code(),
                    loan.currency.code()
                ),
            ),
            Some(_) => {}
        }
        positive(loan.principal.0, at("İlk anapara"), problems);
        positive(loan.remaining.0, at("Kalan anapara"), problems);
        if loan.remaining.0 > loan.principal.0 {
            problems.error(
                at("Kalan anapara"),
                "Kalan anapara ilk anaparadan büyük olamaz.",
            );
        }
        if let Some(day) = day
            && loan.disbursed_on >= day
        {
            problems.error(
                at("Kullandırım tarihi"),
                "Kredi geçiş gününde ya da sonra kullandırılmış. Bu krediyi Dirhem'de açın.",
            );
        }
        let plan: Vec<&LoanInstallment> = installments
            .iter()
            .filter(|installment| fold(&installment.loan) == fold(&loan.name))
            .collect();
        if plan.is_empty() {
            problems.warning(
                at("Kredi adı"),
                "Kredinin taksitleri yok. Taksitleri Kredi taksitleri sayfasına yazın ya da \
                 aktarımdan sonra Dirhem'de girin.",
            );
        } else {
            let total: Decimal = plan.iter().map(|installment| installment.principal.0).sum();
            if total != loan.remaining.0 {
                problems.error(
                    at("Kalan anapara"),
                    format!(
                        "Taksitlerin anapara toplamı {}, kalan anapara {}. İkisi eşit olmalı.",
                        dirhem_domain::format::decimal(total, 2),
                        dirhem_domain::format::decimal(loan.remaining.0, 2)
                    ),
                );
            }
        }
    }
}

fn installments(
    rows: &[LoanInstallment],
    index: &Index,
    day: Option<Date>,
    problems: &mut Problems,
) {
    for installment in rows {
        let at = |column| At::cell(LoanInstallment::TITLE, installment.row, column);
        if !index.loans.contains_key(&fold(&installment.loan)) {
            problems.error(
                at("Kredi adı").with_value(&installment.loan),
                "Bu kredi Krediler sayfasında yok.",
            );
        }
        if let Some(day) = day
            && installment.due_date < day
        {
            problems.error(
                at("Vade"),
                "Taksit geçiş gününden önce. Yalnız ödenmemiş, geçiş günü ve sonraki taksitleri yazın.",
            );
        }
        let total = installment.principal.0
            + installment.interest.0
            + installment
                .charges
                .map_or(Decimal::ZERO, |charges| charges.0);
        if installment.principal.0 < Decimal::ZERO
            || installment.interest.0 < Decimal::ZERO
            || installment
                .charges
                .is_some_and(|charges| charges.0 < Decimal::ZERO)
        {
            problems.error(
                At::row(LoanInstallment::TITLE, installment.row),
                "Tutarlar eksi olamaz.",
            );
        } else if total <= Decimal::ZERO {
            problems.error(
                At::row(LoanInstallment::TITLE, installment.row),
                "Taksitin tutarı yok.",
            );
        }
    }
}

fn fixed_assets(rows: &[FixedAsset], index: &Index, problems: &mut Problems) {
    unique(
        rows,
        "Demirbaş kodu",
        |row| row.code.as_deref().map(fold),
        "kod",
        problems,
    );
    for asset in rows {
        let at = |column| At::cell(FixedAsset::TITLE, asset.row, column);
        positive(asset.cost.0, at("Bedel"), problems);
        if let Some(supplier) = &asset.supplier
            && index.party(supplier).is_none()
        {
            problems.warning(
                at("Tedarikçi").with_value(supplier),
                "Tedarikçi bulunamadı. Adı demirbaşın notuna yazılır.",
            );
        }
    }
}

fn other_balances(rows: &[OtherBalance], known: &Known, problems: &mut Problems) {
    for balance in rows {
        let at = |column| At::cell(OtherBalance::TITLE, balance.row, column);
        let code = balance.account.trim();
        if let Some(sheet) = own_sheet(code) {
            problems.error(
                at("Hesap kodu").with_value(code),
                format!("Bu hesabın bakiyesi {sheet} sayfasından yazılır. Satırı silin."),
            );
            continue;
        }
        match known.accounts.get(code) {
            None => problems.error(
                at("Hesap kodu").with_value(code),
                "Bu hesap Dirhem'in hesap planında yok. Müşavirle kontrol edin.",
            ),
            Some(account) if !account.postable => problems.error(
                at("Hesap kodu").with_value(code),
                "Bu bir ana hesap. Alt hesabın kodunu yazın.",
            ),
            Some(account) if account.requires_party => problems.error(
                at("Hesap kodu").with_value(code),
                "Bu hesap cari ister. Bakiyesini aktarımdan sonra Dirhem'de girin.",
            ),
            Some(_) => {}
        }
        let debit = balance.debit.map_or(Decimal::ZERO, |amount| amount.0);
        let credit = balance.credit.map_or(Decimal::ZERO, |amount| amount.0);
        if debit < Decimal::ZERO || credit < Decimal::ZERO {
            problems.error(
                at("Borç"),
                "Tutar eksi olamaz. Eksi borç yerine alacak yazın.",
            );
        } else if (debit > Decimal::ZERO) == (credit > Decimal::ZERO) {
            problems.error(at("Borç"), "Borç ya da alacaktan yalnız birini yazın.");
        }
    }
}

fn customer_prices(rows: &[CustomerPrice], index: &Index, problems: &mut Problems) {
    unique(
        rows,
        "Ürün kodu",
        |row| Some(format!("{}\u{1f}{}", fold(&row.party), row.product)),
        "müşteri ve ürün",
        problems,
    );
    for price in rows {
        let at = |column| At::cell(CustomerPrice::TITLE, price.row, column);
        if index.party(&price.party).is_none() {
            unknown_party(
                CustomerPrice::TITLE,
                price.row,
                "Cari",
                &price.party,
                problems,
            );
        }
        if index.product(&price.product).is_none() {
            problems.error(
                at("Ürün kodu").with_value(&price.product),
                "Bu ürün kodu Ürünler sayfasında ve Dirhem'de yok.",
            );
        }
    }
}

fn past_invoices(rows: &[PastInvoice], index: &Index, day: Option<Date>, problems: &mut Problems) {
    unique(
        rows,
        "Belge no",
        |row| Some(row.doc_no.clone()),
        "belge no",
        problems,
    );
    for invoice in rows {
        let at = |column| At::cell(PastInvoice::TITLE, invoice.row, column);
        before_day(invoice.date, day, at("Tarih"), problems);
        if index.party(&invoice.party).is_none() {
            problems.warning(
                at("Cari").with_value(&invoice.party),
                "Cari bulunamadı. Fatura arşive unvanla girer.",
            );
        }
        if let Some(gross) = invoice.gross
            && (invoice.net.0 + invoice.vat.0 - gross.0).abs() > Decimal::new(1, 2)
        {
            problems.error(
                at("Toplam"),
                format!(
                    "Toplam, KDV hariç ile KDV'nin toplamı değil ({}). Tutarları kontrol edin.",
                    dirhem_domain::format::decimal(invoice.net.0 + invoice.vat.0, 2)
                ),
            );
        }
    }
}

fn past_lines(rows: &[PastInvoiceLine], index: &Index, problems: &mut Problems) {
    for line in rows {
        let at = |column| At::cell(PastInvoiceLine::TITLE, line.row, column);
        if !index.invoices.contains_key(line.doc_no.as_str()) {
            problems.error(
                at("Belge no").with_value(&line.doc_no),
                "Bu fatura Geçmiş faturalar sayfasında yok.",
            );
        }
        if let Some(code) = &line.product
            && index.product(code).is_none()
        {
            problems.warning(
                at("Ürün kodu").with_value(code),
                "Ürün bulunamadı. Kalem arşive ürün adıyla girer.",
            );
        }
    }
}

fn past_purchases(
    rows: &[PastPurchase],
    index: &Index,
    day: Option<Date>,
    problems: &mut Problems,
) {
    for purchase in rows {
        let at = |column| At::cell(PastPurchase::TITLE, purchase.row, column);
        before_day(purchase.date, day, at("Tarih"), problems);
        positive(purchase.net.0, at("KDV hariç"), problems);
        if index.party(&purchase.party).is_none() {
            problems.warning(
                at("Tedarikçi").with_value(&purchase.party),
                "Tedarikçi bulunamadı. Alış arşive unvanla girer.",
            );
        }
        let vat = purchase.vat.map(|v| v.0).unwrap_or_default();
        if let Some(gross) = purchase.gross
            && (purchase.net.0 + vat - gross.0).abs() > Decimal::new(1, 2)
        {
            problems.error(
                at("Toplam"),
                format!(
                    "Toplam, KDV hariç ile KDV'nin toplamı değil ({}). Tutarları kontrol edin.",
                    dirhem_domain::format::decimal(purchase.net.0 + vat, 2)
                ),
            );
        }
    }
}

fn past_expenses(rows: &[PastExpense], index: &Index, day: Option<Date>, problems: &mut Problems) {
    unique(
        rows,
        "Kayıt no",
        |row| row.record_no.clone(),
        "kayıt no",
        problems,
    );
    for expense in rows {
        let at = |column| At::cell(PastExpense::TITLE, expense.row, column);
        before_day(expense.date, day, at("Tarih"), problems);
        positive(expense.amount.0, at("Tutar"), problems);
        match expense.kind {
            ExpenseKind::Expense => {
                if expense.category.is_none() {
                    problems.error(at("Kategori"), "Giderin kategorisini yazın.");
                }
            }
            ExpenseKind::Salary | ExpenseKind::SocialSecurity | ExpenseKind::Provident => {
                match &expense.employee {
                    None => problems.error(at("Personel"), "Personelin kodunu ya da adını yazın."),
                    Some(name) if !index.employee(name) => problems.error(
                        at("Personel").with_value(name),
                        "Bu personel Personel sayfasında ve Dirhem'de yok.",
                    ),
                    Some(_) => {}
                }
                if expense.period.is_none() {
                    problems.error(
                        at("Dönem"),
                        "Maaşın ya da primin ayını yazın: 10.2026 gibi.",
                    );
                }
            }
        }
    }
}

fn past_payments(rows: &[PastPayment], index: &Index, day: Option<Date>, problems: &mut Problems) {
    for payment in rows {
        let at = |column| At::cell(PastPayment::TITLE, payment.row, column);
        before_day(payment.date, day, at("Tarih"), problems);
        positive(payment.amount.0, at("Tutar"), problems);
        if index.party(&payment.party).is_none() {
            unknown_party(
                PastPayment::TITLE,
                payment.row,
                "Cari",
                &payment.party,
                problems,
            );
        }
    }
}

/// Geçmiş faturalar − tahsilatlar (+ müşteriye ödemeler) = açık alacak kalemleri. Yalnız
/// tahsilatı olan müşteriler için karşılaştırılır; fark uyarıdır.
fn history_balances(transfer: &Transfer, index: &Index, problems: &mut Problems) {
    use std::collections::BTreeMap;
    let mut collected: HashSet<String> = HashSet::new();
    let mut paid: BTreeMap<(String, &str), Decimal> = BTreeMap::new();
    for payment in &transfer.past_payments {
        let key = index.party_key(&payment.party);
        let sign = match payment.direction {
            super::model::PaymentDirection::Collection => {
                collected.insert(key.clone());
                Decimal::ONE
            }
            super::model::PaymentDirection::Payment => -Decimal::ONE,
        };
        *paid.entry((key, payment.currency.code())).or_default() += sign * payment.amount.0;
    }
    if collected.is_empty() {
        return;
    }
    let mut invoiced: BTreeMap<(String, &str), Decimal> = BTreeMap::new();
    let mut names: HashMap<String, String> = HashMap::new();
    for invoice in transfer
        .past_invoices
        .iter()
        .filter(|invoice| !invoice.cancelled.unwrap_or(false))
    {
        let key = index.party_key(&invoice.party);
        names
            .entry(key.clone())
            .or_insert_with(|| invoice.party.clone());
        let gross = invoice.gross.map_or(invoice.net.0 + invoice.vat.0, |g| g.0);
        *invoiced.entry((key, invoice.currency.code())).or_default() += gross;
    }
    let mut open: BTreeMap<(String, &str), Decimal> = BTreeMap::new();
    for item in transfer
        .open_items
        .iter()
        .filter(|item| item.direction == Direction::Receivable)
    {
        *open
            .entry((index.party_key(&item.party), item.currency.code()))
            .or_default() += item.amount.0;
    }
    for ((key, currency), total) in &invoiced {
        if !collected.contains(key) {
            continue;
        }
        let collections = paid
            .get(&(key.clone(), *currency))
            .copied()
            .unwrap_or_default();
        let expected = *total - collections;
        let found = open
            .get(&(key.clone(), *currency))
            .copied()
            .unwrap_or_default();
        if (expected - found).abs() >= Decimal::new(1, 2) {
            let name = names.get(key).cloned().unwrap_or_else(|| key.clone());
            problems.warning(
                At::sheet(PastPayment::TITLE).with_value(&name),
                format!(
                    "{name} ({currency}): geçmiş faturalar {} − tahsilatlar {} = {}, ama açık \
                     kalemler {}. Fark {}. Eksik tahsilat ya da açık kalem olabilir.",
                    dirhem_domain::format::decimal(*total, 2),
                    dirhem_domain::format::decimal(collections, 2),
                    dirhem_domain::format::decimal(expected, 2),
                    dirhem_domain::format::decimal(found, 2),
                    dirhem_domain::format::decimal(expected - found, 2)
                ),
            );
        }
    }
}

fn controls(rows: &[Control], problems: &mut Problems) {
    unique(
        rows,
        "Alan",
        |row| Some(format!("{}\u{1f}{}", row.item.label(), row.currency.code())),
        "alan ve para birimi",
        problems,
    );
}

fn rates(rows: &[RateRow], problems: &mut Problems) {
    unique(
        rows,
        "Tarih",
        |row| Some(format!("{}\u{1f}{}", row.date, row.currency.code())),
        "tarih ve para birimi",
        problems,
    );
    for rate in rows {
        if rate.currency == Currency::Try {
            problems.error(
                At::cell(RateRow::TITLE, rate.row, "Para birimi"),
                "TL'nin kuru yazılmaz. EUR ya da USD yazın.",
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::super::cells::{Money, Percent, Price};
    use super::super::model::{ExpenseKind, MoneyKind};
    use super::*;

    fn day(y: i32, m: u8, d: u8) -> Date {
        Date::from_calendar_date(y, time::Month::try_from(m).unwrap(), d).unwrap()
    }

    fn known() -> Known {
        Known {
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
                    "335".to_owned(),
                    KnownAccount {
                        postable: true,
                        requires_party: true,
                    },
                ),
            ]
            .into(),
            ..Known::default()
        }
    }

    fn product(row: u32, code: &str) -> Product {
        Product {
            row,
            code: code.to_owned(),
            name: format!("Ürün {code}"),
            brand: None,
            kind: None,
            category: None,
            vat: Percent(dec!(5)),
            currency: Currency::Eur,
            list_price: None,
            expiry_tracked: None,
            units_per_box: None,
            reorder_level: None,
            active: None,
        }
    }

    fn messages(transfer: &Transfer) -> Vec<(Option<String>, Option<u32>, String)> {
        let mut problems = Problems::default();
        validate(transfer, &known(), &mut problems);
        problems
            .list()
            .iter()
            .map(|p| (p.sheet.clone(), p.row, p.message.clone()))
            .collect()
    }

    fn with_day() -> Transfer {
        Transfer {
            info: Info {
                transition_day: Some(day(2026, 12, 1)),
                ..Info::default()
            },
            ..Transfer::default()
        }
    }

    #[test]
    fn an_empty_file_has_no_problems_but_data_needs_a_transition_day() {
        assert!(messages(&Transfer::default()).is_empty());
        let transfer = Transfer {
            products: vec![product(2, "A")],
            ..Transfer::default()
        };
        let found = messages(&transfer);
        assert_eq!(found.len(), 1);
        assert!(found[0].2.starts_with("Geçiş günü yok"));
    }

    #[test]
    fn duplicate_codes_and_unknown_tax_rates() {
        let mut transfer = with_day();
        transfer.products = vec![product(2, "A"), product(3, "A")];
        transfer.products[1].vat = Percent(dec!(18));
        let found = messages(&transfer);
        assert_eq!(found.len(), 2);
        assert_eq!(found[0].1, Some(3));
        assert!(found[0].2.contains("2. satırda da var"));
        assert!(found[1].2.contains("KDV oranı yok"));
    }

    #[test]
    fn stock_needs_a_known_product_an_expiry_and_a_cost() {
        let mut transfer = with_day();
        transfer.products = vec![product(2, "A")];
        transfer.stock = vec![
            StockLine {
                row: 2,
                product: "A".to_owned(),
                expiry: None,
                lot_no: None,
                quantity: 3,
                unit_cost: Some(Price(dec!(10))),
                cost_currency: None,
                estimated: None,
                typical_price: None,
            },
            StockLine {
                row: 3,
                product: "B".to_owned(),
                expiry: Some(day(2027, 1, 1)),
                lot_no: None,
                quantity: 1,
                unit_cost: Some(Price(dec!(1))),
                cost_currency: None,
                estimated: None,
                typical_price: None,
            },
            StockLine {
                row: 4,
                product: "A".to_owned(),
                expiry: Some(day(2027, 1, 1)),
                lot_no: None,
                quantity: 1,
                unit_cost: None,
                cost_currency: None,
                estimated: None,
                typical_price: None,
            },
        ];
        let rows: Vec<Option<u32>> = messages(&transfer).iter().map(|found| found.1).collect();
        // 2: SKT yok; 3: ürün yok; 4: maliyet de fiyat da yok; sayfa: toplu bedel yok.
        assert_eq!(rows, vec![Some(2), Some(3), Some(4), None]);
    }

    #[test]
    fn references_resolve_by_code_or_name_in_the_file_or_in_dirhem() {
        let mut known = known();
        known.parties.insert(
            "eski musteri".to_owned(),
            vec![KnownParty {
                customer: true,
                ..KnownParty::default()
            }],
        );
        let mut transfer = with_day();
        transfer.parties = vec![Party {
            row: 2,
            code: Some("C-1".to_owned()),
            name: "Yeni Tedarikçi".to_owned(),
            customer: None,
            supplier: Some(true),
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
        }];
        let item = |row, party: &str, direction| OpenItem {
            row,
            party: party.to_owned(),
            direction,
            doc_no: None,
            doc_date: day(2026, 11, 1),
            due_date: day(2026, 12, 1),
            currency: Currency::Eur,
            amount: Money(dec!(100)),
            doc_amount: None,
        };
        transfer.open_items = vec![
            item(2, "c-1", Direction::Payable),
            item(3, "ESKİ MÜŞTERİ", Direction::Receivable),
            item(4, "yeni tedarikçi", Direction::Receivable),
            item(5, "Kimse", Direction::Receivable),
        ];
        let mut problems = Problems::default();
        validate(&transfer, &known, &mut problems);
        let found: Vec<(Option<u32>, bool)> = problems
            .list()
            .iter()
            .map(|p| (p.row, p.message.contains("yok")))
            .collect();
        // 4: tedarikçiye alacak → uyarı; 5: cari yok → hata.
        assert_eq!(found, vec![(Some(4), false), (Some(5), true)]);
    }

    #[test]
    fn past_records_must_be_before_the_transition_day() {
        let mut transfer = with_day();
        transfer.past_expenses = vec![PastExpense {
            row: 2,
            record_no: None,
            date: day(2026, 12, 1),
            kind: ExpenseKind::Salary,
            category: None,
            employee: None,
            period: None,
            description: None,
            currency: Currency::Try,
            amount: Money(dec!(100)),
            vat: None,
        }];
        let found = messages(&transfer);
        assert_eq!(found.len(), 3);
        assert!(found[0].2.contains("geçiş gününden"));
        assert!(found[1].2.contains("Personel"));
        assert!(found[2].2.contains("ayını"));
    }

    #[test]
    fn other_balances_refuse_own_sheet_and_party_accounts() {
        let mut transfer = with_day();
        let balance =
            |row, account: &str, debit: Option<Decimal>, credit: Option<Decimal>| OtherBalance {
                row,
                account: account.to_owned(),
                account_name: None,
                debit: debit.map(Money),
                credit: credit.map(Money),
                currency: None,
                description: None,
            };
        transfer.other_balances = vec![
            balance(2, "191", Some(dec!(10)), None),
            balance(3, "102.01", Some(dec!(10)), None),
            balance(4, "335", None, Some(dec!(10))),
            balance(5, "999", None, Some(dec!(10))),
            balance(6, "191", Some(dec!(10)), Some(dec!(10))),
        ];
        let rows: Vec<Option<u32>> = messages(&transfer).iter().map(|found| found.1).collect();
        assert_eq!(rows, vec![Some(3), Some(4), Some(5), Some(6)]);
    }

    #[test]
    fn loan_installments_must_sum_to_the_remaining_principal() {
        let mut transfer = with_day();
        transfer.money_accounts = vec![MoneyAccount {
            row: 2,
            name: "Banka EUR".to_owned(),
            kind: MoneyKind::Bank,
            currency: Currency::Eur,
            iban: None,
            opening_balance: None,
        }];
        transfer.loans = vec![Loan {
            row: 2,
            name: "Kredi".to_owned(),
            lender: "Banka".to_owned(),
            reference: None,
            account: "banka eur".to_owned(),
            currency: Currency::Eur,
            principal: Money(dec!(1000)),
            remaining: Money(dec!(600)),
            interest_rate: None,
            disbursed_on: day(2026, 1, 1),
        }];
        let installment = |row, principal| LoanInstallment {
            row,
            loan: "KREDİ".to_owned(),
            due_date: day(2027, 1, 1),
            principal: Money(principal),
            interest: Money(dec!(5)),
            charges: None,
        };
        transfer.installments = vec![installment(2, dec!(300)), installment(3, dec!(300))];
        assert!(messages(&transfer).is_empty());
        transfer.installments.pop();
        let found = messages(&transfer);
        assert_eq!(found.len(), 1);
        assert!(found[0].2.contains("İkisi eşit olmalı"));
    }
}
