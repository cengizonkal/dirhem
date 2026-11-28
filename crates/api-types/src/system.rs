//! Sistem: güncelleme durumu ("Güncelleme" sayfası).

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
