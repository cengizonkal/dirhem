//! Fatura hesabı: kalem tutarları ve toplamlar.
//!
//! Kurallar (PLAN.md 6.5): KDV kalem bazında hesaplanır ve kuruşa yuvarlanır; fatura
//! toplamları kalemlerin toplamıdır, yeniden yuvarlanmaz. KDV toplamı oranlara göre ayrılır.

use rust_decimal::{Decimal, RoundingStrategy};

use crate::{Currency, Money, MoneyError, VatRate};

/// Birim fiyatların ondalık basamak sayısı. Veritabanında `NUMERIC(18,4)`.
pub const UNIT_PRICE_SCALE: u32 = 4;

/// Bir fatura kaleminin girdileri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Line {
    /// Adet.
    pub quantity: u32,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub vat_rate: VatRate,
}

/// Bir kalemin hesaplanmış tutarları.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LineAmounts {
    /// Miktar × birim fiyat, iskontodan önce.
    pub list: Money,
    pub discount: Money,
    /// İskonto düşülmüş, KDV hariç tutar.
    pub net: Money,
    pub vat: Money,
    pub vat_rate: VatRate,
}

/// Faturanın toplamları.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Totals {
    pub list: Money,
    pub discount: Money,
    pub net: Money,
    /// KDV, orana göre; oran sırasıyla. Yalnızca faturada geçen oranlar bulunur.
    pub vat_by_rate: Vec<(VatRate, Money)>,
    pub vat: Money,
    pub gross: Money,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum InvoiceError {
    #[error("miktar sıfırdan büyük olmalı")]
    ZeroQuantity,
    #[error("birim fiyat eksi olamaz ve en çok {UNIT_PRICE_SCALE} ondalık basamak taşıyabilir")]
    InvalidUnitPrice,
    #[error("iskonto %0 ile %100 arasında olmalı")]
    InvalidDiscount,
    #[error(transparent)]
    Money(#[from] MoneyError),
}

impl Line {
    /// Kalemin tutarlarını hesaplar. Birim fiyat KDV hariçtir.
    pub fn amounts(&self, currency: Currency) -> Result<LineAmounts, InvoiceError> {
        let (list, net) = self.priced(currency)?;
        let discount = list.checked_sub(net)?;
        let vat = self.vat_rate.vat_on(net)?;

        Ok(LineAmounts {
            list,
            discount,
            net,
            vat,
            vat_rate: self.vat_rate,
        })
    }

    /// Birim fiyatı KDV dahil yazılmış kalemin tutarları (tedarikçinin faturası fiyatları KDV
    /// dahil gösterdiğinde).
    ///
    /// Kalemin KDV dahil tutarı miktar × birim fiyattır (iskontosu düşülmüş, kuruşa
    /// yuvarlanmış). KDV bunun içinden çıkar ([`VatRate::vat_in`]); KDV hariç tutar kalandır.
    /// Böylece kalemlerin KDV dahil toplamı faturadaki genel toplama kuruşu kuruşuna eşittir;
    /// fiyatı önce KDV hariçe çevirip yuvarlamak bunu vermez. Liste tutarı ve iskonto da KDV
    /// hariç döner.
    pub fn amounts_vat_included(&self, currency: Currency) -> Result<LineAmounts, InvoiceError> {
        let (list_gross, gross) = self.priced(currency)?;
        let vat = self.vat_rate.vat_in(gross)?;
        let net = gross.checked_sub(vat)?;
        let list = list_gross.checked_sub(self.vat_rate.vat_in(list_gross)?)?;
        let discount = list.checked_sub(net)?;

        Ok(LineAmounts {
            list,
            discount,
            net,
            vat,
            vat_rate: self.vat_rate,
        })
    }

    /// Girdileri denetler; miktar × birim fiyatı ve iskontosu düşülmüş halini verir (ikisi de
    /// kuruşa yuvarlanmış, birim fiyat nasıl yazıldıysa öyle: KDV hariç ya da dahil).
    fn priced(&self, currency: Currency) -> Result<(Money, Money), InvoiceError> {
        if self.quantity == 0 {
            return Err(InvoiceError::ZeroQuantity);
        }
        if self.unit_price.is_sign_negative() && !self.unit_price.is_zero()
            || self.unit_price.normalize().scale() > UNIT_PRICE_SCALE
        {
            return Err(InvoiceError::InvalidUnitPrice);
        }
        if self.discount_percent < Decimal::ZERO || self.discount_percent > Decimal::ONE_HUNDRED {
            return Err(InvoiceError::InvalidDiscount);
        }

        let list_exact = Decimal::from(self.quantity)
            .checked_mul(self.unit_price)
            .ok_or(MoneyError::OutOfRange)?;
        let list = Money::new(list_exact, currency)?;
        // İskontolu tutar yuvarlanmamış liste tutarından hesaplanır; iskonto aradaki farktır.
        let discounted_exact = (list_exact * (Decimal::ONE_HUNDRED - self.discount_percent)
            / Decimal::ONE_HUNDRED)
            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero);
        Ok((list, Money::new(discounted_exact, currency)?))
    }
}

