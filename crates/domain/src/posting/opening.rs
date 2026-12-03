//! Açılış fişi: geçiş günü bakiyeleri (PLAN.md 4.4).

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::amounts::Amounts;
use crate::{DocumentRates, Money};

/// Bir kaydın (kasa/banka hesabı, cari, parti) açılış bakiyesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningBalance {
    /// Kasa/banka hesabı, cari ya da parti kimliği.
    pub id: Uuid,
    /// Bakiye: kendi para biriminde ve açılış kuruyla TL ve EUR karşılığı. Eksi bakiye ters
    /// tarafa yazılır (ör. fazla ödemiş müşteri 120 alacak).
    pub amounts: Amounts,
}

/// Hesap planındaki bir hesabın açılış bakiyesi (müşavirin mizanından; aktarım dosyasının
/// "Diğer bakiyeler" sayfası).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningAccount {
    /// `accounts.id`.
    pub account_id: Uuid,
    /// Bakiyenin tarafı.
    pub side: Side,
    pub amounts: Amounts,
}

/// Geçiş günü bakiyeleri. Cari bakiyeler para birimi bazında, her açık kalem ayrı da
/// verilebilir (`opening_items`): kalem sonradan tahsilatla bu değerle kapanır.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct OpeningBalances {
    /// Kasa ve banka hesapları (borç).
    pub money: Vec<OpeningBalance>,
    /// Müşteri bakiyeleri, 120 (borç).
    pub receivables: Vec<OpeningBalance>,
    /// Tedarikçi bakiyeleri, 320 (alacak).
    pub payables: Vec<OpeningBalance>,
    /// Personele borçlar, 335 (alacak).
    pub employees: Vec<OpeningBalance>,
    /// Portföydeki çekler, 101 (borç). `id` çekin kimliğidir; satıra yazılmaz.
    pub cheques: Vec<OpeningBalance>,
    /// Açılış partileri, 153 (borç): `miktar × birim maliyet` (tahmini maliyet dahil).
    pub stock: Vec<OpeningBalance>,
    /// Devam eden banka kredilerinin kalan anaparası, `loan.principal` (alacak). `id` kredinin
    /// kimliğidir; satıra yazılmaz.
    pub loans: Vec<OpeningBalance>,
    /// Öteki bilanço hesapları.
    pub accounts: Vec<OpeningAccount>,
}

/// Satırlar: her bakiye kendi hesabına; borç ve alacak farkı karşı hesaba (`opening.equity`,
/// başlangıçta 500 Sermaye; müşavir değiştirebilir). Borç fazlaysa karşı hesap alacak,
/// alacak fazlaysa borç.
impl Post for OpeningBalances {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let mut lines = Lines::default();
        for balance in &self.money {
            lines.push_signed(
                AccountRef::MoneyAccount(balance.id),
                Side::Debit,
                balance.amounts,
                None,
                None,
            )?;
        }
        let parties = [
            (&self.receivables, RuleKey::SalesReceivable, Side::Debit),
            (&self.payables, RuleKey::PurchasePayable, Side::Credit),
            (&self.employees, RuleKey::PayrollPayable, Side::Credit),
        ];
        for (balances, key, side) in parties {
            for balance in balances {
                lines.push_signed(
                    AccountRef::Rule(key),
                    side,
                    balance.amounts,
                    Some(balance.id),
                    None,
                )?;
            }
        }
        for balance in &self.cheques {
            lines.push_signed(
                AccountRef::Rule(RuleKey::ChequesReceived),
                Side::Debit,
                balance.amounts,
                None,
                None,
            )?;
        }
        for balance in &self.stock {
            lines.push_signed(
                AccountRef::Rule(RuleKey::StockGoods),
                Side::Debit,
                balance.amounts,
                None,
                Some(balance.id),
            )?;
        }
        for balance in &self.loans {
            lines.push_signed(
                AccountRef::Rule(RuleKey::LoanPrincipal),
                Side::Credit,
                balance.amounts,
                None,
                None,
            )?;
        }
        for account in &self.accounts {
            lines.push_signed(
                AccountRef::Account(account.account_id),
                account.side,
                account.amounts,
                None,
                None,
            )?;
        }
        if lines.0.is_empty() {
            return Err(PostingError::NoLines);
        }
        let equity = AccountRef::Rule(RuleKey::OpeningEquity);
        lines.balance_with(equity, equity)?;
        lines.finish()
    }
}

