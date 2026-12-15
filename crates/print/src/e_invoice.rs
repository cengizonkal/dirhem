//! e-Fatura baskısı (docs/e-fatura-plani.md 2, tüzük m.8 ve m.19): Gelir ve Vergi Dairesi
//! amblemi, "Maliye Bakanlığı" ibaresi, karekod, düzenleme saati, imza ve kaşe yeri.
//!
//! Amblem programla dağıtılmaz; sunucu onu Maliye'nin sitesinden indirir ve buraya verir.

use std::fmt::Write as _;
use std::sync::LazyLock;

use dirhem_domain::invoice::{self, LineAmounts};
use dirhem_domain::{Currency, format, words};
use qrcodegen::{QrCode, QrCodeEcc};
use serde::Serialize;
use typst::foundations::{Bytes, Dict, IntoValue};
use typst_as_lib::TypstEngine;

use crate::compile;
use crate::invoice_form::{FormLine, PrintError, Rendered};
use crate::logo::{self, Fallback};

const TEMPLATE: &str = include_str!("../templates/e-invoice.typ");

/// Satıcı ya da alıcı. Boş alan yazılmaz.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Party {
    pub name: String,
    pub address: String,
    pub vkn: String,
    /// Satıcının belge tipi ve numarası: `Vergi sicil no 12345`.
    pub document: String,
    pub branch: String,
    pub phone: String,
    pub email: String,
}

/// Basılacak e-Fatura. Tarihler ve kur basılacakları biçimde gelir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EInvoiceDoc {
    /// Gelir ve Vergi Dairesi amblemi (SVG).
    pub emblem: Vec<u8>,
    /// Firmanın logosu (PNG).
    pub logo: Option<Vec<u8>>,
    pub seller: Party,
    pub customer: Party,
    /// Maliye numarası: `123456789-2026-DIRHEM-00000000001`.
    pub number: String,
    /// Programın iç numarası: `KM-2026-00236`; boşsa yazılmaz.
    pub invoice_no: String,
    /// Doğrulama kodu.
    pub code: String,
    /// Karekoda yazılan adres.
    pub verify_url: String,
    /// `15.12.2026 14:30`
    pub issued_at: String,
    pub due_date: String,
    pub currency: Currency,
    /// Dövizli faturada kur: `1 EUR = 50,0000 TL`.
    pub rate: String,
    /// Dövizli faturada TL karşılığı.
    pub gross_try: String,
    pub notes: String,
    pub lines: Vec<FormLine>,
    /// Test ortamına gönderilen deneme: belgenin üstünde yazar.
    pub trial: bool,
}

impl EInvoiceDoc {
    pub fn render(&self) -> Result<Rendered, PrintError> {
        if self.lines.is_empty() {
            return Err(PrintError::NoLines);
        }
        let amounts: Vec<LineAmounts> = self
            .lines
            .iter()
            .map(|l| l.line.amounts(self.currency))
            .collect::<Result<_, _>>()?;
        let totals = invoice::totals(self.currency, &amounts)?;
        let has_discount = !totals.discount.is_zero();
        let row = |label: String, value: String, bold: bool| TotalRow { label, value, bold };

        let mut rows = vec![row("Toplam".to_owned(), format::money(totals.list), false)];
        if has_discount {
            rows.push(row(
                "İskonto".to_owned(),
                format::money(totals.discount),
                false,
            ));
            rows.push(row(
                "Ara toplam".to_owned(),
                format::money(totals.net),
                false,
            ));
        }
        for (rate, vat) in &totals.vat_by_rate {
            rows.push(row(
                format!("KDV %{}", format::percent(rate.percent())),
                format::money(*vat),
                false,
            ));
        }
        rows.push(row(
            "Ödenecek toplam".to_owned(),
            format::money(totals.gross),
            true,
        ));

        let view = View {
            seller: &self.seller,
            customer: &self.customer,
            number: &self.number,
            invoice_no: &self.invoice_no,
            code: &self.code,
            issued_at: &self.issued_at,
            due_date: &self.due_date,
            currency: self.currency.code(),
            rate: &self.rate,
            gross_try: &self.gross_try,
            notes: &self.notes,
            has_discount,
            lines: self
                .lines
                .iter()
                .zip(&amounts)
                .enumerate()
                .map(|(index, (line, amounts))| LineView {
                    no: index + 1,
                    code: &line.code,
                    description: &line.description,
                    quantity: format::decimal(line.line.quantity.into(), 0),
                    unit_price: format::unit_price(line.line.unit_price),
                    discount: if line.line.discount_percent.is_zero() {
                        String::new()
                    } else {
                        format::percent(line.line.discount_percent)
                    },
                    vat: format::percent(line.line.vat_rate.percent()),
                    amount: format::decimal(amounts.list.amount(), 2),
                })
                .collect(),
            totals: rows,
            in_words: format!("Yalnız {}", words::amount(totals.gross)),
            trial: self.trial,
        };

        static ENGINE: LazyLock<TypstEngine<typst_as_lib::TypstTemplateMainFile>> =
            LazyLock::new(|| compile::engine(TEMPLATE));
        let mut inputs = Dict::new();
        logo::insert(&mut inputs, self.logo.as_deref(), Fallback::Nothing);
        inputs.insert(
            "emblem".into(),
            Bytes::new(self.emblem.clone()).into_value(),
        );
        inputs.insert(
            "qr".into(),
            Bytes::new(qr_svg(&self.verify_url)?.into_bytes()).into_value(),
        );
        compile::pdf(&ENGINE, &view, inputs)
    }
}

