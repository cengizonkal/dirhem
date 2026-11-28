//! Teklif ve proforma (PLAN.md 6.5; Faz 3 3.1): düz A4 kâğıda, logolu başlıkla. Müşteriye
//! PDF olarak gönderilir ya da basılır. Uzun teklif sayfalara bölünür; kalem tablosunun başlığı
//! her sayfada tekrar eder, toplamlar son kalemin altına gelir.

use std::sync::LazyLock;

use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

use crate::invoice_form::{PrintError, Rendered};
use crate::logo::{self, Fallback};
use crate::statement::Header;

const TEMPLATE: &str = include_str!("../templates/quote.typ");
const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

/// Basılacak teklif. Sayılar ve tarihler basılacakları biçimde gelir (`1.050,00`,
/// `24.11.2026`); şablonda hesap yoktur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuoteDoc {
    /// Başlık: "TEKLİF" ya da "PROFORMA FATURA".
    pub title: String,
    /// `TK-2026-0001`; taslakta "Taslak".
    pub number: String,
    /// Taslak mı: sayfaya "TASLAK" damgası basılır.
    pub draft: bool,
    pub date: String,
    /// Geçerlilik tarihi; yoksa boş.
    pub valid_until: String,
    pub company: Header,
    /// Firmanın logosu (PNG); yoksa Dirhem'in logosu basılır. JSON'a girmez, şablona ayrı
    /// girdi olarak gider (`logo.rs`).
    #[serde(skip)]
    pub logo: Option<Vec<u8>>,
    pub customer: Header,
    pub currency: String,
    pub lines: Vec<QuoteRow>,
    /// Toplamlar, yukarıdan aşağı: ara toplam, iskonto, KDV hariç, oran bazında KDV.
    pub totals: Vec<TotalRow>,
    /// Genel toplam, para birimiyle: `1.102,50 EUR`.
    pub gross: String,
    /// Teklifin notu (teslim süresi, ödeme koşulu …); yoksa boş.
    pub notes: String,
    /// Proformada ödeme için banka hesapları; teklifte boş.
    pub banks: Vec<BankRow>,
    /// Belgenin altındaki açıklama ("Bu teklif … tarihine kadar geçerlidir.").
    pub footnote: String,
    /// Basım zamanı: "24.11.2026 17:05".
    pub printed_at: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct QuoteRow {
    pub no: String,
    pub code: String,
    pub description: String,
    pub quantity: String,
    pub unit_price: String,
    /// "%5"; iskonto yoksa boş.
    pub discount: String,
    /// "%5".
    pub vat: String,
    /// İskonto düşülmüş, KDV hariç.
    pub amount: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct TotalRow {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct BankRow {
    /// Hesabın adı: "İş Bankası EUR".
    pub name: String,
    pub currency: String,
    /// Dörder gruplu IBAN.
    pub iban: String,
}

impl QuoteDoc {
    pub fn render(&self) -> Result<Rendered, PrintError> {
        static ENGINE: LazyLock<TypstEngine<typst_as_lib::TypstTemplateMainFile>> =
            LazyLock::new(|| {
                TypstEngine::builder()
                    .main_file(TEMPLATE)
                    .fonts([FONT_REGULAR, FONT_BOLD])
                    .build()
            });
        let json = serde_json::to_string(self).map_err(|e| PrintError::Typst(e.to_string()))?;
        let mut inputs = Dict::new();
        inputs.insert("data".into(), json.into_value());
        logo::insert(&mut inputs, self.logo.as_deref(), Fallback::Dirhem);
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
}

/// IBAN'ı dörder karakterlik gruplara böler: `TR33 0006 1005 …`.
pub fn grouped_iban(iban: &str) -> String {
    iban.chars()
        .filter(|c| !c.is_whitespace())
        .collect::<Vec<_>>()
        .chunks(4)
        .map(|chunk| chunk.iter().collect::<String>())
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize) -> QuoteRow {
        QuoteRow {
            no: (n + 1).to_string(),
            code: format!("DSH-{n:03}"),
            description: "100 MM DISH · uzun bir ürün açıklaması, gerekirse alt satıra geçer"
                .to_owned(),
            quantity: "12".to_owned(),
            unit_price: "42,50".to_owned(),
            discount: if n.is_multiple_of(3) {
                "%5".to_owned()
            } else {
                String::new()
            },
            vat: "%5".to_owned(),
            amount: "484,50".to_owned(),
        }
    }

    fn doc(lines: usize, proforma: bool) -> QuoteDoc {
        QuoteDoc {
            logo: None,
            title: if proforma {
                "PROFORMA FATURA"
            } else {
                "TEKLİF"
            }
            .to_owned(),
            number: "TK-2026-0001".to_owned(),
            draft: false,
            date: "24.11.2026".to_owned(),
            valid_until: "24.12.2026".to_owned(),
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
            currency: "EUR".to_owned(),
            lines: (0..lines).map(row).collect(),
            totals: vec![
                TotalRow {
                    label: "KDV hariç".to_owned(),
                    value: "1.050,00".to_owned(),
                },
                TotalRow {
                    label: "KDV %5".to_owned(),
                    value: "52,50".to_owned(),
                },
            ],
            gross: "1.102,50 EUR".to_owned(),
            notes: "Teslim süresi siparişten sonra iki haftadır.".to_owned(),
            banks: if proforma {
                vec![BankRow {
                    name: "Örnek Banka EUR".to_owned(),
                    currency: "EUR".to_owned(),
                    iban: grouped_iban("TR330006100519786457841326"),
                }]
            } else {
                Vec::new()
            },
            footnote: "Bu teklif 24.12.2026 tarihine kadar geçerlidir.".to_owned(),
            printed_at: "24.11.2026 17:05".to_owned(),
        }
    }

    #[test]
    fn a_quote_renders_on_one_clean_page() {
        for proforma in [false, true] {
            let rendered = doc(3, proforma).render().unwrap();
            assert!(rendered.pdf.starts_with(b"%PDF"));
            assert_eq!(rendered.pages, 1);
            assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
        }
    }

    #[test]
    fn a_draft_renders_with_its_stamp() {
        let draft = QuoteDoc {
            draft: true,
            number: "Taslak".to_owned(),
            ..doc(2, false)
        };
        let rendered = draft.render().unwrap();
        assert_eq!(rendered.pages, 1);
        assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
    }

    #[test]
    fn many_lines_flow_onto_further_pages() {
        let rendered = doc(80, true).render().unwrap();
        assert!(rendered.pages >= 3, "{} sayfa", rendered.pages);
        assert!(rendered.warnings.is_empty(), "{:?}", rendered.warnings);
    }

    #[test]
    fn iban_is_grouped_by_four() {
        assert_eq!(
            grouped_iban("TR330006100519786457841326"),
            "TR33 0006 1005 1978 6457 8413 26"
        );
    }

    #[test]
    fn a_firm_logo_is_printed_in_the_header() {
        let without = doc(2, false).render().unwrap();
        for png in crate::logo::TEST_LOGOS {
            let with = QuoteDoc {
                logo: Some(png.to_vec()),
                ..doc(2, false)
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
