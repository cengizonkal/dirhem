use std::fmt;

use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};

use crate::Currency;

/// Tutarların ondalık basamak sayısı. Veritabanında `NUMERIC(18,2)`.
pub const AMOUNT_SCALE: u32 = 2;

/// Bir tutarın alabileceği en büyük mutlak değer: `NUMERIC(18,2)` sınırı.
pub const MAX_AMOUNT: Decimal =
    Decimal::from_parts(0xA763_FFFF, 0x0DE0_B6B3, 0, false, AMOUNT_SCALE);

/// Para birimi taşıyan, iki ondalık basamağa yuvarlanmış tutar.
///
/// `+` ve `-` bilerek tanımlı değildir. Toplama ve çıkarma [`Money::checked_add`]
/// ve [`Money::checked_sub`] ile yapılır; farklı para birimleri hata döndürür.
///
/// ```
/// use dirhem_domain::{Currency, Money};
/// use rust_decimal::dec;
///
/// let a = Money::new(dec!(10), Currency::Eur).unwrap();
/// let b = Money::new(dec!(5), Currency::Eur).unwrap();
/// assert_eq!(a.checked_add(b).unwrap().amount(), dec!(15));
/// ```
///
/// Aynı kod `+` ile derlenmez:
///
/// ```compile_fail
/// use dirhem_domain::{Currency, Money};
/// use rust_decimal::dec;
///
/// let eur = Money::new(dec!(10), Currency::Eur).unwrap();
/// let lira = Money::new(dec!(10), Currency::Try).unwrap();
/// let _ = eur + lira;
/// ```
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(try_from = "MoneyRepr", into = "MoneyRepr")]
pub struct Money {
    amount: Decimal,
    currency: Currency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum MoneyError {
    #[error("farklı para birimleri birlikte işlenemez: {left} ve {right}")]
    CurrencyMismatch { left: Currency, right: Currency },
    #[error("tutar sınırın dışında")]
    OutOfRange,
    #[error("tutar en çok {AMOUNT_SCALE} ondalık basamak taşıyabilir")]
    TooManyDecimals,
}

impl Money {
    /// Tutarı iki basamağa yuvarlayarak oluşturur (yarım, sıfırdan uzağa).
    pub fn new(amount: Decimal, currency: Currency) -> Result<Self, MoneyError> {
        let mut amount =
            amount.round_dp_with_strategy(AMOUNT_SCALE, RoundingStrategy::MidpointAwayFromZero);
        if amount.abs() > MAX_AMOUNT {
            return Err(MoneyError::OutOfRange);
        }
        amount.rescale(AMOUNT_SCALE);
        Ok(Self { amount, currency })
    }

    pub fn zero(currency: Currency) -> Self {
        Self {
            amount: Decimal::new(0, AMOUNT_SCALE),
            currency,
        }
    }

    pub fn amount(self) -> Decimal {
        self.amount
    }

    pub fn currency(self) -> Currency {
        self.currency
    }

    pub fn is_zero(self) -> bool {
        self.amount.is_zero()
    }

    pub fn is_negative(self) -> bool {
        self.amount.is_sign_negative() && !self.amount.is_zero()
    }

    pub fn negate(self) -> Self {
        Self {
            amount: -self.amount,
            currency: self.currency,
        }
    }

    pub fn checked_add(self, other: Money) -> Result<Self, MoneyError> {
        self.same_currency(other)?;
        let sum = self
            .amount
            .checked_add(other.amount)
            .ok_or(MoneyError::OutOfRange)?;
        Money::new(sum, self.currency)
    }

    pub fn checked_sub(self, other: Money) -> Result<Self, MoneyError> {
        self.checked_add(other.negate())
    }

    /// Aynı para birimindeki tutarları toplar. Boş listede sıfır döner.
    pub fn sum(
        currency: Currency,
        items: impl IntoIterator<Item = Money>,
    ) -> Result<Self, MoneyError> {
        items
            .into_iter()
            .try_fold(Money::zero(currency), Money::checked_add)
    }

    fn same_currency(self, other: Money) -> Result<(), MoneyError> {
        if self.currency == other.currency {
            Ok(())
        } else {
            Err(MoneyError::CurrencyMismatch {
                left: self.currency,
                right: other.currency,
            })
        }
    }
}

/// `1050.00 EUR` biçiminde yazar. Türkçe biçimlendirme (`1.050,00 €`) arayüzün işidir.
impl fmt::Display for Money {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.currency)
    }
}

/// JSON'daki hali: `{"amount": "1050.00", "currency": "EUR"}`.
/// Tutar kayan noktaya dönüşmesin diye her zaman metin olarak taşınır.
#[derive(Serialize, Deserialize)]
struct MoneyRepr {
    #[serde(with = "rust_decimal::serde::str")]
    amount: Decimal,
    currency: Currency,
}

