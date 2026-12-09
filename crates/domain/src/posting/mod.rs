//! Muhasebeleştirme: belgeden yevmiye satırları (PLAN.md 4.1).
//!
//! Kullanıcı yevmiye fişi görmez; fatura, tahsilat, alış gibi belgelerle çalışır. Belge
//! kaydedilirken bu modül o belgeden fişi üretir: `(Belge, Kur) → JournalEntry`. Saf
//! fonksiyonlardır; veritabanı yoktur. Kurlar belgenin içindedir ([`DocumentRates`]).
//!
//! Hesaplar kodla değil, kural anahtarıyla ([`RuleKey`]) seçilir; anahtarın hangi hesaba
//! gittiğini `posting_rules` tablosu söyler. Kasa ve banka satırları doğrudan o kasa/banka
//! hesabına yazılır ([`AccountRef::MoneyAccount`]).
//!
//! Fiş dengesi TL'de kurulur: borç toplamı = alacak toplamı. [`JournalEntry`] dengesiz
//! kurulamaz; veritabanı aynı kuralı ayrıca denetler.
//!
//! [`DocumentRates`]: crate::DocumentRates

mod cash;
mod cheque;
mod collection;
mod expense;
mod import;
mod inventory;
mod loan;
mod opening;
mod period_end;
mod production;
mod purchase;
mod sales;
mod settlement;

use std::fmt;
use std::str::FromStr;

use uuid::Uuid;

pub use cash::{CurrencyExchange, MoneyTransfer, OwnerDirection, OwnerMovement};
pub use cheque::{ChequeBounce, ChequeCollection, ChequeEndorsement, ChequeReceipt};
pub use collection::{Collection, Direction, PartyPayment, Settlement};
pub use expense::{Expense, PayrollAccrual};
pub use import::{ImportCost, ImportReceipt, LotShare};
pub use inventory::{CountDifference, StockWriteOff};
pub use loan::{LoanDisbursement, LoanRepayment};
pub use opening::{
    BeforeOpening, OpeningAccount, OpeningBalance, OpeningBalances, OpeningItemChange,
    SaleBeforeOpening,
};
pub use period_end::{
    ClosingEntries, CostTransfer, ForeignBalance, FxRevaluation, ResultBalance, ResultCarryForward,
    Revalued, YearEndClosing,
};
pub use production::{Production, ProductionCost, material_cost};
pub use purchase::{PurchaseInvoice, PurchaseLine, PurchaseReturn};
pub use sales::{LotIssue, SalesInvoice, SalesLine, SalesReturn};

use crate::amounts::{Amounts, RatesError};
use crate::invoice::InvoiceError;
use crate::{Currency, Money, MoneyError};

