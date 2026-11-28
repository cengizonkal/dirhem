//! Birim fiyat ve fiyat önerisi.

use std::fmt;

use rust_decimal::{Decimal, RoundingStrategy};

use crate::format::{self, ParseNumberError};
use crate::invoice::UNIT_PRICE_SCALE;
use crate::{Currency, Money, MoneyError, Quantity};

/// Bir birim fiyatın alabileceği en büyük değer: `NUMERIC(18,4)` sınırı.
pub const MAX_UNIT_PRICE: Decimal =
    Decimal::from_parts(0xA763_FFFF, 0x0DE0_B6B3, 0, false, UNIT_PRICE_SCALE);

/// Para birimi taşıyan, en çok dört ondalık basamaklı birim fiyat ya da birim maliyet.
/// Eksi olamaz. Veritabanında `NUMERIC(18,4)`.
///
/// Satır tutarı `miktar × birim fiyat` olarak hesaplanır ve o zaman iki basamağa yuvarlanır;
/// birim fiyat dört basamağını korur.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct UnitPrice {
    amount: Decimal,
    currency: Currency,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum UnitPriceError {
    #[error(transparent)]
    NotANumber(#[from] ParseNumberError),
    #[error("Birim fiyat eksi olamaz.")]
    Negative,
    #[error("Birim fiyat en çok {UNIT_PRICE_SCALE} ondalık basamak taşıyabilir.")]
    TooManyDecimals,
    #[error("Birim fiyat çok büyük.")]
    OutOfRange,
}

impl UnitPrice {
    /// Girilen fiyattır: dört basamaktan fazlası sessizce yuvarlanmaz, hatadır.
    pub fn new(amount: Decimal, currency: Currency) -> Result<Self, UnitPriceError> {
        if amount.normalize().scale() > UNIT_PRICE_SCALE {
            return Err(UnitPriceError::TooManyDecimals);
        }
        Self::rounded(amount, currency)
    }

    /// Hesaplanmış fiyat ya da maliyet (ör. toplam maliyet / miktar): dört basamağa
    /// yuvarlanır (yarım, sıfırdan uzağa).
    pub fn rounded(amount: Decimal, currency: Currency) -> Result<Self, UnitPriceError> {
        let mut amount =
            amount.round_dp_with_strategy(UNIT_PRICE_SCALE, RoundingStrategy::MidpointAwayFromZero);
        if amount.is_sign_negative() && !amount.is_zero() {
            return Err(UnitPriceError::Negative);
        }
        if amount > MAX_UNIT_PRICE {
            return Err(UnitPriceError::OutOfRange);
        }
        amount.rescale(UNIT_PRICE_SCALE);
        // `-0` yazılmasın.
        Ok(Self {
            amount: amount.abs(),
            currency,
        })
    }

    /// Kullanıcının yazdığı fiyatı okur: `1.234,5678`.
    pub fn parse(text: &str, currency: Currency) -> Result<Self, UnitPriceError> {
        Self::new(format::parse_decimal(text)?, currency)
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

    /// `miktar × birim fiyat`, iki basamağa yuvarlanmış.
    pub fn total(self, quantity: Quantity) -> Result<Money, MoneyError> {
        let exact = self
            .amount
            .checked_mul(quantity.decimal())
            .ok_or(MoneyError::OutOfRange)?;
        Money::new(exact, self.currency)
    }
}

/// `12.3456 EUR` biçiminde yazar. Türkçe biçim için [`format::unit_price`].
impl fmt::Display for UnitPrice {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} {}", self.amount, self.currency)
    }
}

/// Önerilen fiyatın nereden geldiği. Arayüz bunu fiyatın yanında gösterir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PriceSource {
    /// Müşteriyle anlaşılmış fiyat (`customer_prices`).
    Agreed,
    /// Bu ürünün bu müşteriye kesilen son faturadaki fiyatı.
    LastInvoice,
    /// Ürün kartındaki liste fiyatı.
    ListPrice,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PriceSuggestion {
    pub price: UnitPrice,
    pub source: PriceSource,
}

