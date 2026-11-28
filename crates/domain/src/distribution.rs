//! Bir tutarın kalemlere dağıtımı: ithalat masrafları (PLAN.md 6.6) ve açılış stoğunun
//! tahmini maliyeti (PLAN.md 4.4).
//!
//! Dağıtılan payların toplamı dağıtılan tutara kuruşu kuruşuna eşittir. Yöntem: her pay önce
//! kuruşa aşağı yuvarlanır, artan kuruşlar küsuratı en büyük olan kalemlerden başlayarak birer
//! birer verilir (eşitlikte önceki kalem). Böylece hiçbir pay tam payından bir kuruştan fazla
//! sapmaz ve eksiye düşmez. "Farkı son kaleme yaz" yöntemi ise çok kalemli küçük tutarlarda
//! son kalemi eksiye düşürebilir.

use rust_decimal::{Decimal, RoundingStrategy};

use crate::amounts::{Amounts, DocumentRates, RatesError};
use crate::money::AMOUNT_SCALE;
use crate::price::{UnitPrice, UnitPriceError};
use crate::{Currency, Money, MoneyError, Quantity};

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum DistributionError {
    #[error("dağıtılacak kalem yok")]
    NoItems,
    #[error("dağıtım ağırlığı eksi olamaz")]
    NegativeWeight,
    #[error("bütün ağırlıklar sıfır; tutar dağıtılamaz (miktara göre dağıtmayı deneyin)")]
    ZeroWeights,
    #[error(transparent)]
    Money(#[from] MoneyError),
    #[error(transparent)]
    UnitPrice(#[from] UnitPriceError),
    #[error(transparent)]
    Rates(#[from] RatesError),
}

/// `total`'ı `weights` oranında böler. Sonuç `weights` ile aynı sıradadır ve toplamı `total`'dır.
/// Eksi tutar da dağıtılabilir (ör. masraf iadesi); paylar aynı işareti taşır.
pub fn distribute(total: Money, weights: &[Decimal]) -> Result<Vec<Money>, DistributionError> {
    if weights.is_empty() {
        return Err(DistributionError::NoItems);
    }
    if weights.iter().any(|w| w.is_sign_negative() && !w.is_zero()) {
        return Err(DistributionError::NegativeWeight);
    }
    let weight_sum = weights
        .iter()
        .try_fold(Decimal::ZERO, |sum, w| sum.checked_add(*w))
        .ok_or(MoneyError::OutOfRange)?;
    if weight_sum.is_zero() {
        return Err(DistributionError::ZeroWeights);
    }

    // Kuruş cinsinden çalışılır: 1.050,00 → 105000.
    let cent = Decimal::new(1, AMOUNT_SCALE);
    let total_cents = total.amount().abs() / cent;
    let mut shares: Vec<Decimal> = Vec::with_capacity(weights.len());
    let mut remainders: Vec<(Decimal, usize)> = Vec::with_capacity(weights.len());
    for (index, weight) in weights.iter().enumerate() {
        let exact = total_cents
            .checked_mul(*weight)
            .and_then(|x| x.checked_div(weight_sum))
            .ok_or(MoneyError::OutOfRange)?;
        let floor = exact.round_dp_with_strategy(0, RoundingStrategy::ToZero);
        shares.push(floor);
        remainders.push((exact - floor, index));
    }
    let given: Decimal = shares.iter().copied().sum();
    let mut left = total_cents - given;
    // Küsuratı büyük olan önce; eşitlikte önceki kalem.
    remainders.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    for (_, index) in remainders {
        if left <= Decimal::ZERO {
            break;
        }
        shares[index] += Decimal::ONE;
        left -= Decimal::ONE;
    }

    let negative = total.is_negative();
    shares
        .into_iter()
        .map(|cents| {
            let amount = cents * cent;
            Money::new(if negative { -amount } else { amount }, total.currency())
                .map_err(DistributionError::from)
        })
        .collect()
}

/// Açılış stoğundaki bir ürün: geçiş günü sayılan miktar ve tipik satış fiyatı
/// (geçmiş fatura kalemlerinin ortalaması).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningItem {
    pub quantity: Quantity,
    pub typical_price: Decimal,
}

/// Açılışta bir ürüne düşen tahmini maliyet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct OpeningCost {
    /// Ürünün payı: toplam bedelin "miktar × tipik fiyat" oranındaki kısmı.
    pub share: Money,
    /// Pay ÷ miktar, dört basamak. Parti bu maliyetle açılır ve "tahmini" işaretlenir.
    pub unit_cost: UnitPrice,
}

/// Toplu alımın bedelini (ör. 10.000 EUR) ürünlere "miktar × tipik satış fiyatı" oranında
/// dağıtır (PLAN.md 4.4). Payların toplamı bedele eşittir; birim maliyet dört basamağa
/// yuvarlandığı için "birim maliyet × miktar" paydan en çok yarım kuruş × miktar kadar sapar.
pub fn opening_costs(
    total: Money,
    items: &[OpeningItem],
) -> Result<Vec<OpeningCost>, DistributionError> {
    let weights: Vec<Decimal> = items
        .iter()
        .map(|item| {
            item.quantity
                .decimal()
                .checked_mul(item.typical_price)
                .ok_or(DistributionError::Money(MoneyError::OutOfRange))
        })
        .collect::<Result<_, _>>()?;
    let shares = distribute(total, &weights)?;
    items
        .iter()
        .zip(shares)
        .map(|(item, share)| {
            let unit_cost =
                UnitPrice::rounded(share.amount() / item.quantity.decimal(), total.currency())?;
            Ok(OpeningCost { share, unit_cost })
        })
        .collect()
}

/// İthalat masrafının bir alış satırına düşen payı, TL ve EUR karşılığıyla.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostShare {
    pub try_amount: Money,
    pub eur_amount: Money,
}