/// Belge türü → hesap eşlemesinin anahtarı (`posting_rules.rule_key`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum RuleKey {
    /// Alıcılar (120). Satırda cari zorunlu.
    SalesReceivable,
    /// Yurt içi satışlar (600).
    SalesRevenue,
    /// Hesaplanan KDV (391).
    VatOutput,
    /// İndirilecek KDV (191).
    VatInput,
    /// Ticari mallar (153). Satırda parti bulunur.
    StockGoods,
    /// Satılan ticari mallar maliyeti (621).
    Cogs,
    /// Kambiyo kârları (646).
    FxGain,
    /// Kambiyo zararları (656).
    FxLoss,
    /// Satıcılar (320). Satırda cari zorunlu.
    PurchasePayable,
    /// Alınan çekler (101).
    ChequesReceived,
    /// Verilen sipariş avansları (159). Satırda cari zorunlu.
    AdvancesGiven,
    /// Satıştan iadeler (610).
    SalesReturns,
    /// Sayım ve tesellüm noksanları (197).
    CountShortage,
    /// Sayım ve tesellüm fazlaları (397).
    CountSurplus,
    /// Stoktan müşterilere verilen hediyeler (760 Pazarlama Satış ve Dağıtım Giderleri; yıl
    /// sonunda 761 üzerinden 631'e aktarılır). Gider kategorisinin hesabı da verilebilir.
    StockGiveaway,
    /// SKT'si geçen partinin imhası (689).
    StockDisposal,
    /// Maaş gideri (770 Genel Yönetim Giderleri; yıl sonunda 771 üzerinden 632'ye aktarılır).
    /// Müşavirin gider planına göre değişebilir.
    PayrollExpense,
    /// Personele borçlar (335). Satırda cari (personel) zorunlu.
    PayrollPayable,
    /// İşletme sahibinin kasadan aldığı ve koyduğu para (331 Ortaklara Borçlar).
    OwnerCurrent,
    /// Açılış fişinin karşı hesabı (500 Sermaye).
    OpeningEquity,
    /// Malzemesiz üretim girişinin karşı hesabı (731 Genel Üretim Giderleri Yansıtma).
    ProductionOffset,
    /// Kredi anaparası (300 Banka Kredileri): kullandırım ve taksit ödemesi.
    LoanPrincipal,
    /// Kredi faizi (780 Finansman Giderleri).
    LoanInterest,
    /// Kredi BSİV'i, masrafı ve komisyonu (varsayılan 780).
    LoanCharges,
    /// Borçlanmayla ilgili kur zararı (780 Finansman Giderleri). Kılavuz: "Borçlanma ile ilgili
    /// kur farkları [656] hesabına alınmaz, finansman gideri olarak muhasebeleştirilir."
    /// Kur kârı yine 646'ya gider.
    LoanFxLoss,
    /// Yıl sonu: gelir ve gider hesaplarının kapatıldığı hesap (690 Dönem Kârı veya Zararı).
    YearEndResult,
    /// Yıl sonu: 690'ın (vergi karşılığı ayrıldıktan sonra) devredildiği hesap (692 Dönem Net
    /// Kârı veya Zararı).
    YearEndNet,
    /// Yıl sonu: dönem net kârı (590).
    YearEndProfit,
    /// Yıl sonu: dönem net zararı (591).
    YearEndLoss,
    /// Yeni yılın ilk günü: 590'ın devredildiği hesap (570 Geçmiş Yıllar Kârları).
    RetainedProfit,
    /// Yeni yılın ilk günü: 591'in devredildiği hesap (580 Geçmiş Yıllar Zararları).
    RetainedLoss,
}

impl RuleKey {
    pub const ALL: [RuleKey; 31] = [
        RuleKey::SalesReceivable,
        RuleKey::SalesRevenue,
        RuleKey::VatOutput,
        RuleKey::VatInput,
        RuleKey::StockGoods,
        RuleKey::Cogs,
        RuleKey::FxGain,
        RuleKey::FxLoss,
        RuleKey::PurchasePayable,
        RuleKey::ChequesReceived,
        RuleKey::AdvancesGiven,
        RuleKey::SalesReturns,
        RuleKey::CountShortage,
        RuleKey::CountSurplus,
        RuleKey::StockGiveaway,
        RuleKey::StockDisposal,
        RuleKey::PayrollExpense,
        RuleKey::PayrollPayable,
        RuleKey::OwnerCurrent,
        RuleKey::OpeningEquity,
        RuleKey::ProductionOffset,
        RuleKey::LoanPrincipal,
        RuleKey::LoanInterest,
        RuleKey::LoanCharges,
        RuleKey::LoanFxLoss,
        RuleKey::YearEndResult,
        RuleKey::YearEndNet,
        RuleKey::YearEndProfit,
        RuleKey::YearEndLoss,
        RuleKey::RetainedProfit,
        RuleKey::RetainedLoss,
    ];

