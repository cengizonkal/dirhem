//! Aktarım dosyasının yazılması: boş şablon, örnek dosya ve (sonra) dışa aktarım aynı yazıcıyı
//! kullanır. Sayfa ve sütunlar `model` tanımlarından gelir.
//!
//! Her sayfada başlık satırı kalın ve donuktur; zorunlu sütunun başlığı `*` ile biter ve
//! başlığın notu sütunu anlatır. Seçenekli sütunlarda açılır liste vardır; liste başka yazımı
//! engellemez (okuyucu "TL", "€" gibi yazımları da tanır).

use rust_xlsxwriter::{
    Color, DataValidation, DataValidationErrorStyle, ExcelDateTime, Format, FormatBorder, Note,
    Workbook, Worksheet, XlsxError,
};

use super::cells::{Cell, Kind};
use super::model::{
    ABOUT_SHEET, Cheque, Column, Control, CustomerPrice, Employee, FixedAsset, Info, Loan,
    LoanInstallment, MoneyAccount, OpenItem, OtherBalance, Party, PastExpense, PastInvoice,
    PastInvoiceLine, PastPayment, PastPurchase, Product, RateRow, SheetRow, StockLine, Transfer,
};

/// Açılır listenin ve sütun biçiminin uygulandığı son satır.
const LAST_ROW: u32 = 5000;

struct Formats {
    header: Format,
    required: Format,
    title: Format,
    bold: Format,
    wrap: Format,
}

impl Formats {
    fn new() -> Self {
        let header = Format::new()
            .set_bold()
            .set_background_color(Color::RGB(0x00E8_EEF4))
            .set_border_bottom(FormatBorder::Thin);
        Self {
            required: header.clone().set_background_color(Color::RGB(0x00FF_F2CC)),
            header,
            title: Format::new().set_bold().set_font_size(14),
            bold: Format::new().set_bold(),
            wrap: Format::new().set_text_wrap(),
        }
    }
}

fn number_format(kind: Kind) -> Format {
    match kind {
        Kind::Number(2) => Format::new().set_num_format("#,##0.00"),
        Kind::Number(4) => Format::new().set_num_format("#,##0.00##"),
        Kind::Number(_) => Format::new().set_num_format("#,##0.00####"),
        Kind::Integer => Format::new().set_num_format("0"),
        Kind::Date => Format::new().set_num_format("dd.mm.yyyy"),
        Kind::Text | Kind::Month | Kind::Choice(_) => Format::new().set_num_format("@"),
    }
}

fn width(column: &Column) -> u32 {
    let header = column.header.chars().count() + 4;
    let kind = match column.kind {
        Kind::Text => 18,
        Kind::Date => 12,
        Kind::Number(_) => 14,
        Kind::Integer | Kind::Month | Kind::Choice(_) => 10,
    };
    u32::try_from(header.max(kind)).unwrap_or(40)
}

fn header_text(column: &Column) -> String {
    if column.required {
        format!("{} *", column.header)
    } else {
        column.header.to_owned()
    }
}

fn choice_validation(options: &[&str]) -> Result<DataValidation, XlsxError> {
    Ok(DataValidation::new()
        .allow_list_strings(options)?
        .set_error_style(DataValidationErrorStyle::Information))
}

fn write_cell(
    sheet: &mut Worksheet,
    row: u32,
    col: u16,
    cell: &Cell,
    format: &Format,
) -> Result<(), XlsxError> {
    match cell {
        Cell::Empty => {}
        Cell::Text(text) => {
            sheet.write_string_with_format(row, col, text, format)?;
        }
        Cell::Number(value, _) => {
            sheet.write_with_format(row, col, *value, format)?;
        }
        Cell::Date(date) => {
            let excel = ExcelDateTime::from_ymd(
                u16::try_from(date.year()).unwrap_or(1900),
                u8::from(date.month()),
                date.day(),
            )?;
            sheet.write_datetime_with_format(row, col, &excel, format)?;
        }
    }
    Ok(())
}

fn col(index: usize) -> u16 {
    u16::try_from(index).unwrap_or(u16::MAX)
}

