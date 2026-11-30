//! Dosyadaki sorunların listesi: sayfa, satır, sütun ve ne yapılacağı.

use dirhem_api_types::{TransferProblem, TransferProblemLevel};

#[derive(Debug, Default)]
pub struct Problems(Vec<TransferProblem>);

/// Sorunun yeri.
#[derive(Debug, Clone, Copy, Default)]
pub struct At<'a> {
    pub sheet: Option<&'a str>,
    pub row: Option<u32>,
    pub column: Option<&'a str>,
    pub value: Option<&'a str>,
}

impl<'a> At<'a> {
    pub fn file() -> Self {
        Self::default()
    }

    pub fn sheet(sheet: &'a str) -> Self {
        Self {
            sheet: Some(sheet),
            ..Self::default()
        }
    }

    pub fn row(sheet: &'a str, row: u32) -> Self {
        Self {
            sheet: Some(sheet),
            row: Some(row),
            ..Self::default()
        }
    }

    pub fn cell(sheet: &'a str, row: u32, column: &'a str) -> Self {
        Self {
            sheet: Some(sheet),
            row: Some(row),
            column: Some(column),
            value: None,
        }
    }

    pub fn with_value(self, value: &'a str) -> Self {
        Self {
            value: (!value.is_empty()).then_some(value),
            ..self
        }
    }
}

impl Problems {
    pub fn error(&mut self, at: At<'_>, message: impl Into<String>) {
        self.push(TransferProblemLevel::Error, at, message.into());
    }

    pub fn warning(&mut self, at: At<'_>, message: impl Into<String>) {
        self.push(TransferProblemLevel::Warning, at, message.into());
    }

    fn push(&mut self, level: TransferProblemLevel, at: At<'_>, message: String) {
        self.0.push(TransferProblem {
            level,
            sheet: at.sheet.map(str::to_owned),
            row: at.row,
            column: at.column.map(str::to_owned),
            value: at.value.map(str::to_owned),
            message,
        });
    }

    pub fn has_errors(&self) -> bool {
        self.0
            .iter()
            .any(|problem| problem.level == TransferProblemLevel::Error)
    }

    /// Önce hatalar, sonra uyarılar. Her grup sayfa sırasıyla (`order`), sayfanın içinde satır
    /// sırasıyla; dosyanın genel sorunları başta.
    pub fn sorted(self, order: &[&str]) -> Vec<TransferProblem> {
        let mut list = self.0;
        let rank = |sheet: &Option<String>| match sheet {
            None => 0,
            Some(name) => order
                .iter()
                .position(|title| title == name)
                .map_or(usize::MAX, |index| index + 1),
        };
        list.sort_by_key(|problem| {
            (
                problem.level != TransferProblemLevel::Error,
                rank(&problem.sheet),
                problem.row.unwrap_or(0),
            )
        });
        list
    }

    #[cfg(test)]
    pub fn list(&self) -> &[TransferProblem] {
        &self.0
    }

    pub fn list_is_empty(&self) -> bool {
        self.0.is_empty()
    }
}
