//! Baskı denemesi için örnek faturalar. Müşteri ve tutarlar uydurmadır.

use dirhem_domain::invoice::Line;
use dirhem_domain::{Currency, VatRate};
use rust_decimal::{Decimal, dec};

use crate::e_invoice::Party;
use crate::{Customer, EInvoiceDoc, FormLine, InvoiceForm};

const PRODUCTS: [(&str, &str, Decimal); 15] = [
    ("DSH-100", "100 MM DISH", dec!(42.50)),
    ("DSH-060", "60 MM DISH", dec!(38.00)),
    ("TUP-014", "14 ML TÜP", dec!(55.00)),
    ("4WL-001", "4WELL DISH", dec!(96.00)),
    ("PIP-ICS", "ICSI PIPETS", dec!(12.7500)),
    ("PIP-HLD", "HOLDING PIPETS", dec!(11.9000)),
    ("VTR-FRZ", "VITRIFICATION FREEZE KIT", dec!(310.00)),
    ("VTR-THW", "VITRIFICATION THAWING KIT", dec!(295.00)),
    ("MED-CLT", "CULTURE MEDIUM 50 ML", dec!(74.2000)),
    ("MED-FRT", "FERTILIZATION MEDIUM 50 ML", dec!(71.80)),
    ("OIL-100", "MINERAL OIL 100 ML", dec!(64.00)),
    ("ELD-075", "ELDİVEN 7,5 STERİL", dec!(0.4500)),
    ("LAM-001", "LAM 76×26", dec!(0.0825)),
    ("KAT-ET1", "EMBRİYO TRANSFER KATETERİ", dec!(23.40)),
    ("IGN-OPU", "OPU İĞNESİ 17G", dec!(19.90)),
];

fn customer() -> Customer {
    Customer {
        name: "Örnek Tüp Bebek Merkezi Ltd.".to_owned(),
        address: "Atatürk Cad. No:12 Kat:3, Lefkoşa".to_owned(),
        tax_office: "Lefkoşa".to_owned(),
        tax_no: "MŞ 01234".to_owned(),
    }
}

fn line(index: usize, quantity: u32, discount: Decimal, vat: Decimal) -> FormLine {
    let (code, description, unit_price) = PRODUCTS[index % PRODUCTS.len()];
    FormLine {
        code: code.to_owned(),
        description: description.to_owned(),
        line: Line {
            quantity,
            unit_price,
            discount_percent: discount,
            vat_rate: VatRate::from_percent(vat).expect("örnek oran geçerli"),
        },
    }
}

fn invoice(lines: Vec<FormLine>) -> InvoiceForm {
    InvoiceForm {
        date: "24.11.2026".to_owned(),
        currency: Currency::Eur,
        customer: customer(),
        lines,
    }
}

/// Tek kalemli fatura: formun en boş hali.
pub fn single_line() -> InvoiceForm {
    invoice(vec![line(0, 10, dec!(0), dec!(5))])
}

/// On beş kalemli fatura: formun alabildiği en dolu hal.
pub fn full() -> InvoiceForm {
    let quantities = [10, 5, 20, 4, 100, 100, 2, 2, 6, 6, 3, 500, 1000, 25, 40];
    invoice(
        (0..15)
            .map(|i| line(i, quantities[i], dec!(0), dec!(5)))
            .collect(),
    )
}

/// Üç ayrı KDV oranı ve iskontolu kalemler: toplam bölümünün en uzun hali.
pub fn mixed_vat() -> InvoiceForm {
    invoice(vec![
        line(0, 10, dec!(0), dec!(5)),
        line(6, 2, dec!(10), dec!(5)),
        line(11, 500, dec!(0), dec!(16)),
        line(12, 1000, dec!(5), dec!(16)),
        line(13, 25, dec!(0), dec!(0)),
    ])
}

/// Uzun müşteri adı, uzun ürün adları ve büyük tutarlar: sütunlara sığma denemesi.
pub fn long_text() -> InvoiceForm {
    let mut form = invoice(vec![
            FormLine {
                description: "VITRIFICATION FREEZE KIT · 4 FLAKON · SOĞUK ZİNCİR · ÜRETİCİ PAKETİNDE TESLİM EDİLİR".to_owned(),
                ..line(6, 1250, dec!(12.5), dec!(5))
            },
            FormLine {
                code: "ÇOK-UZUN-STOK-KODU-0001".to_owned(),
                ..line(4, 99_999, dec!(0), dec!(16))
            },
        ],
    );
    form.customer.name =
        "Doğu Akdeniz Üreme Sağlığı ve Tüp Bebek Merkezi İşletmeleri Sanayi ve Ticaret Limited Şirketi"
            .to_owned();
    form.customer.address =
        "Şehit Mustafa Ahmet Ruso Caddesi, Küçük Kaymaklı Mahallesi, No:148/B Kat:2 Daire:5, Lefkoşa"
            .to_owned();
    form.currency = Currency::Try;
    form
}

