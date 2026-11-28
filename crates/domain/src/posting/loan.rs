//! Kredi: kullandırım ve taksit ödemesi (Faz 5 3.4).
//!
//! Anapara `loan.principal` (300 Banka Kredileri), faiz `loan.interest` (780 Finansman
//! Giderleri), BSMV ve masraflar `loan.charges` (varsayılan yine 780) hesabında izlenir.
//! Dövizli kredide satırlar kredinin para birimi ve döviz tutarıyla yazılır; dönem sonu
//! değerlemesi bu satırları para birimine göre bulur.
//!
//! Anaparanın defter değeri kullandırım günü kurudur. Ödemede anapara bu değerle kapanır, banka
//! hesabından çıkan para ise ödeme günü kuruyla; aradaki fark kur farkıdır ve tahsilattaki gibi
//! (`settlement`) satırlar yan yana yazılınca kendiliğinden çıkar. Kur kârı 646'ya, kur zararı
//! KKTC Tek Düzen Hesap Planı Kılavuzu gereği 656'ya değil finansman giderine
//! (`loan.fx_loss`, 780) yazılır.

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::amounts::Amounts;
use crate::{DocumentRates, Money};

/// Kullandırım: kredinin bankadan kasa/banka hesabına girmesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoanDisbursement {
    /// Paranın girdiği kasa/banka hesabı (`money_accounts.id`).
    pub money_account_id: Uuid,
    /// Kredi tutarı (anapara), kredinin para biriminde.
    pub principal: Money,
    /// Bankanın kullandırımda kestiği masraf (tahsis ücreti, dosya masrafı); yoksa sıfır.
    pub fee: Money,
    /// Kullandırım günü kurları; para birimi kredininkiyle aynı.
    pub rates: DocumentRates,
}

/// Satırlar: kasa/banka borç (anapara − masraf), `loan.charges` borç (masraf),
/// `loan.principal` alacak (anapara). Hesaba giren tutarın TL ve EUR karşılığı da anaparadan
/// masraf düşülerek bulunur: yuvarlama farkı kalmaz.
impl Post for LoanDisbursement {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if self.fee.is_negative() {
            return Err(PostingError::Negative);
        }
        let principal = self.rates.amounts(self.principal)?;
        let fee = self.rates.amounts(self.fee)?;
        let received = principal.checked_sub(fee)?;
        if received.original.is_negative() || received.original.is_zero() {
            return Err(PostingError::NotPositive);
        }
        let mut lines = Lines::default();
        lines.push(
            AccountRef::MoneyAccount(self.money_account_id),
            Side::Debit,
            received,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::LoanCharges),
            Side::Debit,
            fee,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::LoanPrincipal),
            Side::Credit,
            principal,
            None,
            None,
        )?;
        lines.finish()
    }
}

/// Taksit ödemesi ya da erken kapama.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LoanRepayment {
    /// Paranın çıktığı kasa/banka hesabı (`money_accounts.id`).
    pub money_account_id: Uuid,
    /// Ödenen anapara ve defterdeki TL ile EUR değeri: kalan anaparanın bu ödemeye düşen kısmı,
    /// kullandırım kuruyla (sunucu kalan anaparadan orantılı bulur; kalanın tamamı ödeniyorsa
    /// kalanın kendisi). Taksitte anapara yoksa (ödemesiz dönem) sıfır.
    pub principal: Amounts,
    pub interest: Money,
    /// BSMV, masraf, erken kapama komisyonu.
    pub charges: Money,
    /// Ödeme günü kurları; para birimi kredininkiyle aynı.
    pub rates: DocumentRates,
}

