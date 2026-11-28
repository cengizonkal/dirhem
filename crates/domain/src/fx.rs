use rust_decimal::{Decimal, RoundingStrategy};

use crate::{Currency, Money, MoneyError};

/// Kurların ondalık basamak sayısı. Veritabanında `NUMERIC(18,6)`.
pub const RATE_SCALE: u32 = 6;

/// Döviz kuru: 1 `base` kaç `quote` eder. Örnek: EUR/TRY = 50,000000.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ExchangeRate {
    base: Currency,
    quote: Currency,
    rate: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum FxError {
    #[error("kur sıfırdan büyük olmalı")]
    NotPositive,
    #[error("kurun iki para birimi aynı olamaz: {0}")]
    SameCurrency(Currency),
    #[error("{rate_base}/{rate_quote} kuru {money} tutarını çeviremez")]
    WrongCurrency {
        rate_base: Currency,
        rate_quote: Currency,
        money: Currency,
    },
    #[error(transparent)]
    Money(#[from] MoneyError),
}

impl ExchangeRate {
    /// Kuru altı basamağa yuvarlayarak oluşturur.
    pub fn new(base: Currency, quote: Currency, rate: Decimal) -> Result<Self, FxError> {
        if base == quote {
            return Err(FxError::SameCurrency(base));
        }
        let rate = rate.round_dp_with_strategy(RATE_SCALE, RoundingStrategy::MidpointAwayFromZero);
        if rate <= Decimal::ZERO {
            return Err(FxError::NotPositive);
        }
        Ok(Self { base, quote, rate })
    }

    pub fn base(self) -> Currency {
        self.base
    }

    pub fn quote(self) -> Currency {
        self.quote
    }

    pub fn rate(self) -> Decimal {
        self.rate
    }

    /// Tutarı kurun öbür para birimine çevirir.
    ///
    /// `base` cinsinden tutar kurla çarpılır, `quote` cinsinden tutar kura bölünür.
    /// Sonuç iki basamağa yuvarlanır.
    pub fn convert(self, money: Money) -> Result<Money, FxError> {
        let (amount, target) = if money.currency() == self.base {
            (money.amount().checked_mul(self.rate), self.quote)
        } else if money.currency() == self.quote {
            (money.amount().checked_div(self.rate), self.base)
        } else {
            return Err(FxError::WrongCurrency {
                rate_base: self.base,
                rate_quote: self.quote,
                money: money.currency(),
            });
        };
        let amount = amount.ok_or(MoneyError::OutOfRange)?;
        Ok(Money::new(amount, target)?)
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn eur_try(rate: Decimal) -> ExchangeRate {
        ExchangeRate::new(Currency::Eur, Currency::Try, rate).unwrap()
    }

    fn money(amount: Decimal, currency: Currency) -> Money {
        Money::new(amount, currency).unwrap()
    }

    #[test]
    fn converts_base_to_quote_by_multiplying() {
        // PLAN.md 4.2: 1.050 EUR, kur 50 → 52.500 TL
        assert_eq!(
            eur_try(dec!(50)).convert(money(dec!(1050), Currency::Eur)),
            Ok(money(dec!(52500), Currency::Try))
        );
    }

    #[test]
    fn converts_quote_to_base_by_dividing() {
        assert_eq!(
            eur_try(dec!(50)).convert(money(dec!(52500), Currency::Try)),
            Ok(money(dec!(1050), Currency::Eur))
        );
        // Yuvarlama: 1000 / 51 = 19,6078…
        assert_eq!(
            eur_try(dec!(51)).convert(money(dec!(1000), Currency::Try)),
            Ok(money(dec!(19.61), Currency::Eur))
        );
    }

    #[test]
    fn collection_at_a_different_rate_shows_the_fx_difference() {
        // PLAN.md 4.2: fatura kuru 50, tahsilat kuru 51 → 1.050 TL kambiyo kârı
        let receivable = money(dec!(1050), Currency::Eur);
        let booked = eur_try(dec!(50)).convert(receivable).unwrap();
        let collected = eur_try(dec!(51)).convert(receivable).unwrap();
        assert_eq!(
            collected.checked_sub(booked),
            Ok(money(dec!(1050), Currency::Try))
        );
    }

    #[test]
    fn refuses_a_currency_outside_the_pair() {
        assert_eq!(
            eur_try(dec!(50)).convert(money(dec!(1), Currency::Usd)),
            Err(FxError::WrongCurrency {
                rate_base: Currency::Eur,
                rate_quote: Currency::Try,
                money: Currency::Usd,
            })
        );
    }

    #[test]
    fn rejects_invalid_rates() {
        assert_eq!(
            ExchangeRate::new(Currency::Eur, Currency::Try, dec!(0)),
            Err(FxError::NotPositive)
        );
        assert_eq!(
            ExchangeRate::new(Currency::Eur, Currency::Try, dec!(-50)),
            Err(FxError::NotPositive)
        );
        // Altı basamağa yuvarlanınca sıfır olan kur da geçersizdir.
        assert_eq!(
            ExchangeRate::new(Currency::Eur, Currency::Try, dec!(0.0000001)),
            Err(FxError::NotPositive)
        );
        assert_eq!(
            ExchangeRate::new(Currency::Eur, Currency::Eur, dec!(1)),
            Err(FxError::SameCurrency(Currency::Eur))
        );
    }

    #[test]
    fn rate_is_rounded_to_six_decimals() {
        assert_eq!(eur_try(dec!(50.1234567)).rate(), dec!(50.123457));
    }

    #[test]
    fn conversion_past_the_limit_is_an_error_not_a_panic() {
        let max = money(crate::money::MAX_AMOUNT, Currency::Eur);
        assert_eq!(
            eur_try(dec!(50)).convert(max),
            Err(FxError::Money(MoneyError::OutOfRange))
        );
    }
}
