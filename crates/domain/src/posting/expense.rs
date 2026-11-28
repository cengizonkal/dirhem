//! Masraf fişi ve maaş tahakkuku (PLAN.md 6.8, 6.9).

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, PaidWith, Post, PostingError, RuleKey, Side};
use crate::{DocumentRates, Money};

/// Masraf fişi (`expenses`): kira, elektrik, yemek, banka masrafı, sosyal sigorta …
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Expense {
    /// Gider kategorisinin hesabı (`expense_categories.account_id`).
    pub expense_account: AccountRef,
    /// Masraf tarihindeki kurlar; para birimi masrafınkiyle aynı.
    pub rates: DocumentRates,
    /// KDV hariç tutar.
    pub net: Money,
    /// KDV; yoksa sıfır.
    pub vat: Money,
    /// KDV indirilebiliyorsa 191'e, indirilemiyorsa gidere yazılır.
    pub vat_deductible: bool,
    /// Peşinse kasa/banka, veresiyeyse borçlanılan cari (320).
    pub paid_with: PaidWith,
}

/// Satırlar: gider borç (KDV hariç; KDV indirilemiyorsa KDV dahil), 191 borç (KDV), kasa/banka
/// ya da 320 alacak (KDV dahil).
impl Post for Expense {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let gross = self.net.checked_add(self.vat)?;
        let (expense, vat) = if self.vat_deductible {
            (self.net, self.vat)
        } else {
            (gross, Money::zero(gross.currency()))
        };
        let mut lines = Lines::default();
        lines.push(
            self.expense_account,
            Side::Debit,
            self.rates.amounts(expense)?,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::VatInput),
            Side::Debit,
            self.rates.amounts(vat)?,
            None,
            None,
        )?;
        let mut credit = lines.sum(Side::Debit, gross.currency())?;
        credit.original = gross;
        let (account, party) = self.paid_with.account();
        lines.push(account, Side::Credit, credit, party, None)?;
        lines.finish()
    }
}

/// Aylık maaş tahakkuku (`payroll_accruals`): net maaş ve elle eklenen prim/fazla mesai
/// personelin alacağına yazılır. Ödemesi [`PartyPayment`](super::PartyPayment) ile (335).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PayrollAccrual {
    pub employee_id: Uuid,
    /// Maaş gideri hesabı: `AccountRef::Rule(RuleKey::PayrollExpense)` ya da bir gider
    /// kategorisinin hesabı.
    pub expense_account: AccountRef,
    /// Tahakkuk tarihindeki kurlar (maaş genelde TL).
    pub rates: DocumentRates,
    /// Net maaş + ekler.
    pub amount: Money,
}

/// Satırlar: gider borç / 335 alacak (personel).
impl Post for PayrollAccrual {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let amounts = self.rates.amounts(self.amount)?;
        let mut lines = Lines::default();
        lines.push(self.expense_account, Side::Debit, amounts, None, None)?;
        lines.push(
            AccountRef::Rule(RuleKey::PayrollPayable),
            Side::Credit,
            amounts,
            Some(self.employee_id),
            None,
        )?;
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

    fn rent() -> AccountRef {
        AccountRef::Account(Uuid::from_u128(0x632))
    }

    fn cash() -> Uuid {
        Uuid::from_u128(0xCA5)
    }

    fn utility() -> Uuid {
        Uuid::from_u128(0xE1)
    }

    fn lira() -> DocumentRates {
        DocumentRates::lira(dec!(50)).unwrap()
    }

    #[test]
    fn rent_paid_from_the_cash_box() {
        let entry = Expense {
            expense_account: rent(),
            rates: lira(),
            net: tl(dec!(10000)),
            vat: tl(dec!(0)),
            vat_deductible: true,
            paid_with: PaidWith::MoneyAccount(cash()),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (rent(), Side::Debit, dec!(10000), tl(dec!(10000))),
                (
                    AccountRef::MoneyAccount(cash()),
                    Side::Credit,
                    dec!(10000),
                    tl(dec!(10000))
                ),
            ]
        );
    }

    #[test]
    fn electricity_on_credit_with_vat() {
        let entry = Expense {
            expense_account: rent(),
            rates: lira(),
            net: tl(dec!(1000)),
            vat: tl(dec!(160)),
            vat_deductible: true,
            paid_with: PaidWith::Supplier(utility()),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (rent(), Side::Debit, dec!(1000), tl(dec!(1000))),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Debit,
                    dec!(160),
                    tl(dec!(160))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(1160),
                    tl(dec!(1160))
                ),
            ]
        );
        assert_eq!(entry.lines()[2].party_id(), Some(utility()));
    }

    #[test]
    fn non_deductible_vat_is_part_of_the_expense() {
        let entry = Expense {
            expense_account: rent(),
            rates: DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap(),
            net: money(dec!(100), Currency::Eur),
            vat: money(dec!(16), Currency::Eur),
            vat_deductible: false,
            paid_with: PaidWith::MoneyAccount(cash()),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    rent(),
                    Side::Debit,
                    dec!(5800),
                    money(dec!(116), Currency::Eur)
                ),
                (
                    AccountRef::MoneyAccount(cash()),
                    Side::Credit,
                    dec!(5800),
                    money(dec!(116), Currency::Eur)
                ),
            ]
        );
    }

    #[test]
    fn salary_accrual_credits_the_employee() {
        let employee = Uuid::from_u128(0xE0);
        let entry = PayrollAccrual {
            employee_id: employee,
            expense_account: AccountRef::Rule(RuleKey::PayrollExpense),
            rates: lira(),
            amount: tl(dec!(32500)),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::PayrollExpense),
                    Side::Debit,
                    dec!(32500),
                    tl(dec!(32500))
                ),
                (
                    AccountRef::Rule(RuleKey::PayrollPayable),
                    Side::Credit,
                    dec!(32500),
                    tl(dec!(32500))
                ),
            ]
        );
        assert_eq!(entry.lines()[1].party_id(), Some(employee));
    }

    proptest! {
        #[test]
        fn every_expense_is_balanced(
            rates in crate::posting::sales::tests::arbitrary_rates(),
            net in 1_i64..100_000_000,
            vat_percent in prop_oneof![Just(0_i64), Just(5), Just(16)],
            vat_deductible in any::<bool>(),
            on_credit in any::<bool>(),
        ) {
            let currency = rates.currency();
            let net = money(Decimal::new(net, 2), currency);
            let vat = money(net.amount() * Decimal::from(vat_percent) / dec!(100), currency);
            let expense = Expense {
                expense_account: rent(),
                rates,
                net,
                vat,
                vat_deductible,
                paid_with: if on_credit { PaidWith::Supplier(utility()) } else { PaidWith::MoneyAccount(cash()) },
            };
            let entry = expense.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
            prop_assert_eq!(entry.lines().last().unwrap().amounts().original, net.checked_add(vat).unwrap());
        }
    }
}