    /// Veritabanındaki adı, ör. `sales.receivable`.
    pub const fn as_str(self) -> &'static str {
        match self {
            RuleKey::SalesReceivable => "sales.receivable",
            RuleKey::SalesRevenue => "sales.revenue",
            RuleKey::VatOutput => "vat.output",
            RuleKey::VatInput => "vat.input",
            RuleKey::StockGoods => "stock.goods",
            RuleKey::Cogs => "cogs",
            RuleKey::FxGain => "fx.gain",
            RuleKey::FxLoss => "fx.loss",
            RuleKey::PurchasePayable => "purchase.payable",
            RuleKey::ChequesReceived => "cheques.received",
            RuleKey::AdvancesGiven => "advances.given",
            RuleKey::SalesReturns => "sales.returns",
            RuleKey::CountShortage => "stock.count_shortage",
            RuleKey::CountSurplus => "stock.count_surplus",
            RuleKey::StockGiveaway => "stock.giveaway",
            RuleKey::StockDisposal => "stock.disposal",
            RuleKey::PayrollExpense => "payroll.expense",
            RuleKey::PayrollPayable => "payroll.payable",
            RuleKey::OwnerCurrent => "owner.current",
            RuleKey::OpeningEquity => "opening.equity",
            RuleKey::ProductionOffset => "production.offset",
            RuleKey::LoanPrincipal => "loan.principal",
            RuleKey::LoanInterest => "loan.interest",
            RuleKey::LoanCharges => "loan.charges",
            RuleKey::LoanFxLoss => "loan.fx_loss",
            RuleKey::YearEndResult => "year_end.result",
            RuleKey::YearEndNet => "year_end.net",
            RuleKey::YearEndProfit => "year_end.profit",
            RuleKey::YearEndLoss => "year_end.loss",
            RuleKey::RetainedProfit => "year_end.retained_profit",
            RuleKey::RetainedLoss => "year_end.retained_loss",
        }
    }

    /// Başlangıç hesap planındaki karşılığı (PLAN.md 4.3). Yalnızca ilk eşleme içindir;
    /// sonra eşlemeyi `posting_rules` tablosu belirler.
    pub const fn seed_account_code(self) -> &'static str {
        match self {
            RuleKey::SalesReceivable => "120",
            RuleKey::SalesRevenue => "600",
            RuleKey::VatOutput => "391",
            RuleKey::VatInput => "191",
            RuleKey::StockGoods => "153",
            RuleKey::Cogs => "621",
            RuleKey::FxGain => "646",
            RuleKey::FxLoss => "656",
            RuleKey::PurchasePayable => "320",
            RuleKey::ChequesReceived => "101",
            RuleKey::AdvancesGiven => "159",
            RuleKey::SalesReturns => "610",
            RuleKey::CountShortage => "197",
            RuleKey::CountSurplus => "397",
            RuleKey::StockGiveaway => "760",
            RuleKey::StockDisposal => "689",
            RuleKey::PayrollExpense => "770",
            RuleKey::PayrollPayable => "335",
            RuleKey::OwnerCurrent => "331",
            RuleKey::OpeningEquity => "500",
            RuleKey::ProductionOffset => "731",
            RuleKey::LoanPrincipal => "300",
            RuleKey::LoanInterest => "780",
            RuleKey::LoanCharges => "780",
            RuleKey::LoanFxLoss => "780",
            RuleKey::YearEndResult => "690",
            RuleKey::YearEndNet => "692",
            RuleKey::YearEndProfit => "590",
            RuleKey::YearEndLoss => "591",
            RuleKey::RetainedProfit => "570",
            RuleKey::RetainedLoss => "580",
        }
    }
}

impl fmt::Display for RuleKey {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("bilinmeyen muhasebe kuralı: {0}")]
pub struct UnknownRuleKey(pub String);

impl FromStr for RuleKey {
    type Err = UnknownRuleKey;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        RuleKey::ALL
            .into_iter()
            .find(|key| key.as_str() == text)
            .ok_or_else(|| UnknownRuleKey(text.to_owned()))
    }
}

/// Yevmiye satırının hesabı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AccountRef {
    /// Kural anahtarıyla seçilen hesap.
    Rule(RuleKey),
    /// Kasa ya da banka hesabı (`money_accounts.id`); hesap planındaki karşılığı o kayıtta.
    MoneyAccount(Uuid),
    /// Hesap planındaki bir hesap (`accounts.id`), ör. gider kategorisinin hesabı
    /// (`expense_categories.account_id`).
    Account(Uuid),
}

/// Belgenin karşılığının ödendiği yer: peşinse kasa/banka, veresiyeyse tedarikçi (320).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum PaidWith {
    /// Kasa ya da banka hesabı (`money_accounts.id`).
    MoneyAccount(Uuid),
    /// Veresiye: borçlanılan cari (`parties.id`), 320'ye.
    Supplier(Uuid),
}

