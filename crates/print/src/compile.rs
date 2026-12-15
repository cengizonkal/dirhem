//! Şablonu derleyip PDF'e çeviren ortak adım.

use serde::Serialize;
use typst::foundations::{Dict, IntoValue};
use typst_as_lib::{TypstEngine, TypstTemplateMainFile};
use typst_layout::PagedDocument;

use crate::invoice_form::{PrintError, Rendered};

const FONT_REGULAR: &[u8] = include_bytes!("../fonts/LiberationSans-Regular.ttf");
const FONT_BOLD: &[u8] = include_bytes!("../fonts/LiberationSans-Bold.ttf");

pub(crate) fn engine(template: &'static str) -> TypstEngine<TypstTemplateMainFile> {
    TypstEngine::builder()
        .main_file(template)
        .fonts([FONT_REGULAR, FONT_BOLD])
        .build()
}

/// `view` şablona `data` girdisi olarak JSON metniyle gider.
pub(crate) fn pdf(
    engine: &TypstEngine<TypstTemplateMainFile>,
    view: &impl Serialize,
    mut inputs: Dict,
) -> Result<Rendered, PrintError> {
    let json = serde_json::to_string(view).map_err(|e| PrintError::Typst(e.to_string()))?;
    inputs.insert("data".into(), json.into_value());
    let compiled = engine.compile_with_input::<_, PagedDocument>(inputs);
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
