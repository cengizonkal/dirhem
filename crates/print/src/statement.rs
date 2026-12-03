//! Cari hesap ekstresi (PLAN.md 6.2): para birimi bazında, devir bakiyeli. Düz A4 kâğıda;
//! uzun ekstre sayfalara bölünür, tablo başlığı her sayfada tekrar eder.

use std::sync::LazyLock;

use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

use crate::invoice_form::{PrintError, Rendered};
use crate::logo::{self, Fallback};

const TEMPLATE: &str = include_str!("../templates/statement.typ");
const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

/// Basılacak ekstre. Sayılar ve tarihler basılacakları biçimde gelir (`1.050,00`, `24.11.2026`).
/// Carinin her para birimi kendi bölümündedir: TL ve EUR hesabı olan carinin ikisi de görünür.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementDoc {
    pub company: Header,
    /// Firmanın logosu (PNG); yoksa logo basılmaz. JSON'a girmez, şablona ayrı
    /// girdi olarak gider (`logo.rs`).
    #[serde(skip)]
    pub logo: Option<Vec<u8>>,
    pub party: Header,
    /// "01.11.2026 – 30.11.2026" ya da "Tüm hareketler".
    pub period: String,
    /// Para birimi başına bir bölüm; en az biri vardır.
    pub sections: Vec<StatementSection>,
    /// Basım zamanı: "24.11.2026 17:05".
    pub printed_at: String,
    /// Tablonun altındaki açıklama ("Artı bakiye cari borcudur" gibi).
    pub note: String,
}

/// Bir para biriminin hareketleri: devir, satırlar, toplamlar ve kapanış.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementSection {
    /// Bölüm başlığındaki kod: "EUR".
    pub currency: String,
    pub opening: String,
    pub lines: Vec<StatementRow>,
    pub total_debit: String,
    pub total_credit: String,
    pub closing: String,
    /// Tablonun altındaki satır: bakiyenin en eski ödenmemiş belgesi ve kaç gündür açık
    /// olduğu. Açık belge yoksa boş.
    pub oldest: String,
}

/// Firma ya da cari başlığı.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize)]
pub struct Header {
    pub name: String,
    pub address: String,
    /// "Vergi dairesi · no"; yoksa boş.
    pub tax: String,
    pub phone: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct StatementRow {
    pub date: String,
    /// Belge türü: "Satış faturası", "Tahsilat".
    pub document: String,
    /// Belge numarası; yoksa boş.
    pub number: String,
    /// Vade (fatura satırında); yoksa boş.
    pub due: String,
    /// Bekleme: belge ödenmediyse "37 gün"; ödendiyse boş.
    pub waiting: String,
    pub debit: String,
    pub credit: String,
    pub balance: String,
}

impl StatementDoc {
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
        logo::insert(&mut inputs, self.logo.as_deref(), Fallback::Nothing);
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

#[cfg(test)]
mod tests {
    use super::*;

    fn row(n: usize) -> StatementRow {
        StatementRow {
            date: "24.11.2026".to_owned(),
            document: "Satış faturası".to_owned(),
            number: format!("KM-2026-{n:05}"),
            due: "24.12.2026".to_owned(),
            waiting: "37 gün".to_owned(),
            debit: "1.050,00".to_owned(),
            credit: String::new(),
            balance: format!("{}.050,00", n + 1),
        }
    }

    fn section(currency: &str, lines: usize) -> StatementSection {
        StatementSection {
            currency: currency.to_owned(),
            opening: "0,00".to_owned(),
            lines: (0..lines).map(row).collect(),
            total_debit: "1.050,00".to_owned(),
            total_credit: "0,00".to_owned(),
            closing: "1.050,00".to_owned(),
            oldest: "En eski ödenmemiş belge: KM-2026-00000 · 24.11.2026 · 37 gündür açık"
                .to_owned(),
        }
    }

    fn doc(sections: Vec<StatementSection>) -> StatementDoc {
        StatementDoc {
            logo: None,
            company: Header {
                name: "Örnek Laboratuvar Ltd.".to_owned(),
                address: "Lefkoşa".to_owned(),
                tax: "Lefkoşa · 123".to_owned(),
                phone: "0392 000 00 00".to_owned(),
            },
            party: Header {
                name: "Örnek Tüp Bebek Merkezi".to_owned(),
                ..Header::default()
            },
            period: "01.11.2026 – 30.11.2026".to_owned(),
            sections,
            printed_at: "24.11.2026 17:05".to_owned(),
            note: "Artı bakiye carinin borcudur.".to_owned(),
        }
    }

    #[test]
    fn a_statement_renders_and_long_ones_span_pages() {
        let short = doc(vec![section("EUR", 3)]).render().unwrap();
        assert!(short.pdf.starts_with(b"%PDF"));
        assert_eq!(short.pages, 1);
        assert!(short.warnings.is_empty(), "{:?}", short.warnings);
        let long = doc(vec![section("EUR", 120)]).render().unwrap();
        assert!(long.pages >= 3, "{} sayfa", long.pages);
    }

    #[test]
    fn every_currency_has_its_own_section() {
        let both = doc(vec![section("EUR", 3), section("TRY", 2)])
            .render()
            .unwrap();
        assert!(both.pdf.starts_with(b"%PDF"));
        assert!(both.warnings.is_empty(), "{:?}", both.warnings);
    }

    #[test]
    fn a_firm_logo_is_printed_only_when_there_is_one() {
        let without = doc(vec![section("EUR", 3)]).render().unwrap();
        for png in crate::logo::TEST_LOGOS {
            let with = StatementDoc {
                logo: Some(png.to_vec()),
                ..doc(vec![section("EUR", 3)])
            }
            .render()
            .unwrap();
            assert!(with.warnings.is_empty(), "{:?}", with.warnings);
            assert_eq!(with.pages, without.pages);
            assert_ne!(with.pdf, without.pdf);
        }
    }
}
