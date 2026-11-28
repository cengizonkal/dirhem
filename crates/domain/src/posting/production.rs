//! Üretim girişi (PLAN.md 6.7): ürün, miktar, SKT ve birim maliyet; yeni parti açılır.
//! Reçete tutulmaz.
//!
//! İki yol vardır:
//! - **Malzemeli:** kullanılan partiler stoktan çıkar; üretilen partinin toplam maliyeti
//!   onların maliyet toplamıdır. Fiş 153'ten 153'e aktarmadır: her malzeme partisi kendi
//!   maliyetiyle alacak, üretilen parti bu alacakların toplamıyla borç. Borç alacaklardan
//!   toplandığı için fiş kuruşu kuruşuna dengelidir.
//! - **Malzemesiz:** maliyet elle girilir: üretilen parti 153 borç, karşı hesap
//!   (`production.offset`, başlangıçta 731) alacak.
//!
//! Birim maliyet alış partisindeki kuralla bulunur: toplam ÷ miktar, dört basamağa yuvarlanır
//! ([`UnitCost::from_total`]). Toplam 153'e olduğu gibi yazılır; birim maliyetin yuvarlama
//! farkı birim başına en çok 0,00005'tir ve partiden çıkışlarda kuruş altı fark olarak kalır.

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, LotIssue, Post, PostingError, RuleKey, Side};
use crate::amounts::Amounts;
use crate::stock::UnitCost;
use crate::{Currency, MoneyError, Quantity};

const STOCK: AccountRef = AccountRef::Rule(RuleKey::StockGoods);

/// Üretilen partinin maliyetinin kaynağı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ProductionCost {
    /// Kullanılan malzeme partileri, miktarları ve maliyetleri. En az bir parti.
    Materials(Vec<LotIssue>),
    /// Malzeme düşülmedi: elle girilen toplam maliyet (birim maliyet × miktar, üretim günü
    /// kurlarıyla TL ve EUR karşılığı).
    Manual(Amounts),
}

/// Üretim girişi (`production_entries`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Production {
    /// Üretimle açılan parti.
    pub lot_id: Uuid,
    /// Üretilen miktar.
    pub quantity: Quantity,
    pub cost: ProductionCost,
}

/// Malzemelerin maliyet toplamı: her parti için `miktar × birim maliyet`. Partilerin maliyet
/// para birimi aynıysa toplam o para birimindedir; farklıysa orijinal tutar EUR karşılığıdır.
/// TL ve EUR karşılıkları her durumda partilerinkinin toplamıdır.
pub fn material_cost(inputs: &[LotIssue]) -> Result<Amounts, PostingError> {
    let Some(first) = inputs.first() else {
        return Err(PostingError::NoLines);
    };
    let currency = first.unit_cost.original().currency();
    let mixed = inputs
        .iter()
        .any(|input| input.unit_cost.original().currency() != currency);
    let mut total = Amounts::zero(if mixed { Currency::Eur } else { currency });
    for input in inputs {
        let mut cost = input.unit_cost.total(input.quantity)?;
        if mixed {
            cost.original = cost.eur_amount;
        }
        total = total.checked_add(cost)?;
    }
    Ok(total)
}

impl Production {
    /// Üretilen partinin toplam maliyeti.
    pub fn total_cost(&self) -> Result<Amounts, PostingError> {
        match &self.cost {
            ProductionCost::Materials(inputs) => material_cost(inputs),
            ProductionCost::Manual(total) => Ok(*total),
        }
    }

    /// Üretilen partinin birim maliyeti: toplam ÷ miktar, dört basamak.
    pub fn unit_cost(&self) -> Result<UnitCost, PostingError> {
        UnitCost::from_total(self.total_cost()?, self.quantity)
            .map_err(|_| PostingError::Money(MoneyError::OutOfRange))
    }
}