impl From<Money> for MoneyRepr {
    fn from(money: Money) -> Self {
        Self {
            amount: money.amount,
            currency: money.currency,
        }
    }
}

impl TryFrom<MoneyRepr> for Money {
    type Error = MoneyError;

    /// Dışarıdan gelen tutar sessizce yuvarlanmaz: fazla basamak hatadır.
    fn try_from(repr: MoneyRepr) -> Result<Self, Self::Error> {
        if repr.amount.normalize().scale() > AMOUNT_SCALE {
            return Err(MoneyError::TooManyDecimals);
        }
        Money::new(repr.amount, repr.currency)
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn eur(amount: Decimal) -> Money {
        Money::new(amount, Currency::Eur).unwrap()
    }

    #[test]
    fn max_amount_is_the_numeric_18_2_limit() {
        assert_eq!(MAX_AMOUNT, dec!(9999999999999999.99));
    }

    #[test]
    fn new_rounds_half_away_from_zero() {
        assert_eq!(eur(dec!(1.005)).amount(), dec!(1.01));
        assert_eq!(eur(dec!(-1.005)).amount(), dec!(-1.01));
        assert_eq!(eur(dec!(1.004)).amount(), dec!(1.00));
        // Mevcut programın ürettiği türden küsurat:
        assert_eq!(eur(dec!(5714.299999999999)).amount(), dec!(5714.30));
    }

    #[test]
    fn new_rejects_amounts_beyond_the_database_limit() {
        assert!(Money::new(MAX_AMOUNT, Currency::Eur).is_ok());
        assert_eq!(
            Money::new(MAX_AMOUNT + dec!(0.01), Currency::Eur),
            Err(MoneyError::OutOfRange)
        );
        assert_eq!(
            Money::new(-MAX_AMOUNT - dec!(0.01), Currency::Eur),
            Err(MoneyError::OutOfRange)
        );
    }

    #[test]
    fn adds_and_subtracts_within_one_currency() {
        assert_eq!(
            eur(dec!(1000)).checked_add(eur(dec!(50))),
            Ok(eur(dec!(1050)))
        );
        assert_eq!(
            eur(dec!(1000)).checked_sub(eur(dec!(1050))),
            Ok(eur(dec!(-50)))
        );
    }

    #[test]
    fn refuses_to_mix_currencies() {
        let lira = Money::new(dec!(10), Currency::Try).unwrap();
        let expected = Err(MoneyError::CurrencyMismatch {
            left: Currency::Eur,
            right: Currency::Try,
        });
        assert_eq!(eur(dec!(10)).checked_add(lira), expected);
        assert_eq!(eur(dec!(10)).checked_sub(lira), expected);
        assert_eq!(Money::sum(Currency::Eur, [eur(dec!(1)), lira]), expected);
    }

    #[test]
    fn addition_past_the_limit_is_an_error_not_a_panic() {
        let max = Money::new(MAX_AMOUNT, Currency::Eur).unwrap();
        assert_eq!(
            max.checked_add(eur(dec!(0.01))),
            Err(MoneyError::OutOfRange)
        );
    }

    #[test]
    fn sum_of_nothing_is_zero() {
        assert_eq!(
            Money::sum(Currency::Usd, []),
            Ok(Money::zero(Currency::Usd))
        );
    }

    #[test]
    fn negative_zero_is_not_negative() {
        assert!(!Money::zero(Currency::Eur).negate().is_negative());
        assert!(eur(dec!(-0.01)).is_negative());
    }

    #[test]
    fn displays_two_decimals_and_iso_code() {
        assert_eq!(eur(dec!(1050)).to_string(), "1050.00 EUR");
        assert_eq!(eur(dec!(-0.5)).to_string(), "-0.50 EUR");
    }

    #[test]
    fn serializes_amount_as_text() {
        let json = serde_json::to_string(&eur(dec!(1050))).unwrap();
        assert_eq!(json, r#"{"amount":"1050.00","currency":"EUR"}"#);
        assert_eq!(
            serde_json::from_str::<Money>(&json).unwrap(),
            eur(dec!(1050))
        );
    }

    #[test]
    fn deserialization_rejects_floats_and_extra_decimals() {
        assert!(serde_json::from_str::<Money>(r#"{"amount":1050.0,"currency":"EUR"}"#).is_err());
        assert!(serde_json::from_str::<Money>(r#"{"amount":"1.005","currency":"EUR"}"#).is_err());
        // Sondaki sıfırlar fazla basamak sayılmaz.
        assert_eq!(
            serde_json::from_str::<Money>(r#"{"amount":"1.500","currency":"EUR"}"#).unwrap(),
            eur(dec!(1.5))
        );
    }
}
