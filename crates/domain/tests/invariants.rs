//! Para, kur ve KDV için her girdide tutması gereken kurallar (proptest).

use dirhem_domain::{Currency, ExchangeRate, Money, MoneyError, VatRate};
use proptest::prelude::*;
use rust_decimal::{Decimal, dec};

fn currency() -> impl Strategy<Value = Currency> {
    prop::sample::select(Currency::ALL.to_vec())
}

/// ±10 milyar aralığında, kuruş hassasiyetinde tutar.
fn cents() -> impl Strategy<Value = Decimal> {
    (-1_000_000_000_000_i64..=1_000_000_000_000_i64).prop_map(|c| Decimal::new(c, 2))
}

/// 0,0001 ile 1000 arasında, altı basamaklı kur.
fn rate() -> impl Strategy<Value = Decimal> {
    (100_i64..=1_000_000_000_i64).prop_map(|r| Decimal::new(r, 6))
}

/// %0 ile %100 arasında, iki basamaklı KDV oranı.
fn vat_rate() -> impl Strategy<Value = VatRate> {
    (0_i64..=10_000_i64).prop_map(|p| VatRate::from_percent(Decimal::new(p, 2)).unwrap())
}

proptest! {
    #[test]
    fn subtracting_what_was_added_restores_the_amount(a in cents(), b in cents(), c in currency()) {
        let a = Money::new(a, c).unwrap();
        let b = Money::new(b, c).unwrap();
        prop_assert_eq!(a.checked_add(b).unwrap().checked_sub(b).unwrap(), a);
    }

    #[test]
    fn addition_is_commutative(a in cents(), b in cents(), c in currency()) {
        let a = Money::new(a, c).unwrap();
        let b = Money::new(b, c).unwrap();
        prop_assert_eq!(a.checked_add(b), b.checked_add(a));
    }

    #[test]
    fn sum_equals_the_exact_decimal_sum(amounts in prop::collection::vec(cents(), 0..20), c in currency()) {
        let exact: Decimal = amounts.iter().copied().sum();
        let total = Money::sum(c, amounts.iter().map(|a| Money::new(*a, c).unwrap())).unwrap();
        prop_assert_eq!(total.amount(), exact);
        prop_assert_eq!(total.currency(), c);
    }

    #[test]
    fn different_currencies_never_add(a in cents(), b in cents(), left in currency(), right in currency()) {
        prop_assume!(left != right);
        let result = Money::new(a, left).unwrap().checked_add(Money::new(b, right).unwrap());
        prop_assert_eq!(result, Err(MoneyError::CurrencyMismatch { left, right }));
    }

    #[test]
    fn amounts_always_carry_two_decimals(mantissa in any::<i64>(), scale in 0_u32..=10, c in currency()) {
        if let Ok(money) = Money::new(Decimal::new(mantissa, scale), c) {
            prop_assert_eq!(money.amount().scale(), 2);
        }
    }

    #[test]
    fn conversion_is_within_half_a_cent_of_the_exact_value(a in cents(), r in rate()) {
        let fx = ExchangeRate::new(Currency::Eur, Currency::Try, r).unwrap();
        let converted = fx.convert(Money::new(a, Currency::Eur).unwrap()).unwrap();
        prop_assert_eq!(converted.currency(), Currency::Try);
        prop_assert!((converted.amount() - a * r).abs() <= dec!(0.005));
    }

    #[test]
    fn converting_back_is_within_rounding_of_the_original(a in cents(), r in rate()) {
        let fx = ExchangeRate::new(Currency::Eur, Currency::Try, r).unwrap();
        let original = Money::new(a, Currency::Eur).unwrap();
        let back = fx.convert(fx.convert(original).unwrap()).unwrap();
        // Gidişte en çok yarım kuruş TL kayar; dönüşte bu 0,005/kur EUR eder, üstüne yarım sent eklenir.
        let tolerance = dec!(0.005) / r + dec!(0.005);
        prop_assert!((back.amount() - original.amount()).abs() <= tolerance);
    }

    #[test]
    fn vat_is_within_half_a_cent_and_has_the_sign_of_the_net(net in cents(), rate in vat_rate(), c in currency()) {
        let net = Money::new(net, c).unwrap();
        let vat = rate.vat_on(net).unwrap();
        let exact = net.amount() * rate.percent() / dec!(100);
        prop_assert_eq!(vat.currency(), c);
        prop_assert!((vat.amount() - exact).abs() <= dec!(0.005));
        prop_assert!(vat.is_zero() || vat.is_negative() == net.is_negative());
    }

    #[test]
    fn gross_is_net_plus_vat(net in cents(), rate in vat_rate(), c in currency()) {
        let net = Money::new(net, c).unwrap();
        let gross = rate.gross_of(net).unwrap();
        prop_assert_eq!(gross.checked_sub(net), rate.vat_on(net));
    }
}
