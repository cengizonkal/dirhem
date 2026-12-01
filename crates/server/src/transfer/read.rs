//! Aktarım dosyasının okunması: `.xlsx` → [`Transfer`].
//!
//! Sayfa ve sütun adlarıyla bulunur; büyük/küçük harf, Türkçe harf, `*` ve boşluk farkı
//! sayılmaz. Sütunların sırası serbesttir. Tanınmayan sayfa ve sütun uyarıdır. Okunamayan hücre
//! satırı düşürür ve hata olarak yazılır; bütün hatalar bir defada toplanır.

use std::collections::HashMap;
use std::io::Cursor;

use calamine::{Data, Range, Reader, open_workbook_auto_from_rs};

use super::cells::{Field, is_blank, text_of};
use super::model::{ABOUT_SHEET, Info, SheetRow, Transfer};
use super::problems::{At, Problems};
use crate::old_program::fold;

/// Başlığın karşılaştırma hali: "SKT *" → "skt".
pub fn header_key(text: &str) -> String {
    fold(text.trim().trim_end_matches('*'))
}

/// Bir veri satırı: hücreleri başlığın sütunlarına göre.
pub struct RawRow<'a> {
    /// Excel'deki satır numarası (başlık 1).
    pub number: u32,
    cells: &'a [Data],
    columns: &'a HashMap<String, usize>,
}

impl RawRow<'_> {
    /// Sütunun değeri. Sütun yoksa: isteğe bağlı alan boş, zorunlu alan `None` (eksik sütun
    /// sayfa başında bir kez söylenir). Okunamayan hücre hata yazar ve `None` döner.
    pub fn field<T: Field>(
        &self,
        sheet: &'static str,
        header: &'static str,
        problems: &mut Problems,
    ) -> Option<T> {
        let Some(&index) = self.columns.get(&header_key(header)) else {
            return T::read(&Data::Empty).ok();
        };
        let cell = self.cells.get(index).unwrap_or(&Data::Empty);
        match T::read(cell) {
            Ok(value) => Some(value),
            Err(message) => {
                let text = text_of(cell);
                problems.error(
                    At::cell(sheet, self.number, header).with_value(&text),
                    message,
                );
                None
            }
        }
    }
}

/// Dosyayı okur. Dosya hiç açılamazsa `Err` (kullanıcıya gösterilecek cümle).
pub fn read(bytes: &[u8]) -> Result<(Transfer, Problems), String> {
    let mut workbook = open_workbook_auto_from_rs(Cursor::new(bytes)).map_err(|_| {
        "Dosya açılamadı. Excel dosyası (.xlsx) seçin: Dirhem'in aktarım şablonuyla hazırlanmış olmalı."
            .to_owned()
    })?;
    let mut problems = Problems::default();
    let mut sheets: HashMap<String, Range<Data>> = HashMap::new();
    for name in workbook.sheet_names() {
        let Ok(range) = workbook.worksheet_range(&name) else {
            problems.error(At::sheet(&name), "Sayfa okunamadı.");
            continue;
        };
        sheets.insert(fold(&name), range);
        if !known_sheet(&name)
            && fold(&name) != fold(ABOUT_SHEET)
            && fold(&name) != fold(super::marked::LIST)
            && !range_is_empty(&name, &sheets)
        {
            problems.warning(
                At::sheet(&name),
                "Dirhem bu sayfayı tanımıyor; okunmadı. Sayfanın adını şablondaki gibi yazın.",
            );
        }
    }
    let info = sheets
        .get(&fold(Info::TITLE))
        .map(|range| read_info(range, &mut problems))
        .unwrap_or_default();
    let mut transfer = Transfer {
        info,
        ..Transfer::default()
    };
    transfer.products = rows(&sheets, &mut problems);
    transfer.parties = rows(&sheets, &mut problems);
    transfer.employees = rows(&sheets, &mut problems);
    transfer.money_accounts = rows(&sheets, &mut problems);
    transfer.open_items = rows(&sheets, &mut problems);
    transfer.stock = rows(&sheets, &mut problems);
    transfer.cheques = rows(&sheets, &mut problems);
    transfer.loans = rows(&sheets, &mut problems);
    transfer.installments = rows(&sheets, &mut problems);
    transfer.fixed_assets = rows(&sheets, &mut problems);
    transfer.other_balances = rows(&sheets, &mut problems);
    transfer.customer_prices = rows(&sheets, &mut problems);
    transfer.past_invoices = rows(&sheets, &mut problems);
    transfer.past_lines = rows(&sheets, &mut problems);
    transfer.past_purchases = rows(&sheets, &mut problems);
    transfer.past_expenses = rows(&sheets, &mut problems);
    transfer.past_payments = rows(&sheets, &mut problems);
    transfer.controls = rows(&sheets, &mut problems);
    transfer.rates = rows(&sheets, &mut problems);
    Ok((transfer, problems))
}

