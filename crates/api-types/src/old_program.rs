//! Eski programdan aktarım ("Ayarlar → Eski programdan aktarım"): eski programın yedeği
//! (`pg_dump --format=custom`) yüklenir. `POST /api/v1/old-program/preview` ne yazılacağını
//! söyler ve hiçbir şey yazmaz; `POST /api/v1/old-program/import` aynı dosyayla yazar. Gövde
//! dosyanın kendisidir (`application/octet-stream`).
//!
//! Tekrar yüklemek güvenlidir: var olan kayıtlar eklenmez, yalnızca boş alanları doldurulur.

use serde::{Deserialize, Serialize};

/// Aktarılan bir kayıt türünün sayıları.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldProgramSection {
    /// "Ürünler", "Müşteriler" …
    pub title: String,
    /// Yeni eklenen.
    pub added: u32,
    /// Var olan; boş alanları dolduruldu ya da kalemleri yenilendi.
    pub updated: u32,
    /// Var olan, değişmeyen.
    pub unchanged: u32,
    /// Aktarılmayan (nedeni notlarda).
    pub skipped: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OldProgramNoteLevel {
    Info,
    /// Kontrol edilmesi gereken.
    Warning,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldProgramNote {
    pub level: OldProgramNoteLevel,
    pub text: String,
    /// Düzeltmenin yapılacağı sayfa ("/acilis", "/personel" …).
    #[serde(default)]
    pub href: Option<String>,
}

/// Önerilen açılışın özeti (ayrıntısı açılış sayfasında).
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldProgramOpening {
    /// Ödenmemiş satış faturaları: sayı ve para birimi bazında toplam ("1.234,56 EUR").
    pub receivables: u32,
    pub receivables_total: String,
    /// Ödenmemiş alışlar.
    pub payables: u32,
    pub payables_total: String,
    /// Stok satırları ve toplam adet.
    pub stock_lines: u32,
    pub stock_pieces: u32,
    /// Maliyeti bilinen satırlar ve toplamı (EUR).
    pub stock_costed_lines: u32,
    pub stock_costed_eur: String,
    /// Bakiyesi girilecek kasa/banka hesapları.
    pub accounts: u32,
}

/// Ön izlemenin ya da aktarımın sonucu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OldProgramReport {
    /// Yazıldı mı (ön izlemede `false`).
    pub applied: bool,
    /// Yedeğin alındığı an ("27.11.2026 09:55") ve veritabanının adı.
    pub taken_at: String,
    pub database: String,
    pub sections: Vec<OldProgramSection>,
    /// Sıradaki program fatura numarası ("KM-2026-00237") ve son matbu numara.
    pub next_invoice_no: Option<String>,
    pub last_form_no: Option<i32>,
    pub opening: OldProgramOpening,
    pub notes: Vec<OldProgramNote>,
}
