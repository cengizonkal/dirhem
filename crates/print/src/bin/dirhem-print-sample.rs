//! Baskı denemesi: örnek faturaları matbu form düzeninde PDF olarak yazar.
//! Her örnek iki kez yazılır: düz ve ayar cetvelleriyle. e-Fatura örnekleri de yazılır; gerçek
//! amblem için SVG dosyası ikinci değişken olarak verilir.
//!
//!   cargo run -p dirhem-print --bin dirhem-print-sample -- <çıktı dizini> [amblem.svg]

use std::path::{Path, PathBuf};

use dirhem_print::{FormLayout, InvoiceForm, Rendered, samples};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::args()
        .nth(1)
        .map(PathBuf::from)
        .ok_or("kullanım: dirhem-print-sample <çıktı dizini>")?;
    std::fs::create_dir_all(&dir)?;
    let emblem = std::env::args().nth(2).map(std::fs::read).transpose()?;

    let plain = FormLayout::default();
    let ruled = FormLayout {
        ruler: true,
        ..FormLayout::default()
    };
    for sample in samples::all() {
        write(
            &dir.join(format!("{}.pdf", sample.name)),
            &sample.form,
            &plain,
        )?;
        write(
            &dir.join(format!("{}-cetvelli.pdf", sample.name)),
            &sample.form,
            &ruled,
        )?;
    }
    for mut sample in samples::e_invoices() {
        if let Some(emblem) = &emblem {
            sample.doc.emblem.clone_from(emblem);
        }
        save(
            &dir.join(format!("{}.pdf", sample.name)),
            &sample.doc.render()?,
        )?;
    }
    Ok(())
}

fn write(
    path: &Path,
    form: &InvoiceForm,
    layout: &FormLayout,
) -> Result<(), Box<dyn std::error::Error>> {
    save(path, &form.render(layout)?)
}

fn save(path: &Path, rendered: &Rendered) -> Result<(), Box<dyn std::error::Error>> {
    for warning in &rendered.warnings {
        eprintln!("uyarı ({}): {warning}", path.display());
    }
    std::fs::write(path, &rendered.pdf)?;
    println!(
        "{} ({} sayfa, {} bayt)",
        path.display(),
        rendered.pages,
        rendered.pdf.len()
    );
    Ok(())
}
