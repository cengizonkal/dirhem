//! Tutarın yazıyla okunuşu; faturadaki "Yazı ile" alanı için.

use crate::{Currency, Money};

const ONES: [&str; 10] = [
    "", "bir", "iki", "üç", "dört", "beş", "altı", "yedi", "sekiz", "dokuz",
];
const TENS: [&str; 10] = [
    "", "on", "yirmi", "otuz", "kırk", "elli", "altmış", "yetmiş", "seksen", "doksan",
];
/// Üçer basamaklık öbeklerin adları, küçükten büyüğe.
const GROUPS: [&str; 6] = ["", "bin", "milyon", "milyar", "trilyon", "katrilyon"];

/// Tam sayının Türkçe okunuşu: `1050` → `bin elli`.
pub fn number(value: u64) -> String {
    if value == 0 {
        return "sıfır".to_owned();
    }
    let mut words: Vec<&str> = Vec::new();
    let mut rest = value;
    let mut groups = Vec::new();
    while rest > 0 {
        groups.push((rest % 1000) as usize);
        rest /= 1000;
    }
    for (index, &group) in groups.iter().enumerate().rev() {
        if group == 0 {
            continue;
        }
        // "bir bin" denmez, "bin" denir. Diğer öbeklerde "bir" söylenir: "bir milyon".
        if !(group == 1 && index == 1) {
            let hundreds = group / 100;
            if hundreds > 1 {
                words.push(ONES[hundreds]);
            }
            if hundreds > 0 {
                words.push("yüz");
            }
            words.push(TENS[group / 10 % 10]);
            words.push(ONES[group % 10]);
        }
        words.push(GROUPS[index]);
    }
    words.retain(|word| !word.is_empty());
    words.join(" ")
}

/// Tutarın yazıyla okunuşu: `1.050,25 EUR` → `bin elli Euro yirmi beş Cent`.
pub fn amount(value: Money) -> String {
    let (unit, subunit) = match value.currency() {
        Currency::Try => ("Türk Lirası", "Kuruş"),
        Currency::Eur => ("Euro", "Cent"),
        Currency::Usd => ("ABD Doları", "Cent"),
    };
    // Tutar iki ondalık basamaklıdır: mantis, kuruş cinsinden tam sayıdır.
    let minor_total = value.amount().mantissa().unsigned_abs();
    let whole = u64::try_from(minor_total / 100).expect("tutar sınırı u64'e sığar");
    let minor = (minor_total % 100) as u64;

    let mut text = String::new();
    if value.is_negative() {
        text.push_str("eksi ");
    }
    text.push_str(&number(whole));
    text.push(' ');
    text.push_str(unit);
    if minor > 0 {
        text.push(' ');
        text.push_str(&number(minor));
        text.push(' ');
        text.push_str(subunit);
    }
    text
}

#[cfg(test)]
mod tests {
    use rust_decimal::{Decimal, dec};

    use super::*;

    #[test]
    fn small_numbers() {
        assert_eq!(number(0), "sıfır");
        assert_eq!(number(1), "bir");
        assert_eq!(number(10), "on");
        assert_eq!(number(11), "on bir");
        assert_eq!(number(25), "yirmi beş");
        assert_eq!(number(90), "doksan");
    }

    #[test]
    fn hundreds_and_thousands_drop_the_leading_bir() {
        assert_eq!(number(100), "yüz");
        assert_eq!(number(101), "yüz bir");
        assert_eq!(number(200), "iki yüz");
        assert_eq!(number(999), "dokuz yüz doksan dokuz");
        assert_eq!(number(1000), "bin");
        assert_eq!(number(1001), "bin bir");
        assert_eq!(number(1050), "bin elli");
        assert_eq!(number(1100), "bin yüz");
        assert_eq!(number(2000), "iki bin");
        assert_eq!(number(21_000), "yirmi bir bin");
        assert_eq!(number(100_000), "yüz bin");
        assert_eq!(number(101_000), "yüz bir bin");
    }

    #[test]
    fn millions_and_beyond_keep_bir() {
        assert_eq!(number(1_000_000), "bir milyon");
        assert_eq!(number(1_001_000), "bir milyon bin");
        assert_eq!(number(2_000_000_000), "iki milyar");
        assert_eq!(
            number(1_234_567),
            "bir milyon iki yüz otuz dört bin beş yüz altmış yedi"
        );
        assert_eq!(
            number(9_999_999_999_999_999),
            "dokuz katrilyon dokuz yüz doksan dokuz trilyon dokuz yüz doksan dokuz milyar \
             dokuz yüz doksan dokuz milyon dokuz yüz doksan dokuz bin dokuz yüz doksan dokuz"
        );
    }

    fn money(value: Decimal, currency: Currency) -> Money {
        Money::new(value, currency).unwrap()
    }

    #[test]
    fn amounts_name_the_currency_and_its_subunit() {
        assert_eq!(amount(money(dec!(1050), Currency::Eur)), "bin elli Euro");
        assert_eq!(
            amount(money(dec!(1050.25), Currency::Eur)),
            "bin elli Euro yirmi beş Cent"
        );
        assert_eq!(
            amount(money(dec!(52500), Currency::Try)),
            "elli iki bin beş yüz Türk Lirası"
        );
        assert_eq!(
            amount(money(dec!(800.05), Currency::Usd)),
            "sekiz yüz ABD Doları beş Cent"
        );
    }

    #[test]
    fn amounts_below_one_and_below_zero() {
        assert_eq!(amount(money(dec!(0), Currency::Eur)), "sıfır Euro");
        assert_eq!(
            amount(money(dec!(0.05), Currency::Try)),
            "sıfır Türk Lirası beş Kuruş"
        );
        assert_eq!(
            amount(money(dec!(-12.50), Currency::Eur)),
            "eksi on iki Euro elli Cent"
        );
    }

    #[test]
    fn the_largest_amount_is_spelled_without_panicking() {
        let text = amount(money(crate::money::MAX_AMOUNT, Currency::Try));
        assert!(text.starts_with("dokuz katrilyon"));
        assert!(text.ends_with("doksan dokuz Kuruş"));
    }
}
