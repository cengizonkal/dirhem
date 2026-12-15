//! Baskı çıktıları. Belgeler [Typst](https://typst.app) şablonlarından PDF olarak üretilir;
//! şablonlar ve yazı tipleri ikilinin içine gömülüdür, çalışırken dışarıdan dosya okunmaz.

mod compile;
pub mod e_invoice;
pub mod invoice_copy;
pub mod invoice_form;
mod logo;
pub mod open_statement;
pub mod quote;
pub mod samples;
pub mod statement;

pub use e_invoice::EInvoiceDoc;
pub use invoice_copy::InvoiceCopy;
pub use invoice_form::{Customer, FormLayout, FormLine, InvoiceForm, PrintError, Rendered};
pub use open_statement::{OpenStatementDoc, OpenStatementPrintSection, OpenStatementRow};
pub use statement::{Header, StatementDoc, StatementRow, StatementSection};
