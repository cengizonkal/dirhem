//! Belgenin üç tutarı: kendi para birimi, TL (defter) ve EUR (rapor) karşılığı
//! (PLAN.md ilke 2 ve 4.1).
//!
//! Karşılıklar belge tarihindeki kurla bir kez hesaplanır ve belgeyle saklanır; kur sonradan
//! değişse de kesilmiş belge değişmez.
//!
//! **Yuvarlama:**
//! - TL karşılığı = tutar × `rate_try`, kuruşa yuvarlanır (yarım, sıfırdan uzağa).
//! - EUR karşılığı: EUR belgede tutarın kendisidir, çeviri yoktur. Diğer belgelerde
//!   *yuvarlanmış* TL karşılığı `eur_rate_try`'ye bölünür ve kuruşa yuvarlanır. Böylece rapor
//!   tutarı defterdeki TL tutarından türer; USD belge önce TL'ye, sonra EUR'ya çevrilir.
//! - Belge toplamı kalemlerin ayrı ayrı çevrilmiş tutarlarının toplamıdır; toplam yeniden
//!   çevrilmez. Yevmiye kuralları bu yüzden dengeyi kalemlerden kurar (bkz. `posting`).

use rust_decimal::{Decimal, RoundingStrategy};

use crate::fx::RATE_SCALE;
use crate::{Currency, ExchangeRate, FxError, Money, MoneyError};

/// Bir tutarın üç hali.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amounts {
    /// İşlemin kendi para birimindeki tutar.
    pub original: Money,
    /// TL karşılığı: resmi defter.
    pub try_amount: Money,
    /// EUR karşılığı: yönetim raporları.
    pub eur_amount: Money,
}

impl Amounts {
    /// Verilen para biriminde sıfır tutar.
    pub fn zero(currency: Currency) -> Self {
        Self {
            original: Money::zero(currency),
            try_amount: Money::zero(Currency::Try),
            eur_amount: Money::zero(Currency::Eur),
        }
    }

    pub fn is_zero(&self) -> bool {
        self.original.is_zero() && self.try_amount.is_zero() && self.eur_amount.is_zero()
    }

    /// Üç tutarı ayrı ayrı toplar. Orijinal para birimleri aynı olmalıdır.
    pub fn checked_add(self, other: Amounts) -> Result<Self, MoneyError> {
        Ok(Self {
            original: self.original.checked_add(other.original)?,
            try_amount: self.try_amount.checked_add(other.try_amount)?,
            eur_amount: self.eur_amount.checked_add(other.eur_amount)?,
        })
    }

    pub fn checked_sub(self, other: Amounts) -> Result<Self, MoneyError> {
        self.checked_add(other.negate())
    }

    pub fn negate(self) -> Self {
        Self {
            original: self.original.negate(),
            try_amount: self.try_amount.negate(),
            eur_amount: self.eur_amount.negate(),
        }
    }

    pub fn abs(self) -> Self {
        let abs = |money: Money| {
            if money.is_negative() {
                money.negate()
            } else {
                money
            }
        };
        Self {
            original: abs(self.original),
            try_amount: abs(self.try_amount),
            eur_amount: abs(self.eur_amount),
        }
    }

    /// Tutarın bir kısmı: `part / whole` oranında, her biri kuruşa yuvarlanmış.
    ///
    /// Kısmi tahsilatta faturanın kapanan kısmının defterdeki TL ve EUR değeri böyle bulunur.
    /// `part` `whole`'a eşitse tutarın kendisi döner (yuvarlama farkı kalmaz). Orijinal para
    /// birimi TL ya da EUR ise o karşılık oransız, `part`'ın kendisidir.
    pub fn portion(self, part: Money) -> Result<Self, MoneyError> {
        if part == self.original {
            return Ok(self);
        }
        if part.currency() != self.original.currency() {
            return Err(MoneyError::CurrencyMismatch {
                left: self.original.currency(),
                right: part.currency(),
            });
        }
        if self.original.is_zero() {
            return Err(MoneyError::OutOfRange);
        }
        let scale = |money: Money| -> Result<Money, MoneyError> {
            let exact = money
                .amount()
                .checked_mul(part.amount())
                .and_then(|product| product.checked_div(self.original.amount()))
                .ok_or(MoneyError::OutOfRange)?;
            Money::new(exact, money.currency())
        };
        let try_amount = match part.currency() {
            Currency::Try => Money::new(part.amount(), Currency::Try)?,
            _ => scale(self.try_amount)?,
        };
        let eur_amount = match part.currency() {
            Currency::Eur => Money::new(part.amount(), Currency::Eur)?,
            _ => scale(self.eur_amount)?,
        };
        Ok(Self {
            original: part,
            try_amount,
            eur_amount,
        })
    }
}