/// Satırlar: malzemeliyse her malzeme partisi 153 alacak (partiyle) ve üretilen parti 153 borç
/// (alacakların toplamı); malzemesizse üretilen parti 153 borç, `production.offset` alacak.
/// Maliyeti sıfır olan üretimin fişi yoktur (`PostingError::TooFewLines`).
impl Post for Production {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let mut lines = Lines::default();
        match &self.cost {
            ProductionCost::Materials(inputs) => {
                if inputs.is_empty() {
                    return Err(PostingError::NoLines);
                }
                let total = material_cost(inputs)?;
                lines.push(STOCK, Side::Debit, total, None, Some(self.lot_id))?;
                for input in inputs {
                    let cost = input.unit_cost.total(input.quantity)?;
                    lines.push(STOCK, Side::Credit, cost, None, Some(input.lot_id))?;
                }
            }
            ProductionCost::Manual(total) => {
                lines.push(STOCK, Side::Debit, *total, None, Some(self.lot_id))?;
                lines.push(
                    AccountRef::Rule(RuleKey::ProductionOffset),
                    Side::Credit,
                    *total,
                    None,
                    None,
                )?;
            }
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
    use crate::{DocumentRates, UnitPrice};

    fn lot(n: u128) -> Uuid {
        Uuid::from_u128(0x200 + n)
    }

    fn cost(original: UnitPrice, try_cost: Decimal, eur_cost: Decimal) -> UnitCost {
        UnitCost::new(
            original,
            UnitPrice::new(try_cost, Currency::Try).unwrap(),
            UnitPrice::new(eur_cost, Currency::Eur).unwrap(),
        )
        .unwrap()
    }

    fn eur_lot(n: u128, quantity: u32, eur: Decimal, try_cost: Decimal) -> LotIssue {
        LotIssue {
            lot_id: lot(n),
            quantity: Quantity::new(quantity).unwrap(),
            unit_cost: cost(UnitPrice::new(eur, Currency::Eur).unwrap(), try_cost, eur),
        }
    }

    #[test]
    fn materials_move_from_153_to_153_at_their_cost() {
        // 3 × 10 EUR (500 TL) ve 2 × 4,5 EUR (225 TL) malzemeden 7 adet üretiliyor.
        let production = Production {
            lot_id: lot(99),
            quantity: Quantity::new(7).unwrap(),
            cost: ProductionCost::Materials(vec![
                eur_lot(1, 3, dec!(10), dec!(500)),
                eur_lot(2, 2, dec!(4.5), dec!(225)),
            ]),
        };
        let entry = production.post().unwrap();
        let eur = |amount| money(amount, Currency::Eur);
        assert_eq!(
            summary(&entry),
            vec![
                (STOCK, Side::Debit, dec!(1950), eur(dec!(39))),
                (STOCK, Side::Credit, dec!(1500), eur(dec!(30))),
                (STOCK, Side::Credit, dec!(450), eur(dec!(9))),
            ]
        );
        assert_eq!(entry.lines()[0].lot_id(), Some(lot(99)));
        assert_eq!(entry.lines()[1].lot_id(), Some(lot(1)));
        assert_eq!(entry.lines()[2].lot_id(), Some(lot(2)));
        // Kabul ölçütü: malzemeden hesaplanan maliyet kullanılan partilerin maliyet toplamıdır.
        let total = production.total_cost().unwrap();
        assert_eq!(total.eur_amount, eur(dec!(39)));
        assert_eq!(total.try_amount, tl(dec!(1950)));
        // Birim maliyet: 39 / 7 = 5,571428… → 5,5714 EUR; 1950 / 7 → 278,5714 TL.
        let unit = production.unit_cost().unwrap();
        assert_eq!(unit.eur_cost().amount(), dec!(5.5714));
        assert_eq!(unit.try_cost().amount(), dec!(278.5714));
        assert_eq!(unit.original().currency(), Currency::Eur);
    }

    #[test]
    fn mixed_currency_materials_are_summed_in_euros() {
        let lira = LotIssue {
            lot_id: lot(3),
            quantity: Quantity::new(2).unwrap(),
            unit_cost: cost(
                UnitPrice::new(dec!(100), Currency::Try).unwrap(),
                dec!(100),
                dec!(2),
            ),
        };
        let total = material_cost(&[eur_lot(1, 1, dec!(10), dec!(500)), lira]).unwrap();
        assert_eq!(total.original, money(dec!(14), Currency::Eur));
        assert_eq!(total.try_amount, tl(dec!(700)));
        assert_eq!(total.eur_amount, money(dec!(14), Currency::Eur));
        // Hepsi TL ise toplam TL kalır.
        let only_lira = material_cost(&[lira, lira]).unwrap();
        assert_eq!(only_lira.original, tl(dec!(400)));
    }

    #[test]
    fn a_manual_cost_is_booked_against_the_production_offset() {
        // 12 adet × 8,25 EUR, kur 50: 99 EUR = 4.950 TL.
        let rates = DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap();
        let total = rates
            .amounts(
                UnitPrice::new(dec!(8.25), Currency::Eur)
                    .unwrap()
                    .total(Quantity::new(12).unwrap())
                    .unwrap(),
            )
            .unwrap();
        let production = Production {
            lot_id: lot(1),
            quantity: Quantity::new(12).unwrap(),
            cost: ProductionCost::Manual(total),
        };
        let entry = production.post().unwrap();
        let eur = money(dec!(99), Currency::Eur);
        assert_eq!(
            summary(&entry),
            vec![
                (STOCK, Side::Debit, dec!(4950), eur),
                (
                    AccountRef::Rule(RuleKey::ProductionOffset),
                    Side::Credit,
                    dec!(4950),
                    eur
                ),
            ]
        );
        assert_eq!(
            production.unit_cost().unwrap().eur_cost().amount(),
            dec!(8.25)
        );
    }

    #[test]
    fn an_empty_or_free_production_has_no_entry() {
        let empty = Production {
            lot_id: lot(1),
            quantity: Quantity::ONE,
            cost: ProductionCost::Materials(vec![]),
        };
        assert_eq!(empty.post(), Err(PostingError::NoLines));
        let free = Production {
            lot_id: lot(1),
            quantity: Quantity::ONE,
            cost: ProductionCost::Manual(Amounts::zero(Currency::Eur)),
        };
        assert_eq!(free.post(), Err(PostingError::TooFewLines));
        assert!(free.unit_cost().unwrap().eur_cost().is_zero());
    }

    proptest! {
        #[test]
        fn every_production_is_balanced_and_costs_its_materials(
            inputs in proptest::collection::vec(
                (1_u32..50, 1_i64..10_000_000, 100_i64..100_000_000, 0_u8..3), 1..6),
            quantity in 1_u32..500,
        ) {
            let issues: Vec<LotIssue> = inputs
                .into_iter()
                .enumerate()
                .map(|(n, (quantity, eur_cost, try_cost, currency))| {
                    let eur = Decimal::new(eur_cost, 4);
                    let lira = Decimal::new(try_cost, 4);
                    let original = match currency {
                        0 => UnitPrice::new(eur, Currency::Eur).unwrap(),
                        1 => UnitPrice::new(lira, Currency::Try).unwrap(),
                        _ => UnitPrice::rounded(eur * dec!(1.1), Currency::Usd).unwrap(),
                    };
                    LotIssue {
                        lot_id: lot(n as u128),
                        quantity: Quantity::new(quantity).unwrap(),
                        unit_cost: cost(original, lira, eur),
                    }
                })
                .collect();
            let production = Production {
                lot_id: lot(1000),
                quantity: Quantity::new(quantity).unwrap(),
                cost: ProductionCost::Materials(issues.clone()),
            };
            let total = production.total_cost().unwrap();
            let mut try_sum = tl(Decimal::ZERO);
            let mut eur_sum = money(Decimal::ZERO, Currency::Eur);
            for issue in &issues {
                let cost = issue.unit_cost.total(issue.quantity).unwrap();
                try_sum = try_sum.checked_add(cost.try_amount).unwrap();
                eur_sum = eur_sum.checked_add(cost.eur_amount).unwrap();
            }
            prop_assert_eq!(total.try_amount, try_sum);
            prop_assert_eq!(total.eur_amount, eur_sum);
            let entry = production.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
            prop_assert_eq!(entry.total_debit().unwrap(), try_sum);
        }
    }
}
