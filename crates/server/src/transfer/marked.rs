//! Hataları işaretli dosya: ofisin yüklediği dosya, sorunlu hücreleri kırmızı (uyarıda sarı) ve
//! notlu olarak geri iner. Başta "Dirhem hataları" sayfası bütün sorunları listeler. Dosya
//! hücrelerin değerlerinden yeniden yazılır: Excel'deki renkler, formüller ve açılır listeler
//! kaybolur (sayfanın notu bunu söyler).

use std::collections::HashMap;
use std::io::Cursor;

use calamine::{Data, Reader, open_workbook_auto_from_rs};
use dirhem_api_types::{TransferProblem, TransferProblemLevel};
use rust_xlsxwriter::{Color, Format, FormatBorder, Note, Workbook, Worksheet, XlsxError};

use super::cells::text_of;
use super::read::header_key;
use crate::old_program::fold;

/// Sorunların listesi sayfası; okuyucu bu sayfayı okumaz.
pub const LIST: &str = "Dirhem hataları";

fn level_text(level: TransferProblemLevel) -> &'static str {
    match level {
        TransferProblemLevel::Error => "Hata",
        TransferProblemLevel::Warning => "Uyarı",
    }
}

fn write_value(
    sheet: &mut Worksheet,
    row: u32,
    col: u16,
    cell: &Data,
    format: Option<&Format>,
    date: &Format,
) -> Result<(), XlsxError> {
    let plain = Format::new();
    let format = format.unwrap_or(&plain);
    match cell {
        Data::Empty => {
            if format != &plain {
                sheet.write_blank(row, col, format)?;
            }
        }
        Data::Float(value) => {
            sheet.write_number_with_format(row, col, *value, format)?;
        }
        Data::Int(value) => {
            sheet.write_number_with_format(row, col, *value as f64, format)?;
        }
        Data::DateTime(value) => {
            let merged = if format == &plain { date } else { format };
            sheet.write_number_with_format(row, col, value.as_f64(), merged)?;
        }
        other => {
            sheet.write_string_with_format(row, col, text_of(other), format)?;
        }
    }
    Ok(())
}

