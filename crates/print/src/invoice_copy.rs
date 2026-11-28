//! Fatura sureti: müşteriyle paylaşılan düz A4 kopya, logolu başlıkla (Faz 3 3.3).
//!
//! Asıl fatura matbu forma basılan dökümdür (`invoice_form`); suret onun bilgi kopyasıdır ve
//! WhatsApp ya da e-postayla gönderilir. Tutarlar matbu formdakiyle aynı hesaptan gelir.

use std::sync::LazyLock;

use dirhem_domain::invoice::{self, LineAmounts};
use dirhem_domain::{Currency, format, words};
use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

use crate::invoice_form::{FormLine, PrintError, Rendered};
use crate::logo::{self, Fallback};
use crate::statement::Header;

const TEMPLATE: &str = include_str!("../templates/invoice-copy.typ");
const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

/// Basılacak suret. Tarihler ve kur basılacakları biçimde gelir (`24.11.2026`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceCopy {
    pub company: Header,
    /// Firmanın logosu (PNG); yoksa Dirhem'in logosu basılır (`logo.rs`).
    pub logo: Option<Vec<u8>>,
    pub customer: Header,
    /// Program numarası: `KM-2026-00236`.
    pub invoice_no: String,
    /// Matbu form numarası; boşsa yazılmaz.
    pub form_no: String,
    pub date: String,
    pub due_date: String,
    pub currency: Currency,
    /// Dövizli faturada kur: `1 EUR = 50,0000 TL`; TL faturada boş.
    pub rate: String,
    /// Dövizli faturada TL karşılığı: `52.500,00 TL`; TL faturada boş.
    pub gross_try: String,
    pub notes: String,
    pub lines: Vec<FormLine>,
    /// Basım zamanı: `24.11.2026 17:05`.
    pub printed_at: String,
}

impl InvoiceCopy {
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

        let mut rows = vec![TotalRow::new("Toplam", format::money(totals.list))];
        if has_discount {
            rows.push(TotalRow::new("İndirim", format::money(totals.discount)));
            rows.push(TotalRow::new("Ara toplam", format::money(totals.net)));
        }
        for (rate, vat) in &totals.vat_by_rate {
            rows.push(TotalRow::new(
                format!("KDV %{}", format::percent(rate.percent())),
                format::money(*vat),
            ));
        }
        rows.push(TotalRow {
            bold: true,
            ..TotalRow::new("Genel toplam", format::money(totals.gross))
        });

        let view = View {
            company: &self.company,
            customer: &self.customer,
            invoice_no: &self.invoice_no,
            form_no: &self.form_no,
            date: &self.date,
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
                .map(|(line, amounts)| LineView {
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
            printed_at: &self.printed_at,
        };
        compile(&view, self.logo.as_deref())
    }
}

fn compile(view: &View<'_>, firm_logo: Option<&[u8]>) -> Result<Rendered, PrintError> {
    static ENGINE: LazyLock<TypstEngine<typst_as_lib::TypstTemplateMainFile>> =
        LazyLock::new(|| {
            TypstEngine::builder()
                .main_file(TEMPLATE)
                .fonts([FONT_REGULAR, FONT_BOLD])
                .build()
        });
    let json = serde_json::to_string(view).map_err(|e| PrintError::Typst(e.to_string()))?;
    let mut inputs = Dict::new();
    inputs.insert("data".into(), json.into_value());
    logo::insert(&mut inputs, firm_logo, Fallback::Dirhem);
    let compiled = ENGINE.compile_with_input::<_, PagedDocument>(inputs);
    let warnings = compiled
        .warnings
        .iter()
        .map(|warning| warning.message.to_string())
        .collect();
    let document = compiled
        .output
        .map_err(|error| PrintError::Typst(error.to_string()))?;
    let pdf = typst_pdf::pdf(&document, &Default::default()).map_err(|errors| {
        PrintError::Typst(
            errors
                .iter()
                .map(|error| error.message.to_string())
                .collect::<Vec<_>>()
                .join("; "),
        )
    })?;
    Ok(Rendered {
        pdf,
        pages: document.pages().len(),
        warnings,
    })
}

// Şablona giden veri. Sayılar burada biçimlenir; şablon yalnızca yerleştirir.

#[derive(Serialize)]
struct View<'a> {
    company: &'a Header,
    customer: &'a Header,
    invoice_no: &'a str,
    form_no: &'a str,
    date: &'a str,
    due_date: &'a str,
    currency: &'static str,
    rate: &'a str,
    gross_try: &'a str,
    notes: &'a str,
    has_discount: bool,
    lines: Vec<LineView<'a>>,
    totals: Vec<TotalRow>,
    in_words: String,
    printed_at: &'a str,
}