/// Kalem tutarlarından fatura toplamlarını çıkarır.
pub fn totals(currency: Currency, lines: &[LineAmounts]) -> Result<Totals, InvoiceError> {
    let list = Money::sum(currency, lines.iter().map(|line| line.list))?;
    let discount = Money::sum(currency, lines.iter().map(|line| line.discount))?;
    let net = Money::sum(currency, lines.iter().map(|line| line.net))?;

    let mut vat_by_rate: Vec<(VatRate, Money)> = Vec::new();
    for line in lines {
        match vat_by_rate
            .iter_mut()
            .find(|(rate, _)| *rate == line.vat_rate)
        {
            Some((_, total)) => *total = total.checked_add(line.vat)?,
            None => vat_by_rate.push((line.vat_rate, line.vat)),
        }
    }
    vat_by_rate.sort_by_key(|(rate, _)| *rate);

    let vat = Money::sum(currency, vat_by_rate.iter().map(|(_, total)| *total))?;
    let gross = net.checked_add(vat)?;

    Ok(Totals {
        list,
        discount,
        net,
        vat_by_rate,
        vat,
        gross,
    })
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn rate(percent: Decimal) -> VatRate {
        VatRate::from_percent(percent).unwrap()
    }

    fn eur(amount: Decimal) -> Money {
        Money::new(amount, Currency::Eur).unwrap()
    }

    fn line(quantity: u32, unit_price: Decimal, discount: Decimal, vat: Decimal) -> Line {
        Line {
            quantity,
            unit_price,
            discount_percent: discount,
            vat_rate: rate(vat),
        }
    }

    #[test]
    fn a_plain_line() {
        // PLAN.md 4.2: 10 × 100 EUR + %5 KDV
        let amounts = line(10, dec!(100), dec!(0), dec!(5))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.list, eur(dec!(1000)));
        assert_eq!(amounts.discount, eur(dec!(0)));
        assert_eq!(amounts.net, eur(dec!(1000)));
        assert_eq!(amounts.vat, eur(dec!(50)));
    }

    #[test]
    fn discount_reduces_the_net_and_the_vat() {
        let amounts = line(3, dec!(19.99), dec!(10), dec!(16))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.list, eur(dec!(59.97)));
        assert_eq!(amounts.net, eur(dec!(53.97))); // 53,973
        assert_eq!(amounts.discount, eur(dec!(6.00)));
        assert_eq!(amounts.vat, eur(dec!(8.64))); // 8,6352
    }

    #[test]
    fn four_decimal_unit_prices_are_kept_until_the_line_total() {
        let amounts = line(1000, dec!(0.1234), dec!(0), dec!(5))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.net, eur(dec!(123.40)));
        assert_eq!(amounts.vat, eur(dec!(6.17)));
    }

    #[test]
    fn a_vat_included_unit_price_keeps_the_gross_total_of_the_invoice() {
        // Tedarikçinin faturası: 250 × 0,60 EUR, KDV %5 dahil = 150,00 EUR.
        let amounts = line(250, dec!(0.60), dec!(0), dec!(5))
            .amounts_vat_included(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.vat, eur(dec!(7.14))); // 150 × 5 / 105 = 7,1428…
        assert_eq!(amounts.net, eur(dec!(142.86)));
        assert_eq!(amounts.list, eur(dec!(142.86)));
        assert_eq!(amounts.discount, eur(dec!(0)));
        assert_eq!(amounts.net.checked_add(amounts.vat), Ok(eur(dec!(150))));

        // Fiyatı KDV hariçe çevirip (0,60 / 1,05 = 0,5714) girmek toplamı tutturmaz.
        let converted = line(250, dec!(0.5714), dec!(0), dec!(5))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(
            converted.net.checked_add(converted.vat),
            Ok(eur(dec!(149.99)))
        );
    }

    #[test]
    fn a_vat_included_line_without_vat_is_the_plain_line() {
        let included = line(7, dec!(12.3456), dec!(0), dec!(0))
            .amounts_vat_included(Currency::Eur)
            .unwrap();
        let plain = line(7, dec!(12.3456), dec!(0), dec!(0))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(included, plain);
    }

    #[test]
    fn a_vat_included_line_with_a_discount() {
        // 3 × 23,20 = 69,60 dahil; %10 iskonto → 62,64 dahil; KDV %16: 8,64; hariç 54,00.
        let amounts = line(3, dec!(23.20), dec!(10), dec!(16))
            .amounts_vat_included(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.vat, eur(dec!(8.64)));
        assert_eq!(amounts.net, eur(dec!(54.00)));
        assert_eq!(amounts.list, eur(dec!(60.00)));
        assert_eq!(amounts.discount, eur(dec!(6.00)));
    }

    #[test]
    fn vat_included_lines_are_checked_like_plain_lines() {
        assert_eq!(
            line(0, dec!(1), dec!(0), dec!(5)).amounts_vat_included(Currency::Eur),
            Err(InvoiceError::ZeroQuantity)
        );
        assert_eq!(
            line(1, dec!(1.00001), dec!(0), dec!(5)).amounts_vat_included(Currency::Eur),
            Err(InvoiceError::InvalidUnitPrice)
        );
    }

    #[test]
    fn a_full_discount_gives_a_free_line() {
        let amounts = line(2, dec!(50), dec!(100), dec!(5))
            .amounts(Currency::Eur)
            .unwrap();
        assert_eq!(amounts.net, eur(dec!(0)));
        assert_eq!(amounts.discount, eur(dec!(100)));
        assert_eq!(amounts.vat, eur(dec!(0)));
    }

    #[test]
    fn rejects_invalid_lines() {
        let currency = Currency::Eur;
        assert_eq!(
            line(0, dec!(1), dec!(0), dec!(5)).amounts(currency),
            Err(InvoiceError::ZeroQuantity)
        );
        assert_eq!(
            line(1, dec!(-1), dec!(0), dec!(5)).amounts(currency),
            Err(InvoiceError::InvalidUnitPrice)
        );
        assert_eq!(
            line(1, dec!(1.00001), dec!(0), dec!(5)).amounts(currency),
            Err(InvoiceError::InvalidUnitPrice)
        );
        assert_eq!(
            line(1, dec!(1), dec!(100.01), dec!(5)).amounts(currency),
            Err(InvoiceError::InvalidDiscount)
        );
        assert_eq!(
            line(1, dec!(1), dec!(-1), dec!(5)).amounts(currency),
            Err(InvoiceError::InvalidDiscount)
        );
    }

    #[test]
    fn totals_split_vat_by_rate_in_rate_order() {
        let lines: Vec<LineAmounts> = [
            line(2, dec!(100), dec!(0), dec!(16)),
            line(10, dec!(100), dec!(0), dec!(5)),
            line(1, dec!(40), dec!(0), dec!(0)),
            line(1, dec!(50), dec!(10), dec!(5)),
        ]
        .iter()
        .map(|l| l.amounts(Currency::Eur).unwrap())
        .collect();

        let totals = totals(Currency::Eur, &lines).unwrap();

        assert_eq!(totals.list, eur(dec!(1290)));
        assert_eq!(totals.discount, eur(dec!(5)));
        assert_eq!(totals.net, eur(dec!(1285)));
        assert_eq!(
            totals.vat_by_rate,
            vec![
                (rate(dec!(0)), eur(dec!(0))),
                (rate(dec!(5)), eur(dec!(52.25))),
                (rate(dec!(16)), eur(dec!(32))),
            ]
        );
        assert_eq!(totals.vat, eur(dec!(84.25)));
        assert_eq!(totals.gross, eur(dec!(1369.25)));
    }

    #[test]
    fn totals_of_no_lines_are_zero() {
        let totals = totals(Currency::Try, &[]).unwrap();
        assert_eq!(totals.gross, Money::zero(Currency::Try));
        assert!(totals.vat_by_rate.is_empty());
    }

    #[test]
    fn invoice_total_is_the_sum_of_rounded_lines_not_a_rounded_sum() {
        // Üç kalemin her birinde KDV 0,005'ten yukarı yuvarlanır: 3 × 0,01 = 0,03.
        // Toplam üzerinden hesaplansaydı 0,30 × %5 = 0,015 → 0,02 çıkardı.
        let lines: Vec<LineAmounts> = (0..3)
            .map(|_| {
                line(1, dec!(0.10), dec!(0), dec!(5))
                    .amounts(Currency::Eur)
                    .unwrap()
            })
            .collect();
        let totals = totals(Currency::Eur, &lines).unwrap();
        assert_eq!(totals.vat, eur(dec!(0.03)));
        assert_eq!(totals.gross, eur(dec!(0.33)));
    }
}
