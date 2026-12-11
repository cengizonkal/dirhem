//! Sistem: güncelleme durumu ("Güncelleme" sayfası), hata kayıtları, veri silme.

use serde::{Deserialize, Serialize};

/// `GET /api/v1/system/update` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateStatus {
    /// Bu kurulumda güncelleme düzeneği var mı. Pi'de vardır; geliştirme makinesinde yoktur.
    pub available: bool,
    /// Çalışan sürüm, ör. `20261125-121500` (yayımlandığı an). Bilinmiyorsa yok.
    pub version: Option<String>,
    /// Güncelleyicinin son çalışması; hiç çalışmadıysa yok.
    pub last_run: Option<UpdateRun>,
    /// Güncelleme deposuna en son ulaşılan an ("25.11.2026 03:15"); hiç ulaşılmadıysa yok.
    pub last_check_at: Option<String>,
    /// İstek sırada ya da güncelleme sürüyor: yeni istek kabul edilmez.
    pub busy: bool,
    /// Kullanıcıya gösterilecek uyarı: sürüm kurulamadı ya da günlerdir denetlenemiyor.
    pub warning: Option<String>,
    /// Son çalışmanın günlüğü (sonu); sorun olduğunda destek için.
    pub log: Option<String>,
}

/// Güncelleyicinin bir çalışması.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UpdateRun {
    pub state: UpdateState,
    /// Çalışmanın bittiği (sürüyorsa başladığı) an: "25.11.2026 03:15".
    pub at: String,
    pub source: UpdateSource,
    /// İlgili sürüm: kurulan, kurulamayan ya da güncel bulunan.
    pub version: Option<String>,
    /// Sonucu anlatan cümle.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateState {
    /// Güncelleme sürüyor.
    Running,
    /// Kurulu sürüm güncel; bir şey değişmedi.
    UpToDate,
    /// Yeni sürüm kuruldu.
    Installed,
    /// Yeni sürüm kurulamadı; eski sürüm çalışıyor.
    InstallFailed,
    /// Yeni sürüm var mı bakılamadı (internet yok, erişim anahtarı geçersiz…).
    CheckFailed,
}

/// Güncellemenin geldiği yol.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UpdateSource {
    /// Güncelleme deposundan (gece denetimi ya da "Şimdi denetle").
    Github,
    /// Arayüzden yüklenen paket dosyası.
    File,
    /// Pi'de komutla ya da geliştirme makinesinden.
    Manual,
}

/// `GET /api/v1/system/erase`: "Verileri sil" sayfasında silinecek kayıtların sayıları.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraseSummary {
    /// Kayıt türü ve sayısı ("Cariler", 25); yalnızca kaydı olan türler.
    pub counts: Vec<EraseCount>,
    /// Bu kurulumda silmeden önce yedek alınabiliyor mu. Alınamıyorsa silme reddedilir.
    pub can_back_up: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraseCount {
    pub label: String,
    pub count: i64,
}

/// `POST /api/v1/system/erase` isteği. `confirm` onay sözcüğüdür (`sil`, bkz.
/// [`is_erase_confirmation`]); `password` isteği gönderen kullanıcının parolası.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraseInput {
    pub confirm: String,
    pub password: String,
}

/// `POST /api/v1/system/erase` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EraseResult {
    /// Silmeden hemen önce alınan yedeğin dosya adı (`dirhem-silmeden-once-….dump`).
    pub backup_file: String,
}

/// Silme onayı: "sil", büyük/küçük harf ve Türkçe i/ı/İ/I farkı gözetilmeden.
pub fn is_erase_confirmation(text: &str) -> bool {
    let folded: String = text
        .trim()
        .chars()
        .flat_map(char::to_lowercase)
        // "İ" küçülünce "i" ve üstteki nokta olur.
        .filter(|c| *c != '\u{307}')
        .map(|c| if c == 'ı' { 'i' } else { c })
        .collect();
    folded == "sil"
}

#[cfg(test)]
mod tests {
    use super::is_erase_confirmation;

    #[test]
    fn the_erase_confirmation_is_sil_in_any_case() {
        for text in ["sil", "SİL", "SIL", "Sil", "sıl", " sil "] {
            assert!(is_erase_confirmation(text), "{text}");
        }
        for text in ["", "si", "sill", "evet", "s i l"] {
            assert!(!is_erase_confirmation(text), "{text}");
        }
    }
}

/// Beklenmeyen bir sunucu hatasının kaydı: `GET /api/v1/system/errors` satırı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ServerErrorRow {
    /// Kullanıcının hata kutusunda gördüğü kod, ör. `K7Q2M9`.
    pub reference: String,
    /// Hatanın anı: "11.12.2026 14:05".
    pub at: String,
    /// İstek: "PUT /api/v1/sales-invoices/…".
    pub request: String,
    /// Hatanın ayrıntısı (veritabanı ya da program mesajı).
    pub detail: String,
    /// Hatanın çıktığı program sürümü.
    pub version: Option<String>,
}