/// Satırlar: `loan.principal` borç (defter değeriyle), `loan.interest` borç (faiz),
/// `loan.charges` borç (masraf), kasa/banka alacak (ödenen toplam, günün kuruyla). Anaparanın
/// günün kuruyla değeri defter değerinden büyükse borç eksik kalır, kur zararı finansman
/// giderine (`loan.fx_loss`, 780) borçlanır; küçükse 646 (kur kârı) alacaklanır. EUR kredide EUR
/// karşılığında fark yoktur.
impl Post for LoanRepayment {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if [self.principal.original, self.interest, self.charges]
            .into_iter()
            .any(Money::is_negative)
        {
            return Err(PostingError::Negative);
        }
        let principal_today = self.rates.amounts(self.principal.original)?;
        let interest = self.rates.amounts(self.interest)?;
        let charges = self.rates.amounts(self.charges)?;
        let paid = principal_today
            .checked_add(interest)?
            .checked_add(charges)?;
        if paid.original.is_zero() {
            return Err(PostingError::NotPositive);
        }
        let mut lines = Lines::default();
        lines.push(
            AccountRef::Rule(RuleKey::LoanPrincipal),
            Side::Debit,
            self.principal,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::LoanInterest),
            Side::Debit,
            interest,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::LoanCharges),
            Side::Debit,
            charges,
            None,
            None,
        )?;
        lines.push(
            AccountRef::MoneyAccount(self.money_account_id),
            Side::Credit,
            paid,
            None,
            None,
        )?;
        lines.balance_with_borrowing_fx()?;
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::Currency;
    use crate::posting::tests::{balance, money, summary, tl};

    fn bank() -> Uuid {
        Uuid::from_u128(0xBA)
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn eur_at(rate: Decimal) -> DocumentRates {
        DocumentRates::new(Currency::Eur, rate, rate).unwrap()
    }

    fn rule(key: RuleKey) -> AccountRef {
        AccountRef::Rule(key)
    }

    #[test]
    fn a_disbursement_books_the_debt_and_the_fee() {
        let entry = LoanDisbursement {
            money_account_id: bank(),
            principal: tl(dec!(100000)),
            fee: tl(dec!(1000)),
            rates: DocumentRates::lira(dec!(50)).unwrap(),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Debit,
                    dec!(99000),
                    tl(dec!(99000))
                ),
                (
                    rule(RuleKey::LoanCharges),
                    Side::Debit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
                (
                    rule(RuleKey::LoanPrincipal),
                    Side::Credit,
                    dec!(100000),
                    tl(dec!(100000))
                ),
            ]
        );
        let without_fee = LoanDisbursement {
            money_account_id: bank(),
            principal: eur(dec!(10000)),
            fee: eur(dec!(0)),
            rates: eur_at(dec!(50)),
        }
        .post()
        .unwrap();
        assert_eq!(without_fee.lines().len(), 2);
        assert_eq!(
            balance(&[&without_fee], rule(RuleKey::LoanPrincipal)),
            tl(dec!(-500000))
        );
    }

    #[test]
    fn a_fee_larger_than_the_loan_is_refused() {
        let disbursement = LoanDisbursement {
            money_account_id: bank(),
            principal: tl(dec!(100)),
            fee: tl(dec!(100)),
            rates: DocumentRates::lira(dec!(50)).unwrap(),
        };
        assert_eq!(disbursement.post(), Err(PostingError::NotPositive));
        let negative = LoanDisbursement {
            fee: tl(dec!(-1)),
            ..disbursement
        };
        assert_eq!(negative.post(), Err(PostingError::Negative));
    }

    #[test]
    fn a_lira_installment_has_no_exchange_difference() {
        let rates = DocumentRates::lira(dec!(50)).unwrap();
        let entry = LoanRepayment {
            money_account_id: bank(),
            principal: rates.amounts(tl(dec!(8000))).unwrap(),
            interest: tl(dec!(1000)),
            charges: tl(dec!(50)),
            rates,
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    rule(RuleKey::LoanPrincipal),
                    Side::Debit,
                    dec!(8000),
                    tl(dec!(8000))
                ),
                (
                    rule(RuleKey::LoanInterest),
                    Side::Debit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
                (
                    rule(RuleKey::LoanCharges),
                    Side::Debit,
                    dec!(50),
                    tl(dec!(50))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(9050),
                    tl(dec!(9050))
                ),
            ]
        );
    }

    #[test]
    fn a_euro_installment_paid_at_a_higher_rate_books_an_exchange_loss() {
        // 10.000 EUR 50'den kullandırıldı (500.000 TL). 1.000 EUR anapara + 100 EUR faiz 52'den
        // ödendi: banka 57.200 TL alacak; anapara 50.000 TL (defter), faiz 5.200 TL; fark
        // 2.000 TL kur zararı.
        let open = eur_at(dec!(50)).amounts(eur(dec!(10000))).unwrap();
        let entry = LoanRepayment {
            money_account_id: bank(),
            principal: open.portion(eur(dec!(1000))).unwrap(),
            interest: eur(dec!(100)),
            charges: eur(dec!(0)),
            rates: eur_at(dec!(52)),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    rule(RuleKey::LoanPrincipal),
                    Side::Debit,
                    dec!(50000),
                    eur(dec!(1000))
                ),
                (
                    rule(RuleKey::LoanInterest),
                    Side::Debit,
                    dec!(5200),
                    eur(dec!(100))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(57200),
                    eur(dec!(1100))
                ),
                (
                    rule(RuleKey::LoanFxLoss),
                    Side::Debit,
                    dec!(2000),
                    tl(dec!(2000))
                ),
            ]
        );
        // EUR raporunda kur farkı yoktur.
        assert!(entry.lines()[3].amounts().eur_amount.is_zero());
    }

    #[test]
    fn a_euro_installment_paid_at_a_lower_rate_books_an_exchange_gain() {
        let open = eur_at(dec!(50)).amounts(eur(dec!(10000))).unwrap();
        let entry = LoanRepayment {
            money_account_id: bank(),
            principal: open.portion(eur(dec!(2500))).unwrap(),
            interest: eur(dec!(0)),
            charges: eur(dec!(10)),
            rates: eur_at(dec!(49)),
        }
        .post()
        .unwrap();
        assert_eq!(balance(&[&entry], rule(RuleKey::FxGain)), tl(dec!(-2500)));
        assert_eq!(
            balance(&[&entry], AccountRef::MoneyAccount(bank())),
            tl(dec!(-122990))
        );
    }

    #[test]
    fn an_interest_only_installment_has_no_principal_line() {
        let rates = DocumentRates::lira(dec!(50)).unwrap();
        let entry = LoanRepayment {
            money_account_id: bank(),
            principal: Amounts::zero(Currency::Try),
            interest: tl(dec!(1200)),
            charges: tl(dec!(0)),
            rates,
        }
        .post()
        .unwrap();
        assert_eq!(entry.lines().len(), 2);
        let nothing = LoanRepayment {
            interest: tl(dec!(0)),
            ..LoanRepayment {
                money_account_id: bank(),
                principal: Amounts::zero(Currency::Try),
                interest: tl(dec!(0)),
                charges: tl(dec!(0)),
                rates,
            }
        };
        assert_eq!(nothing.post(), Err(PostingError::NotPositive));
    }

    #[test]
    fn the_currencies_must_match_the_rates() {
        let entry = LoanRepayment {
            money_account_id: bank(),
            principal: Amounts::zero(Currency::Eur),
            interest: tl(dec!(10)),
            charges: eur(dec!(0)),
            rates: eur_at(dec!(50)),
        };
        assert!(matches!(entry.post(), Err(PostingError::Rates(_))));
    }

    proptest! {
        /// Her ödeme dengelidir; kur farkı anaparanın bugünkü değeri ile defter değeri arasındaki
        /// farka eşittir.
        #[test]
        fn a_repayment_balances_and_the_difference_is_the_principal_revaluation(
            principal in 1i64..100_000_000,
            paid in 1i64..100_000_000,
            interest in 0i64..10_000_000,
            booked_rate in 1i64..10_000_000,
            today_rate in 1i64..10_000_000,
        ) {
            let paid = paid.min(principal);
            let open = eur_at(Decimal::new(booked_rate, 4))
                .amounts(eur(Decimal::new(principal, 2)))
                .unwrap();
            let part = open.portion(eur(Decimal::new(paid, 2))).unwrap();
            let rates = eur_at(Decimal::new(today_rate, 4));
            let Ok(entry) = (LoanRepayment {
                money_account_id: bank(),
                principal: part,
                interest: eur(Decimal::new(interest, 2)),
                charges: eur(Decimal::ZERO),
                rates,
            })
            .post() else {
                // Çok küçük kurla TL karşılığı sıfır kalan satır (kuruşun altı) kurulamaz.
                return Ok(());
            };
            prop_assert_eq!(entry.total_debit().unwrap(), entry.total_credit().unwrap());
            let today = rates.amounts(part.original).unwrap().try_amount.amount();
            let fx = balance(&[&entry], rule(RuleKey::FxGain))
                .checked_add(balance(&[&entry], rule(RuleKey::LoanFxLoss)))
                .unwrap()
                .amount();
            prop_assert_eq!(fx, today - part.try_amount.amount());
        }
    }
}