/// Fatura satırı için fiyat önerir (PLAN.md 6.5): anlaşmalı fiyat → o müşteriye son fatura
/// fiyatı → liste fiyatı. Hiçbiri yoksa öneri yoktur, fiyat elle girilir.
///
/// Yalnızca faturanın para birimindeki fiyatlar önerilir: EUR anlaşmalı fiyat TL faturaya
/// kurla çevrilerek önerilmez, sıradaki kaynağa geçilir. Çeviri gerekiyorsa kullanıcı karar verir.
pub fn suggest_price(
    invoice_currency: Currency,
    agreed: Option<UnitPrice>,
    last_invoice: Option<UnitPrice>,
    list_price: Option<UnitPrice>,
) -> Option<PriceSuggestion> {
    [
        (agreed, PriceSource::Agreed),
        (last_invoice, PriceSource::LastInvoice),
        (list_price, PriceSource::ListPrice),
    ]
    .into_iter()
    .find_map(|(price, source)| {
        price
            .filter(|price| price.currency() == invoice_currency)
            .map(|price| PriceSuggestion { price, source })
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn eur(amount: Decimal) -> UnitPrice {
        UnitPrice::new(amount, Currency::Eur).unwrap()
    }

    #[test]
    fn max_unit_price_is_the_numeric_18_4_limit() {
        assert_eq!(MAX_UNIT_PRICE, dec!(99999999999999.9999));
    }

    #[test]
    fn keeps_four_decimals_and_refuses_more() {
        assert_eq!(eur(dec!(12.3456)).amount(), dec!(12.3456));
        assert_eq!(eur(dec!(42.5)).amount(), dec!(42.5000));
        assert_eq!(
            UnitPrice::new(dec!(1.00001), Currency::Eur),
            Err(UnitPriceError::TooManyDecimals)
        );
        assert_eq!(
            UnitPrice::new(dec!(-1), Currency::Eur),
            Err(UnitPriceError::Negative)
        );
        assert!(UnitPrice::new(dec!(0), Currency::Eur).is_ok());
    }

    #[test]
    fn computed_costs_are_rounded_to_four_decimals() {
        let cost = UnitPrice::rounded(dec!(29400) / dec!(3), Currency::Try).unwrap();
        assert_eq!(cost.amount(), dec!(9800.0000));
        let cost = UnitPrice::rounded(dec!(100) / dec!(3), Currency::Eur).unwrap();
        assert_eq!(cost.amount(), dec!(33.3333));
        assert_eq!(
            UnitPrice::rounded(dec!(-0.00001), Currency::Eur)
                .unwrap()
                .amount(),
            dec!(0)
        );
    }

    #[test]
    fn reads_turkish_text() {
        assert_eq!(
            UnitPrice::parse("1.234,5678", Currency::Eur),
            Ok(eur(dec!(1234.5678)))
        );
        assert_eq!(
            UnitPrice::parse("42.5", Currency::Eur),
            Err(UnitPriceError::NotANumber(ParseNumberError::DotAsDecimal))
        );
    }

    #[test]
    fn line_total_is_rounded_once_at_the_end() {
        let quantity = Quantity::new(1000).unwrap();
        assert_eq!(
            eur(dec!(0.1234)).total(quantity),
            Money::new(dec!(123.40), Currency::Eur)
        );
        assert_eq!(
            eur(dec!(0.0005)).total(Quantity::ONE),
            Money::new(dec!(0.00), Currency::Eur)
        );
    }

    #[test]
    fn suggestion_prefers_agreed_then_last_invoice_then_list() {
        let (agreed, last, list) = (eur(dec!(10)), eur(dec!(11)), eur(dec!(12)));
        let suggest = |a, b, c| suggest_price(Currency::Eur, a, b, c);
        assert_eq!(
            suggest(Some(agreed), Some(last), Some(list)),
            Some(PriceSuggestion {
                price: agreed,
                source: PriceSource::Agreed
            })
        );
        assert_eq!(
            suggest(None, Some(last), Some(list)),
            Some(PriceSuggestion {
                price: last,
                source: PriceSource::LastInvoice
            })
        );
        assert_eq!(
            suggest(None, None, Some(list)),
            Some(PriceSuggestion {
                price: list,
                source: PriceSource::ListPrice
            })
        );
        assert_eq!(suggest(None, None, None), None);
    }

    #[test]
    fn a_price_in_another_currency_is_skipped() {
        let agreed_in_lira = UnitPrice::new(dec!(500), Currency::Try).unwrap();
        let list = eur(dec!(12));
        assert_eq!(
            suggest_price(Currency::Eur, Some(agreed_in_lira), None, Some(list)),
            Some(PriceSuggestion {
                price: list,
                source: PriceSource::ListPrice
            })
        );
        assert_eq!(
            suggest_price(Currency::Usd, Some(agreed_in_lira), None, Some(list)),
            None
        );
    }
}
