//! Hesap bildirisi: carinin açık faturaları, bekleme günü, gecikmesi ve durumuyla. Düz A4
//! kâğıda, logolu başlıkla; eski programın "Hesap bildirisi"nin karşılığıdır. Uzun liste
//! sayfalara bölünür, tablo başlığı her sayfada tekrar eder.

use std::sync::LazyLock;

use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

use crate::invoice_form::{PrintError, Rendered};
use crate::statement::Header;

const TEMPLATE: &str = include_str!("../templates/open_statement.typ");
const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");
/// Arayüzün logosu; rengi `currentColor`dır, basılırken mürekkep rengine boyanır.
const LOGO: &str = include_str!("../../web/assets/logo.svg");
/// Şablondaki mürekkep rengiyle aynı.
const INK: &str = "#1b2a5e";

/// Basılacak hesap bildirisi. Sayılar ve tarihler basılacakları biçimde gelir (`1.050,00`,
/// `24.11.2026`); şablonda hesap yoktur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenStatementDoc {
    pub company: Header,
    pub party: Header,
    /// Rapor tarihi: "19.11.2026".
    pub as_of: String,
    /// Bölümler; boşsa "açık fatura yok" yazılır.
    pub sections: Vec<OpenStatementPrintSection>,
    /// Basım zamanı: "19.11.2026 17:05".
    pub printed_at: String,
    /// Tablonun altındaki açıklama (eşikler).
    pub note: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenStatementPrintSection {
    /// Bölüm başlığı: "Açık faturalar · EUR".
    pub title: String,
    /// Belgenin üstündeki özette net tutarın adı: "Bakiye" ya da "Bizim borcumuz".
    pub headline: String,
    pub currency: String,
    pub rows: Vec<OpenStatementRow>,
    pub total_open: String,
    /// "Eşlenmemiş tahsilat" ya da "Eşlenmemiş ödeme".
    pub unapplied_label: String,
    /// Eşlenmemiş tutar; yoksa boş (satır basılmaz).
    pub unapplied: String,
    pub net: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct OpenStatementRow {
    pub date: String,
    pub document: String,
    pub due: String,
    pub amount: String,
    pub open: String,
    /// "71 gün".
    pub waiting: String,
    /// "41 gün"; vadesi gelmemişse boş.
    pub overdue: String,
    /// "GECİKMİŞ".
    pub status: String,
    /// Satırın rengi: `waiting`, `attention`, `late`, `critical`.
    pub level: String,
}

/// Şablona giden veri: belge ve logo.
#[derive(Serialize)]
struct Input<'a> {
    #[serde(flatten)]
    doc: &'a OpenStatementDoc,
    logo: String,
}

impl OpenStatementDoc {
    pub fn render(&self) -> Result<Rendered, PrintError> {
        static ENGINE: LazyLock<TypstEngine<typst_as_lib::TypstTemplateMainFile>> =
            LazyLock::new(|| {
                TypstEngine::builder()
                    .main_file(TEMPLATE)
                    .fonts([FONT_REGULAR, FONT_BOLD])
                    .build()
            });
        let input = Input {
            doc: self,
            logo: LOGO.replace("currentColor", INK),
        };
        let json = serde_json::to_string(&input).map_err(|e| PrintError::Typst(e.to_string()))?;
        let mut inputs = Dict::new();
        inputs.insert("data".into(), json.into_value());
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

    const LEVELS: [(&str, &str, &str); 4] = [
        ("waiting", "BEKLİYOR", ""),
        ("attention", "DİKKAT", "15 gün"),
        ("late", "GECİKMİŞ", "41 gün"),
        ("critical", "KRİTİK", "75 gün"),
    ];

    fn row(n: usize) -> OpenStatementRow {
        let (level, status, overdue) = LEVELS[n % LEVELS.len()];
        OpenStatementRow {
            date: "09.09.2026".to_owned(),
            document: format!("{}", 150 + n),
            due: "09.10.2026".to_owned(),
            amount: "1.774,50".to_owned(),
            open: "1.774,50".to_owned(),
            waiting: "71 gün".to_owned(),
            overdue: overdue.to_owned(),
            status: status.to_owned(),
            level: level.to_owned(),
        }
    }

    fn section(currency: &str, rows: usize, unapplied: &str) -> OpenStatementPrintSection {
        OpenStatementPrintSection {
            title: format!("Açık faturalar · {currency}"),
            headline: "Bakiye".to_owned(),
            currency: currency.to_owned(),
            rows: (0..rows).map(row).collect(),
            total_open: "7.902,30".to_owned(),
            unapplied_label: "Eşlenmemiş tahsilat".to_owned(),
            unapplied: unapplied.to_owned(),
            net: "7.902,30".to_owned(),
        }
    }

    fn doc(sections: Vec<OpenStatementPrintSection>) -> OpenStatementDoc {
        OpenStatementDoc {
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
            as_of: "19.11.2026".to_owned(),
            sections,
            printed_at: "19.11.2026 17:05".to_owned(),
            note: dirhem_domain::aging::NOTE.to_owned(),
        }
    }

    #[test]
    fn a_statement_renders_every_status_and_long_ones_span_pages() {
        let short = doc(vec![section("EUR", 6, "")]).render().unwrap();
        assert!(short.pdf.starts_with(b"%PDF"));
        assert_eq!(short.pages, 1);
        assert!(short.warnings.is_empty(), "{:?}", short.warnings);
        let long = doc(vec![section("EUR", 120, "")]).render().unwrap();
        assert!(long.pages >= 3, "{} sayfa", long.pages);
    }

    #[test]
    fn two_currencies_an_advance_and_an_empty_statement_render() {
        let both = doc(vec![section("EUR", 3, "500,00"), section("TRY", 2, "")])
            .render()
            .unwrap();
        assert!(both.pdf.starts_with(b"%PDF"));
        assert!(both.warnings.is_empty(), "{:?}", both.warnings);
        let empty = doc(Vec::new()).render().unwrap();
        assert_eq!(empty.pages, 1);
        assert!(empty.warnings.is_empty(), "{:?}", empty.warnings);
    }
}