#[derive(Serialize)]
struct LineView<'a> {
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

impl TotalRow {
    fn new(label: impl Into<String>, value: String) -> Self {
        Self {
            label: label.into(),
            value,
            bold: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use dirhem_domain::VatRate;
    use dirhem_domain::invoice::Line;
    use rust_decimal::Decimal;

    use super::*;

    fn line(n: usize, discount: u32) -> FormLine {
        FormLine {
            code: format!("DSH-{n:03}"),
            description: "100 MM DISH · uzun bir ürün adı, satıra sığmazsa alta geçer".to_owned(),
            line: Line {
                quantity: 10,
                unit_price: Decimal::new(4250, 2),
                discount_percent: Decimal::from(discount),
                vat_rate: VatRate::from_percent(Decimal::from(if n.is_multiple_of(2) {
                    5
                } else {
                    16
                }))
                .unwrap(),
            },
        }
    }

    fn copy(lines: usize, discount: u32) -> InvoiceCopy {
        InvoiceCopy {
            logo: None,
            company: Header {
                name: "Örnek Laboratuvar Ltd.".to_owned(),
                address: "Lefkoşa".to_owned(),
                tax: "Lefkoşa · 123".to_owned(),
                phone: "0392 000 00 00".to_owned(),
            },
            customer: Header {
                name: "Örnek Tüp Bebek Merkezi".to_owned(),
                address: "Girne".to_owned(),
                ..Header::default()
            },
            invoice_no: "KM-2026-00236".to_owned(),
            form_no: "228".to_owned(),
            date: "24.11.2026".to_owned(),
            due_date: "23.01.2027".to_owned(),
            currency: Currency::Eur,
            rate: "1 EUR = 50,0000 TL".to_owned(),
            gross_try: "52.500,00 TL".to_owned(),
            notes: String::new(),
            lines: (0..lines).map(|n| line(n, discount)).collect(),
            printed_at: "24.11.2026 17:05".to_owned(),
        }
    }

    #[test]
    fn a_copy_renders_with_the_logo_and_long_ones_span_pages() {
        let short = copy(3, 0).render().unwrap();
        assert!(short.pdf.starts_with(b"%PDF"));
        assert_eq!(short.pages, 1);
        assert!(short.warnings.is_empty(), "{:?}", short.warnings);
        let discounted = copy(2, 10).render().unwrap();
        assert!(discounted.warnings.is_empty(), "{:?}", discounted.warnings);
        // Firma ayarları girilmemişse başlık yalnızca logodur.
        let anonymous = InvoiceCopy {
            company: Header::default(),
            ..copy(1, 0)
        }
        .render()
        .unwrap();
        assert!(anonymous.warnings.is_empty(), "{:?}", anonymous.warnings);
        // Matbu formun 15 kalem sınırı surette yoktur.
        let long = copy(60, 0).render().unwrap();
        assert!(long.pages >= 2, "{} sayfa", long.pages);
    }

    #[test]
    fn a_copy_without_lines_is_refused() {
        assert!(matches!(copy(0, 0).render(), Err(PrintError::NoLines)));
    }

    #[test]
    fn a_firm_logo_is_printed_in_the_header() {
        let without = copy(2, 0).render().unwrap();
        for png in crate::logo::TEST_LOGOS {
            let with = InvoiceCopy {
                logo: Some(png.to_vec()),
                ..copy(2, 0)
            }
            .render()
            .unwrap();
            assert!(with.warnings.is_empty(), "{:?}", with.warnings);
            assert_eq!(with.pages, without.pages);
            // Logo yoksa Dirhem'in logosu basılır; firma logosu onun yerini alır.
            assert_ne!(with.pdf, without.pdf);
        }
    }
}