/// Karekod, SVG olarak. Kenar boşluğu (4 birim) standardın istediği kadardır.
fn qr_svg(text: &str) -> Result<String, PrintError> {
    const BORDER: i32 = 4;
    let code = QrCode::encode_text(text, QrCodeEcc::Medium)
        .map_err(|error| PrintError::Typst(format!("karekod: {error}")))?;
    let side = code.size() + 2 * BORDER;
    let mut path = String::new();
    for y in 0..code.size() {
        for x in 0..code.size() {
            if code.get_module(x, y) {
                let _ = write!(path, "M{},{}h1v1h-1z", x + BORDER, y + BORDER);
            }
        }
    }
    Ok(format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 {side} {side}\" width=\"{side}\" height=\"{side}\"><rect width=\"{side}\" height=\"{side}\" fill=\"#fff\"/><path d=\"{path}\" fill=\"#000\"/></svg>"
    ))
}

#[derive(Serialize)]
struct View<'a> {
    seller: &'a Party,
    customer: &'a Party,
    number: &'a str,
    invoice_no: &'a str,
    code: &'a str,
    issued_at: &'a str,
    due_date: &'a str,
    currency: &'static str,
    rate: &'a str,
    gross_try: &'a str,
    notes: &'a str,
    has_discount: bool,
    lines: Vec<LineView<'a>>,
    totals: Vec<TotalRow>,
    in_words: String,
    trial: bool,
}

#[derive(Serialize)]
struct LineView<'a> {
    no: usize,
    code: &'a str,
    description: &'a str,
    quantity: String,
    unit_price: String,
    discount: String,
    vat: String,
    amount: String,
}

#[derive(Serialize)]
struct TotalRow {
    label: String,
    value: String,
    bold: bool,
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::samples;

    #[test]
    fn every_sample_renders_without_warnings() {
        for sample in samples::e_invoices() {
            let rendered = sample.doc.render().unwrap();
            assert_eq!(rendered.warnings, Vec::<String>::new(), "{}", sample.name);
            assert!(rendered.pdf.starts_with(b"%PDF"));
            assert_eq!(rendered.pages, sample.pages, "{}", sample.name);
        }
    }

    #[test]
    fn the_code_is_drawn_inside_its_quiet_zone() {
        let svg = qr_svg("https://efatura.maliye.gov.ct.tr/dogrula/?code=x").unwrap();
        // Sol üst köşedeki desenin ilk birimi kenar boşluğundan sonra başlar.
        assert!(svg.contains("M4,4h1v1h-1z"));
        assert!(!svg.contains("M3,") && !svg.contains(",3h1"));
    }

    #[test]
    fn an_invoice_without_lines_is_refused() {
        let mut doc = samples::e_invoices().remove(0).doc;
        doc.lines.clear();
        assert!(matches!(doc.render(), Err(PrintError::NoLines)));
    }
}
