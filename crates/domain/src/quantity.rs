//! Miktar: stok ve satış adetle tutulur (PLAN.md 6.1).

use std::fmt;

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};

use crate::format::{self, ParseNumberError};

/// Bir miktarın alabileceği en büyük değer: veritabanındaki `integer` sınırı.
pub const MAX_QUANTITY: u32 = i32::MAX as u32;

/// Adet. Sıfırdan büyük tam sayıdır; ondalıklı miktar yoktur.
///
/// Kutuyla gelen mal alış girişinde adede çevrilir ("5 kutu × 100"); program kutu tutmaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(try_from = "u32", into = "u32")]
pub struct Quantity(u32);

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum QuantityError {
    #[error(transparent)]
    NotANumber(#[from] ParseNumberError),
    #[error("Miktar adet olarak tam sayı olmalı.")]
    Fractional,
    #[error("Miktar sıfırdan büyük olmalı.")]
    NotPositive,
    #[error("Miktar çok büyük.")]
    TooLarge,
}

impl Quantity {
    pub const ONE: Quantity = Quantity(1);

    pub fn new(count: u32) -> Result<Self, QuantityError> {
        match count {
            0 => Err(QuantityError::NotPositive),
            n if n > MAX_QUANTITY => Err(QuantityError::TooLarge),
            n => Ok(Self(n)),
        }
    }

    /// Kullanıcının yazdığı miktarı okur: `8`, `1.000`. `2,5` ondalıklı olduğu için reddedilir.
    pub fn parse(text: &str) -> Result<Self, QuantityError> {
        let value = format::parse_decimal(text)?;
        if value.fract() != Decimal::ZERO {
            return Err(QuantityError::Fractional);
        }
        if value <= Decimal::ZERO {
            return Err(QuantityError::NotPositive);
        }
        let count = u32::try_from(value).map_err(|_| QuantityError::TooLarge)?;
        Self::new(count)
    }

    pub fn get(self) -> u32 {
        self.0
    }

    pub fn decimal(self) -> Decimal {
        Decimal::from(self.0)
    }

    pub fn checked_add(self, other: Quantity) -> Option<Quantity> {
        self.0
            .checked_add(other.0)
            .and_then(|n| Quantity::new(n).ok())
    }
}

impl TryFrom<u32> for Quantity {
    type Error = QuantityError;

    fn try_from(count: u32) -> Result<Self, Self::Error> {
        Self::new(count)
    }
}

impl From<Quantity> for u32 {
    fn from(quantity: Quantity) -> Self {
        quantity.0
    }
}

impl fmt::Display for Quantity {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_quantity_is_a_positive_whole_number() {
        assert_eq!(Quantity::new(8).map(Quantity::get), Ok(8));
        assert_eq!(Quantity::new(0), Err(QuantityError::NotPositive));
        assert_eq!(
            Quantity::new(MAX_QUANTITY + 1),
            Err(QuantityError::TooLarge)
        );
        assert!(Quantity::new(MAX_QUANTITY).is_ok());
    }

    #[test]
    fn reads_turkish_text_and_rejects_fractions() {
        assert_eq!(Quantity::parse("8"), Ok(Quantity(8)));
        assert_eq!(Quantity::parse(" 1.000 "), Ok(Quantity(1000)));
        assert_eq!(Quantity::parse("8,0"), Ok(Quantity(8)));
        assert_eq!(Quantity::parse("2,5"), Err(QuantityError::Fractional));
        assert_eq!(Quantity::parse("0"), Err(QuantityError::NotPositive));
        assert_eq!(Quantity::parse("-3"), Err(QuantityError::NotPositive));
        assert_eq!(
            Quantity::parse(""),
            Err(QuantityError::NotANumber(ParseNumberError::Empty))
        );
        assert_eq!(
            Quantity::parse("99.999.999.999"),
            Err(QuantityError::TooLarge)
        );
    }

    #[test]
    fn json_is_a_plain_number_and_zero_is_refused() {
        assert_eq!(serde_json::to_string(&Quantity(6)).unwrap(), "6");
        assert_eq!(serde_json::from_str::<Quantity>("6").unwrap(), Quantity(6));
        assert!(serde_json::from_str::<Quantity>("0").is_err());
        assert!(serde_json::from_str::<Quantity>("2.5").is_err());
    }

    #[test]
    fn addition_stays_within_the_limit() {
        assert_eq!(Quantity(6).checked_add(Quantity(2)), Some(Quantity(8)));
        assert_eq!(Quantity(MAX_QUANTITY).checked_add(Quantity::ONE), None);
    }
}
