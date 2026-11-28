//! Excel dosyalarının okunması: sütunlar başlık satırındaki adlarıyla bulunur, sıraya
//! güvenilmez.

use std::path::{Path, PathBuf};
use std::str::FromStr;

use calamine::{Data, Reader, open_workbook_auto};
use rust_decimal::Decimal;
use rust_decimal::prelude::FromPrimitive;
use time::{Date, Duration, Month};

use crate::text::fold;

#[derive(Debug, thiserror::Error)]
pub enum SheetError {
    #[error("{dir}: \"{prefix}*.xlsx\" dosyası bulunamadı")]
    Missing { dir: String, prefix: &'static str },
    #[error("{dir} okunamadı: {message}")]
    Directory { dir: String, message: String },
    #[error("{file} açılamadı: {message}")]
    Open { file: String, message: String },
    #[error("{file}: içinde sayfa yok")]
    Empty { file: String },
    #[error("{file}: \"{column}\" sütunu yok. Başlık satırındakiler: {found}")]
    MissingColumn {
        file: String,
        column: &'static str,
        found: String,
    },
}

/// Dizindeki `prefix` ile başlayan en yeni (adı en büyük) `.xlsx` dosyası:
/// `Satislar_20261124.xlsx` ile `Satislar_20261201.xlsx` varsa ikincisi.
pub fn find_file(dir: &Path, prefix: &'static str) -> Result<PathBuf, SheetError> {
    let entries = std::fs::read_dir(dir).map_err(|error| SheetError::Directory {
        dir: dir.display().to_string(),
        message: error.to_string(),
    })?;
    entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|name| name.to_str())
                .is_some_and(|name| name.starts_with(prefix) && name.ends_with(".xlsx"))
        })
        .max()
        .ok_or(SheetError::Missing {
            dir: dir.display().to_string(),
            prefix,
        })
}

/// İlk sayfanın satırları; başlık satırı ayrı tutulur.
pub struct Sheet {
    /// Dosyanın adı (yolsuz); raporda ve aktarım günlüğünde görünür.
    pub file: String,
    header: Vec<String>,
    pub rows: Vec<Row>,
}

/// Bir veri satırı. `number`, Excel'deki satır numarasıdır (başlık 1, ilk veri 2).
pub struct Row {
    pub number: u32,
    cells: Vec<Data>,
}

impl Sheet {
    pub fn open(path: &Path) -> Result<Self, SheetError> {
        let file = path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| path.display().to_string());
        let mut workbook = open_workbook_auto(path).map_err(|error| SheetError::Open {
            file: file.clone(),
            message: error.to_string(),
        })?;
        let first = workbook
            .sheet_names()
            .first()
            .cloned()
            .ok_or_else(|| SheetError::Empty { file: file.clone() })?;
        let range = workbook
            .worksheet_range(&first)
            .map_err(|error| SheetError::Open {
                file: file.clone(),
                message: error.to_string(),
            })?;
        let mut rows = range.rows();
        let header: Vec<String> = rows
            .next()
            .ok_or_else(|| SheetError::Empty { file: file.clone() })?
            .iter()
            .map(|cell| cell.to_string().trim().to_owned())
            .collect();
        // Başlık satırı 1; aralık ilk satırdan başlamıyorsa kaydırılır.
        let offset = range.start().map_or(0, |(row, _)| row);
        let rows = rows
            .enumerate()
            .map(|(index, cells)| Row {
                number: offset + index as u32 + 2,
                cells: cells.to_vec(),
            })
            .filter(|row| row.cells.iter().any(|cell| !is_blank(cell)))
            .collect();
        Ok(Self { file, header, rows })
    }

    /// Sütunun sırası. Ad büyük/küçük harf ve Türkçe harf ayrımı yapılmadan eşlenir.
    pub fn column(&self, name: &'static str) -> Result<usize, SheetError> {
        let wanted = fold(name);
        self.header
            .iter()
            .position(|header| fold(header) == wanted)
            .ok_or_else(|| SheetError::MissingColumn {
                file: self.file.clone(),
                column: name,
                found: self.header.join(", "),
            })
    }
}

fn is_blank(cell: &Data) -> bool {
    match cell {
        Data::Empty => true,
        Data::String(text) => text.trim().is_empty(),
        _ => false,
    }
}