/// Yazılmış bir açık kalemin düzeltmesi: kalemin para birimi ya da tutarı yanlış girilmiş, ya
/// da kalem hiç olmamalıydı. Açılış fişi değişmez; bu fiş kalemin eski cari satırını ters
/// tarafa yazar, yeni değeri kendi tarafına yazar. Fark açılış hesabına (`opening.equity`)
/// gider: açılış baştan doğru yazılmış gibi olur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningItemChange {
    pub party_id: Uuid,
    /// Kalemin cari hesabı: alacakta `SalesReceivable`, borçta `PurchasePayable`.
    pub account: RuleKey,
    /// Kalemin hesaptaki tarafı: alacak kalemi borç, borç kalemi alacak.
    pub side: Side,
    /// Kalemin defterdeki eski değeri.
    pub old: Amounts,
    /// Yeni değeri; kalem siliniyorsa yok.
    pub new: Option<Amounts>,
}

impl Post for OpeningItemChange {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let account = AccountRef::Rule(self.account);
        let mut lines = Lines::default();
        lines.push(
            account,
            self.side.opposite(),
            self.old,
            Some(self.party_id),
            None,
        )?;
        if let Some(new) = self.new {
            lines.push(account, self.side, new, Some(self.party_id), None)?;
        }
        if lines.0.is_empty() {
            return Err(PostingError::NoLines);
        }
        let equity = AccountRef::Rule(RuleKey::OpeningEquity);
        lines.balance_with(equity, equity)?;
        lines.finish()
    }
}

/// Geçiş öncesi kaydı (eski programdan): şirketin kuruluşundan geçiş gününe kadarki bir gelir
/// tablosu kalemi (maaş, prim, masraf) eski tarihiyle deftere girer. Karşı hesap açılış hesabıdır
/// (`opening.equity`): kaydın ödemesi kasa ve banka açılış bakiyelerinin içindedir, ödenmemişse
/// açılışın açık kalemlerindedir. Kasa, banka ve cari bakiyeleri değişmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BeforeOpening {
    /// Gelir tablosu hesabı: gider kategorisinin hesabı ya da maaş gideri.
    pub account: AccountRef,
    /// Hesabın yazıldığı taraf: gider borç.
    pub side: Side,
    /// Kaydın tarihindeki kurlar.
    pub rates: DocumentRates,
    pub amount: Money,
}

/// Satırlar: hesap `side` tarafına, açılış hesabı karşı tarafa; ikisi aynı tutarla.
impl Post for BeforeOpening {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let amounts = self.rates.amounts(self.amount)?;
        let mut lines = Lines::default();
        lines.push(self.account, self.side, amounts, None, None)?;
        lines.push(
            AccountRef::Rule(RuleKey::OpeningEquity),
            self.side.opposite(),
            amounts,
            None,
            None,
        )?;
        lines.finish()
    }
}

/// Geçiş öncesi satış (eski programın faturası): satış eski tarihiyle deftere girer. Satış KDV
/// hariç tutarıyla 600 alacak, açılış hesabı (`opening.equity`) borç. Satılan malın tahmini
/// maliyeti verilirse 621 borç, açılış hesabı alacak. Alacak (120), kasa, banka ve stok (153)
/// açılış bakiyelerinin içindedir; değişmez. KDV o dönemde ödenmiştir, deftere girmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SaleBeforeOpening {
    /// Faturanın tarihindeki kurlar.
    pub rates: DocumentRates,
    /// KDV hariç satış, faturanın para biriminde.
    pub revenue: Money,
    /// Satılan malın tahmini maliyeti, faturanın para biriminde; bilinmiyorsa yok.
    pub cost: Option<Money>,
}