/// Belgenin kurları. Belge tarihinde sabitlenir ve belgeyle saklanır
/// (`rate_try`, `eur_rate_try` sütunları).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DocumentRates {
    currency: Currency,
    /// 1 birim belge para birimi kaç TL eder. TL belgede 1.
    rate_try: Decimal,
    /// O günkü EUR/TRY: rapor karşılığı için.
    eur_rate_try: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum RatesError {
    #[error("kur sıfırdan büyük olmalı")]
    NotPositive,
    #[error("TL belgesinin kuru 1 olmalı")]
    LiraRateNotOne,
    #[error("{document} belgesinin kurları {money} tutarını çeviremez")]
    WrongCurrency { document: Currency, money: Currency },
    #[error(transparent)]
    Money(#[from] MoneyError),
}

impl From<FxError> for RatesError {
    fn from(error: FxError) -> Self {
        match error {
            FxError::Money(error) => Self::Money(error),
            // Kurlar `new`'de denetlendiği için çeviride başka hata beklenmez.
            _ => Self::NotPositive,
        }
    }
}

impl DocumentRates {
    /// Kurları altı basamağa yuvarlayarak oluşturur.
    pub fn new(
        currency: Currency,
        rate_try: Decimal,
        eur_rate_try: Decimal,
    ) -> Result<Self, RatesError> {
        let round = |rate: Decimal| {
            rate.round_dp_with_strategy(RATE_SCALE, RoundingStrategy::MidpointAwayFromZero)
        };
        let (rate_try, eur_rate_try) = (round(rate_try), round(eur_rate_try));
        if rate_try <= Decimal::ZERO || eur_rate_try <= Decimal::ZERO {
            return Err(RatesError::NotPositive);
        }
        if currency == Currency::Try && rate_try != Decimal::ONE {
            return Err(RatesError::LiraRateNotOne);
        }
        Ok(Self {
            currency,
            rate_try,
            eur_rate_try,
        })
    }

    /// TL belgesinin kurları: yalnızca EUR/TRY gerekir.
    pub fn lira(eur_rate_try: Decimal) -> Result<Self, RatesError> {
        Self::new(Currency::Try, Decimal::ONE, eur_rate_try)
    }

    pub fn currency(self) -> Currency {
        self.currency
    }

    pub fn rate_try(self) -> Decimal {
        self.rate_try
    }

    pub fn eur_rate_try(self) -> Decimal {
        self.eur_rate_try
    }

    /// Belge para birimindeki tutarın TL karşılığı.
    pub fn to_try(self, money: Money) -> Result<Money, RatesError> {
        self.check(money)?;
        match self.currency {
            Currency::Try => Ok(money),
            currency => {
                Ok(ExchangeRate::new(currency, Currency::Try, self.rate_try)?.convert(money)?)
            }
        }
    }

    /// Belge para birimindeki tutarın EUR karşılığı.
    pub fn to_eur(self, money: Money) -> Result<Money, RatesError> {
        self.amounts(money).map(|amounts| amounts.eur_amount)
    }

    /// Belge para birimindeki tutarın üç hali.
    pub fn amounts(self, money: Money) -> Result<Amounts, RatesError> {
        let try_amount = self.to_try(money)?;
        let eur_amount = match self.currency {
            Currency::Eur => money,
            _ => ExchangeRate::new(Currency::Eur, Currency::Try, self.eur_rate_try)?
                .convert(try_amount)?,
        };
        Ok(Amounts {
            original: money,
            try_amount,
            eur_amount,
        })
    }

    fn check(self, money: Money) -> Result<(), RatesError> {
        if money.currency() == self.currency {
            Ok(())
        } else {
            Err(RatesError::WrongCurrency {
                document: self.currency,
                money: money.currency(),
            })
        }
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn money(amount: Decimal, currency: Currency) -> Money {
        Money::new(amount, currency).unwrap()
    }

    #[test]
    fn a_euro_document_keeps_its_euros_as_the_report_amount() {
        // PLAN.md 4.2: 1.050 EUR, kur 50
        let rates = DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap();
        assert_eq!(
            rates.amounts(money(dec!(1050), Currency::Eur)),
            Ok(Amounts {
                original: money(dec!(1050), Currency::Eur),
                try_amount: money(dec!(52500), Currency::Try),
                eur_amount: money(dec!(1050), Currency::Eur),
            })
        );
    }

    #[test]
    fn a_lira_document_is_its_own_book_amount() {
        let rates = DocumentRates::lira(dec!(51)).unwrap();
        let amounts = rates.amounts(money(dec!(1000), Currency::Try)).unwrap();
        assert_eq!(amounts.try_amount, money(dec!(1000), Currency::Try));
        // 1000 / 51 = 19,6078…
        assert_eq!(amounts.eur_amount, money(dec!(19.61), Currency::Eur));
    }

    #[test]
    fn a_dollar_document_goes_through_lira_to_euro() {
        // 100 USD × 45,123456 = 4.512,3456 → 4.512,35 TL; 4.512,35 / 50 = 90,247 → 90,25 EUR
        let rates = DocumentRates::new(Currency::Usd, dec!(45.123456), dec!(50)).unwrap();
        let amounts = rates.amounts(money(dec!(100), Currency::Usd)).unwrap();
        assert_eq!(amounts.try_amount, money(dec!(4512.35), Currency::Try));
        assert_eq!(amounts.eur_amount, money(dec!(90.25), Currency::Eur));
    }

    #[test]
    fn rates_are_checked() {
        assert_eq!(
            DocumentRates::new(Currency::Try, dec!(2), dec!(50)),
            Err(RatesError::LiraRateNotOne)
        );
        assert_eq!(
            DocumentRates::new(Currency::Eur, dec!(0), dec!(50)),
            Err(RatesError::NotPositive)
        );
        assert_eq!(
            DocumentRates::new(Currency::Eur, dec!(50), dec!(-1)),
            Err(RatesError::NotPositive)
        );
        let rates = DocumentRates::new(Currency::Eur, dec!(50.1234567), dec!(50)).unwrap();
        assert_eq!(rates.rate_try(), dec!(50.123457));
    }

    #[test]
    fn only_the_document_currency_is_converted() {
        let rates = DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap();
        assert_eq!(
            rates.to_try(money(dec!(1), Currency::Usd)),
            Err(RatesError::WrongCurrency {
                document: Currency::Eur,
                money: Currency::Usd
            })
        );
    }

    #[test]
    fn a_portion_is_proportional_and_the_whole_is_exact() {
        let rates = DocumentRates::new(Currency::Usd, dec!(33.333333), dec!(50)).unwrap();
        let whole = rates.amounts(money(dec!(100), Currency::Usd)).unwrap();
        assert_eq!(whole.try_amount, money(dec!(3333.33), Currency::Try));

        let third = whole.portion(money(dec!(33.33), Currency::Usd)).unwrap();
        // 3.333,33 × 33,33 / 100 = 1.110,999…
        assert_eq!(third.try_amount, money(dec!(1111.00), Currency::Try));
        assert_eq!(whole.portion(whole.original), Ok(whole));

        // EUR'da EUR karşılığı oransız, kendisidir.
        let rates = DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap();
        let whole = rates.amounts(money(dec!(1050), Currency::Eur)).unwrap();
        let half = whole.portion(money(dec!(525), Currency::Eur)).unwrap();
        assert_eq!(half.eur_amount, money(dec!(525), Currency::Eur));
        assert_eq!(half.try_amount, money(dec!(26250), Currency::Try));
    }
}
