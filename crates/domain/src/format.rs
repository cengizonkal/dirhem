//! Türkçe sayı ve tutar yazımı ve okunması: binlik ayırıcı nokta, ondalık ayırıcı virgül.

use std::str::FromStr;

use rust_decimal::{Decimal, RoundingStrategy};

use crate::Money;

/// Sayıyı verilen ondalık basamakla yazar: `1234.5` → `1.234,50`.
pub fn decimal(value: Decimal, decimals: u32) -> String {
    let mut rounded =
        value.round_dp_with_strategy(decimals, RoundingStrategy::MidpointAwayFromZero);
    rounded.rescale(decimals);
    let negative = rounded.is_sign_negative() && !rounded.is_zero();
    let digits = rounded.abs().to_string();
    let (whole, fraction) = digits.split_once('.').unwrap_or((&digits, ""));

    let mut out = String::new();
    if negative {
        out.push('-');
    }
    for (index, digit) in whole.chars().enumerate() {
        if index > 0 && (whole.len() - index).is_multiple_of(3) {
            out.push('.');
        }
        out.push(digit);
    }
    if !fraction.is_empty() {
        out.push(',');
        out.push_str(fraction);
    }
    out
}

/// Tutarı para birimi koduyla yazar: `1.050,00 EUR`.
pub fn money(value: Money) -> String {
    format!("{} {}", decimal(value.amount(), 2), value.currency())
}

/// Yüzdeyi gereksiz sıfırlar olmadan yazar: `5`, `16`, `7,5`.
pub fn percent(value: Decimal) -> String {
    let value = value.normalize();
    decimal(value, value.scale())
}

/// Türkçe alfabe sırası: büyük/küçük harf ayrımı yok, `I` ile `ı`, `İ` ile `i` eş.
/// Alfabe dışındaki harfler (q, w, x, rakamlar, işaretler) Unicode sırasıyla alfabenin
/// önüne (rakamlar, işaretler) ya da arkasına (q, w, x) yerleşir; veritabanının `tr-x-icu`
/// sıralamasına yakındır ama onun yerine geçmez.
pub fn turkish_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    const ALPHABET: &str = "abcçdefgğhıijklmnoöprsştuüvyz";
    fn key(c: char) -> (u8, u32) {
        let lower = match c {
            'I' => 'ı',
            'İ' => 'i',
            other => other.to_lowercase().next().unwrap_or(other),
        };
        match ALPHABET.chars().position(|letter| letter == lower) {
            Some(rank) => (1, rank as u32),
            None if lower.is_alphabetic() => (2, lower as u32),
            None => (0, lower as u32),
        }
    }
    a.chars().map(key).cmp(b.chars().map(key))
}

/// Tarihi Türkçe yazar: `24.11.2026`.
pub fn date(value: time::Date) -> String {
    format!(
        "{:02}.{:02}.{}",
        value.day(),
        u8::from(value.month()),
        value.year()
    )
}

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

/// Ayın adı: `Kasım`.
pub fn month_name(month: time::Month) -> &'static str {
    MONTHS[usize::from(u8::from(month)) - 1]
}

/// Ayın üç harfli kısa adı (grafik ekseni): `Kas`, `Şub`, `Ağu`.
pub fn month_short(month: time::Month) -> String {
    month_name(month).chars().take(3).collect()
}

/// Ay ve yıl: `Kasım 2026`.
pub fn month_year(value: time::Date) -> String {
    format!("{} {}", month_name(value.month()), value.year())
}

/// Birim fiyatı en az iki basamakla, gerekiyorsa dört basamağa kadar yazar:
/// `42.5` → `42,50`, `12.3456` → `12,3456`.
pub fn unit_price(value: Decimal) -> String {
    let scale = value.normalize().scale().clamp(2, 4);
    decimal(value, scale)
}