fn data_sheet<T: SheetRow>(
    book: &mut Workbook,
    formats: &Formats,
    rows: &[T],
) -> Result<(), XlsxError> {
    let sheet = book.add_worksheet();
    sheet.set_name(T::TITLE)?;
    let cell_formats: Vec<Format> = T::COLUMNS
        .iter()
        .map(|column| number_format(column.kind))
        .collect();
    for (index, column) in T::COLUMNS.iter().enumerate() {
        let c = col(index);
        let format = if column.required {
            &formats.required
        } else {
            &formats.header
        };
        sheet.write_string_with_format(0, c, header_text(column), format)?;
        sheet.set_column_width(c, width(column))?;
        sheet.set_column_format(c, &cell_formats[index])?;
        if !column.note.is_empty() {
            let mut text = column.note.to_owned();
            if column.required {
                text.push_str(" Zorunlu.");
            }
            sheet.insert_note(0, c, &Note::new(text).add_author_prefix(false))?;
        }
        if let Kind::Choice(options) = column.kind {
            sheet.add_data_validation(1, c, LAST_ROW, c, &choice_validation(options)?)?;
        }
    }
    sheet.set_freeze_panes(1, 0)?;
    for (offset, row) in rows.iter().enumerate() {
        let r = u32::try_from(offset).unwrap_or(u32::MAX - 1) + 1;
        for (index, cell) in row.cells().iter().enumerate() {
            write_cell(sheet, r, col(index), cell, &cell_formats[index])?;
        }
    }
    Ok(())
}

fn info_sheet(book: &mut Workbook, formats: &Formats, info: &Info) -> Result<(), XlsxError> {
    let sheet = book.add_worksheet();
    sheet.set_name(Info::TITLE)?;
    sheet.write_string_with_format(0, 0, "Alan", &formats.header)?;
    sheet.write_string_with_format(0, 1, "Değer", &formats.header)?;
    sheet.write_string_with_format(0, 2, "Açıklama", &formats.header)?;
    sheet.set_column_width(0, 26)?;
    sheet.set_column_width(1, 20)?;
    sheet.set_column_width(2, 90)?;
    for (index, (field, cell)) in Info::FIELDS.iter().zip(info.cells()).enumerate() {
        let row = u32::try_from(index).unwrap_or(u32::MAX - 1) + 1;
        sheet.write_string_with_format(row, 0, field.label, &formats.bold)?;
        write_cell(sheet, row, 1, &cell, &number_format(field.kind))?;
        sheet.write_string(row, 2, field.note)?;
        if let Kind::Choice(options) = field.kind {
            sheet.add_data_validation(row, 1, row, 1, &choice_validation(options)?)?;
        } else if field.kind == Kind::Date && matches!(cell, Cell::Empty) {
            sheet.set_cell_format(row, 1, &number_format(field.kind))?;
        }
    }
    sheet.set_freeze_panes(1, 0)?;
    Ok(())
}

/// Sayfaların anlatımı: okunmaz, yalnız insan içindir.
fn about_sheet(book: &mut Workbook, formats: &Formats) -> Result<(), XlsxError> {
    let sheet = book.add_worksheet();
    sheet.set_name(ABOUT_SHEET)?;
    sheet.set_column_width(0, 28)?;
    sheet.set_column_width(1, 10)?;
    sheet.set_column_width(2, 100)?;
    let mut row = 0;
    sheet.write_string_with_format(row, 0, "Dirhem aktarım dosyası", &formats.title)?;
    for text in [
        "Eski programdaki veriyi bu dosyaya yazın. Sonra Dirhem'de \"Ayarlar → Aktarım\" sayfasında dosyayı seçin.",
        "Dirhem dosyayı denetler ve hataları sayfa, satır ve sütunla gösterir. Hatayı dosyada düzeltin ve dosyayı yeniden seçin.",
        "Yalnız Bilgi sayfası zorunludur. Boş sayfa atlanır. Sayfa ve sütun adlarını değiştirmeyin; sütunların sırası serbesttir.",
        "Başlığı * ile biten sütun zorunludur. Başlığın notu sütunu anlatır. Tarih gg.aa.yyyy, tutar 1234,56 biçimindedir.",
        "Sayfalar birbirine kodla bağlanır: Açık kalemler sayfası cariyi cari koduyla ya da unvanıyla, Stok sayfası ürünü ürün koduyla söyler.",
    ] {
        row += 1;
        sheet.write_string(row, 0, text)?;
    }
    row += 1;
    let sections: [(&str, &str, &[Column]); 20] = [
        (Info::TITLE, Info::ABOUT, &[]),
        (Product::TITLE, Product::ABOUT, Product::COLUMNS),
        (Party::TITLE, Party::ABOUT, Party::COLUMNS),
        (Employee::TITLE, Employee::ABOUT, Employee::COLUMNS),
        (
            MoneyAccount::TITLE,
            MoneyAccount::ABOUT,
            MoneyAccount::COLUMNS,
        ),
        (OpenItem::TITLE, OpenItem::ABOUT, OpenItem::COLUMNS),
        (StockLine::TITLE, StockLine::ABOUT, StockLine::COLUMNS),
        (Cheque::TITLE, Cheque::ABOUT, Cheque::COLUMNS),
        (Loan::TITLE, Loan::ABOUT, Loan::COLUMNS),
        (
            LoanInstallment::TITLE,
            LoanInstallment::ABOUT,
            LoanInstallment::COLUMNS,
        ),
        (FixedAsset::TITLE, FixedAsset::ABOUT, FixedAsset::COLUMNS),
        (
            OtherBalance::TITLE,
            OtherBalance::ABOUT,
            OtherBalance::COLUMNS,
        ),
        (
            CustomerPrice::TITLE,
            CustomerPrice::ABOUT,
            CustomerPrice::COLUMNS,
        ),
        (PastInvoice::TITLE, PastInvoice::ABOUT, PastInvoice::COLUMNS),
        (
            PastInvoiceLine::TITLE,
            PastInvoiceLine::ABOUT,
            PastInvoiceLine::COLUMNS,
        ),
        (
            PastPurchase::TITLE,
            PastPurchase::ABOUT,
            PastPurchase::COLUMNS,
        ),
        (PastExpense::TITLE, PastExpense::ABOUT, PastExpense::COLUMNS),
        (PastPayment::TITLE, PastPayment::ABOUT, PastPayment::COLUMNS),
        (Control::TITLE, Control::ABOUT, Control::COLUMNS),
        (RateRow::TITLE, RateRow::ABOUT, RateRow::COLUMNS),
    ];
    for (title, about, columns) in sections {
        row += 1;
        sheet.write_string_with_format(row, 0, title, &formats.title)?;
        sheet.write_string_with_format(row, 2, about, &formats.wrap)?;
        for column in columns {
            row += 1;
            sheet.write_string_with_format(row, 0, column.header, &formats.bold)?;
            if column.required {
                sheet.write_string(row, 1, "zorunlu")?;
            }
            sheet.write_string_with_format(row, 2, column.note, &formats.wrap)?;
        }
        row += 1;
    }
    Ok(())
}

