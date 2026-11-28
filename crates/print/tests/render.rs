//! Matbu fatura çıktısının testleri.

use dirhem_domain::VatRate;
use dirhem_domain::invoice::Line;
use dirhem_print::{FormLayout, FormLine, InvoiceForm, PrintError, samples};
use rust_decimal::{Decimal, dec};

fn line(vat: Decimal) -> FormLine {
    FormLine {
        code: "K-1".to_owned(),
        description: "Kalem".to_owned(),
        line: Line {
            quantity: 1,
            unit_price: dec!(10),
            discount_percent: dec!(0),
            vat_rate: VatRate::from_percent(vat).unwrap(),
        },
    }
}

fn with_lines(lines: Vec<FormLine>) -> InvoiceForm {
    InvoiceForm {
        lines,
        ..samples::single_line()
    }
}

#[test]
fn every_sample_renders_to_one_clean_a4_page() {
    let layout = FormLayout::default();
    for samples::Sample { name, form, .. } in samples::all() {
        let rendered = form
            .render(&layout)
            .unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(rendered.pages, 1, "{name}: iki yarı tek sayfada olmalı");
        // Uyarı çoğunlukla bulunamayan yazı tipi demektir: çıktı başka yazı tipiyle basılır.
        assert_eq!(rendered.warnings, Vec::<String>::new(), "{name}");
        assert!(rendered.pdf.starts_with(b"%PDF-"), "{name}");
    }
}

#[test]
fn the_same_invoice_always_gives_the_same_pdf() {
    let layout = FormLayout::default();
    let first = samples::full().render(&layout).unwrap().pdf;
    let second = samples::full().render(&layout).unwrap().pdf;
    assert_eq!(first, second);
}

#[test]
fn fifteen_lines_fit_and_the_sixteenth_does_not() {
    let layout = FormLayout::default();
    let fifteen = with_lines((0..15).map(|_| line(dec!(5))).collect());
    assert_eq!(fifteen.line_capacity(&layout), 15);
    assert!(fifteen.render(&layout).is_ok());

    let sixteen = with_lines((0..16).map(|_| line(dec!(5))).collect());
    assert!(matches!(
        sixteen.render(&layout),
        Err(PrintError::TooManyLines { max: 15, got: 16 })
    ));
}

#[test]
fn each_extra_vat_rate_costs_one_line() {
    let layout = FormLayout::default();
    let mut lines: Vec<FormLine> = (0..12).map(|_| line(dec!(5))).collect();
    lines.push(line(dec!(16)));
    lines.push(line(dec!(0)));

    // Üç oran: toplamlara iki satır eklenir, kalemlere 13 satır kalır.
    let fourteen = with_lines(lines.clone());
    assert_eq!(fourteen.line_capacity(&layout), 13);
    assert!(matches!(
        fourteen.render(&layout),
        Err(PrintError::TooManyLines { max: 13, got: 14 })
    ));

    lines.remove(0);
    assert!(with_lines(lines).render(&layout).is_ok());
}

#[test]
fn an_invoice_without_lines_is_refused() {
    assert!(matches!(
        with_lines(Vec::new()).render(&FormLayout::default()),
        Err(PrintError::NoLines)
    ));
}

#[test]
fn an_invalid_line_is_reported_not_printed() {
    let mut bad = line(dec!(5));
    bad.line.quantity = 0;
    assert!(matches!(
        with_lines(vec![bad]).render(&FormLayout::default()),
        Err(PrintError::Invoice(_))
    ));
}

#[test]
fn layout_changes_move_the_output() {
    let form = samples::single_line();
    let default = form.render(&FormLayout::default()).unwrap().pdf;
    let shifted = form
        .render(&FormLayout {
            second_top: 180.0,
            ..FormLayout::default()
        })
        .unwrap()
        .pdf;
    assert_ne!(default, shifted);
}

#[test]
fn the_ruler_is_extra_ink_on_the_same_single_page() {
    let form = samples::full();
    let plain = form.render(&FormLayout::default()).unwrap();
    let ruled = form
        .render(&FormLayout {
            ruler: true,
            ..FormLayout::default()
        })
        .unwrap();
    assert_eq!(ruled.pages, 1);
    assert_eq!(ruled.warnings, Vec::<String>::new());
    assert_ne!(plain.pdf, ruled.pdf);
}
