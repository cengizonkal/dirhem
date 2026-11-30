//! Aktarım dosyası ("Ayarlar → Aktarım", `settings.edit`; docs/aktarim-dosyasi.md).
//!
//! Firma eski programından tek bir Excel dosyasıyla geçer. `GET /api/v1/transfer/template` boş
//! şablonu, `GET /api/v1/transfer/sample` sahte verili örneği indirir.
//! `POST /api/v1/transfer/check` yüklenen dosyayı denetler; hata yoksa aktarımı dener ve geri
//! alır (ön izleme). `POST /api/v1/transfer/import` aynı dosyayı yazar. Gövde dosyanın
//! kendisidir (`application/octet-stream`).
//!
//! Yeniden yüklemek güvenlidir: aynı dosya ikinci kez hiçbir şeyi değiştirmez.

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

/// Bir kayıt türünün sayıları.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferSection {
    /// "Ürünler", "Cariler" …
    pub title: String,
    /// Yeni eklenen.
    pub added: u32,
    /// Var olan; dosyadaki değerle değişen.
    pub updated: u32,
    /// Var olan, değişmeyen.
    pub unchanged: u32,
    /// Yazılmayan (nedeni uyarılarda).
    pub skipped: u32,
}

/// Kontrol sayfasındaki bir toplamın karşılaştırması.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferControl {
    /// "Alacak toplamı" …
    pub item: String,
    pub currency: String,
    /// Eski programın raporundaki toplam ("1.672,00").
    pub expected: String,
    /// Dirhem'in yazdığı toplam.
    pub found: String,
    pub ok: bool,
}

/// Dosyanın denetimi ve aktarımın (ön izlemede: yazılacakların) sonucu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TransferReport {
    /// Yazıldı mı (ön izlemede `false`).
    #[serde(default)]
    pub applied: bool,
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
    /// Kayıt türü başına sayılar. Dosyada hata varsa boş (aktarım denenmez).
    #[serde(default)]
    pub sections: Vec<TransferSection>,
    /// Var olan kayıtlarda değişecek alanlar: "Ürün KH-100: liste fiyatı 2,50 → 2,30".
    #[serde(default)]
    pub changes: Vec<String>,
    /// Sıradaki program fatura numarası ("KM-2026-00121"), devralındıysa.
    #[serde(default)]
    pub next_invoice_no: Option<String>,
    /// Faturada önerilecek ilk matbu no, devralındıysa.
    #[serde(default)]
    pub next_form_no: Option<i32>,
    /// Kontrol sayfasındaki toplamların karşılaştırması.
    #[serde(default)]
    pub controls: Vec<TransferControl>,
}

impl TransferReport {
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
