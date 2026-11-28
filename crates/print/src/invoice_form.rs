//! Matbu fatura formuna baskı.
//!
//! Form A4'tür ve alt alta iki eş yarıdan oluşur; başlıklar matbaada basılmıştır.
//! Program yalnızca gövdeyi, iki yarıya da aynı içerikle basar (PLAN.md 6.5).

use std::sync::LazyLock;

use dirhem_domain::invoice::{self, InvoiceError, Line, LineAmounts};
use dirhem_domain::{Currency, format, words};
use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::TypstEngine;
use typst_layout::PagedDocument;

const TEMPLATE: &str = include_str!("../templates/invoice-form.typ");
const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

/// Şablonun her zaman gösterdiği toplam satırları: Toplam, İndirim, Ara Toplam, KDV, Genel Toplam.
/// Birden fazla KDV oranı varsa her biri bir satır ekler ve kalemlere bir satır daha az yer kalır.
const BASE_TOTAL_ROWS: usize = 5;

/// Formun ölçüleri, milimetre. Varsayılanlar ilk kullanıcının matbu formunun Excel şablonundan
/// alınmıştır; gerçek formla denenip ayarlardan düzeltilir.
#[derive(Debug, Clone, PartialEq, Serialize, serde::Deserialize)]
pub struct FormLayout {
    /// Üst yarıda gövdenin sayfanın üstünden uzaklığı.
    pub first_top: f64,
    /// Alt yarıda gövdenin sayfanın üstünden uzaklığı.
    pub second_top: f64,
    /// Gövdenin sol kenardan uzaklığı.
    pub left: f64,
    /// Kalem ve toplam satırlarının yüksekliği.
    pub row_height: f64,
    /// En üstteki "Para Birimi" satırının yüksekliği.
    pub first_row_height: f64,
    /// Sütun genişlikleri: kod, açıklama, miktar, birim fiyat, iskonto, KDV, tutar.
    pub columns: [f64; 7],
    /// Yazı boyutu, punto.
    pub font_size: f64,
    /// Tek KDV oranlı faturada forma sığan kalem sayısı.
    pub max_lines: usize,
    /// Kalem satırları birer atlayarak açık zeminli basılsın mı.
    pub zebra: bool,
    /// Ayar için milimetre cetvelleri basılsın mı: sağ kenarda dikey, iki yarının arasında yatay.
    pub ruler: bool,
}

impl Default for FormLayout {
    fn default() -> Self {
        Self {
            first_top: 27.5,
            second_top: 178.3,
            left: 8.0,
            row_height: 4.49,
            first_row_height: 6.45,
            columns: [24.0, 80.0, 13.0, 21.0, 12.0, 13.0, 26.0],
            font_size: 9.0,
            max_lines: 15,
            zebra: true,
            ruler: false,
        }
    }
}