/// Bir baskı örneği: dosya adı, kullanıcıya gösterilen başlık ve fatura.
pub struct Sample {
    pub name: &'static str,
    pub title: &'static str,
    pub form: InvoiceForm,
}

/// Bütün örnekler.
pub fn all() -> Vec<Sample> {
    vec![
        Sample {
            name: "fatura-15-kalem",
            title: "15 kalemli fatura: formun en dolu hali",
            form: full(),
        },
        Sample {
            name: "fatura-1-kalem",
            title: "Tek kalemli fatura",
            form: single_line(),
        },
        Sample {
            name: "fatura-karisik-kdv",
            title: "Üç KDV oranlı, iskontolu fatura",
            form: mixed_vat(),
        },
        Sample {
            name: "fatura-uzun-metin",
            title: "Uzun adlar ve büyük tutarlar",
            form: long_text(),
        },
    ]
}

/// Bir e-Fatura örneği: Daire'ye onay için verilir (docs/e-fatura-plani.md 3).
pub struct EInvoiceSample {
    pub name: &'static str,
    pub doc: EInvoiceDoc,
    /// Beklenen sayfa sayısı.
    pub pages: usize,
}

/// Amblem yerine geçen düz şekil; gerçek amblem programla dağıtılmaz.
const PLACEHOLDER_EMBLEM: &str = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 60 60\" width=\"60\" height=\"60\"><circle cx=\"30\" cy=\"30\" r=\"28\" fill=\"none\" stroke=\"#888\" stroke-width=\"2\"/></svg>";

fn e_invoice(currency: Currency, lines: Vec<FormLine>) -> EInvoiceDoc {
    let foreign = currency != Currency::Try;
    EInvoiceDoc {
        emblem: PLACEHOLDER_EMBLEM.as_bytes().to_vec(),
        logo: None,
        seller: Party {
            name: "ÖRNEK MEDİKAL LTD.".to_owned(),
            address: "Örnek Sokak No:1, Lefkoşa".to_owned(),
            vkn: "123456789".to_owned(),
            document: "Vergi sicil no: 12345".to_owned(),
            branch: "DIRHEM".to_owned(),
            phone: "0392 000 00 00".to_owned(),
            email: "info@ornek.com".to_owned(),
        },
        customer: Party {
            name: "Örnek Tüp Bebek Merkezi Ltd.".to_owned(),
            address: "Atatürk Cad. No:12 Kat:3, Lefkoşa".to_owned(),
            vkn: "987654321".to_owned(),
            ..Party::default()
        },
        number: "123456789-2026-DIRHEM-00000000001".to_owned(),
        invoice_no: "KM-2026-00001".to_owned(),
        code: "0197c2f0-0000-7000-8000-000000000001".to_owned(),
        verify_url:
            "https://efatura.maliye.gov.ct.tr/dogrula/?code=0197c2f0-0000-7000-8000-000000000001"
                .to_owned(),
        issued_at: "15.12.2026 14:30".to_owned(),
        due_date: "14.01.2027".to_owned(),
        currency,
        rate: if foreign {
            format!("1 {currency} = 50,0000 TL")
        } else {
            String::new()
        },
        gross_try: if foreign {
            "22.312,50 TL".to_owned()
        } else {
            String::new()
        },
        notes: String::new(),
        lines,
        trial: false,
    }
}

/// Bütün e-Fatura örnekleri: TL, dövizli, iskontolu ve çok sayfalı.
pub fn e_invoices() -> Vec<EInvoiceSample> {
    vec![
        EInvoiceSample {
            name: "e-fatura-tl",
            doc: e_invoice(Currency::Try, vec![line(0, 10, dec!(0), dec!(5))]),
            pages: 1,
        },
        EInvoiceSample {
            name: "e-fatura-eur",
            doc: e_invoice(Currency::Eur, vec![line(0, 10, dec!(0), dec!(5))]),
            pages: 1,
        },
        EInvoiceSample {
            name: "e-fatura-iskontolu",
            doc: EInvoiceDoc {
                notes: "Numuneler bedelsizdir.".to_owned(),
                trial: true,
                ..e_invoice(
                    Currency::Try,
                    vec![
                        line(6, 2, dec!(10), dec!(5)),
                        line(11, 500, dec!(0), dec!(16)),
                        line(13, 25, dec!(100), dec!(0)),
                    ],
                )
            },
            pages: 1,
        },
        EInvoiceSample {
            name: "e-fatura-cok-sayfali",
            doc: e_invoice(
                Currency::Eur,
                (0..60).map(|i| line(i, 3, dec!(0), dec!(5))).collect(),
            ),
            pages: 2,
        },
    ]
}
