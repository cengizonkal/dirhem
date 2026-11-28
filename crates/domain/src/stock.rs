//! Parti maliyeti ve parti seçimi (FEFO). PLAN.md 6.1.

use time::Date;
use uuid::Uuid;

use crate::amounts::Amounts;
use crate::price::{UnitPrice, UnitPriceError};
use crate::{Currency, MoneyError, Quantity};

/// Partinin birim maliyeti üç haliyle (`lots.unit_cost_orig/_try/_eur`, dört basamak).
///
/// EUR ile alınan malın EUR maliyeti alış belgesindeki tutardır; araya kur çevirisi girmez.
/// Böylece EUR alınıp EUR satılan malın EUR kârı kurdan etkilenmez (PLAN.md 4.1).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct UnitCost {
    original: UnitPrice,
    try_cost: UnitPrice,
    eur_cost: UnitPrice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UnitCostError {
    #[error("maliyetin TL ya da EUR karşılığı yanlış para biriminde")]
    WrongCurrency,
    #[error("TL ya da EUR maliyette karşılık maliyetin kendisi olmalı")]
    Inconsistent,
    #[error(transparent)]
    Price(#[from] UnitPriceError),
}

impl UnitCost {
    pub fn new(
        original: UnitPrice,
        try_cost: UnitPrice,
        eur_cost: UnitPrice,
    ) -> Result<Self, UnitCostError> {
        if try_cost.currency() != Currency::Try || eur_cost.currency() != Currency::Eur {
            return Err(UnitCostError::WrongCurrency);
        }
        let consistent = match original.currency() {
            Currency::Try => original == try_cost,
            Currency::Eur => original == eur_cost,
            Currency::Usd => true,
        };
        if !consistent {
            return Err(UnitCostError::Inconsistent);
        }
        Ok(Self {
            original,
            try_cost,
            eur_cost,
        })
    }

    /// Alış satırının tutarından birim maliyet: her karşılık miktara bölünür ve dört basamağa
    /// yuvarlanır. Yuvarlama farkı birim başına en çok 0,00005'tir.
    pub fn from_total(total: Amounts, quantity: Quantity) -> Result<Self, UnitCostError> {
        let per_unit = |amount: rust_decimal::Decimal, currency| {
            UnitPrice::rounded(amount / quantity.decimal(), currency)
        };
        Self::new(
            per_unit(total.original.amount(), total.original.currency())?,
            per_unit(total.try_amount.amount(), Currency::Try)?,
            per_unit(total.eur_amount.amount(), Currency::Eur)?,
        )
    }

    pub fn original(self) -> UnitPrice {
        self.original
    }

    pub fn try_cost(self) -> UnitPrice {
        self.try_cost
    }

    pub fn eur_cost(self) -> UnitPrice {
        self.eur_cost
    }

    /// `miktar × birim maliyet`, üç hali ayrı ayrı kuruşa yuvarlanmış.
    pub fn total(self, quantity: Quantity) -> Result<Amounts, MoneyError> {
        Ok(Amounts {
            original: self.original.total(quantity)?,
            try_amount: self.try_cost.total(quantity)?,
            eur_amount: self.eur_cost.total(quantity)?,
        })
    }
}

/// Satışa aday parti: ürünün eldeki partilerinden biri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AvailableLot {
    pub lot_id: Uuid,
    /// SKT. Takip edilmeyen üründe yok.
    pub expiry: Option<Date>,
    /// Giriş tarihi: SKT'leri aynı partilerde önce eski olan çıkar.
    pub received_on: Date,
    /// Eldeki miktar (`lot_balances`).
    pub on_hand: u32,
}

impl AvailableLot {
    /// SKT günü dahil satılabilir; ertesi gün geçmiş sayılır.
    pub fn is_expired(&self, today: Date) -> bool {
        self.expiry.is_some_and(|expiry| expiry < today)
    }
}

/// Bir satırın bir partiden düşen kısmı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Allocation {
    pub lot_id: Uuid,
    pub quantity: Quantity,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum AllocationError {
    #[error("Stok yetmiyor: {requested} adet istendi, satılabilir {available} adet var.")]
    NotEnough { requested: u32, available: u32 },
}

impl AllocationError {
    /// Eksik kalan miktar.
    pub fn missing(self) -> u32 {
        match self {
            Self::NotEnough {
                requested,
                available,
            } => requested - available,
        }
    }
}