/// Kullanıcının yazdığı sayı okunamadı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum ParseNumberError {
    #[error("Bir sayı yazın.")]
    Empty,
    #[error("Sayı okunamadı. Örnek: 1.234,56")]
    Invalid,
    /// `42.5` gibi: `42,5` mi `425` mi kastedildiği bilinemez.
    #[error("Nokta binlik ayırıcıdır; ondalık için virgül kullanın. Örnek: 1.234,56")]
    DotAsDecimal,
}

/// Türkçe yazılmış sayıyı okur: `1.234,56`, `1234,56`, `42`, `-3,5`, `0,5`.
///
/// Virgül ondalık ayırıcıdır. Nokta yalnızca binlik ayırıcıdır ve üçlü gruplar arasında
/// durmalıdır: `1.234` bin iki yüz otuz dörttür, `42.5` ise belirsiz olduğu için reddedilir.
/// Baştaki ve sondaki boşluklar yok sayılır.
pub fn parse_decimal(input: &str) -> Result<Decimal, ParseNumberError> {
    let text = input.trim();
    if text.is_empty() {
        return Err(ParseNumberError::Empty);
    }
    let (negative, unsigned) = match text.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (whole, fraction) = match unsigned.split_once(',') {
        Some((whole, fraction)) => (whole, Some(fraction)),
        None => (unsigned, None),
    };
    let all_digits = |part: &str| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit());

    if let Some(fraction) = fraction
        && !all_digits(fraction)
    {
        return Err(ParseNumberError::Invalid);
    }
    let mut groups = whole.split('.');
    let first = groups.next().unwrap_or_default();
    let rest: Vec<&str> = groups.collect();
    if !all_digits(first) || rest.iter().any(|group| !all_digits(group)) {
        return Err(ParseNumberError::Invalid);
    }
    if !rest.is_empty() && (first.len() > 3 || rest.iter().any(|group| group.len() != 3)) {
        return Err(ParseNumberError::DotAsDecimal);
    }

    let mut plain = String::with_capacity(text.len());
    if negative {
        plain.push('-');
    }
    plain.push_str(first);
    rest.iter().for_each(|group| plain.push_str(group));
    if let Some(fraction) = fraction {
        plain.push('.');
        plain.push_str(fraction);
    }
    Decimal::from_str_exact(&plain)
        .or_else(|_| Decimal::from_str(&plain))
        .map_err(|_| ParseNumberError::Invalid)
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;
    use crate::Currency;

    #[test]
    fn groups_thousands_with_dots_and_uses_a_decimal_comma() {
        assert_eq!(decimal(dec!(0), 2), "0,00");
        assert_eq!(decimal(dec!(5), 2), "5,00");
        assert_eq!(decimal(dec!(999.9), 2), "999,90");
        assert_eq!(decimal(dec!(1000), 2), "1.000,00");
        assert_eq!(decimal(dec!(1234567.891), 2), "1.234.567,89");
        assert_eq!(decimal(dec!(52500), 0), "52.500");
        assert_eq!(decimal(dec!(12.3456), 4), "12,3456");
    }

    #[test]
    fn rounds_half_away_from_zero() {
        assert_eq!(decimal(dec!(1.005), 2), "1,01");
        assert_eq!(decimal(dec!(-1.005), 2), "-1,01");
        assert_eq!(decimal(dec!(0.5), 0), "1");
    }

    #[test]
    fn negative_numbers_keep_their_sign_but_zero_does_not() {
        assert_eq!(decimal(dec!(-1234.5), 2), "-1.234,50");
        assert_eq!(decimal(dec!(-0.001), 2), "0,00");
    }

    #[test]
    fn money_carries_its_currency_code() {
        let amount = Money::new(dec!(1050), Currency::Eur).unwrap();
        assert_eq!(money(amount), "1.050,00 EUR");
    }

    #[test]
    fn turkish_alphabetical_order() {
        let mut names = vec![
            "Zeta", "çay", "Cam", "ılık", "İnce", "Işık", "iğne", "Öz", "ok", "şeker", "Su",
            "Ürün", "ufuk", "Ğ",
        ];
        names.sort_by(|a, b| turkish_cmp(a, b));
        assert_eq!(
            names,
            [
                "Cam", "çay", "Ğ", "ılık", "Işık", "iğne", "İnce", "ok", "Öz", "Su", "şeker",
                "ufuk", "Ürün", "Zeta"
            ]
        );
        assert_eq!(turkish_cmp("ISIL", "ısıl"), std::cmp::Ordering::Equal);
        assert_eq!(turkish_cmp("100 MM", "DISH"), std::cmp::Ordering::Less);
    }

    #[test]
    fn dates_are_day_month_year() {
        assert_eq!(date(time::macros::date!(2026 - 03 - 05)), "05.03.2026");
        assert_eq!(date(time::macros::date!(2026 - 11 - 24)), "24.11.2026");
    }

    #[test]
    fn writes_month_names_in_turkish() {
        assert_eq!(
            month_year(time::macros::date!(2026 - 11 - 24)),
            "Kasım 2026"
        );
        assert_eq!(month_short(time::Month::February), "Şub");
        assert_eq!(month_short(time::Month::August), "Ağu");
        assert_eq!(month_short(time::Month::December), "Ara");
    }

    #[test]
    fn unit_price_shows_two_to_four_decimals() {
        assert_eq!(unit_price(dec!(42.5)), "42,50");
        assert_eq!(unit_price(dec!(42.5000)), "42,50");
        assert_eq!(unit_price(dec!(1234)), "1.234,00");
        assert_eq!(unit_price(dec!(12.3456)), "12,3456");
        assert_eq!(unit_price(dec!(0.12345)), "0,1235");
    }

    #[test]
    fn reads_turkish_numbers() {
        assert_eq!(parse_decimal("42"), Ok(dec!(42)));
        assert_eq!(parse_decimal(" 42,5 "), Ok(dec!(42.5)));
        assert_eq!(parse_decimal("0,5"), Ok(dec!(0.5)));
        assert_eq!(parse_decimal("1234,56"), Ok(dec!(1234.56)));
        assert_eq!(parse_decimal("1.234,56"), Ok(dec!(1234.56)));
        assert_eq!(parse_decimal("1.234"), Ok(dec!(1234)));
        assert_eq!(parse_decimal("12.345.678,9"), Ok(dec!(12345678.9)));
        assert_eq!(parse_decimal("-3,5"), Ok(dec!(-3.5)));
        assert_eq!(parse_decimal("12,3456"), Ok(dec!(12.3456)));
    }

    #[test]
    fn a_dot_is_never_read_as_a_decimal_point() {
        assert_eq!(parse_decimal("42.5"), Err(ParseNumberError::DotAsDecimal));
        assert_eq!(parse_decimal("42.50"), Err(ParseNumberError::DotAsDecimal));
        assert_eq!(
            parse_decimal("1234.567"),
            Err(ParseNumberError::DotAsDecimal)
        );
        assert_eq!(
            parse_decimal("1.23.456"),
            Err(ParseNumberError::DotAsDecimal)
        );
    }

    #[test]
    fn rejects_what_is_not_a_number() {
        assert_eq!(parse_decimal(""), Err(ParseNumberError::Empty));
        assert_eq!(parse_decimal("   "), Err(ParseNumberError::Empty));
        for text in [
            "abc", "1,2,3", ",5", "5,", "-", "1..234", ".5", "1 234", "+5", "1e3",
        ] {
            assert_eq!(
                parse_decimal(text),
                Err(ParseNumberError::Invalid),
                "{text}"
            );
        }
    }

    #[test]
    fn what_is_written_is_read_back() {
        for value in [dec!(0), dec!(42.5), dec!(1234.56), dec!(-1234567.8912)] {
            assert_eq!(parse_decimal(&decimal(value, 4)), Ok(value));
            assert_eq!(parse_decimal(&unit_price(value)), Ok(value));
        }
    }

    #[test]
    fn percent_drops_trailing_zeros() {
        assert_eq!(percent(dec!(5.00)), "5");
        assert_eq!(percent(dec!(16)), "16");
        assert_eq!(percent(dec!(7.50)), "7,5");
        assert_eq!(percent(dec!(0)), "0");
    }
}
