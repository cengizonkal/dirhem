//! KKTC e-Fatura (docs/e-fatura-plani.md): Maliye hesabı, deneme faturası ve satış
//! faturasındaki e-Fatura bilgisi.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::{PendingApproval, ProblemAction};

/// Maliye'nin iki ortamı. Satış faturası yalnız gerçek ortama kesilir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EInvoiceEnvironment {
    Production,
    Test,
}

impl EInvoiceEnvironment {
    pub const ALL: [Self; 2] = [Self::Production, Self::Test];

    /// Veritabanındaki ve adreslerdeki adı.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Production => "production",
            Self::Test => "test",
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            Self::Production => "Gerçek ortam",
            Self::Test => "Test ortamı",
        }
    }
}

/// e-Fatura ayarları: `GET /api/v1/e-invoice/settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceSettings {
    pub production: Option<EInvoiceAccount>,
    pub test: Option<EInvoiceAccount>,
    /// Baskıdaki amblem indirildi mi.
    pub has_emblem: bool,
}

/// Bir ortamın hesabı. Parola döndürülmez.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceAccount {
    pub environment: EInvoiceEnvironment,
    pub username: String,
    pub vkn: Option<String>,
    /// Maliye'deki unvan, belge numarası ve belge tipi. Faturaya aynen yazılır.
    pub title: Option<String>,
    pub document_no: Option<String>,
    pub document_type: Option<String>,
    pub branch: Option<EInvoiceBranch>,
    pub tax_code: Option<String>,
    pub unit_code: Option<String>,
    /// Kullanıcının adına fatura kesebildiği mükellefler.
    pub taxpayers: Vec<EInvoiceTaxpayer>,
    pub branches: Vec<EInvoiceBranch>,
    pub tax_codes: Vec<EInvoiceCode>,
    pub unit_codes: Vec<EInvoiceCode>,
    pub currencies: Vec<String>,
    pub stamp: Option<EInvoiceStamp>,
    /// Son başarılı denetim, `15.12.2026 14:05`.
    pub checked_at: Option<String>,
    /// e-Fatura kesme açık mı (yalnız gerçek ortamda).
    pub enabled: bool,
    /// Hesabın kullanıma hazır olması için yapılacaklar, sırayla. Boşsa hazırdır.
    pub missing: Vec<String>,
}

/// Maliye'deki pul durumu.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceStamp {
    pub balance: Decimal,
    /// Bugün tarihli bir faturanın pul ücreti; Maliye bildirmediyse yok.
    pub fee: Option<Decimal>,
    /// Pul ücretinden muaf.
    pub exempt: bool,
    /// Okunduğu an, `15.12.2026 14:05`.
    pub read_at: String,
}

/// Maliye'deki durumu ilgi isteyen fatura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceAlert {
    pub invoice_id: Uuid,
    pub number: String,
    pub customer_name: String,
    /// Ne oldu ve ne yapılacak.
    pub text: String,
    /// Kullanıcının bir şey yapması gerekiyor; değilse program kendisi yeniden dener.
    pub needs_action: bool,
}

/// Ana sayfadaki uyarılar: `GET /api/v1/e-invoice/alerts`.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EInvoiceAlerts {
    pub invoices: Vec<EInvoiceAlert>,
    /// Pul azaldıysa uyarı cümlesi.
    pub stamp: Option<String>,
    /// Gelen faturalar okunuyor mu: gerçek ortamın hesabı yazılmış ve denenmiş.
    #[serde(default)]
    pub incoming: bool,
    /// Kaydedilmeyi bekleyen gelen fatura sayısı.
    #[serde(default)]
    pub incoming_waiting: u32,
    /// Programda kayıtlı, ama tedarikçinin Maliye'de iptal ettiği gelen faturalar.
    #[serde(default)]
    pub incoming_cancelled: Vec<crate::IncomingAlert>,
}

impl EInvoiceStamp {
    /// Bu kadar fatura kalınca pul uyarısı çıkar.
    pub const LOW: u32 = 10;

    /// Kalan pulla kesilebilecek fatura sayısı; ücret bilinmiyorsa ya da muafsa yok.
    pub fn invoices_left(&self) -> Option<u32> {
        if self.exempt {
            return None;
        }
        let fee = self.fee.filter(|fee| *fee > Decimal::ZERO)?;
        let left = self.balance.checked_div(fee)?.floor();
        u32::try_from(left.max(Decimal::ZERO)).ok()
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceTaxpayer {
    pub vkn: String,
    pub title: String,
}

/// Maliye'deki şube: fatura serisini ayırır, faturadaki satıcı adresini verir.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EInvoiceBranch {
    pub code: String,
    pub city: String,
    pub address: String,
    #[serde(default)]
    pub address2: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub email: Option<String>,
}

/// Kod listesinin öğesi (vergi, birim).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceCode {
    pub code: String,
    pub name: String,
}

/// Hesabın kaydı: `PUT /api/v1/e-invoice/accounts/{ortam}` gövdesi.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceAccountInput {
    pub username: String,
    /// Boşsa kayıtlı parola kalır.
    #[serde(default)]
    pub password: Option<String>,
}