/// Bir masrafı (TL ve EUR karşılığıyla) satırlara dağıtır. TL ve EUR ayrı ayrı dağıtılır;
/// ikisinin toplamı da masrafın kendi karşılığına eşittir.
pub fn distribute_cost(
    cost_try: Money,
    cost_eur: Money,
    weights: &[Decimal],
) -> Result<Vec<CostShare>, DistributionError> {
    let try_shares = distribute(cost_try, weights)?;
    let eur_shares = distribute(cost_eur, weights)?;
    Ok(try_shares
        .into_iter()
        .zip(eur_shares)
        .map(|(try_amount, eur_amount)| CostShare {
            try_amount,
            eur_amount,
        })
        .collect())
}

/// Alış satırının masraflar eklenmiş ("gümrüklenmiş") tutarı. Parti maliyeti bundan
/// hesaplanır (`stock::UnitCost::from_total`).
///
/// TL ve EUR karşılığına payların toplamı eklenir. Orijinal (alış para birimindeki) tutar:
/// EUR alışta EUR karşılığı, TL alışta TL karşılığıdır; diğerlerinde TL payı alış faturasının
/// kuruyla alış para birimine çevrilir.
pub fn landed_amounts(
    line: Amounts,
    shares: &[CostShare],
    purchase_rates: DocumentRates,
) -> Result<Amounts, DistributionError> {
    let added_try = Money::sum(Currency::Try, shares.iter().map(|s| s.try_amount))?;
    let added_eur = Money::sum(Currency::Eur, shares.iter().map(|s| s.eur_amount))?;
    let try_amount = line.try_amount.checked_add(added_try)?;
    let eur_amount = line.eur_amount.checked_add(added_eur)?;
    let original = match line.original.currency() {
        Currency::Try => try_amount,
        Currency::Eur => eur_amount,
        currency => {
            let added = Money::new(added_try.amount() / purchase_rates.rate_try(), currency)?;
            line.original.checked_add(added)?
        }
    };
    Ok(Amounts {
        original,
        try_amount,
        eur_amount,
    })
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::dec;

    use super::*;

    fn eur(amount: Decimal) -> Money {
        Money::new(amount, Currency::Eur).unwrap()
    }

    fn amounts_of(shares: &[Money]) -> Vec<Decimal> {
        shares.iter().map(|m| m.amount()).collect()
    }

    #[test]
    fn splits_by_weight_to_the_cent() {
        let shares = distribute(eur(dec!(100)), &[dec!(1), dec!(1), dec!(1)]).unwrap();
        // 33,333… üç kez: artan kuruş ilk kaleme.
        assert_eq!(amounts_of(&shares), [dec!(33.34), dec!(33.33), dec!(33.33)]);

        let shares = distribute(eur(dec!(1000)), &[dec!(2000), dec!(1000), dec!(1000)]).unwrap();
        assert_eq!(amounts_of(&shares), [dec!(500), dec!(250), dec!(250)]);
    }

    #[test]
    fn leftover_cents_go_to_the_largest_remainders() {
        // Tam paylar: 0,0571… 0,0285… 0,0142… → aşağı: 0,05 0,02 0,01 = 0,08; artan 2 kuruş
        // küsuratı en büyük ikiye (0,0085 ve 0,0071) gider.
        let shares = distribute(eur(dec!(0.10)), &[dec!(4), dec!(2), dec!(1)]).unwrap();
        assert_eq!(amounts_of(&shares), [dec!(0.06), dec!(0.03), dec!(0.01)]);
    }

    #[test]
    fn many_small_items_never_go_negative() {
        // "Farkı son kaleme yaz" burada son kalemi -0,03 yapardı.
        let mut weights = vec![dec!(1); 6];
        weights.push(dec!(0.0001));
        let shares = distribute(eur(dec!(0.03)), &weights).unwrap();
        assert!(shares.iter().all(|s| !s.is_negative()));
        assert_eq!(Money::sum(Currency::Eur, shares).unwrap(), eur(dec!(0.03)));
    }

    #[test]
    fn a_negative_total_gives_negative_shares() {
        let shares = distribute(eur(dec!(-10)), &[dec!(1), dec!(2)]).unwrap();
        assert_eq!(amounts_of(&shares), [dec!(-3.33), dec!(-6.67)]);
    }

    #[test]
    fn bad_weights_are_errors() {
        assert_eq!(
            distribute(eur(dec!(1)), &[]),
            Err(DistributionError::NoItems)
        );
        assert_eq!(
            distribute(eur(dec!(1)), &[dec!(0), dec!(0)]),
            Err(DistributionError::ZeroWeights)
        );
        assert_eq!(
            distribute(eur(dec!(1)), &[dec!(1), dec!(-1)]),
            Err(DistributionError::NegativeWeight)
        );
    }

    #[test]
    fn opening_cost_follows_quantity_times_typical_price() {
        // 20.000 EUR; A: 10 × 100 = 1.000, B: 30 × 50 = 1.500, C: 5 × 300 = 1.500 → 1/4, 3/8, 3/8.
        let items = [
            OpeningItem {
                quantity: Quantity::new(10).unwrap(),
                typical_price: dec!(100),
            },
            OpeningItem {
                quantity: Quantity::new(30).unwrap(),
                typical_price: dec!(50),
            },
            OpeningItem {
                quantity: Quantity::new(5).unwrap(),
                typical_price: dec!(300),
            },
        ];
        let costs = opening_costs(eur(dec!(20000)), &items).unwrap();
        let shares: Vec<_> = costs.iter().map(|c| c.share.amount()).collect();
        assert_eq!(shares, [dec!(5000), dec!(7500), dec!(7500)]);
        let units: Vec<_> = costs.iter().map(|c| c.unit_cost.amount()).collect();
        assert_eq!(units, [dec!(500), dec!(250), dec!(1500)]);
    }

    #[test]
    fn opening_unit_cost_is_rounded_to_four_places() {
        let items = [
            OpeningItem {
                quantity: Quantity::new(3).unwrap(),
                typical_price: dec!(1),
            },
            OpeningItem {
                quantity: Quantity::new(7).unwrap(),
                typical_price: dec!(1),
            },
        ];
        let costs = opening_costs(eur(dec!(100)), &items).unwrap();
        assert_eq!(costs[0].share.amount(), dec!(30));
        assert_eq!(costs[1].share.amount(), dec!(70));
        let costs = opening_costs(eur(dec!(10)), &items).unwrap();
        // 3,00 ÷ 3 = 1; 7,00 ÷ 7 = 1.
        assert_eq!(costs[0].unit_cost.amount(), dec!(1));
        let costs = opening_costs(eur(dec!(1)), &items[..1]).unwrap();
        assert_eq!(costs[0].unit_cost.amount(), dec!(0.3333));
    }

    #[test]
    fn landed_cost_adds_the_shares_in_every_currency() {
        let rates = DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap();
        let line = rates.amounts(eur(dec!(1000))).unwrap();
        // Navlun 100 EUR (masraf günü kuru 51): 5.100 TL; 2/3'ü bu satıra.
        let shares = distribute_cost(
            Money::new(dec!(5100), Currency::Try).unwrap(),
            eur(dec!(100)),
            &[dec!(2), dec!(1)],
        )
        .unwrap();
        let landed = landed_amounts(line, &shares[..1], rates).unwrap();
        assert_eq!(landed.try_amount.amount(), dec!(53400));
        assert_eq!(landed.eur_amount.amount(), dec!(1066.67));
        // EUR alışta orijinal tutar EUR karşılığıdır.
        assert_eq!(landed.original, landed.eur_amount);

        let usd = DocumentRates::new(Currency::Usd, dec!(40), dec!(50)).unwrap();
        let line = usd
            .amounts(Money::new(dec!(100), Currency::Usd).unwrap())
            .unwrap();
        let shares = [CostShare {
            try_amount: Money::new(dec!(400), Currency::Try).unwrap(),
            eur_amount: eur(dec!(8)),
        }];
        let landed = landed_amounts(line, &shares, usd).unwrap();
        assert_eq!(landed.original.amount(), dec!(110));
        assert_eq!(landed.try_amount.amount(), dec!(4400));
    }

    proptest! {
        #[test]
        fn shares_always_add_up_and_stay_within_a_cent(
            cents in -10_000_000i64..10_000_000,
            weights in prop::collection::vec(0u32..100_000, 1..20),
        ) {
            prop_assume!(weights.iter().any(|w| *w > 0));
            let total = Money::new(Decimal::new(cents, 2), Currency::Eur).unwrap();
            let weights: Vec<Decimal> = weights.into_iter().map(Decimal::from).collect();
            let shares = distribute(total, &weights).unwrap();
            prop_assert_eq!(Money::sum(Currency::Eur, shares.iter().copied()).unwrap(), total);
            let weight_sum: Decimal = weights.iter().copied().sum();
            for (share, weight) in shares.iter().zip(&weights) {
                let exact = total.amount() * weight / weight_sum;
                prop_assert!((share.amount() - exact).abs() < dec!(0.01));
                prop_assert!(share.is_zero() || share.is_negative() == total.is_negative());
            }
        }
    }
}