/// Dosyayı sorunlarıyla işaretler. Dosya okunamazsa `Err` (kullanıcıya gösterilecek cümle).
pub fn workbook(bytes: &[u8], problems: &[TransferProblem]) -> Result<Vec<u8>, String> {
    let mut source = open_workbook_auto_from_rs(Cursor::new(bytes))
        .map_err(|_| "Dosya açılamadı. Excel dosyası (.xlsx) seçin.".to_owned())?;
    let excel = |error: XlsxError| format!("Excel: {error}");
    let mut book = Workbook::new();
    let header = Format::new()
        .set_bold()
        .set_border_bottom(FormatBorder::Thin);
    let error_fill = Format::new().set_background_color(Color::RGB(0x00FF_C7CE));
    let warning_fill = Format::new().set_background_color(Color::RGB(0x00FF_EB9C));
    let date = Format::new().set_num_format("dd.mm.yyyy");

    // Sorunların listesi.
    let list = book.add_worksheet();
    list.set_name(LIST).map_err(excel)?;
    for (col, title) in ["Tür", "Sayfa", "Satır", "Sütun", "Değer", "Ne yapılacak"]
        .iter()
        .enumerate()
    {
        list.write_string_with_format(0, col as u16, *title, &header)
            .map_err(excel)?;
    }
    for (width, col) in [(8, 0), (24, 1), (7, 2), (20, 3), (24, 4), (100, 5)] {
        list.set_column_width(col, width).map_err(excel)?;
    }
    for (index, problem) in problems.iter().enumerate() {
        let row = u32::try_from(index).unwrap_or(u32::MAX - 1) + 1;
        let fill = match problem.level {
            TransferProblemLevel::Error => &error_fill,
            TransferProblemLevel::Warning => &warning_fill,
        };
        list.write_string_with_format(row, 0, level_text(problem.level), fill)
            .map_err(excel)?;
        list.write_string(row, 1, problem.sheet.as_deref().unwrap_or("Dosya"))
            .map_err(excel)?;
        if let Some(number) = problem.row {
            list.write_number(row, 2, number).map_err(excel)?;
        }
        list.write_string(row, 3, problem.column.as_deref().unwrap_or_default())
            .map_err(excel)?;
        list.write_string(row, 4, problem.value.as_deref().unwrap_or_default())
            .map_err(excel)?;
        list.write_string(row, 5, &problem.message).map_err(excel)?;
    }
    let last = u32::try_from(problems.len()).unwrap_or(u32::MAX - 3) + 2;
    list.write_string(
        last,
        0,
        "Dirhem bu dosyayı hücrelerin değerlerinden yeniden yazdı: renkler, formüller ve açılır \
         listeler kayboldu. Hataları düzeltin, bu sayfayı silmeden de dosyayı yeniden seçebilirsiniz.",
    )
    .map_err(excel)?;

    for name in source.sheet_names() {
        if fold(&name) == fold(LIST) {
            continue;
        }
        let Ok(range) = source.worksheet_range(&name) else {
            continue;
        };
        let sheet = book.add_worksheet();
        sheet.set_name(&name).map_err(excel)?;
        let (top, left) = range.start().unwrap_or((0, 0));
        // Başlık satırındaki sütunlar (başlık 1. satırdadır).
        let mut columns: HashMap<String, u16> = HashMap::new();
        if top == 0
            && let Some(first) = range.rows().next()
        {
            for (index, cell) in first.iter().enumerate() {
                let col = u16::try_from(left as usize + index).unwrap_or(u16::MAX);
                columns.entry(header_key(&text_of(cell))).or_insert(col);
            }
        }
        // Hücre → (biçim, notlar).
        let mut marks: HashMap<(u32, u16), (bool, Vec<String>)> = HashMap::new();
        for problem in problems
            .iter()
            .filter(|p| p.sheet.as_deref().is_some_and(|s| fold(s) == fold(&name)))
        {
            let row = problem.row.map_or(0, |number| number.saturating_sub(1));
            let col = problem
                .column
                .as_deref()
                .and_then(|column| columns.get(&header_key(column)).copied())
                .unwrap_or(0);
            let mark = marks.entry((row, col)).or_insert((false, Vec::new()));
            mark.0 |= problem.level == TransferProblemLevel::Error;
            mark.1.push(format!(
                "{}: {}",
                level_text(problem.level),
                problem.message
            ));
        }
        for (index, cells) in range.rows().enumerate() {
            let row = top + u32::try_from(index).unwrap_or(u32::MAX - top);
            for (offset, cell) in cells.iter().enumerate() {
                let col = u16::try_from(left as usize + offset).unwrap_or(u16::MAX);
                let format = match marks.get(&(row, col)) {
                    Some((true, _)) => Some(&error_fill),
                    Some((false, _)) => Some(&warning_fill),
                    None if row == 0 => Some(&header),
                    None => None,
                };
                write_value(sheet, row, col, cell, format, &date).map_err(excel)?;
            }
        }
        for ((row, col), (error, notes)) in &marks {
            let inside = (
                row.saturating_sub(top) as usize,
                usize::from(*col).saturating_sub(left as usize),
            );
            if range.get(inside).is_none() {
                // Hücre aralığın dışında (ör. boş zorunlu hücre): rengi yine verilir.
                let fill = if *error { &error_fill } else { &warning_fill };
                sheet.write_blank(*row, *col, fill).map_err(excel)?;
            }
            sheet
                .insert_note(
                    *row,
                    *col,
                    &Note::new(notes.join("\n")).add_author_prefix(false),
                )
                .map_err(excel)?;
        }
        sheet.set_freeze_panes(1, 0).map_err(excel)?;
    }
    if let Ok(sheet) = book.worksheet_from_name(LIST) {
        sheet.set_active(true);
    }
    book.save_to_buffer().map_err(excel)
}

#[cfg(test)]
mod tests {
    use super::super::read::read;
    use super::*;

    #[test]
    fn problem_cells_are_marked_and_listed() {
        let mut book = Workbook::new();
        let sheet = book.add_worksheet();
        sheet.set_name("Stok").unwrap();
        sheet.write_string(0, 0, "Ürün kodu").unwrap();
        sheet.write_string(0, 1, "Miktar").unwrap();
        sheet.write_string(1, 0, "P-1").unwrap();
        sheet.write_string(1, 1, "beş").unwrap();
        let bytes = book.save_to_buffer().unwrap();
        let (_, problems) = read(&bytes).unwrap();
        let problems = problems.sorted(&["Stok"]);
        assert_eq!(problems.len(), 1);
        let marked = workbook(&bytes, &problems).unwrap();
        let mut again = open_workbook_auto_from_rs(Cursor::new(marked)).unwrap();
        assert_eq!(
            again.sheet_names(),
            vec![LIST.to_owned(), "Stok".to_owned()]
        );
        let list = again.worksheet_range(LIST).unwrap();
        assert_eq!(text_of(list.get((1, 1)).unwrap()), "Stok");
        assert_eq!(text_of(list.get((1, 3)).unwrap()), "Miktar");
        let stock = again.worksheet_range("Stok").unwrap();
        assert_eq!(text_of(stock.get((1, 1)).unwrap()), "beş");
        // İşaretli dosya yeniden seçilebilir: hata listesi sayfası okunmaz, aynı hata kalır.
        let (_, again) = read(&workbook(&bytes, &problems).unwrap()).unwrap();
        assert_eq!(again.sorted(&["Stok"]), problems);
    }
}
