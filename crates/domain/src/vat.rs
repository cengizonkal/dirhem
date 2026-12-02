use rust_decimal::Decimal;

use crate::{Money, MoneyError};

/// KDV oranı, yüzde olarak. KKTC'de kullanılanlar: %0, %5, %16.
///
/// Oranlar koda gömülü değildir; veritabanındaki `tax_rates` tablosundan gelir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct VatRate(Decimal);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum VatError {
    #[error("KDV oranı %0 ile %100 arasında olmalı")]
    OutOfRange,
}

impl VatRate {
    pub const ZERO: VatRate = VatRate(Decimal::ZERO);

    pub fn from_percent(percent: Decimal) -> Result<Self, VatError> {
        if percent < Decimal::ZERO || percent > Decimal::ONE_HUNDRED {
            return Err(VatError::OutOfRange);
        }
        Ok(Self(percent.normalize()))
    }

    pub fn percent(self) -> Decimal {
        self.0
    }

    /// KDV hariç tutarın KDV'si, iki basamağa yuvarlanmış.
    ///
    /// KDV kalem bazında hesaplanır; fatura toplamı kalem KDV'lerinin toplamıdır.
    pub fn vat_on(self, net: Money) -> Result<Money, MoneyError> {
        // net ≤ MAX_AMOUNT ve oran ≤ 100 olduğu için çarpım Decimal'e sığar.
        let vat = net.amount() * self.0 / Decimal::ONE_HUNDRED;
        Money::new(vat, net.currency())
    }

    /// KDV dahil tutar: net + KDV.
    pub fn gross_of(self, net: Money) -> Result<Money, MoneyError> {
        net.checked_add(self.vat_on(net)?)
    }

    /// KDV dahil tutarın içindeki KDV, iki basamağa yuvarlanmış: dahil × oran / (100 + oran).
    ///
    /// KDV hariç tutar kalandır (`dahil − KDV`); böylece ikisinin toplamı faturada yazan KDV
    /// dahil tutara kuruşu kuruşuna eşittir.
    pub fn vat_in(self, gross: Money) -> Result<Money, MoneyError> {
        // gross ≤ MAX_AMOUNT ve oran ≤ 100 olduğu için çarpım Decimal'e sığar; bölen ≥ 100.
        let vat = gross.amount() * self.0 / (Decimal::ONE_HUNDRED + self.0);
        Money::new(vat, gross.currency())
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;
    use crate::Currency;

    fn eur(amount: Decimal) -> Money {
        Money::new(amount, Currency::Eur).unwrap()
    }

    fn rate(percent: Decimal) -> VatRate {
        VatRate::from_percent(percent).unwrap()
    }

    #[test]
    fn five_percent_of_a_thousand() {
        // PLAN.md 4.2: 1.000 EUR + %5 KDV = 1.050 EUR
        assert_eq!(rate(dec!(5)).vat_on(eur(dec!(1000))), Ok(eur(dec!(50))));
        assert_eq!(rate(dec!(5)).gross_of(eur(dec!(1000))), Ok(eur(dec!(1050))));
    }

    #[test]
    fn rounds_to_the_cent_half_away_from_zero() {
        // 0,10 × %5 = 0,005 → 0,01
        assert_eq!(rate(dec!(5)).vat_on(eur(dec!(0.10))), Ok(eur(dec!(0.01))));
        // 0,09 × %5 = 0,0045 → 0,00
        assert_eq!(rate(dec!(5)).vat_on(eur(dec!(0.09))), Ok(eur(dec!(0.00))));
        // 33,33 × %16 = 5,3328 → 5,33
        assert_eq!(rate(dec!(16)).vat_on(eur(dec!(33.33))), Ok(eur(dec!(5.33))));
    }

    #[test]
    fn vat_inside_a_gross_amount() {
        // 1.050 EUR'nun içinde %5 KDV: 50 EUR.
        assert_eq!(rate(dec!(5)).vat_in(eur(dec!(1050))), Ok(eur(dec!(50))));
        // 150 × 5 / 105 = 7,142857… → 7,14 (KDV hariç 142,86).
        assert_eq!(rate(dec!(5)).vat_in(eur(dec!(150))), Ok(eur(dec!(7.14))));
        // 3.450 × 10 / 110 = 313,636… → 313,64
        assert_eq!(
            rate(dec!(10)).vat_in(eur(dec!(3450))),
            Ok(eur(dec!(313.64)))
        );
        assert_eq!(VatRate::ZERO.vat_in(eur(dec!(99.99))), Ok(eur(dec!(0))));
        assert_eq!(rate(dec!(16)).vat_in(eur(dec!(-116))), Ok(eur(dec!(-16))));
    }

    #[test]
    fn negative_net_gives_negative_vat() {
        // İade ve iptal satırları eksi tutarla gelir.
        assert_eq!(rate(dec!(5)).vat_on(eur(dec!(-1000))), Ok(eur(dec!(-50))));
    }

    #[test]
    fn zero_rate_gives_zero_vat() {
        assert_eq!(
            VatRate::ZERO.vat_on(eur(dec!(1234.56))),
            Ok(Money::zero(Currency::Eur))
        );
    }

    #[test]
    fn rejects_rates_outside_zero_to_hundred() {
        assert_eq!(VatRate::from_percent(dec!(-1)), Err(VatError::OutOfRange));
        assert_eq!(
            VatRate::from_percent(dec!(100.01)),
            Err(VatError::OutOfRange)
        );
        assert!(VatRate::from_percent(dec!(100)).is_ok());
    }

    #[test]
    fn equal_rates_compare_equal_regardless_of_scale() {
        assert_eq!(rate(dec!(5)), rate(dec!(5.00)));
    }

    #[test]
    fn gross_past_the_limit_is_an_error_not_a_panic() {
        let max = Money::new(crate::money::MAX_AMOUNT, Currency::Eur).unwrap();
        assert_eq!(rate(dec!(16)).gross_of(max), Err(MoneyError::OutOfRange));
    }
}
