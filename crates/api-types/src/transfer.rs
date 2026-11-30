//! Aktarım dosyası ("Ayarlar → Aktarım", `settings.edit`; docs/aktarim-dosyasi.md).
//!
//! Firma eski programından tek bir Excel dosyasıyla geçer. `GET /api/v1/transfer/template` boş
//! şablonu, `GET /api/v1/transfer/sample` sahte verili örneği indirir.
//! `POST /api/v1/transfer/check` yüklenen dosyayı denetler ve hiçbir şey yazmaz; gövde dosyanın
//! kendisidir (`application/octet-stream`).

use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum TransferProblemLevel {
    /// Aktarımı durdurur.
    Error,
    /// Kontrol edilmesi gereken; aktarımı durdurmaz.
    Warning,
}

/// Dosyadaki bir sorun. Sayfa, satır ve sütun biliniyorsa yazılır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferProblem {
    pub level: TransferProblemLevel,
    /// Sayfanın adı ("Stok").
    #[serde(default)]
    pub sheet: Option<String>,
    /// Excel'deki satır numarası (başlık 1, ilk veri 2).
    #[serde(default)]
    pub row: Option<u32>,
    /// Sütunun başlığı ("SKT").
    #[serde(default)]
    pub column: Option<String>,
    /// Hücredeki değer, metin olarak.
    #[serde(default)]
    pub value: Option<String>,
    pub message: String,
}

/// Bir sayfanın okunan satır sayısı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferSheetCount {
    pub sheet: String,
    pub rows: u32,
}

/// Dosyanın denetimi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferCheck {
    /// Bilgi sayfasındaki geçiş günü, okunduysa ("01.12.2026").
    #[serde(default)]
    pub transition_day: Option<String>,
    /// Bilgi sayfasındaki kaynak program.
    #[serde(default)]
    pub source: Option<String>,
    /// Veri olan sayfalar, dosyadaki sırayla.
    pub sheets: Vec<TransferSheetCount>,
    /// Önce hatalar, sonra uyarılar; her grupta sayfa ve satır sırasıyla.
    pub problems: Vec<TransferProblem>,
}

impl TransferCheck {
    pub fn errors(&self) -> usize {
        self.problems
            .iter()
            .filter(|problem| problem.level == TransferProblemLevel::Error)
            .count()
    }

    pub fn warnings(&self) -> usize {
        self.problems.len() - self.errors()
    }
}
