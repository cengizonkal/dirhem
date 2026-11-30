//! Hücre değerleri: Excel hücresinden okuma, hücreye yazma.
//!
//! Okuyucu hoşgörülüdür: tutar Excel sayısı ya da `1.234,56` metni, tarih Excel tarihi ya da
//! `gg.aa.yyyy`, para birimi `TL` ya da `€` olabilir. Kayan noktalı Excel sayısı sütunun
//! basamağına yuvarlanır (`5714.299999999999` → `5714,30`).

use std::str::FromStr;

use calamine::Data;
use dirhem_domain::Currency;
use rust_decimal::prelude::FromPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use time::{Date, Duration, Month};

use crate::old_program::fold;

/// Hücreye yazılacak değer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Cell {
    Empty,
    Text(String),
    /// Sayı ve gösterilecek ondalık basamak.
    Number(Decimal, u32),
    Date(Date),
}

/// Sütunun türü: şablondaki biçim ve açılır liste buna göre seçilir.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Text,
    /// Ondalıklı sayı ve basamak sayısı.
    Number(u32),
    Integer,
    Date,
    /// Ay: `2026-10` ya da `10.2026`.
    Month,
    /// Seçenekler; açılır liste olur.
    Choice(&'static [&'static str]),
}

/// Bir hücre türü: boş olmayan hücreden okunur, hücreye yazılır.
pub trait Value: Sized {
    const KIND: Kind;
    fn parse(cell: &Data) -> Result<Self, String>;
    fn cell(&self) -> Cell;
}

/// Sütunun alanı: `T` zorunlu, `Option<T>` isteğe bağlıdır.
pub trait Field: Sized {
    const REQUIRED: bool;
    const KIND: Kind;
    fn read(cell: &Data) -> Result<Self, String>;
    fn cell(&self) -> Cell;
}

impl<T: Value> Field for T {
    const REQUIRED: bool = true;
    const KIND: Kind = T::KIND;

    fn read(cell: &Data) -> Result<Self, String> {
        if is_blank(cell) {
            return Err("Bu sütun boş olamaz.".to_owned());
        }
        T::parse(cell)
    }

    fn cell(&self) -> Cell {
        Value::cell(self)
    }
}

impl<T: Value> Field for Option<T> {
    const REQUIRED: bool = false;
    const KIND: Kind = T::KIND;

    fn read(cell: &Data) -> Result<Self, String> {
        if is_blank(cell) {
            return Ok(None);
        }
        T::parse(cell).map(Some)
    }

    fn cell(&self) -> Cell {
        self.as_ref().map_or(Cell::Empty, Value::cell)
    }
}