impl Post for SaleBeforeOpening {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let equity = AccountRef::Rule(RuleKey::OpeningEquity);
        let revenue = self.rates.amounts(self.revenue)?;
        let mut lines = Lines::default();
        lines.push(
            AccountRef::Rule(RuleKey::SalesRevenue),
            Side::Credit,
            revenue,
            None,
            None,
        )?;
        lines.push(equity, Side::Debit, revenue, None, None)?;
        if let Some(cost) = self.cost {
            let cost = self.rates.amounts(cost)?;
            lines.push(
                AccountRef::Rule(RuleKey::Cogs),
                Side::Debit,
                cost,
                None,
                None,
            )?;
            lines.push(equity, Side::Credit, cost, None, None)?;
        }
        if lines.0.is_empty() {
            return Err(PostingError::NoLines);
        }
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::posting::tests::{money, summary, tl};
    use crate::{Currency, DocumentRates, Money};

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn at50(amount: Money) -> Amounts {
        let rates = match amount.currency() {
            Currency::Try => DocumentRates::lira(dec!(50)),
            currency => DocumentRates::new(currency, dec!(50), dec!(50)),
        };
        rates.unwrap().amounts(amount).unwrap()
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn balance(n: u128, amount: Money) -> OpeningBalance {
        OpeningBalance {
            id: id(n),
            amounts: at50(amount),
        }
    }

    #[test]
    fn the_opening_entry_balances_against_equity() {
        let opening = OpeningBalances {
            money: vec![balance(1, tl(dec!(10000))), balance(2, eur(dec!(2000)))],
            receivables: vec![balance(3, eur(dec!(4200)))],
            payables: vec![balance(4, eur(dec!(1000)))],
            employees: Vec::new(),
            cheques: Vec::new(),
            stock: vec![balance(5, eur(dec!(588)))],
            loans: Vec::new(),
            accounts: Vec::new(),
        };
        let entry = opening.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(id(1)),
                    Side::Debit,
                    dec!(10000),
                    tl(dec!(10000))
                ),
                (
                    AccountRef::MoneyAccount(id(2)),
                    Side::Debit,
                    dec!(100000),
                    eur(dec!(2000))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Debit,
                    dec!(210000),
                    eur(dec!(4200))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(50000),
                    eur(dec!(1000))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(29400),
                    eur(dec!(588))
                ),
                // 349.400 − 50.000
                (
                    AccountRef::Rule(RuleKey::OpeningEquity),
                    Side::Credit,
                    dec!(299400),
                    tl(dec!(299400))
                ),
            ]
        );
        assert_eq!(entry.lines()[2].party_id(), Some(id(3)));
        assert_eq!(entry.lines()[3].party_id(), Some(id(4)));
        assert_eq!(entry.lines()[4].lot_id(), Some(id(5)));
    }

    #[test]
    fn loans_and_other_accounts_take_their_sides() {
        let vat = Uuid::from_u128(191);
        let opening = OpeningBalances {
            money: vec![balance(1, tl(dec!(1000)))],
            cheques: vec![balance(6, tl(dec!(500)))],
            loans: vec![balance(7, tl(dec!(800)))],
            accounts: vec![OpeningAccount {
                account_id: vat,
                side: Side::Credit,
                amounts: at50(tl(dec!(300))),
            }],
            ..OpeningBalances::default()
        };
        let entry = opening.post().unwrap();
        let side_of = |account: AccountRef| {
            entry
                .lines()
                .iter()
                .find(|line| line.account() == account)
                .map(|line| (line.debit_try().amount(), line.credit_try().amount()))
                .unwrap()
        };
        assert_eq!(
            side_of(AccountRef::Rule(RuleKey::ChequesReceived)),
            (dec!(500), dec!(0))
        );
        assert_eq!(
            side_of(AccountRef::Rule(RuleKey::LoanPrincipal)),
            (dec!(0), dec!(800))
        );
        assert_eq!(side_of(AccountRef::Account(vat)), (dec!(0), dec!(300)));
        // 1.000 + 500 borç; 800 + 300 alacak: açılış hesabı 400 alacak.
        assert_eq!(
            side_of(AccountRef::Rule(RuleKey::OpeningEquity)),
            (dec!(0), dec!(400))
        );
    }

    #[test]
    fn a_customer_in_credit_goes_to_the_credit_side() {
        let opening = OpeningBalances {
            money: vec![balance(1, tl(dec!(1000)))],
            receivables: vec![OpeningBalance {
                id: id(3),
                amounts: at50(tl(dec!(1500))).negate(),
            }],
            ..OpeningBalances::default()
        };
        let entry = opening.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(id(1)),
                    Side::Debit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(1500),
                    tl(dec!(1500))
                ),
                (
                    AccountRef::Rule(RuleKey::OpeningEquity),
                    Side::Debit,
                    dec!(500),
                    tl(dec!(500))
                ),
            ]
        );
    }

    #[test]
    fn an_empty_opening_is_refused() {
        assert_eq!(
            OpeningBalances::default().post(),
            Err(PostingError::NoLines)
        );
    }

    #[test]
    fn a_corrected_item_swaps_its_party_line_and_sends_the_difference_to_equity() {
        // 510,40 "TRY" yazılmış borç aslında 510,40 EUR: 320 TL'de kapanır, EUR'da açılır.
        let entry = OpeningItemChange {
            party_id: id(4),
            account: RuleKey::PurchasePayable,
            side: Side::Credit,
            old: at50(tl(dec!(510.40))),
            new: Some(at50(eur(dec!(510.40)))),
        }
        .post()
        .unwrap();
        let payable = AccountRef::Rule(RuleKey::PurchasePayable);
        assert_eq!(
            summary(&entry),
            vec![
                (payable, Side::Debit, dec!(510.40), tl(dec!(510.40))),
                (payable, Side::Credit, dec!(25520.00), eur(dec!(510.40))),
                // 25.520,00 − 510,40
                (
                    AccountRef::Rule(RuleKey::OpeningEquity),
                    Side::Debit,
                    dec!(25009.60),
                    tl(dec!(25009.60))
                ),
            ]
        );
        assert!(
            entry.lines()[..2]
                .iter()
                .all(|line| line.party_id() == Some(id(4)))
        );
        assert_eq!(entry.total_debit(), entry.total_credit());
    }

    #[test]
    fn a_removed_item_is_taken_back_against_equity() {
        let entry = OpeningItemChange {
            party_id: id(3),
            account: RuleKey::SalesReceivable,
            side: Side::Debit,
            old: at50(eur(dec!(200))),
            new: None,
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(10000),
                    eur(dec!(200))
                ),
                (
                    AccountRef::Rule(RuleKey::OpeningEquity),
                    Side::Debit,
                    dec!(10000),
                    tl(dec!(10000))
                ),
            ]
        );
    }

    fn arbitrary_balances(currency: Currency) -> impl Strategy<Value = Vec<OpeningBalance>> {
        proptest::collection::vec(
            (-100_000_000_i64..100_000_000, 1_000_000_i64..100_000_000),
            0..4,
        )
        .prop_map(move |raw| {
            raw.into_iter()
                .enumerate()
                .map(|(n, (amount, rate))| {
                    let rate = Decimal::new(rate, 6);
                    let rates = match currency {
                        Currency::Try => DocumentRates::lira(rate),
                        _ => DocumentRates::new(currency, rate, rate),
                    }
                    .unwrap();
                    OpeningBalance {
                        id: id(n as u128),
                        amounts: rates
                            .amounts(money(Decimal::new(amount, 2), currency))
                            .unwrap(),
                    }
                })
                .collect()
        })
    }

    #[test]
    fn a_cost_before_the_opening_is_set_against_equity() {
        let salary = AccountRef::Account(id(0x770));
        let entry = BeforeOpening {
            account: salary,
            side: Side::Debit,
            rates: DocumentRates::lira(dec!(50)).unwrap(),
            amount: tl(dec!(138088)),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (salary, Side::Debit, dec!(138088), tl(dec!(138088))),
                (
                    AccountRef::Rule(RuleKey::OpeningEquity),
                    Side::Credit,
                    dec!(138088),
                    tl(dec!(138088))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].amounts().eur_amount, eur(dec!(2761.76)));
        assert!(entry.lines().iter().all(|line| line.party_id().is_none()));
    }

    #[test]
    fn a_foreign_cost_before_the_opening_keeps_its_currency() {
        let entry = BeforeOpening {
            account: AccountRef::Account(id(0x770)),
            side: Side::Debit,
            rates: DocumentRates::new(Currency::Usd, dec!(42.5), dec!(50)).unwrap(),
            amount: money(dec!(13), Currency::Usd),
        }
        .post()
        .unwrap();
        let line = entry.lines()[1];
        assert_eq!(line.side(), Side::Credit);
        assert_eq!(line.amounts().original, money(dec!(13), Currency::Usd));
        assert_eq!(line.amounts().try_amount, tl(dec!(552.50)));
    }

    #[test]
    fn a_sale_before_the_opening_books_revenue_and_estimated_cost_against_equity() {
        let entry = SaleBeforeOpening {
            rates: DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap(),
            revenue: eur(dec!(1000)),
            cost: Some(eur(dec!(533))),
        }
        .post()
        .unwrap();
        let equity = AccountRef::Rule(RuleKey::OpeningEquity);
        assert_eq!(
            summary(&entry),
            [
                (
                    AccountRef::Rule(RuleKey::SalesRevenue),
                    Side::Credit,
                    dec!(50000.00),
                    eur(dec!(1000))
                ),
                (equity, Side::Debit, dec!(50000.00), eur(dec!(1000))),
                (
                    AccountRef::Rule(RuleKey::Cogs),
                    Side::Debit,
                    dec!(26650.00),
                    eur(dec!(533))
                ),
                (equity, Side::Credit, dec!(26650.00), eur(dec!(533))),
            ]
        );
        assert_eq!(entry.total_debit(), entry.total_credit());
    }

    #[test]
    fn a_sale_before_the_opening_without_a_known_cost_books_only_revenue() {
        let entry = SaleBeforeOpening {
            rates: DocumentRates::lira(dec!(50)).unwrap(),
            revenue: tl(dec!(10000)),
            cost: None,
        }
        .post()
        .unwrap();
        assert_eq!(entry.lines().len(), 2);
        assert_eq!(entry.lines()[0].amounts().eur_amount, eur(dec!(200)));
    }

    proptest! {
        #[test]
        fn every_opening_entry_is_balanced(
            money in arbitrary_balances(Currency::Try),
            receivables in arbitrary_balances(Currency::Eur),
            payables in arbitrary_balances(Currency::Usd),
            stock in arbitrary_balances(Currency::Eur),
        ) {
            let opening = OpeningBalances { money, receivables, payables, stock, ..OpeningBalances::default() };
            match opening.post() {
                Ok(entry) => prop_assert_eq!(entry.total_debit(), entry.total_credit()),
                Err(PostingError::NoLines) => {}
                Err(error) => prop_assert!(false, "{error}"),
            }
        }
    }
}
