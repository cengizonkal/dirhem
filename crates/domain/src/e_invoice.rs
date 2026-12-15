//! KKTC e-Fatura kuralları (docs/e-fatura-plani.md): numara biçimi, tarih sınırları ve
//! Maliye'nin toplam denetimi.
//!
//! Maliye gönderilen toplamları kendisi yeniden hesaplar ve bir kuruş farkta faturayı reddeder.
//! [`Amounts::of`] aynı hesabı yapar; fatura hesabının ([`crate::invoice::totals`]) bununla
//! aynı sonucu verdiği özellik testiyle denetlenir.

use std::fmt;
use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy};
use time::{Date, Duration, Month};

/// Fatura tarihi en çok bu kadar gün geride olabilir.
pub const MAX_AGE_DAYS: i64 = 14;

/// Bir e-Fatura'da en çok kalem. Maliye sınır koymuyor; isteğin boyu böyle sınırlı kalır.
pub const MAX_LINES: usize = 200;

/// VKN: dokuz rakam.
pub fn is_vkn(text: &str) -> bool {
    text.len() == 9 && text.bytes().all(|b| b.is_ascii_digit())
}

/// Şube kodu: 1–9 büyük Latin harfi ya da rakam. Tire numaranın ayırıcısıdır.
pub fn is_branch(text: &str) -> bool {
    (1..=9).contains(&text.len())
        && text
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

/// e-Fatura numarası: `VKN-YIL-ŞUBE-SIRA`, sıra 11 haneli.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Number {
    pub vkn: String,
    pub year: i32,
    pub branch: String,
    pub sequence: u32,
}

impl fmt::Display for Number {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}-{:04}-{}-{:011}",
            self.vkn, self.year, self.branch, self.sequence
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("e-Fatura numarası VKN-YIL-ŞUBE-SIRA biçiminde değil")]
pub struct NumberError;

impl FromStr for Number {
    type Err = NumberError;

    fn from_str(text: &str) -> Result<Self, NumberError> {
        let mut parts = text.split('-');
        let (Some(vkn), Some(year), Some(branch), Some(sequence), None) = (
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
            parts.next(),
        ) else {
            return Err(NumberError);
        };
        if !is_vkn(vkn) || year.len() != 4 || sequence.len() != 11 || branch.is_empty() {
            return Err(NumberError);
        }
        Ok(Self {
            vkn: vkn.to_owned(),
            year: year.parse().map_err(|_| NumberError)?,
            branch: branch.to_owned(),
            sequence: sequence.parse().map_err(|_| NumberError)?,
        })
    }
}

/// Numaranın satıcı VKN'si; biçimi farklı olsa da ilk dokuz rakam okunur.
pub fn seller_vkn(number: &str) -> Option<&str> {
    number.split('-').next().filter(|vkn| is_vkn(vkn))
}

/// Faturanın iptal edilebileceği son gün: fatura tarihini izleyen ayın 20'si.
pub fn cancel_until(invoice_date: Date) -> Date {
    let (year, month) = match invoice_date.month() {
        Month::December => (invoice_date.year() + 1, Month::January),
        month => (invoice_date.year(), month.next()),
    };
    Date::from_calendar_date(year, month, 20).unwrap_or(Date::MAX)
}

/// Bugün kesilebilecek en eski fatura tarihi.
pub fn oldest_date(today: Date) -> Date {
    today - Duration::days(MAX_AGE_DAYS)
}

/// Maliye'nin toplamları hesaplarken kullandığı kalem bilgisi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmountLine {
    pub quantity: Decimal,
    pub unit_price: Decimal,
    pub discount: Decimal,
    pub tax: Decimal,
}

/// Maliye'nin hesapladığı toplamlar.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Amounts {
    /// `faturaToplami`: miktar × fiyat, her satır kuruşa yuvarlanmış.
    pub list: Decimal,
    /// `iskontoToplami`
    pub discount: Decimal,
    /// `kdvToplami`
    pub tax: Decimal,
    /// `vergiDahilToplam` ve `odenecekToplam`
    pub gross: Decimal,
}

