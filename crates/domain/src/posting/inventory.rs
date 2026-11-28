//! Belgesiz stok hareketleri: sayım farkı, hediye (bedelsiz çıkış) ve imha (PLAN.md 6.1, 6.9).
//! Tutarlar partinin maliyetidir: `miktar × birim maliyet`.

use super::{AccountRef, JournalEntry, Lines, LotIssue, Post, PostingError, RuleKey, Side};

const STOCK: AccountRef = AccountRef::Rule(RuleKey::StockGoods);

/// Sayım farkı (`stock_counts`): sayılan ile kayıttaki miktarın farkı, parti bazında.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CountDifference {
    /// Eksik çıkan partiler ve eksik miktar.
    pub shortages: Vec<LotIssue>,
    /// Fazla çıkan partiler ve fazla miktar (mevcut ya da sayımla açılan parti).
    pub surpluses: Vec<LotIssue>,
}

/// Satırlar: noksan için 197 borç / 153 alacak, fazla için 153 borç / 397 alacak; her parti
/// için, partinin maliyetiyle.
impl Post for CountDifference {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if self.shortages.is_empty() && self.surpluses.is_empty() {
            return Err(PostingError::NoLines);
        }
        let mut lines = Lines::default();
        for issue in &self.shortages {
            let cost = issue.unit_cost.total(issue.quantity)?;
            lines.push(
                AccountRef::Rule(RuleKey::CountShortage),
                Side::Debit,
                cost,
                None,
                None,
            )?;
            lines.push(STOCK, Side::Credit, cost, None, Some(issue.lot_id))?;
        }
        for issue in &self.surpluses {
            let cost = issue.unit_cost.total(issue.quantity)?;
            lines.push(STOCK, Side::Debit, cost, None, Some(issue.lot_id))?;
            lines.push(
                AccountRef::Rule(RuleKey::CountSurplus),
                Side::Credit,
                cost,
                None,
                None,
            )?;
        }
        lines.finish()
    }
}

/// Stoktan gidere çıkış (`stock_issues`): müşteriye hediye ya da SKT'si geçen partinin imhası.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StockWriteOff {
    /// Gider hesabı: hediyede `RuleKey::StockGiveaway` ya da "müşterilere verilen hediyeler"
    /// kategorisinin hesabı; imhada `RuleKey::StockDisposal`.
    pub expense_account: AccountRef,
    /// Çıkan partiler ve miktarları.
    pub issues: Vec<LotIssue>,
}

/// Satırlar: her parti için gider borç / 153 alacak, partinin maliyetiyle.
impl Post for StockWriteOff {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        if self.issues.is_empty() {
            return Err(PostingError::NoLines);
        }
        let mut lines = Lines::default();
        for issue in &self.issues {
            let cost = issue.unit_cost.total(issue.quantity)?;
            lines.push(self.expense_account, Side::Debit, cost, None, None)?;
            lines.push(STOCK, Side::Credit, cost, None, Some(issue.lot_id))?;
        }
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};
    use uuid::Uuid;

    use super::*;
    use crate::posting::tests::{money, summary};
    use crate::stock::UnitCost;
    use crate::{Currency, Quantity, UnitPrice};

    fn lot(n: u128) -> Uuid {
        Uuid::from_u128(0x100 + n)
    }

    /// PLAN.md 4.2'deki parti: birim 60 EUR / 2.940 TL.
    fn issue(n: u128, quantity: u32) -> LotIssue {
        LotIssue {
            lot_id: lot(n),
            quantity: Quantity::new(quantity).unwrap(),
            unit_cost: UnitCost::new(
                UnitPrice::new(dec!(60), Currency::Eur).unwrap(),
                UnitPrice::new(dec!(2940), Currency::Try).unwrap(),
                UnitPrice::new(dec!(60), Currency::Eur).unwrap(),
            )
            .unwrap(),
        }
    }

    fn eur(amount: Decimal) -> crate::Money {
        money(amount, Currency::Eur)
    }

    #[test]
    fn a_count_books_shortages_to_197_and_surpluses_to_397() {
        // Kabul ölçütü: sayım farkı düzeltme hareketi ve 197 / 397 kaydı üretir.
        let entry = CountDifference {
            shortages: vec![issue(1, 2)],
            surpluses: vec![issue(2, 1)],
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::CountShortage),
                    Side::Debit,
                    dec!(5880),
                    eur(dec!(120))
                ),
                (STOCK, Side::Credit, dec!(5880), eur(dec!(120))),
                (STOCK, Side::Debit, dec!(2940), eur(dec!(60))),
                (
                    AccountRef::Rule(RuleKey::CountSurplus),
                    Side::Credit,
                    dec!(2940),
                    eur(dec!(60))
                ),
            ]
        );
        assert_eq!(entry.lines()[1].lot_id(), Some(lot(1)));
        assert_eq!(entry.lines()[2].lot_id(), Some(lot(2)));
    }

    #[test]
    fn a_gift_and_a_disposal_leave_stock_at_cost() {
        let gift = StockWriteOff {
            expense_account: AccountRef::Rule(RuleKey::StockGiveaway),
            issues: vec![issue(1, 1)],
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&gift),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGiveaway),
                    Side::Debit,
                    dec!(2940),
                    eur(dec!(60))
                ),
                (STOCK, Side::Credit, dec!(2940), eur(dec!(60))),
            ]
        );
        let disposal = StockWriteOff {
            expense_account: AccountRef::Rule(RuleKey::StockDisposal),
            issues: vec![issue(1, 3), issue(2, 1)],
        }
        .post()
        .unwrap();
        assert_eq!(
            disposal.total_credit(),
            Ok(crate::posting::tests::tl(dec!(11760)))
        );
        assert_eq!(
            StockWriteOff {
                expense_account: AccountRef::Rule(RuleKey::StockDisposal),
                issues: vec![]
            }
            .post(),
            Err(PostingError::NoLines)
        );
    }

    proptest! {
        #[test]
        fn every_count_is_balanced(
            shortages in proptest::collection::vec((1_u32..100, 0_i64..100_000_000, 100_i64..100_000_000), 0..5),
            surpluses in proptest::collection::vec((1_u32..100, 0_i64..100_000_000, 100_i64..100_000_000), 0..5),
        ) {
            let issues = |raw: Vec<(u32, i64, i64)>| -> Vec<LotIssue> {
                raw.into_iter().enumerate().map(|(n, (quantity, eur_cost, try_cost))| LotIssue {
                    lot_id: lot(n as u128),
                    quantity: Quantity::new(quantity).unwrap(),
                    unit_cost: UnitCost::new(
                        UnitPrice::new(Decimal::new(eur_cost, 4), Currency::Eur).unwrap(),
                        UnitPrice::new(Decimal::new(try_cost, 4), Currency::Try).unwrap(),
                        UnitPrice::new(Decimal::new(eur_cost, 4), Currency::Eur).unwrap(),
                    ).unwrap(),
                }).collect()
            };
            let count = CountDifference { shortages: issues(shortages), surpluses: issues(surpluses) };
            match count.post() {
                Ok(entry) => prop_assert_eq!(entry.total_debit(), entry.total_credit()),
                // Partisiz ya da maliyeti kuruşa yuvarlanınca sıfır çıkan sayım: satır yok.
                Err(PostingError::NoLines | PostingError::TooFewLines) => {}
                Err(error) => prop_assert!(false, "{error}"),
            }
        }
    }
}
