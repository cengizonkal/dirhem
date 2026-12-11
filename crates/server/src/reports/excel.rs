//! Raporun Excel dosyası: ekrandaki tablonun aynısı (başlık, alt başlık, sütunlar, satırlar,
//! toplam, açıklamalar). Müşavir paketi birden çok tabloyu ayrı sayfalara yazar.

use axum::http::header;
use axum::response::{IntoResponse, Response};
use dirhem_api_types::{Cell, ColumnKind, ReportTable};
use rust_xlsxwriter::{ExcelDateTime, Format, FormatBorder, Workbook, Worksheet, XlsxError};

use crate::error::ApiError;

fn excel_error(error: XlsxError) -> ApiError {
    ApiError::internal(format!("Excel: {error}"))
}

/// Sütun türünün sayı biçimi.
fn num_format(kind: ColumnKind) -> &'static str {
    match kind {
        ColumnKind::Integer => "#,##0",
        ColumnKind::Money => "#,##0.00",
        ColumnKind::Rate => "#,##0.00##",
        // Değer yüzde sayısıdır (12,5); Excel'in % biçimi 100 ile çarpacağından işaret yazı olarak.
        ColumnKind::Percent => "\"%\"0.0",
        ColumnKind::Date => "dd.mm.yyyy",
        ColumnKind::Text => "@",
    }
}

/// Excel sayfa adı: en çok 31 karakter, `[]:*?/\` olmadan.
pub fn sheet_name(title: &str) -> String {
    title
        .chars()
        .map(|c| if "[]:*?/\\".contains(c) { '-' } else { c })
        .take(31)
        .collect()
}

fn write_table(sheet: &mut Worksheet, table: &ReportTable) -> Result<(), XlsxError> {
    let title = Format::new().set_bold().set_font_size(14);
    let muted = Format::new().set_italic();
    let header = Format::new()
        .set_bold()
        .set_border_bottom(FormatBorder::Thin);
    let formats: Vec<Format> = table
        .columns
        .iter()
        .map(|c| Format::new().set_num_format(num_format(c.kind)))
        .collect();
    let bold: Vec<Format> = formats.iter().map(|f| f.clone().set_bold()).collect();
    let mut widths: Vec<usize> = table
        .columns
        .iter()
        .map(|c| c.label.chars().count())
        .collect();

    sheet.write_string_with_format(0, 0, &table.title, &title)?;
    sheet.write_string_with_format(1, 0, &table.subtitle, &muted)?;
    let mut row: u32 = 3;
    for (col, column) in table.columns.iter().enumerate() {
        sheet.write_string_with_format(row, col_index(col), &column.label, &header)?;
    }
    let mut write_cells =
        |sheet: &mut Worksheet, row: u32, cells: &[Cell], strong: bool, indent: u8| {
            for (col, cell) in cells.iter().enumerate() {
                let Some(format) = (if strong {
                    bold.get(col)
                } else {
                    formats.get(col)
                }) else {
                    continue;
                };
                let format = if col == 0 && indent > 0 {
                    format.clone().set_indent(indent)
                } else {
                    format.clone()
                };
                let width = match cell {
                    Cell::Empty => 0,
                    Cell::Text(text) | Cell::Link { text, .. } => {
                        sheet.write_string_with_format(row, col_index(col), text, &format)?;
                        text.chars().count() + usize::from(indent) * 2
                    }
                    Cell::Number(value) => {
                        sheet.write_with_format(row, col_index(col), *value, &format)?;
                        value.to_string().len() + 4
                    }
                    Cell::Date(date) => {
                        let excel = ExcelDateTime::from_ymd(
                            u16::try_from(date.year()).unwrap_or(1900),
                            u8::from(date.month()),
                            date.day(),
                        )?;
                        sheet.write_datetime_with_format(row, col_index(col), &excel, &format)?;
                        10
                    }
                };
                if let Some(w) = widths.get_mut(col) {
                    *w = (*w).max(width);
                }
            }
            Ok::<(), XlsxError>(())
        };
    for line in &table.rows {
        row += 1;
        write_cells(sheet, row, &line.cells, line.emphasis, line.level)?;
    }
    if let Some(totals) = &table.totals {
        row += 1;
        write_cells(sheet, row, totals, true, 0)?;
    }
    row += 1;
    for note in &table.notes {
        row += 1;
        sheet.write_string_with_format(row, 0, note, &muted)?;
    }
    for (col, width) in widths.iter().enumerate() {
        let width = u32::try_from((*width).clamp(8, 60)).unwrap_or(60) + 2;
        sheet.set_column_width(col_index(col), width)?;
    }
    sheet.set_freeze_panes(4, 0)?;
    Ok(())
}

fn col_index(col: usize) -> u16 {
    u16::try_from(col).unwrap_or(u16::MAX)
}

/// Tabloları sırayla ayrı sayfalara yazar; sayfa adı tablonun başlığıdır.
pub fn workbook(tables: &[&ReportTable]) -> Result<Vec<u8>, ApiError> {
    let mut book = Workbook::new();
    let mut used: Vec<String> = Vec::new();
    for table in tables {
        let mut name = sheet_name(&table.title);
        // Aynı adlı iki sayfa olamaz.
        let mut n = 2;
        while used.contains(&name) {
            let suffix = format!(" ({n})");
            name = format!(
                "{}{suffix}",
                sheet_name(&table.title)
                    .chars()
                    .take(31 - suffix.chars().count())
                    .collect::<String>()
            );
            n += 1;
        }
        used.push(name.clone());
        let sheet = book.add_worksheet();
        sheet.set_name(&name).map_err(excel_error)?;
        write_table(sheet, table).map_err(excel_error)?;
    }
    book.save_to_buffer().map_err(excel_error)
}

/// Excel dosyasının HTTP cevabı (indirme).
pub fn response(bytes: Vec<u8>, file_name: &str) -> Response {
    (
        [
            (
                header::CONTENT_TYPE,
                "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet".to_owned(),
            ),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
        ],
        bytes,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use dirhem_api_types::{Column, Row};
    use rust_decimal::Decimal;

    use super::*;

    #[test]
    fn a_table_becomes_a_workbook() {
        let table = ReportTable {
            title: "Ciro: aylık".to_owned(),
            subtitle: "01.11.2026 – 30.11.2026 · EUR".to_owned(),
            columns: vec![
                Column::new("Ay", ColumnKind::Text),
                Column::new("Tutar", ColumnKind::Money),
                Column::new("Pay", ColumnKind::Percent),
            ],
            rows: vec![Row::new(vec![
                Cell::text("Kasım 2026"),
                Cell::Number(Decimal::new(123_456, 2)),
                Cell::Number(Decimal::ONE_HUNDRED),
            ])],
            totals: Some(vec![
                Cell::text("Toplam"),
                Cell::Number(Decimal::new(123_456, 2)),
            ]),
            notes: vec!["Not".to_owned()],
            segments: None,
            chart: None,
        };
        let bytes = workbook(&[&table, &table]).unwrap();
        assert!(bytes.starts_with(b"PK"), "xlsx bir zip dosyasıdır");
    }

    #[test]
    fn sheet_names_are_cleaned_and_short() {
        assert_eq!(sheet_name("Ciro: aylık/müşteri"), "Ciro- aylık-müşteri");
        assert_eq!(sheet_name(&"x".repeat(40)).chars().count(), 31);
    }
}
