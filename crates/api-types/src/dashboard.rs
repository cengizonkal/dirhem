//! Ana ekran panosu ve müşavir paketi (Faz 4 3.7, 3.8).

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;

use crate::{BackupStatus, RateForDate};

/// Ana ekran panosu: `GET /api/v1/dashboard`. Vadesi geçen alacaklar, SKT ve kritik stok
/// kartları kendi uçlarından gelir; burada yalnızca özet sayılar, kur ve yedek durumu var.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dashboard {
    /// Firmanın saat dilimine göre bugün.
    pub today: Date,
    /// Bu ayın ilk günü; ciro ve kâr bu günden bugüne.
    pub month_start: Date,
    /// Bu ayın cirosu: kesinleşmiş satışlar, KDV hariç, iptaller düşülmüş; EUR (her işlemin
    /// kendi günündeki kurla). Ciro raporuyla aynı tanım.
    pub turnover_eur: Decimal,
    /// Bu ay kesilen (iptal edilmemiş) fatura sayısı.
    pub invoice_count: u32,
    /// Bu ayın brüt kârı (ciro − satılan malın maliyeti), EUR. Yalnızca `cost.view` izni olana.
    #[serde(default)]
    pub gross_profit_eur: Option<Decimal>,
    /// Son 12 ay, eskiden yeniye; sonuncusu bu aydır (ayın başından bugüne). Satışı olmayan ay
    /// sıfırla listededir.
    #[serde(default)]
    pub months: Vec<DashboardMonth>,
    /// Bugünkü kurlar (EUR, USD); kuru olmayan para birimi listede yok.
    #[serde(default)]
    pub rates: Vec<RateForDate>,
    /// Son gece yedeğinin durumu.
    #[serde(default)]
    pub backup: BackupStatus,
}

/// Panodaki "Son 12 ay" grafiğinin bir ayı: ciro ve brüt kâr, panonun kutularıyla aynı tanım.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DashboardMonth {
    /// Ayın ilk günü.
    pub month: Date,
    pub turnover_eur: Decimal,
    /// Yalnızca `cost.view` izni olana.
    #[serde(default)]
    pub gross_profit_eur: Option<Decimal>,
}

/// Müşavir paketinin sayfaları, sırasıyla: rapor kataloğundaki anahtarlar. Paket
/// (`GET /api/v1/accountant-package?month=2026-11`) her birini ayın ilk ve son günüyle, TL
/// olarak çalıştırır; ilk sayfa içindekiler.
pub const ACCOUNTANT_PACKAGE_REPORTS: [&str; 7] = [
    "party-payments",
    "party-balances",
    "invoice-list",
    "vat-list",
    "purchase-list",
    "expense-list",
    "trial-balance",
];