/// Dosyayı yazar: Açıklama, Bilgi ve veri sayfaları.
pub fn workbook(transfer: &Transfer) -> Result<Vec<u8>, XlsxError> {
    let formats = Formats::new();
    let mut book = Workbook::new();
    about_sheet(&mut book, &formats)?;
    info_sheet(&mut book, &formats, &transfer.info)?;
    data_sheet(&mut book, &formats, &transfer.products)?;
    data_sheet(&mut book, &formats, &transfer.parties)?;
    data_sheet(&mut book, &formats, &transfer.employees)?;
    data_sheet(&mut book, &formats, &transfer.money_accounts)?;
    data_sheet(&mut book, &formats, &transfer.open_items)?;
    data_sheet(&mut book, &formats, &transfer.stock)?;
    data_sheet(&mut book, &formats, &transfer.cheques)?;
    data_sheet(&mut book, &formats, &transfer.loans)?;
    data_sheet(&mut book, &formats, &transfer.installments)?;
    data_sheet(&mut book, &formats, &transfer.fixed_assets)?;
    data_sheet(&mut book, &formats, &transfer.other_balances)?;
    data_sheet(&mut book, &formats, &transfer.customer_prices)?;
    data_sheet(&mut book, &formats, &transfer.past_invoices)?;
    data_sheet(&mut book, &formats, &transfer.past_lines)?;
    data_sheet(&mut book, &formats, &transfer.past_purchases)?;
    data_sheet(&mut book, &formats, &transfer.past_expenses)?;
    data_sheet(&mut book, &formats, &transfer.past_payments)?;
    data_sheet(&mut book, &formats, &transfer.controls)?;
    data_sheet(&mut book, &formats, &transfer.rates)?;
    // Dosya Bilgi sayfasında açılır.
    if let Ok(sheet) = book.worksheet_from_name(Info::TITLE) {
        sheet.set_active(true);
    }
    book.save_to_buffer()
}

#[cfg(test)]
mod tests {
    use super::super::read::read;
    use super::super::sample::sample;
    use super::*;

    #[test]
    fn the_blank_template_reads_back_empty() {
        let bytes = workbook(&Transfer::default()).unwrap();
        let (transfer, problems) = read(&bytes).unwrap();
        assert!(problems.list().is_empty(), "{:?}", problems.list());
        assert_eq!(transfer, Transfer::default());
    }

    #[test]
    fn the_sample_reads_back_unchanged() {
        let sample = sample();
        let bytes = workbook(&sample).unwrap();
        let (transfer, problems) = read(&bytes).unwrap();
        assert!(problems.list().is_empty(), "{:?}", problems.list());
        assert_eq!(transfer, sample);
    }
}