fn known_sheet(name: &str) -> bool {
    let key = fold(name);
    key == fold(Info::TITLE) || super::model::SHEETS.iter().any(|title| fold(title) == key)
}

fn range_is_empty(name: &str, sheets: &HashMap<String, Range<Data>>) -> bool {
    sheets
        .get(&fold(name))
        .is_none_or(|range| range.rows().all(|row| row.iter().all(is_blank)))
}

/// Bilgi sayfası: A sütunu alanın adı, B sütunu değeri. Başlık satırı ("Alan", "Değer") ve
/// tanınmayan alanlar atlanır.
fn read_info(range: &Range<Data>, problems: &mut Problems) -> Info {
    let offset = range.start().map_or(0, |(row, _)| row);
    let mut values: HashMap<String, (u32, Data)> = HashMap::new();
    for (index, cells) in range.rows().enumerate() {
        let number = offset + u32::try_from(index).unwrap_or(u32::MAX) + 1;
        let label = cells.first().map(text_of).unwrap_or_default();
        if label.is_empty() {
            continue;
        }
        let key = header_key(&label);
        let known = Info::FIELDS
            .iter()
            .any(|field| header_key(field.label) == key);
        if !known {
            if key != "alan" && cells.get(1).is_some_and(|cell| !is_blank(cell)) {
                problems.warning(
                    At::row(Info::TITLE, number).with_value(&label),
                    "Dirhem bu alanı tanımıyor; okunmadı.",
                );
            }
            continue;
        }
        let value = cells.get(1).cloned().unwrap_or(Data::Empty);
        if values.insert(key, (number, value)).is_some() {
            problems.error(
                At::row(Info::TITLE, number).with_value(&label),
                "Bu alan sayfada iki kez yazılmış. Birini silin.",
            );
        }
    }
    Info::read(|label| values.get(&header_key(label)).cloned(), problems)
}

