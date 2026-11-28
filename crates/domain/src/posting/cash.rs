//! Kasa ve banka işlemleri: virman, döviz bozdurma, işletme sahibinin aldığı ve koyduğu para
//! (PLAN.md 6.4).

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::amounts::Amounts;
use crate::{DocumentRates, Money};

/// Aynı para birimindeki iki kasa/banka hesabı arasında aktarım (`money_transfers`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MoneyTransfer {
    pub from_account_id: Uuid,
    pub to_account_id: Uuid,
    pub amount: Money,
    /// Aktarım günü kurları; para birimi tutarınkiyle aynı.
    pub rates: DocumentRates,
}

/// Satırlar: hedef borç / kaynak alacak, aynı tutar ve günün kuruyla.
impl Post for MoneyTransfer {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if self.from_account_id == self.to_account_id {
            return Err(PostingError::SameAccount);
        }
        let amounts = self.rates.amounts(self.amount)?;
        let mut lines = Lines::default();
        lines.push(
            AccountRef::MoneyAccount(self.to_account_id),
            Side::Debit,
            amounts,
            None,
            None,
        )?;
        lines.push(
            AccountRef::MoneyAccount(self.from_account_id),
            Side::Credit,
            amounts,
            None,
            None,
        )?;
        lines.finish()
    }
}

/// Döviz bozdurma: bir hesaptan döviz satılır, karşılığı başka para biriminde başka hesaba
/// girer (ör. 1.000 EUR satıldı, 51.000 TL alındı). Tek işlemdir; kur farkı kendiliğinden
/// oluşur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CurrencyExchange {
    pub from_account_id: Uuid,
    /// Satılan dövizin tutarı ve defter değeri: kaynak hesapta bu tutarın TL ve EUR karşılığı
    /// (sunucu hesabın bakiyesinden orantılı hesaplar). Kur farkı bu değere göre çıkar.
    pub sold: Amounts,
    pub to_account_id: Uuid,
    /// Alınan tutar.
    pub received: Money,
    /// Bozdurma günü kurları; para birimi alınan tutarınkiyle aynı.
    pub rates: DocumentRates,
}

/// Satırlar: alınan hesap borç (günün kuruyla) / satılan hesap alacak (defter değeriyle);
/// fark 646 ya da 656. EUR karşılığı tahsilattaki gibi: fark aynı yöndeyse yazılır.
impl Post for CurrencyExchange {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if self.from_account_id == self.to_account_id {
            return Err(PostingError::SameAccount);
        }
        if self.sold.original.currency() == self.received.currency() {
            return Err(PostingError::SameCurrency);
        }
        let mut lines = Lines::default();
        lines.push(
            AccountRef::MoneyAccount(self.to_account_id),
            Side::Debit,
            self.rates.amounts(self.received)?,
            None,
            None,
        )?;
        lines.push(
            AccountRef::MoneyAccount(self.from_account_id),
            Side::Credit,
            self.sold,
            None,
            None,
        )?;
        lines.balance_with_fx()?;
        lines.finish()
    }
}

/// İşletme sahibinin parası (`owner_movements`). Gider değildir; 331'de izlenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OwnerDirection {
    /// Sahip kasadan para aldı: 331 borç / kasa alacak.
    Withdrawal,
    /// Sahip kasaya para koydu: kasa borç / 331 alacak.
    Deposit,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OwnerMovement {
    pub money_account_id: Uuid,
    pub direction: OwnerDirection,
    pub amount: Money,
    /// İşlem günü kurları; para birimi tutarınkiyle aynı.
    pub rates: DocumentRates,
}

impl Post for OwnerMovement {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let amounts = self.rates.amounts(self.amount)?;
        let owner = AccountRef::Rule(RuleKey::OwnerCurrent);
        let money = AccountRef::MoneyAccount(self.money_account_id);
        let (debit, credit) = match self.direction {
            OwnerDirection::Withdrawal => (owner, money),
            OwnerDirection::Deposit => (money, owner),
        };
        let mut lines = Lines::default();
        lines.push(debit, Side::Debit, amounts, None, None)?;
        lines.push(credit, Side::Credit, amounts, None, None)?;
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::Currency;
    use crate::posting::tests::{money, summary, tl};