pub fn is_blank(cell: &Data) -> bool {
    match cell {
        Data::Empty => true,
        Data::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

/// Hücrenin metin hali: hata mesajında ve metin sütunlarında. Tam sayı ondalıksız yazılır.
pub fn text_of(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => {
            text.trim().to_owned()
        }
        Data::Float(value) => Decimal::from_f64(*value)
            .map(|value| value.normalize().to_string())
            .unwrap_or_else(|| value.to_string()),
        Data::Int(value) => value.to_string(),
        Data::Bool(true) => "evet".to_owned(),
        Data::Bool(false) => "hayır".to_owned(),
        Data::DateTime(value) => excel_serial(value.as_f64())
            .map(dirhem_domain::format::date)
            .unwrap_or_default(),
        Data::Error(error) => format!("#{error:?}"),
    }
}

fn number(cell: &Data) -> Result<Decimal, String> {
    match cell {
        Data::Float(value) => Decimal::from_f64(*value).ok_or_else(|| "Sayı okunamadı.".to_owned()),
        Data::Int(value) => Ok(Decimal::from(*value)),
        Data::DateTime(_) | Data::Bool(_) | Data::Error(_) => Err("Bir sayı yazın.".to_owned()),
        other => {
            let text = text_of(other);
            let compact: String = text.chars().filter(|c| !c.is_whitespace()).collect();
            dirhem_domain::format::parse_decimal(&compact)
                .ok()
                .or_else(|| Decimal::from_str(&compact).ok())
                .ok_or_else(|| {
                    "Sayı okunamadı. Sayıyı 1234,56 ya da 1.234,56 biçiminde yazın.".to_owned()
                })
        }
    }
}

fn rounded(cell: &Data, scale: u32) -> Result<Decimal, String> {
    Ok(number(cell)?
        .round_dp_with_strategy(scale, RoundingStrategy::MidpointAwayFromZero)
        .normalize())
}

fn whole(cell: &Data) -> Result<i64, String> {
    let value = number(cell)?;
    // Excel'in kayan noktası tam sayıyı 2.9999999 yazabilir.
    let near = value.round_dp_with_strategy(6, RoundingStrategy::MidpointAwayFromZero);
    if near.fract() != Decimal::ZERO {
        return Err("Tam sayı yazın.".to_owned());
    }
    i64::try_from(near.trunc()).map_err(|_| "Sayı çok büyük.".to_owned())
}

impl Value for String {
    const KIND: Kind = Kind::Text;

    fn parse(cell: &Data) -> Result<Self, String> {
        match cell {
            Data::Error(_) => Err("Hücrede Excel hatası var.".to_owned()),
            other => Ok(text_of(other)),
        }
    }

    fn cell(&self) -> Cell {
        Cell::Text(self.clone())
    }
}

/// Tutar: iki basamak, eksi olabilir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Money(pub Decimal);

impl Value for Money {
    const KIND: Kind = Kind::Number(2);

    fn parse(cell: &Data) -> Result<Self, String> {
        rounded(cell, 2).map(Money)
    }

    fn cell(&self) -> Cell {
        Cell::Number(self.0, 2)
    }
}

/// Birim fiyat ya da maliyet: dört basamak, eksi olamaz.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Price(pub Decimal);

impl Value for Price {
    const KIND: Kind = Kind::Number(4);

    fn parse(cell: &Data) -> Result<Self, String> {
        let value = rounded(cell, 4)?;
        if value.is_sign_negative() && !value.is_zero() {
            return Err("Eksi olamaz.".to_owned());
        }
        Ok(Price(value))
    }

    fn cell(&self) -> Cell {
        Cell::Number(self.0, 4)
    }
}

/// Kur: bir birimin TL karşılığı, altı basamak, sıfırdan büyük.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Rate(pub Decimal);

impl Value for Rate {
    const KIND: Kind = Kind::Number(6);

    fn parse(cell: &Data) -> Result<Self, String> {
        let value = rounded(cell, 6)?;
        if value <= Decimal::ZERO {
            return Err("Sıfırdan büyük bir kur yazın.".to_owned());
        }
        Ok(Rate(value))
    }

    fn cell(&self) -> Cell {
        Cell::Number(self.0, 6)
    }
}

/// Yüzde: 0 ile 100 arası, iki basamak (`%5` için 5 yazılır).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct Percent(pub Decimal);

impl Value for Percent {
    const KIND: Kind = Kind::Number(2);

    fn parse(cell: &Data) -> Result<Self, String> {
        let text = text_of(cell);
        let value = match text.strip_prefix('%').or_else(|| text.strip_suffix('%')) {
            Some(rest) if matches!(cell, Data::String(_)) => {
                rounded(&Data::String(rest.trim().to_owned()), 2)?
            }
            _ => rounded(cell, 2)?,
        };
        if value < Decimal::ZERO || value > Decimal::ONE_HUNDRED {
            return Err("0 ile 100 arasında bir yüzde yazın (%5 için 5).".to_owned());
        }
        Ok(Percent(value))
    }

    fn cell(&self) -> Cell {
        Cell::Number(self.0, 2)
    }
}

impl Value for u32 {
    const KIND: Kind = Kind::Integer;

    fn parse(cell: &Data) -> Result<Self, String> {
        let value = whole(cell)?;
        u32::try_from(value).map_err(|_| "Eksi olmayan bir tam sayı yazın.".to_owned())
    }

    fn cell(&self) -> Cell {
        Cell::Number(Decimal::from(*self), 0)
    }
}

impl Value for i32 {
    const KIND: Kind = Kind::Integer;

    fn parse(cell: &Data) -> Result<Self, String> {
        i32::try_from(whole(cell)?).map_err(|_| "Sayı çok büyük.".to_owned())
    }

    fn cell(&self) -> Cell {
        Cell::Number(Decimal::from(*self), 0)
    }
}

impl Value for Date {
    const KIND: Kind = Kind::Date;

    fn parse(cell: &Data) -> Result<Self, String> {
        let problem = || "Tarih okunamadı. Tarihi gg.aa.yyyy biçiminde yazın.".to_owned();
        match cell {
            Data::DateTime(value) => excel_serial(value.as_f64()).ok_or_else(problem),
            Data::Float(value) => excel_serial(*value).ok_or_else(problem),
            Data::Int(value) => excel_serial(Decimal::from(*value)).ok_or_else(problem),
            other => parse_date(&text_of(other)).ok_or_else(problem),
        }
    }

    fn cell(&self) -> Cell {
        Cell::Date(*self)
    }
}

/// Ay (maaş ve prim dönemi): ayın ilk günü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct Period(pub Date);

impl Value for Period {
    const KIND: Kind = Kind::Month;

    fn parse(cell: &Data) -> Result<Self, String> {
        let problem = || "Ay okunamadı. Ayı 10.2026 biçiminde yazın.".to_owned();
        let date = match cell {
            Data::DateTime(value) => excel_serial(value.as_f64()),
            Data::Float(_) | Data::Int(_) => None,
            other => {
                let text = text_of(other);
                parse_month(&text).or_else(|| parse_date(&text))
            }
        }
        .ok_or_else(problem)?;
        date.replace_day(1).map(Period).map_err(|_| problem())
    }

    fn cell(&self) -> Cell {
        Cell::Text(format!("{:02}.{}", u8::from(self.0.month()), self.0.year()))
    }
}

/// Evet/hayır.
impl Value for bool {
    const KIND: Kind = Kind::Choice(&["evet", "hayır"]);

    fn parse(cell: &Data) -> Result<Self, String> {
        if let Data::Bool(value) = cell {
            return Ok(*value);
        }
        match fold(&text_of(cell)).as_str() {
            "evet" | "e" | "x" | "1" | "var" | "true" | "dogru" | "yes" => Ok(true),
            "hayir" | "h" | "0" | "yok" | "false" | "yanlis" | "no" => Ok(false),
            _ => Err("\"evet\" ya da \"hayır\" yazın.".to_owned()),
        }
    }

    fn cell(&self) -> Cell {
        Cell::Text(if *self { "evet" } else { "hayır" }.to_owned())
    }
}

impl Value for Currency {
    const KIND: Kind = Kind::Choice(&["TRY", "EUR", "USD"]);

    fn parse(cell: &Data) -> Result<Self, String> {
        match fold(&text_of(cell)).as_str() {
            "try" | "tl" | "ytl" | "₺" | "turk lirasi" => Ok(Currency::Try),
            "eur" | "euro" | "avro" | "€" => Ok(Currency::Eur),
            "usd" | "$" | "dolar" | "us dolari" => Ok(Currency::Usd),
            _ => Err("Para birimi TRY, EUR ya da USD olmalı.".to_owned()),
        }
    }

    fn cell(&self) -> Cell {
        Cell::Text(self.code().to_owned())
    }
}

/// Seçenekli bir sütunun türü: her değerin şablondaki adı ve okurken kabul edilen başka
/// yazımları.
macro_rules! choice {
    (
        $(#[$meta:meta])*
        $name:ident {
            $( $variant:ident => $label:literal $(| $alias:literal)* ),+ $(,)?
        }
    ) => {
        $(#[$meta])*
        #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
        pub enum $name {
            $( $variant, )+
        }

        impl $name {
            pub const LABELS: &'static [&'static str] = &[$( $label ),+];

            pub fn label(self) -> &'static str {
                match self {
                    $( Self::$variant => $label, )+
                }
            }
        }

        impl $crate::transfer::cells::Value for $name {
            const KIND: $crate::transfer::cells::Kind =
                $crate::transfer::cells::Kind::Choice(Self::LABELS);

            fn parse(cell: &calamine::Data) -> Result<Self, String> {
                let text = $crate::old_program::fold(&$crate::transfer::cells::text_of(cell));
                $(
                    if text == $crate::old_program::fold($label)
                        $( || text == $crate::old_program::fold($alias) )*
                    {
                        return Ok(Self::$variant);
                    }
                )+
                Err(format!(
                    "Şunlardan birini yazın: {}.",
                    Self::LABELS
                        .iter()
                        .map(|label| format!("\"{label}\""))
                        .collect::<Vec<_>>()
                        .join(", ")
                ))
            }

            fn cell(&self) -> $crate::transfer::cells::Cell {
                $crate::transfer::cells::Cell::Text(self.label().to_owned())
            }
        }
    };
}
pub(crate) use choice;

fn parse_date(text: &str) -> Option<Date> {
    let day_part = text.split_whitespace().next()?;
    let (year, month, day) = if let Some((year, rest)) = day_part.split_once('-') {
        let (month, day) = rest.split_once('-')?;
        (year, month, day)
    } else {
        let mut parts = day_part.split(['.', '/']);
        let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
        if parts.next().is_some() {
            return None;
        }
        (year, month, day)
    };
    if year.len() != 4 {
        return None;
    }
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// `10.2026`, `10/2026` ya da `2026-10`.
fn parse_month(text: &str) -> Option<Date> {
    let text = text.trim();
    let (year, month) = if let Some((year, month)) = text.split_once('-') {
        (year, month)
    } else {
        let (month, year) = text.split_once(['.', '/'])?;
        (year, month)
    };
    if year.len() != 4 || month.contains(['.', '/', '-']) {
        return None;
    }
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, 1).ok()
}

/// Excel'in gün sayısı (1899-12-30'dan bu yana); saat kısmı atılır.
fn excel_serial(value: impl Into<SerialDay>) -> Option<Date> {
    let days = value.into().0?;
    if !(1..=2_958_465).contains(&days) {
        return None;
    }
    let epoch = Date::from_calendar_date(1899, Month::December, 30).ok()?;
    epoch.checked_add(Duration::days(days))
}

/// Excel gün sayısının tam kısmı.
struct SerialDay(Option<i64>);

impl From<f64> for SerialDay {
    fn from(value: f64) -> Self {
        // Kayan nokta yalnız okunur; tam kısmı `Decimal` ile alınır.
        SerialDay(Decimal::from_f64(value).and_then(|value| i64::try_from(value.trunc()).ok()))
    }
}

impl From<Decimal> for SerialDay {
    fn from(value: Decimal) -> Self {
        SerialDay(i64::try_from(value.trunc()).ok())
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn text(value: &str) -> Data {
        Data::String(value.to_owned())
    }

    #[test]
    fn amounts_accept_excel_numbers_and_turkish_text() {
        assert_eq!(
            Money::parse(&Data::Float(5714.299999999999)),
            Ok(Money(dec!(5714.3)))
        );
        assert_eq!(Money::parse(&text("1.234,56")), Ok(Money(dec!(1234.56))));
        assert_eq!(Money::parse(&text("-12,5")), Ok(Money(dec!(-12.5))));
        assert!(Money::parse(&text("on iki")).is_err());
        assert_eq!(Price::parse(&text("-1")), Err("Eksi olamaz.".to_owned()));
    }

    #[test]
    fn dates_accept_excel_days_and_text() {
        let day = Date::from_calendar_date(2026, Month::December, 1).unwrap();
        assert_eq!(<Date as Value>::parse(&Data::Float(46357.0)), Ok(day));
        assert_eq!(<Date as Value>::parse(&text("01.12.2026")), Ok(day));
        assert_eq!(<Date as Value>::parse(&text("2026-12-01")), Ok(day));
        assert!(<Date as Value>::parse(&text("31.02.2027")).is_err());
        assert!(<Date as Value>::parse(&text("1.12.26")).is_err());
    }

    #[test]
    fn months_take_the_first_day() {
        let day = Date::from_calendar_date(2026, Month::October, 1).unwrap();
        assert_eq!(Period::parse(&text("10.2026")), Ok(Period(day)));
        assert_eq!(Period::parse(&text("2026-10")), Ok(Period(day)));
        assert_eq!(Period::parse(&text("15.10.2026")), Ok(Period(day)));
        assert_eq!(Value::cell(&Period(day)), Cell::Text("10.2026".to_owned()));
    }

    #[test]
    fn yes_no_currency_and_percent_spellings() {
        assert_eq!(bool::parse(&text("Evet")), Ok(true));
        assert_eq!(bool::parse(&text("H")), Ok(false));
        assert!(bool::parse(&text("belki")).is_err());
        assert_eq!(Currency::parse(&text("TL")), Ok(Currency::Try));
        assert_eq!(Currency::parse(&text("€")), Ok(Currency::Eur));
        assert_eq!(Percent::parse(&text("%16")), Ok(Percent(dec!(16))));
        assert!(Percent::parse(&Data::Float(120.0)).is_err());
    }

    #[test]
    fn required_and_optional_fields() {
        assert_eq!(<Option<u32> as Field>::read(&Data::Empty), Ok(None));
        assert!(<u32 as Field>::read(&text("  ")).is_err());
        assert_eq!(<u32 as Field>::read(&Data::Float(3.0000000001)), Ok(3));
        assert!(<u32 as Field>::read(&Data::Float(2.5)).is_err());
        assert!(<u32 as Field>::read(&Data::Int(-1)).is_err());
        assert_eq!(
            <String as Field>::read(&Data::Float(1234.0)),
            Ok("1234".to_owned())
        );
    }
}