impl PaidWith {
    /// Alacak satırının hesabı ve carisi.
    fn account(self) -> (AccountRef, Option<Uuid>) {
        match self {
            PaidWith::MoneyAccount(id) => (AccountRef::MoneyAccount(id), None),
            PaidWith::Supplier(party) => (AccountRef::Rule(RuleKey::PurchasePayable), Some(party)),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Side {
    Debit,
    Credit,
}

impl Side {
    pub fn opposite(self) -> Self {
        match self {
            Side::Debit => Side::Credit,
            Side::Credit => Side::Debit,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum PostingError {
    #[error("belgede kalem yok")]
    NoLines,
    #[error("yevmiye fişinde en az iki satır olmalı")]
    TooFewLines,
    #[error("yevmiye fişi dengesiz: borç {debit}, alacak {credit}")]
    Unbalanced { debit: Money, credit: Money },
    #[error("yevmiye satırının TL tutarı sıfırdan büyük olmalı")]
    NotPositive,
    #[error("yevmiye satırının tutarları eksi olamaz")]
    Negative,
    #[error("yevmiye satırının TL ya da EUR karşılığı yanlış para biriminde")]
    WrongCurrency,
    #[error("TL ya da EUR satırında karşılık orijinal tutara eşit olmalı")]
    Inconsistent,
    #[error(
        "ödeme {payment}, kapatılan belge {invoice}: para birimleri farklıysa çevirme kuru girilmeli"
    )]
    SettlementCurrency {
        payment: Currency,
        invoice: Currency,
    },
    #[error("kapatılan tutar sıfırdan büyük olmalı ve belgenin açık tutarını aşmamalı")]
    InvalidSettlement,
    #[error("kapatılan belgelerin toplamı ödenen tutarı aşıyor")]
    SettlementsExceedPayment,
    #[error("masraf payları masrafın tutarına eşit değil")]
    AllocationMismatch,
    #[error("kaynak ve hedef hesap aynı olamaz")]
    SameAccount,
    #[error("bozdurmada satılan ve alınan para birimleri farklı olmalı")]
    SameCurrency,
    #[error(transparent)]
    Fx(#[from] crate::FxError),
    #[error(transparent)]
    Distribution(#[from] crate::distribution::DistributionError),
    #[error(transparent)]
    Money(#[from] MoneyError),
    #[error(transparent)]
    Rates(#[from] RatesError),
    #[error(transparent)]
    Invoice(#[from] InvoiceError),
}

/// Yevmiye satırı (`journal_lines`).
///
/// Kurallar (veritabanındaki kısıtlarla aynı): TL tutarı sıfırdan büyüktür ve ya borçta ya
/// alacaktadır; orijinal tutar ve EUR karşılığı eksi değildir; TL satırında orijinal tutar TL
/// tutarına, EUR satırında EUR karşılığına eşittir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JournalLine {
    account: AccountRef,
    side: Side,
    amounts: Amounts,
    party_id: Option<Uuid>,
    lot_id: Option<Uuid>,
}

impl JournalLine {
    pub fn new(account: AccountRef, side: Side, amounts: Amounts) -> Result<Self, PostingError> {
        let Amounts {
            original,
            try_amount,
            eur_amount,
        } = amounts;
        if try_amount.currency() != Currency::Try || eur_amount.currency() != Currency::Eur {
            return Err(PostingError::WrongCurrency);
        }
        if original.is_negative() || eur_amount.is_negative() || try_amount.is_negative() {
            return Err(PostingError::Negative);
        }
        if try_amount.is_zero() {
            return Err(PostingError::NotPositive);
        }
        let consistent = match original.currency() {
            Currency::Try => original == try_amount,
            Currency::Eur => original == eur_amount,
            Currency::Usd => true,
        };
        if !consistent {
            return Err(PostingError::Inconsistent);
        }
        Ok(Self {
            account,
            side,
            amounts,
            party_id: None,
            lot_id: None,
        })
    }

    /// Cari: 120, 320, 159 satırlarında zorunlu (veritabanı denetler).
    pub fn with_party(mut self, party_id: Uuid) -> Self {
        self.party_id = Some(party_id);
        self
    }

    /// Parti: 153 satırlarında.
    pub fn with_lot(mut self, lot_id: Uuid) -> Self {
        self.lot_id = Some(lot_id);
        self
    }

    pub fn account(&self) -> AccountRef {
        self.account
    }

    pub fn side(&self) -> Side {
        self.side
    }

    pub fn amounts(&self) -> Amounts {
        self.amounts
    }

    pub fn party_id(&self) -> Option<Uuid> {
        self.party_id
    }

    pub fn lot_id(&self) -> Option<Uuid> {
        self.lot_id
    }

    /// `debit_try` sütunu: borç satırında TL tutarı, alacakta sıfır.
    pub fn debit_try(&self) -> Money {
        match self.side {
            Side::Debit => self.amounts.try_amount,
            Side::Credit => Money::zero(Currency::Try),
        }
    }

    /// `credit_try` sütunu.
    pub fn credit_try(&self) -> Money {
        match self.side {
            Side::Credit => self.amounts.try_amount,
            Side::Debit => Money::zero(Currency::Try),
        }
    }
}

/// Dengeli yevmiye fişinin satırları. Tarih, açıklama, numara ve kaynak belge sunucunun
/// işidir; bu tip yalnızca satırları ve dengeyi taşır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JournalEntry {
    lines: Vec<JournalLine>,
}

impl JournalEntry {
    /// En az iki satır ve TL'de borç = alacak şartıyla kurar.
    pub fn new(lines: Vec<JournalLine>) -> Result<Self, PostingError> {
        if lines.len() < 2 {
            return Err(PostingError::TooFewLines);
        }
        let entry = Self { lines };
        let (debit, credit) = (entry.total_debit()?, entry.total_credit()?);
        if debit != credit {
            return Err(PostingError::Unbalanced { debit, credit });
        }
        Ok(entry)
    }

    pub fn lines(&self) -> &[JournalLine] {
        &self.lines
    }

    pub fn into_lines(self) -> Vec<JournalLine> {
        self.lines
    }

    pub fn total_debit(&self) -> Result<Money, MoneyError> {
        Money::sum(Currency::Try, self.lines.iter().map(JournalLine::debit_try))
    }

    pub fn total_credit(&self) -> Result<Money, MoneyError> {
        Money::sum(
            Currency::Try,
            self.lines.iter().map(JournalLine::credit_try),
        )
    }

    /// İptal fişi: her satır aynı tutarla ters tarafa yazılır (PLAN.md ilke 5). Asıl fiş
    /// değişmez; ikisi birlikte her hesabı, cariyi ve partiyi sıfırlar.
    pub fn reversal(&self) -> JournalEntry {
        JournalEntry {
            lines: self
                .lines
                .iter()
                .map(|line| JournalLine {
                    side: line.side.opposite(),
                    ..*line
                })
                .collect(),
        }
    }
}

/// Muhasebeleştirilebilen belge.
pub trait Post {
    fn post(&self) -> Result<JournalEntry, PostingError>;
}

/// Kuralların ortak yardımcısı: sıfır tutarlı satırları atlar (%0 KDV gibi), kalanları sırayla
/// toplar.
#[derive(Default)]
struct Lines(Vec<JournalLine>);

impl Lines {
    fn push(
        &mut self,
        account: AccountRef,
        side: Side,
        amounts: Amounts,
        party_id: Option<Uuid>,
        lot_id: Option<Uuid>,
    ) -> Result<(), PostingError> {
        if amounts.is_zero() {
            return Ok(());
        }
        let mut line = JournalLine::new(account, side, amounts)?;
        line.party_id = party_id;
        line.lot_id = lot_id;
        self.0.push(line);
        Ok(())
    }

    /// Verilen taraftaki satırların üç tutarının toplamı, `currency` orijinal para birimiyle.
    /// Yalnızca orijinal para birimi `currency` olan satırlar için anlamlıdır.
    fn sum(&self, side: Side, currency: Currency) -> Result<Amounts, MoneyError> {
        self.0
            .iter()
            .filter(|line| line.side == side)
            .try_fold(Amounts::zero(currency), |sum, line| {
                sum.checked_add(line.amounts)
            })
    }

    /// Tutar eksiyse satırı ters tarafa artı tutarla yazar (ör. açılışta alacak bakiyeli
    /// müşteri). İşaretini TL tutarı belirler.
    fn push_signed(
        &mut self,
        account: AccountRef,
        side: Side,
        amounts: Amounts,
        party_id: Option<Uuid>,
        lot_id: Option<Uuid>,
    ) -> Result<(), PostingError> {
        if amounts.try_amount.is_negative() {
            self.push(account, side.opposite(), amounts.abs(), party_id, lot_id)
        } else {
            self.push(account, side, amounts, party_id, lot_id)
        }
    }

    /// Verilen taraftaki satırların TL ve EUR toplamı.
    fn totals(&self, side: Side) -> Result<(Money, Money), MoneyError> {
        self.0.iter().filter(|line| line.side == side).try_fold(
            (Money::zero(Currency::Try), Money::zero(Currency::Eur)),
            |(try_sum, eur_sum), line| {
                Ok((
                    try_sum.checked_add(line.amounts.try_amount)?,
                    eur_sum.checked_add(line.amounts.eur_amount)?,
                ))
            },
        )
    }

    /// TL dengesini bir fark satırıyla kurar: alacak eksikse `credit_account` alacağa, borç
    /// eksikse `debit_account` borca yazılır (kur farkında 646 / 656). Fark yoksa satır yoktur.
    ///
    /// Satır TL'dir. EUR karşılığı borç ve alacak EUR toplamlarının farkıdır: EUR raporunda da
    /// fark varsa ve aynı yöndeyse yazılır, yoksa sıfırdır (ör. EUR alacağın EUR tahsilatında
    /// EUR raporunda kur farkı yoktur). Satırın yönünü TL farkı belirler.
    fn balance_with(
        &mut self,
        credit_account: AccountRef,
        debit_account: AccountRef,
    ) -> Result<(), PostingError> {
        let (debit_try, debit_eur) = self.totals(Side::Debit)?;
        let (credit_try, credit_eur) = self.totals(Side::Credit)?;
        let difference = debit_try.checked_sub(credit_try)?;
        if difference.is_zero() {
            return Ok(());
        }
        let (account, side) = if difference.is_negative() {
            (debit_account, Side::Debit)
        } else {
            (credit_account, Side::Credit)
        };
        let eur_difference = debit_eur.checked_sub(credit_eur)?;
        let eur_amount = if !eur_difference.is_zero()
            && eur_difference.is_negative() == difference.is_negative()
        {
            Money::new(eur_difference.amount().abs(), Currency::Eur)?
        } else {
            Money::zero(Currency::Eur)
        };
        let try_amount = Money::new(difference.amount().abs(), Currency::Try)?;
        self.push(
            account,
            side,
            Amounts {
                original: try_amount,
                try_amount,
                eur_amount,
            },
            None,
            None,
        )
    }

    /// Kur farkı satırı: alacak eksikse 646, borç eksikse 656.
    fn balance_with_fx(&mut self) -> Result<(), PostingError> {
        self.balance_with(
            AccountRef::Rule(RuleKey::FxGain),
            AccountRef::Rule(RuleKey::FxLoss),
        )
    }

    /// Borçlanmanın kur farkı satırı: alacak eksikse 646, borç eksikse finansman gideri (780).
    fn balance_with_borrowing_fx(&mut self) -> Result<(), PostingError> {
        self.balance_with(
            AccountRef::Rule(RuleKey::FxGain),
            AccountRef::Rule(RuleKey::LoanFxLoss),
        )
    }

    fn finish(self) -> Result<JournalEntry, PostingError> {
        JournalEntry::new(self.0)
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use rust_decimal::{Decimal, dec};

    use super::*;

    pub fn money(amount: Decimal, currency: Currency) -> Money {
        Money::new(amount, currency).unwrap()
    }

    pub fn tl(amount: Decimal) -> Money {
        money(amount, Currency::Try)
    }

    /// Satırın özeti: (hesap, taraf, TL tutarı, orijinal tutar).
    pub fn summary(entry: &JournalEntry) -> Vec<(AccountRef, Side, Decimal, Money)> {
        entry
            .lines()
            .iter()
            .map(|line| {
                (
                    line.account(),
                    line.side(),
                    line.amounts().try_amount.amount(),
                    line.amounts().original,
                )
            })
            .collect()
    }

    /// Bir hesabın TL bakiyesi (borç − alacak).
    pub fn balance(entries: &[&JournalEntry], account: AccountRef) -> Money {
        let mut total = Money::zero(Currency::Try);
        for line in entries.iter().flat_map(|entry| entry.lines()) {
            if line.account() == account {
                total = total
                    .checked_add(line.debit_try())
                    .and_then(|t| t.checked_sub(line.credit_try()))
                    .unwrap();
            }
        }
        total
    }

    fn lira_line(side: Side, amount: Decimal) -> JournalLine {
        let amount = tl(amount);
        JournalLine::new(
            AccountRef::Rule(RuleKey::Cogs),
            side,
            Amounts {
                original: amount,
                try_amount: amount,
                eur_amount: money(dec!(1), Currency::Eur),
            },
        )
        .unwrap()
    }

    #[test]
    fn rule_keys_round_trip_through_text() {
        for key in RuleKey::ALL {
            assert_eq!(key.as_str().parse::<RuleKey>(), Ok(key));
        }
        assert_eq!(
            "sales.unknown".parse::<RuleKey>(),
            Err(UnknownRuleKey("sales.unknown".to_owned()))
        );
        let codes: Vec<&str> = RuleKey::ALL.iter().map(|k| k.seed_account_code()).collect();
        assert_eq!(
            codes,
            [
                "120", "600", "391", "191", "153", "621", "646", "656", "320", "101", "159", "610",
                "197", "397", "760", "689", "770", "335", "331", "500", "731", "300", "780", "780",
                "780", "690", "692", "590", "591", "570", "580"
            ]
        );
    }

    #[test]
    fn an_unbalanced_entry_cannot_be_built() {
        assert_eq!(
            JournalEntry::new(vec![
                lira_line(Side::Debit, dec!(100)),
                lira_line(Side::Credit, dec!(99.99)),
            ]),
            Err(PostingError::Unbalanced {
                debit: tl(dec!(100)),
                credit: tl(dec!(99.99))
            })
        );
        assert_eq!(
            JournalEntry::new(vec![lira_line(Side::Debit, dec!(100))]),
            Err(PostingError::TooFewLines)
        );
        assert!(
            JournalEntry::new(vec![
                lira_line(Side::Debit, dec!(100)),
                lira_line(Side::Credit, dec!(60)),
                lira_line(Side::Credit, dec!(40)),
            ])
            .is_ok()
        );
    }

    #[test]
    fn a_line_follows_the_database_rules() {
        let account = AccountRef::Rule(RuleKey::SalesRevenue);
        let amounts = |original: Money, try_amount: Decimal, eur: Decimal| Amounts {
            original,
            try_amount: tl(try_amount),
            eur_amount: money(eur, Currency::Eur),
        };
        let eur = |amount| money(amount, Currency::Eur);
        assert_eq!(
            JournalLine::new(
                account,
                Side::Credit,
                amounts(eur(dec!(0)), dec!(0), dec!(0))
            ),
            Err(PostingError::NotPositive)
        );
        assert_eq!(
            JournalLine::new(
                account,
                Side::Credit,
                amounts(eur(dec!(-1)), dec!(50), dec!(-1))
            ),
            Err(PostingError::Negative)
        );
        // TL satırında orijinal = TL; EUR satırında orijinal = EUR karşılığı.
        assert_eq!(
            JournalLine::new(
                account,
                Side::Credit,
                amounts(tl(dec!(10)), dec!(11), dec!(0.2))
            ),
            Err(PostingError::Inconsistent)
        );
        assert_eq!(
            JournalLine::new(
                account,
                Side::Credit,
                amounts(eur(dec!(10)), dec!(500), dec!(9))
            ),
            Err(PostingError::Inconsistent)
        );
        let usd = money(dec!(10), Currency::Usd);
        assert!(JournalLine::new(account, Side::Credit, amounts(usd, dec!(450), dec!(9))).is_ok());
    }

    #[test]
    fn a_reversal_swaps_every_side_and_nets_to_zero() {
        let entry = JournalEntry::new(vec![
            lira_line(Side::Debit, dec!(100)),
            lira_line(Side::Credit, dec!(100)),
        ])
        .unwrap();
        let reversal = entry.reversal();
        assert_eq!(
            reversal
                .lines()
                .iter()
                .map(JournalLine::side)
                .collect::<Vec<_>>(),
            [Side::Credit, Side::Debit]
        );
        assert_eq!(reversal.reversal(), entry);
    }
}