    fn account(n: u128) -> Uuid {
        Uuid::from_u128(0xA00 + n)
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    #[test]
    fn a_transfer_moves_the_same_amount() {
        let entry = MoneyTransfer {
            from_account_id: account(1),
            to_account_id: account(2),
            amount: eur(dec!(500)),
            rates: DocumentRates::new(Currency::Eur, dec!(51), dec!(51)).unwrap(),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(account(2)),
                    Side::Debit,
                    dec!(25500),
                    eur(dec!(500))
                ),
                (
                    AccountRef::MoneyAccount(account(1)),
                    Side::Credit,
                    dec!(25500),
                    eur(dec!(500))
                ),
            ]
        );
        let same = MoneyTransfer {
            from_account_id: account(1),
            to_account_id: account(1),
            amount: eur(dec!(1)),
            rates: DocumentRates::new(Currency::Eur, dec!(51), dec!(51)).unwrap(),
        };
        assert_eq!(same.post(), Err(PostingError::SameAccount));
    }

    #[test]
    fn selling_euros_books_the_difference_to_their_book_value() {
        // Hesapta 50'den duran 1.000 EUR (50.000 TL) 51.000 TL'ye bozduruldu.
        let entry = CurrencyExchange {
            from_account_id: account(1),
            sold: DocumentRates::new(Currency::Eur, dec!(50), dec!(50))
                .unwrap()
                .amounts(eur(dec!(1000)))
                .unwrap(),
            to_account_id: account(2),
            received: tl(dec!(51000)),
            rates: DocumentRates::lira(dec!(51)).unwrap(),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(account(2)),
                    Side::Debit,
                    dec!(51000),
                    tl(dec!(51000))
                ),
                (
                    AccountRef::MoneyAccount(account(1)),
                    Side::Credit,
                    dec!(50000),
                    eur(dec!(1000))
                ),
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
            ]
        );
        // EUR raporunda: 51.000 TL / 51 = 1.000 EUR girdi, 1.000 EUR çıktı; kur farkı yok.
        assert!(entry.lines()[2].amounts().eur_amount.is_zero());
    }

    #[test]
    fn a_bank_rate_below_book_value_is_an_fx_loss() {
        let entry = CurrencyExchange {
            from_account_id: account(1),
            sold: DocumentRates::new(Currency::Eur, dec!(50), dec!(50))
                .unwrap()
                .amounts(eur(dec!(1000)))
                .unwrap(),
            to_account_id: account(2),
            received: tl(dec!(49800)),
            rates: DocumentRates::lira(dec!(50.5)).unwrap(),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry)[2],
            (
                AccountRef::Rule(RuleKey::FxLoss),
                Side::Debit,
                dec!(200),
                tl(dec!(200))
            )
        );
        // EUR: 49.800 / 50,5 = 986,14 girdi, 1.000 çıktı: 13,86 EUR kayıp.
        assert_eq!(entry.lines()[2].amounts().eur_amount, eur(dec!(13.86)));
    }

    #[test]
    fn the_owner_takes_and_brings_money() {
        let cash = account(9);
        let lira = DocumentRates::lira(dec!(50)).unwrap();
        let taken = OwnerMovement {
            money_account_id: cash,
            direction: OwnerDirection::Withdrawal,
            amount: tl(dec!(5000)),
            rates: lira,
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&taken),
            vec![
                (
                    AccountRef::Rule(RuleKey::OwnerCurrent),
                    Side::Debit,
                    dec!(5000),
                    tl(dec!(5000))
                ),
                (
                    AccountRef::MoneyAccount(cash),
                    Side::Credit,
                    dec!(5000),
                    tl(dec!(5000))
                ),
            ]
        );
        let brought = OwnerMovement {
            money_account_id: cash,
            direction: OwnerDirection::Deposit,
            amount: tl(dec!(5000)),
            rates: lira,
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&brought),
            vec![
                (
                    AccountRef::MoneyAccount(cash),
                    Side::Debit,
                    dec!(5000),
                    tl(dec!(5000))
                ),
                (
                    AccountRef::Rule(RuleKey::OwnerCurrent),
                    Side::Credit,
                    dec!(5000),
                    tl(dec!(5000))
                ),
            ]
        );
    }

    proptest! {
        #[test]
        fn every_exchange_is_balanced(
            sold in 1_i64..100_000_000,
            book_rate in 1_000_000_i64..100_000_000,
            received in 1_i64..10_000_000_000,
            eur_rate in 1_000_000_i64..100_000_000,
            sell_usd in any::<bool>(),
        ) {
            let sold_currency = if sell_usd { Currency::Usd } else { Currency::Eur };
            let book = DocumentRates::new(sold_currency, Decimal::new(book_rate, 6), Decimal::new(eur_rate, 6)).unwrap();
            let exchange = CurrencyExchange {
                from_account_id: account(1),
                sold: book.amounts(money(Decimal::new(sold, 2), sold_currency)).unwrap(),
                to_account_id: account(2),
                received: tl(Decimal::new(received, 2)),
                rates: DocumentRates::lira(Decimal::new(eur_rate, 6)).unwrap(),
            };
            let entry = exchange.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
        }
    }
}