/// FEFO (ilk biten ilk çıkar): istenen miktarı partilere dağıtır.
///
/// Sıra: SKT'si en yakın parti önce; SKT'siz partiler en sonda; SKT'leri aynıysa önce giren,
/// o da aynıysa kimliği küçük olan (UUIDv7 zamana göre artar). SKT'si geçmiş ve eldeki
/// miktarı sıfır olan partiler seçilmez. Miktar bir partiyi aşarsa satır partilere bölünür.
///
/// Stok yetmezse hiçbir şey ayrılmaz; hata satılabilir miktarı söyler. Kullanıcı başka parti
/// seçebilir; bu fonksiyon yalnızca öneridir.
pub fn allocate_fefo(
    lots: &[AvailableLot],
    requested: Quantity,
    today: Date,
) -> Result<Vec<Allocation>, AllocationError> {
    let mut sellable: Vec<&AvailableLot> = lots
        .iter()
        .filter(|lot| lot.on_hand > 0 && !lot.is_expired(today))
        .collect();
    // `None` SKT en sona: (SKT yok mu?, SKT) sıralaması.
    sellable.sort_by_key(|lot| {
        (
            lot.expiry.is_none(),
            lot.expiry,
            lot.received_on,
            lot.lot_id,
        )
    });

    let available = sellable
        .iter()
        .fold(0_u64, |sum, lot| sum + u64::from(lot.on_hand));
    if available < u64::from(requested.get()) {
        return Err(AllocationError::NotEnough {
            requested: requested.get(),
            // `available < requested ≤ u32::MAX`
            available: available as u32,
        });
    }

    let mut remaining = requested.get();
    let mut allocations = Vec::new();
    for lot in sellable {
        if remaining == 0 {
            break;
        }
        let take = remaining.min(lot.on_hand);
        remaining -= take;
        allocations.push(Allocation {
            lot_id: lot.lot_id,
            // `take > 0` ve `take ≤ requested`
            quantity: Quantity::new(take).expect("parti miktarı sıfırdan büyük"),
        });
    }
    Ok(allocations)
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};
    use time::macros::date;

    use super::*;
    use crate::{DocumentRates, Money};

    const TODAY: Date = date!(2026 - 11 - 24);

    fn id(n: u128) -> Uuid {
        Uuid::from_u128(n)
    }

    fn lot(n: u128, expiry: Option<Date>, received_on: Date, on_hand: u32) -> AvailableLot {
        AvailableLot {
            lot_id: id(n),
            expiry,
            received_on,
            on_hand,
        }
    }

    fn qty(n: u32) -> Quantity {
        Quantity::new(n).unwrap()
    }

    fn split(allocations: &[Allocation]) -> Vec<(Uuid, u32)> {
        allocations
            .iter()
            .map(|a| (a.lot_id, a.quantity.get()))
            .collect()
    }

    #[test]
    fn eight_units_are_split_six_and_two_across_two_lots() {
        // Faz 1 kabul ölçütü: 8 adetlik satır 6 + 2 olarak iki partiye bölünür.
        let lots = [
            lot(1, Some(date!(2028 - 03 - 31)), date!(2026 - 01 - 10), 10),
            lot(2, Some(date!(2027 - 06 - 30)), date!(2026 - 05 - 01), 6),
        ];
        let allocations = allocate_fefo(&lots, qty(8), TODAY).unwrap();
        assert_eq!(split(&allocations), vec![(id(2), 6), (id(1), 2)]);
    }

    #[test]
    fn an_expired_lot_is_never_chosen_but_its_last_day_is_sellable() {
        let lots = [
            lot(1, Some(date!(2026 - 11 - 23)), date!(2025 - 01 - 01), 50),
            lot(2, Some(TODAY), date!(2025 - 06 - 01), 1),
            lot(3, Some(date!(2027 - 01 - 01)), date!(2026 - 01 - 01), 5),
        ];
        let allocations = allocate_fefo(&lots, qty(3), TODAY).unwrap();
        assert_eq!(split(&allocations), vec![(id(2), 1), (id(3), 2)]);
    }

    #[test]
    fn lots_without_expiry_come_last_and_ties_go_to_the_older_lot() {
        let lots = [
            lot(1, None, date!(2025 - 01 - 01), 5),
            lot(2, Some(date!(2027 - 01 - 01)), date!(2026 - 02 - 01), 1),
            lot(3, Some(date!(2027 - 01 - 01)), date!(2026 - 01 - 01), 1),
            lot(4, None, date!(2024 - 01 - 01), 1),
        ];
        let allocations = allocate_fefo(&lots, qty(5), TODAY).unwrap();
        assert_eq!(
            split(&allocations),
            vec![(id(3), 1), (id(2), 1), (id(4), 1), (id(1), 2)]
        );
    }

    #[test]
    fn not_enough_stock_reserves_nothing_and_says_how_much_is_sellable() {
        let lots = [
            lot(1, Some(date!(2026 - 01 - 01)), date!(2025 - 01 - 01), 100),
            lot(2, Some(date!(2027 - 01 - 01)), date!(2026 - 01 - 01), 3),
        ];
        let error = allocate_fefo(&lots, qty(5), TODAY).unwrap_err();
        assert_eq!(
            error,
            AllocationError::NotEnough {
                requested: 5,
                available: 3
            }
        );
        assert_eq!(error.missing(), 2);
        assert_eq!(
            error.to_string(),
            "Stok yetmiyor: 5 adet istendi, satılabilir 3 adet var."
        );
    }

    #[test]
    fn unit_cost_of_a_euro_purchase_keeps_the_euro_price() {
        let rates = DocumentRates::new(Currency::Eur, dec!(49), dec!(49)).unwrap();
        let total = rates
            .amounts(Money::new(dec!(600), Currency::Eur).unwrap())
            .unwrap();
        let cost = UnitCost::from_total(total, qty(3)).unwrap();
        assert_eq!(cost.original().amount(), dec!(200));
        assert_eq!(cost.eur_cost().amount(), dec!(200));
        assert_eq!(cost.try_cost().amount(), dec!(9800));
        assert_eq!(cost.total(qty(3)).unwrap(), total);
    }

    #[test]
    fn unit_cost_currencies_must_agree() {
        let price = |amount: Decimal, currency| UnitPrice::new(amount, currency).unwrap();
        assert_eq!(
            UnitCost::new(
                price(dec!(10), Currency::Eur),
                price(dec!(500), Currency::Try),
                price(dec!(11), Currency::Eur),
            ),
            Err(UnitCostError::Inconsistent)
        );
        assert_eq!(
            UnitCost::new(
                price(dec!(10), Currency::Eur),
                price(dec!(500), Currency::Eur),
                price(dec!(10), Currency::Eur),
            ),
            Err(UnitCostError::WrongCurrency)
        );
    }

    /// Rastgele partiler; kimlikler sıra numarasıdır, çakışmaz.
    fn arbitrary_lots() -> impl Strategy<Value = Vec<AvailableLot>> {
        proptest::collection::vec(
            (proptest::option::of(-60_i64..800), -400_i64..0, 0_u32..30),
            0..12,
        )
        .prop_map(|lots| {
            lots.into_iter()
                .enumerate()
                .map(
                    |(index, (expiry_days, received_days, on_hand))| AvailableLot {
                        lot_id: id(index as u128 + 1),
                        expiry: expiry_days.map(|days| TODAY + time::Duration::days(days)),
                        received_on: TODAY + time::Duration::days(received_days),
                        on_hand,
                    },
                )
                .collect()
        })
    }

    proptest! {
        #[test]
        fn allocation_adds_up_and_never_touches_an_expired_lot(
            lots in arbitrary_lots(),
            requested in 1_u32..120,
        ) {
            let sellable: u32 = lots
                .iter()
                .filter(|lot| !lot.is_expired(TODAY))
                .map(|lot| lot.on_hand)
                .sum();
            match allocate_fefo(&lots, qty(requested), TODAY) {
                Ok(allocations) => {
                    let total: u32 = allocations.iter().map(|a| a.quantity.get()).sum();
                    prop_assert_eq!(total, requested);
                    let chosen: Vec<&AvailableLot> = allocations
                        .iter()
                        .map(|a| lots.iter().find(|lot| lot.lot_id == a.lot_id).unwrap())
                        .collect();
                    for (allocation, lot) in allocations.iter().zip(&chosen) {
                        prop_assert!(!lot.is_expired(TODAY));
                        prop_assert!(allocation.quantity.get() <= lot.on_hand);
                    }
                    // Son parti dışındakiler tamamen kullanılır.
                    for (allocation, lot) in allocations.iter().zip(&chosen).rev().skip(1) {
                        prop_assert_eq!(allocation.quantity.get(), lot.on_hand);
                    }
                    // Seçilen partiler SKT sırasındadır (SKT'siz en sonda) ve seçilmeyen
                    // satılabilir hiçbir parti son seçilenden önce gelmez.
                    let key = |lot: &AvailableLot| (lot.expiry.is_none(), lot.expiry, lot.received_on, lot.lot_id);
                    prop_assert!(chosen.windows(2).all(|pair| key(pair[0]) <= key(pair[1])));
                    let last = key(chosen[chosen.len() - 1]);
                    prop_assert!(lots.iter()
                        .filter(|lot| lot.on_hand > 0 && !lot.is_expired(TODAY))
                        .filter(|lot| !chosen.iter().any(|c| c.lot_id == lot.lot_id))
                        .all(|lot| key(lot) > last));
                }
                Err(AllocationError::NotEnough { requested: asked, available }) => {
                    prop_assert_eq!(asked, requested);
                    prop_assert_eq!(available, sellable);
                    prop_assert!(sellable < requested);
                }
            }
        }
    }
}