impl Row {
    fn cell(&self, column: usize) -> &Data {
        self.cells.get(column).unwrap_or(&Data::Empty)
    }

    /// Kırpılmış metin; boşsa ya da "-" ise `None`. Sayı hücresi tam sayıysa ondalıksız yazılır.
    pub fn text(&self, column: usize) -> Option<String> {
        let text = match self.cell(column) {
            Data::Empty => return None,
            Data::String(text) | Data::DateTimeIso(text) | Data::DurationIso(text) => {
                text.trim().to_owned()
            }
            Data::Float(value) => Decimal::from_f64(*value)?.normalize().to_string(),
            Data::Int(value) => value.to_string(),
            other => other.to_string().trim().to_owned(),
        };
        (!text.is_empty() && text != "-").then_some(text)
    }

    /// Sayı: Excel sayısı ya da metin (`1.234,56` ya da `1234.56`). Boşsa `None`.
    pub fn number(&self, column: usize) -> Result<Option<Decimal>, String> {
        match self.cell(column) {
            Data::Empty => Ok(None),
            Data::Float(value) => Decimal::from_f64(*value)
                .map(|value| Some(value.normalize()))
                .ok_or_else(|| format!("sayı okunamadı: {value}")),
            Data::Int(value) => Ok(Some(Decimal::from(*value))),
            _ => match self.text(column) {
                None => Ok(None),
                Some(text) => parse_number(&text)
                    .map(Some)
                    .ok_or_else(|| format!("sayı okunamadı: \"{text}\"")),
            },
        }
    }

    /// Tarih: `2026-11-24 14:05:00`, `2026-11-24`, `24.11.2026` ya da Excel tarihi.
    pub fn date(&self, column: usize) -> Result<Option<Date>, String> {
        match self.cell(column) {
            Data::Empty => Ok(None),
            Data::DateTime(value) => excel_serial(value.as_f64())
                .map(Some)
                .ok_or_else(|| "tarih okunamadı".to_owned()),
            Data::Float(value) => excel_serial(*value)
                .map(Some)
                .ok_or_else(|| "tarih okunamadı".to_owned()),
            _ => match self.text(column) {
                None => Ok(None),
                Some(text) => parse_date(&text)
                    .map(Some)
                    .ok_or_else(|| format!("tarih okunamadı: \"{text}\"")),
            },
        }
    }
}

fn parse_number(text: &str) -> Option<Decimal> {
    dirhem_domain::format::parse_decimal(text)
        .ok()
        .or_else(|| Decimal::from_str(text.trim()).ok())
}

fn parse_date(text: &str) -> Option<Date> {
    let day_part = text.split_whitespace().next()?;
    let (year, month, day) = if let Some((year, rest)) = day_part.split_once('-') {
        let (month, day) = rest.split_once('-')?;
        (year, month, day)
    } else {
        let mut parts = day_part.split('.');
        let (day, month, year) = (parts.next()?, parts.next()?, parts.next()?);
        (year, month, day)
    };
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Excel'in gün sayısı (1899-12-30'dan bu yana); saat kısmı atılır.
fn excel_serial(value: f64) -> Option<Date> {
    if !value.is_finite() || value.is_sign_negative() {
        return None;
    }
    let epoch = Date::from_calendar_date(1899, Month::December, 30).ok()?;
    epoch.checked_add(Duration::days(value.trunc() as i64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dates_in_the_export_formats() {
        let expected = Date::from_calendar_date(2026, Month::November, 24).unwrap();
        assert_eq!(parse_date("2026-11-24 14:05:00"), Some(expected));
        assert_eq!(parse_date("2026-11-24"), Some(expected));
        assert_eq!(parse_date("24.11.2026"), Some(expected));
        assert_eq!(parse_date("2026-02-31"), None);
        assert_eq!(parse_date("dün"), None);
        assert_eq!(excel_serial(46350.6), Some(expected));
    }

    #[test]
    fn numbers_in_both_notations() {
        assert_eq!(parse_number("1.234,56"), Some(Decimal::new(123456, 2)));
        assert_eq!(parse_number("1234.56"), Some(Decimal::new(123456, 2)));
        assert_eq!(parse_number("12"), Some(Decimal::from(12)));
        assert_eq!(parse_number("on iki"), None);
    }
}