/// Parola günlüğe yazılmasın.
impl std::fmt::Debug for EInvoiceAccountInput {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("EInvoiceAccountInput")
            .field("username", &self.username)
            .field("password", &self.password.as_ref().map(|_| "…"))
            .finish()
    }
}

/// Satıcı seçimi: `PUT /api/v1/e-invoice/accounts/{ortam}/seller` gövdesi. Verilmeyen alan
/// değişmez.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct EInvoiceSellerInput {
    #[serde(default)]
    pub vkn: Option<String>,
    #[serde(default)]
    pub branch: Option<String>,
    #[serde(default)]
    pub tax_code: Option<String>,
    #[serde(default)]
    pub unit_code: Option<String>,
}

/// `PUT /api/v1/e-invoice/enabled` gövdesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceEnabled {
    pub enabled: bool,
}

/// Deneme faturası: `POST /api/v1/e-invoice/trials` gövdesi. Seçilen satış faturasının kopyası
/// test ortamına gider; stok ve muhasebe değişmez.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceTrialInput {
    pub invoice_id: Uuid,
}

/// Gönderilmiş deneme: `GET /api/v1/e-invoice/trials`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceTrial {
    pub code: Uuid,
    pub number: String,
    pub invoice_id: Uuid,
    pub customer_name: String,
    pub currency: Currency,
    pub gross_amount: Decimal,
    /// `15.12.2026 14:05`
    pub sent_at: String,
    pub accepted: bool,
    /// Reddedildiyse nedeni.
    pub error: Option<String>,
    pub verify_url: String,
}

/// Satış faturasının e-Fatura durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum EInvoiceStatus {
    /// Gönderim yarım kaldı; sonucu öğrenilecek. Fatura hâlâ taslaktır.
    Sending,
    /// Gönderildi, cevap gelmedi. Program yeniden dener.
    Waiting,
    Accepted,
    /// Cevap beklenirken Maliye reddetti: fatura programda kesili, Maliye'de yok.
    Refused,
    Cancelled,
}

impl EInvoiceStatus {
    /// Ekrandaki ad.
    pub const fn label(self) -> &'static str {
        match self {
            Self::Sending => "Gönderim yarım kaldı",
            Self::Waiting => "Onay bekliyor",
            Self::Accepted => "Maliye'de kayıtlı",
            Self::Refused => "Maliye reddetti",
            Self::Cancelled => "Maliye'de iptal edildi",
        }
    }
}

/// Satış faturasının e-Fatura bilgisi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceInfo {
    /// Doğrulama kodu.
    pub code: Uuid,
    /// `123456789-2026-DIRHEM-00000000001`
    pub number: String,
    pub status: EInvoiceStatus,
    /// Faturanın iptal edilebileceği son gün.
    pub cancel_until: Date,
    /// Müşterinin faturayı denetleyebileceği adres.
    pub verify_url: String,
    pub stamp_fee: Option<Decimal>,
    /// Son hata: ret nedeni ya da cevap alınamamasının nedeni.
    pub error: Option<String>,
    /// Maliye'nin resmî XML dosyası alındı mı.
    pub has_ubl: bool,
}

/// Kesme bölümündeki e-Fatura seçeneği (`PostPreview::e_invoice`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EInvoiceOffer {
    /// Müşteri e-Fatura kullanıyor: seçenek hazır gelir.
    pub suggested: bool,
    /// Verilecek e-Fatura numarasının tahmini.
    pub next_number: String,
    pub stamp: Option<EInvoiceStamp>,
    /// e-Fatura kesilemiyorsa nedeni.
    pub problem: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ProblemAction>,
    /// Kesmeye engel olmayan uyarılar (müşteride VKN yok).
    pub notes: Vec<String>,
}

/// e-Fatura kesme: `POST /api/v1/sales-invoices/{id}/post-e-invoice` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PostEInvoice {
    /// Stoğu yetmeyen satırlar için onay (`stock.pending_sale` izni).
    #[serde(default)]
    pub pending: Vec<PendingApproval>,
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn stamp_balance_in_invoices() {
        let stamp = |balance, fee, exempt| EInvoiceStamp {
            balance,
            fee,
            exempt,
            read_at: String::new(),
        };
        assert_eq!(
            stamp(dec!(100), Some(dec!(7.50)), false).invoices_left(),
            Some(13)
        );
        assert_eq!(
            stamp(dec!(5), Some(dec!(7.50)), false).invoices_left(),
            Some(0)
        );
        assert_eq!(stamp(dec!(5), None, false).invoices_left(), None);
        assert_eq!(stamp(dec!(5), Some(dec!(7.50)), true).invoices_left(), None);
    }

    #[test]
    fn the_password_is_not_in_the_debug_text() {
        let input = EInvoiceAccountInput {
            username: "123456789".to_owned(),
            password: Some("çok gizli".to_owned()),
        };
        assert!(!format!("{input:?}").contains("gizli"));
    }
}