/// Bir veri sayfasının satırları. Sayfa yoksa boş.
fn rows<T: SheetRow>(sheets: &HashMap<String, Range<Data>>, problems: &mut Problems) -> Vec<T> {
    let Some(range) = sheets.get(&fold(T::TITLE)) else {
        return Vec::new();
    };
    let offset = range.start().map_or(0, |(row, _)| row);
    let mut lines = range.rows();
    let Some(header) = lines.next() else {
        return Vec::new();
    };
    // Aralık ilk satırdan başlamıyorsa başlık o satırdadır.
    let header_row = offset + 1;
    let mut columns: HashMap<String, usize> = HashMap::new();
    for (index, cell) in header.iter().enumerate() {
        let title = text_of(cell);
        if title.is_empty() {
            continue;
        }
        let key = header_key(&title);
        if !T::COLUMNS
            .iter()
            .any(|column| header_key(column.header) == key)
        {
            problems.warning(
                At::row(T::TITLE, header_row).with_value(&title),
                format!("Dirhem \"{title}\" sütununu tanımıyor; okunmadı."),
            );
            continue;
        }
        if columns.insert(key, index).is_some() {
            problems.error(
                At::row(T::TITLE, header_row).with_value(&title),
                format!("\"{title}\" sütunu iki kez var. Birini silin."),
            );
        }
    }
    let data: Vec<(u32, &[Data])> = lines
        .enumerate()
        .map(|(index, cells)| {
            (
                header_row + u32::try_from(index).unwrap_or(u32::MAX) + 1,
                cells,
            )
        })
        .filter(|(_, cells)| cells.iter().any(|cell| !is_blank(cell)))
        .collect();
    if data.is_empty() {
        return Vec::new();
    }
    let mut missing = false;
    for column in T::COLUMNS.iter().filter(|column| column.required) {
        if !columns.contains_key(&header_key(column.header)) {
            missing = true;
            problems.error(
                At::sheet(T::TITLE),
                format!(
                    "\"{}\" sütunu yok. Bu sütun zorunludur: başlığı şablondaki gibi yazın.",
                    column.header
                ),
            );
        }
    }
    if missing {
        return Vec::new();
    }
    data.into_iter()
        .filter_map(|(number, cells)| {
            T::read(
                &RawRow {
                    number,
                    cells,
                    columns: &columns,
                },
                problems,
            )
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use dirhem_api_types::TransferProblemLevel;
    use rust_xlsxwriter::Workbook;

    use super::*;

    fn book(sheets: &[(&str, &[&[&str]])]) -> Vec<u8> {
        let mut book = Workbook::new();
        for (name, rows) in sheets {
            let sheet = book.add_worksheet();
            sheet.set_name(*name).unwrap();
            for (r, row) in rows.iter().enumerate() {
                for (c, value) in row.iter().enumerate() {
                    if !value.is_empty() {
                        sheet.write_string(r as u32, c as u16, *value).unwrap();
                    }
                }
            }
        }
        book.save_to_buffer().unwrap()
    }

    #[test]
    fn columns_are_found_by_name_in_any_order() {
        let bytes = book(&[(
            "STOK",
            &[
                &["Miktar *", "ürün kodu", "skt"],
                &["5", "P-1", "01.12.2027"],
                &["", "", ""],
                &["3", "P-2", ""],
            ],
        )]);
        let (transfer, problems) = read(&bytes).unwrap();
        assert!(problems.list().is_empty(), "{:?}", problems.list());
        assert_eq!(transfer.stock.len(), 2);
        assert_eq!(transfer.stock[0].product, "P-1");
        assert_eq!(transfer.stock[0].quantity, 5);
        assert_eq!(transfer.stock[1].row, 4);
        assert_eq!(transfer.stock[1].expiry, None);
    }

    #[test]
    fn every_bad_cell_is_reported_with_its_place() {
        let bytes = book(&[(
            "Stok",
            &[
                &["Ürün kodu", "Miktar", "SKT"],
                &["P-1", "beş", "31.02.2027"],
                &["", "2", ""],
            ],
        )]);
        let (transfer, problems) = read(&bytes).unwrap();
        assert!(transfer.stock.is_empty());
        let places: Vec<(Option<u32>, Option<&str>)> = problems
            .list()
            .iter()
            .map(|p| (p.row, p.column.as_deref()))
            .collect();
        assert_eq!(
            places,
            vec![
                (Some(2), Some("SKT")),
                (Some(2), Some("Miktar")),
                (Some(3), Some("Ürün kodu")),
            ]
        );
        assert_eq!(problems.list()[1].value.as_deref(), Some("beş"));
    }

    #[test]
    fn a_missing_required_column_is_one_error() {
        let bytes = book(&[("Stok", &[&["Ürün kodu", "SKT"], &["P-1", ""], &["P-2", ""]])]);
        let (_, problems) = read(&bytes).unwrap();
        assert_eq!(problems.list().len(), 1);
        assert!(problems.list()[0].message.contains("\"Miktar\" sütunu yok"));
    }

    #[test]
    fn unknown_sheets_and_columns_are_warnings() {
        let bytes = book(&[
            (
                "Stok",
                &[&["Ürün kodu", "Miktar", "Raf"], &["P-1", "1", "A3"]],
            ),
            ("Notlarım", &[&["bir şey"]]),
            ("Açıklama", &[&["şablonun anlatımı"]]),
        ]);
        let (transfer, problems) = read(&bytes).unwrap();
        assert_eq!(transfer.stock.len(), 1);
        let levels: Vec<_> = problems.list().iter().map(|p| p.level).collect();
        assert_eq!(levels, vec![TransferProblemLevel::Warning; 2]);
    }

    #[test]
    fn info_is_read_by_label() {
        let bytes = book(&[(
            "Bilgi",
            &[
                &["Alan", "Değer"],
                &["Geçiş günü", "01.12.2026"],
                &["Son fatura no", "235"],
                &["Geçmiş satışlar deftere", "evet"],
                &["Maliyet oranı (%)", "yüz"],
            ],
        )]);
        let (transfer, problems) = read(&bytes).unwrap();
        assert_eq!(
            transfer.info.transition_day,
            Some(time::Date::from_calendar_date(2026, time::Month::December, 1).unwrap())
        );
        assert_eq!(transfer.info.last_invoice_no, Some(235));
        assert_eq!(transfer.info.post_past_sales, Some(true));
        assert_eq!(problems.list().len(), 1);
        assert_eq!(problems.list()[0].row, Some(5));
    }

    #[test]
    fn a_file_that_is_not_excel_is_refused() {
        assert!(read(b"PGDMP not excel").is_err());
    }
}