/// Forma basılacak fatura.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvoiceForm {
    /// Fatura tarihi, basılacağı biçimde: `24.11.2026`.
    pub date: String,
    pub currency: Currency,
    pub customer: Customer,
    pub lines: Vec<FormLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Customer {
    pub name: String,
    pub address: String,
    pub tax_office: String,
    pub tax_no: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FormLine {
    pub code: String,
    pub description: String,
    pub line: Line,
}

#[derive(Debug, thiserror::Error)]
pub enum PrintError {
    #[error("faturada kalem yok")]
    NoLines,
    #[error("bu fatura forma sığmıyor: {got} kalem var, en çok {max} kalem basılabilir")]
    TooManyLines { max: usize, got: usize },
    #[error(transparent)]
    Invoice(#[from] InvoiceError),
    #[error("PDF üretilemedi: {0}")]
    Typst(String),
}

/// Üretilen çıktı.
#[derive(Debug, Clone)]
pub struct Rendered {
    pub pdf: Vec<u8>,
    pub pages: usize,
    /// Şablon derlenirken çıkan uyarılar (ör. bulunamayan yazı tipi). Boş olmalıdır.
    pub warnings: Vec<String>,
}

impl InvoiceForm {
    /// Bu faturanın forma sığması için en çok kaç kalemi olabilir.
    ///
    /// Tek KDV oranında `layout.max_lines`; her ek oran toplamlara bir satır ekler ve
    /// kalemlerden bir satır alır.
    pub fn line_capacity(&self, layout: &FormLayout) -> usize {
        let mut rates: Vec<_> = self.lines.iter().map(|l| l.line.vat_rate).collect();
        rates.sort();
        rates.dedup();
        layout
            .max_lines
            .saturating_sub(rates.len().saturating_sub(1))
    }

    /// Faturayı matbu form düzeninde PDF'e çevirir.
    pub fn render(&self, layout: &FormLayout) -> Result<Rendered, PrintError> {
        if self.lines.is_empty() {
            return Err(PrintError::NoLines);
        }
        let capacity = self.line_capacity(layout);
        if self.lines.len() > capacity {
            return Err(PrintError::TooManyLines {
                max: capacity,
                got: self.lines.len(),
            });
        }

        let amounts: Vec<LineAmounts> = self
            .lines
            .iter()
            .map(|l| l.line.amounts(self.currency))
            .collect::<Result<_, _>>()?;
        let totals = invoice::totals(self.currency, &amounts)?;

        let mut total_rows = vec![
            TotalRow::new("Toplam", format::money(totals.list)),
            TotalRow::new("İndirim", format::money(totals.discount)),
            TotalRow::new("Ara Toplam", format::money(totals.net)),
        ];
        for (rate, vat) in &totals.vat_by_rate {
            total_rows.push(TotalRow::new(
                format!("KDV %{}", format::percent(rate.percent())),
                format::money(*vat),
            ));
        }
        total_rows.push(TotalRow {
            bold: true,
            ..TotalRow::new("Genel Toplam", format::money(totals.gross))
        });

        let view = View {
            layout: LayoutView {
                layout,
                line_rows: layout.max_lines - (total_rows.len() - BASE_TOTAL_ROWS),
            },
            currency_label: match self.currency {
                Currency::Try => "TL",
                Currency::Eur => "EURO",
                Currency::Usd => "USD",
            },
            date: &self.date,
            customer: CustomerView {
                name: &self.customer.name,
                address: &self.customer.address,
                tax_office: &self.customer.tax_office,
                tax_no: &self.customer.tax_no,
            },
            lines: self
                .lines
                .iter()
                .zip(&amounts)
                .map(|(line, amounts)| LineView {
                    code: &line.code,
                    description: &line.description,
                    quantity: format::decimal(line.line.quantity.into(), 0),
                    unit_price: unit_price(line.line.unit_price),
                    discount: if line.line.discount_percent.is_zero() {
                        String::new()
                    } else {
                        format::percent(line.line.discount_percent)
                    },
                    vat: format::percent(line.line.vat_rate.percent()),
                    amount: format::decimal(amounts.list.amount(), 2),
                })
                .collect(),
            totals: total_rows,
            in_words: format!("Yalnız {}", words::amount(totals.gross)),
        };
        compile(&view)
    }
}

/// Birim fiyat en az iki, gerekiyorsa dört ondalık basamakla yazılır: `100,00`, `0,1234`.
fn unit_price(price: rust_decimal::Decimal) -> String {
    format::decimal(price, price.normalize().scale().max(2))
}

fn compile(view: &View<'_>) -> Result<Rendered, PrintError> {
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
    layout: LayoutView<'a>,
    currency_label: &'static str,
    date: &'a str,
    customer: CustomerView<'a>,
    lines: Vec<LineView<'a>>,
    totals: Vec<TotalRow>,
    in_words: String,
}

#[derive(Serialize)]
struct LayoutView<'a> {
    #[serde(flatten)]
    layout: &'a FormLayout,
    /// Tabloda çizilecek kalem satırı sayısı (boşlar dahil).
    line_rows: usize,
}

#[derive(Serialize)]
struct CustomerView<'a> {
    name: &'a str,
    address: &'a str,
    tax_office: &'a str,
    tax_no: &'a str,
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