impl Amounts {
    pub fn of(lines: &[AmountLine]) -> Self {
        let list: Decimal = lines
            .iter()
            .map(|line| {
                (line.quantity * line.unit_price)
                    .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
            })
            .sum();
        let discount: Decimal = lines.iter().map(|line| line.discount).sum();
        let tax: Decimal = lines.iter().map(|line| line.tax).sum();
        Self {
            list,
            discount,
            tax,
            gross: list - discount + tax,
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use time::macros::date;

    use super::*;
    use crate::invoice::{Line, totals};
    use crate::{Currency, VatRate};

    #[test]
    fn number_round_trips() {
        let number = Number {
            vkn: "123456789".to_owned(),
            year: 2026,
            branch: "KASA1".to_owned(),
            sequence: 1,
        };
        let text = "123456789-2026-KASA1-00000000001";
        assert_eq!(number.to_string(), text);
        assert_eq!(text.parse(), Ok(number));
        for wrong in [
            "",
            "123456789-2026-KASA1-1",
            "12345678-2026-KASA1-00000000001",
            "123456789-26-KASA1-00000000001",
            "123456789-2026-KA-SA-00000000001",
        ] {
            assert_eq!(wrong.parse::<Number>(), Err(NumberError), "{wrong}");
        }
        assert_eq!(seller_vkn(text), Some("123456789"));
        assert_eq!(seller_vkn("FT-2026-1"), None);
    }

    #[test]
    fn vkn_and_branch() {
        assert!(is_vkn("123456789"));
        assert!(!is_vkn("12345678"));
        assert!(!is_vkn("12345678a"));
        for branch in ["DIRHEM", "KASA1", "1", "ABCDEFGHI"] {
            assert!(is_branch(branch), "{branch}");
        }
        for branch in ["", "dirhem", "ŞUBE", "A-B", "ABCDEFGHIJ", "A B"] {
            assert!(!is_branch(branch), "{branch}");
        }
    }

    #[test]
    fn cancel_until_is_the_twentieth_of_the_next_month() {
        assert_eq!(cancel_until(date!(2026 - 03 - 15)), date!(2026 - 04 - 20));
        assert_eq!(cancel_until(date!(2026 - 12 - 31)), date!(2027 - 01 - 20));
        assert_eq!(cancel_until(date!(2026 - 01 - 31)), date!(2026 - 02 - 20));
    }

    #[test]
    fn oldest_date_is_fourteen_days_back() {
        assert_eq!(oldest_date(date!(2026 - 12 - 15)), date!(2026 - 12 - 01));
    }

    proptest! {
        /// Programın toplamları Maliye'nin hesabıyla kuruşu kuruşuna aynıdır: fatura
        /// "toplam tutarsız" diye reddedilmez.
        #[test]
        fn our_totals_match_the_ministry(
            lines in prop::collection::vec(
                (1u32..5_000, 1i64..10_000_000, 0i64..=10_000, 0i64..=2_000),
                1..30,
            )
        ) {
            let amounts: Vec<_> = lines
                .iter()
                .map(|(quantity, price, discount, vat)| {
                    let line = Line {
                        quantity: *quantity,
                        unit_price: Decimal::new(*price, 4),
                        discount_percent: Decimal::new(*discount, 2),
                        vat_rate: VatRate::from_percent(Decimal::new(*vat, 2)).unwrap(),
                    };
                    (line, line.amounts(Currency::Eur).unwrap())
                })
                .collect();
            let ours = totals(
                Currency::Eur,
                &amounts.iter().map(|(_, a)| *a).collect::<Vec<_>>(),
            )
            .unwrap();
            let theirs = Amounts::of(
                &amounts
                    .iter()
                    .map(|(line, a)| AmountLine {
                        quantity: Decimal::from(line.quantity),
                        unit_price: line.unit_price,
                        discount: a.discount.amount(),
                        tax: a.vat.amount(),
                    })
                    .collect::<Vec<_>>(),
            );
            prop_assert_eq!(theirs.list, ours.list.amount());
            prop_assert_eq!(theirs.discount, ours.discount.amount());
            prop_assert_eq!(theirs.tax, ours.vat.amount());
            prop_assert_eq!(theirs.gross, ours.gross.amount());
            // İndirim satır tutarını aşmaz (Maliye'nin dördüncü aşama kuralı).
            for (_, a) in &amounts {
                prop_assert!(a.discount.amount() >= Decimal::ZERO);
                prop_assert!(a.discount.amount() <= a.list.amount());
            }
        }
    }
}
