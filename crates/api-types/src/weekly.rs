//! Haftalık otomatik özet (PLAN.md 6.10; Faz 3 3.4).
//!
//! Özet her pazartesi sabahı hazırlanır ve `weekly_reports` tablosunda JSON olarak saklanır;
//! aynı hafta yeniden üretilirse kayıt yenilenir. Alanlar `#[serde(default)]` taşır: içerik
//! sonradan genişlerse eski haftalar da okunur.

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Bir para birimindeki toplam.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyTotal {
    pub currency: Currency,
    /// Kendi para birimindeki tutar.
    pub amount: Decimal,
    /// EUR karşılığı (belgelerde saklanan değer).
    pub amount_eur: Decimal,
    /// Belge sayısı.
    pub count: u32,
}

/// Para birimi bazında toplamlar ve EUR karşılıklarının toplamı.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Totals {
    #[serde(default)]
    pub by_currency: Vec<CurrencyTotal>,
    #[serde(default)]
    pub total_eur: Decimal,
    #[serde(default)]
    pub count: u32,
}

/// Geçen haftanın brüt kârı (EUR). Yalnızca `cost.view` izni olana gösterilir.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct WeeklyProfit {
    /// Ciro: KDV hariç, EUR karşılığı.
    pub revenue_eur: Decimal,
    /// Satılan malın maliyeti: faturaların düştüğü partilerin maliyeti.
    pub cost_eur: Decimal,
    pub profit_eur: Decimal,
    /// Henüz partiye eşlenmemiş (stoğu bekleyen) satır sayısı: maliyetleri eşlenince yazılır,
    /// bu kâra girmemiştir.
    #[serde(default)]
    pub unmatched_lines: u32,
}

/// Açık alacak kalemi: vadesi geçen ya da bu hafta dolacak fatura (ya da açılış kalemi).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyReceivable {
    pub document_id: Uuid,
    /// Satış faturasıysa `true` (bağlantı verilir); açılış kalemiyse `false`.
    #[serde(default)]
    pub is_invoice: bool,
    pub document_no: String,
    pub party_id: Uuid,
    pub party_name: String,
    pub due_date: Date,
    /// Özetin tarihine göre: artı gecikme, eksi kalan gün.
    pub overdue_days: i32,
    pub currency: Currency,
    pub open_amount: Decimal,
    pub open_eur: Decimal,
}

/// Portföydeki, vadesi bu hafta (ya da daha önce) dolan çek.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyCheque {
    pub cheque_id: Uuid,
    pub cheque_no: String,
    pub bank_name: String,
    pub party_name: String,
    pub due_date: Date,
    pub currency: Currency,
    pub amount: Decimal,
}

/// SKT'si eşiğe giren ya da geçmiş parti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyLot {
    pub lot_id: Uuid,
    pub product_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub expiry_date: Date,
    /// Özetin tarihine göre; eksiyse SKT geçmiş.
    pub days_left: i32,
    pub quantity: u32,
}

/// Kritik seviyenin altındaki ürün.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyLowStock {
    pub product_id: Uuid,
    pub product: String,
    /// Eldeki satılabilir miktar (SKT'si geçmiş partiler hariç).
    pub on_hand: u32,
    pub reorder_level: u32,
}

/// Geçen hafta iptal edilen fatura.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyCancellation {
    pub document_id: Uuid,
    /// `true` satış, `false` alış faturası.
    pub is_sale: bool,
    pub document_no: String,
    pub party_name: String,
    pub document_date: Date,
    pub cancelled_on: Date,
    pub cancelled_by: String,
    pub reason: String,
    pub currency: Currency,
    pub gross_amount: Decimal,
}

/// Stoğu bekleyen satış satırı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyPendingSale {
    pub invoice_id: Uuid,
    pub invoice_no: String,
    pub invoice_date: Date,
    pub customer_name: String,
    pub product: String,
    pub open_quantity: u32,
}

/// Son yedeğin durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum BackupState {
    /// Son yedek 36 saatten yeni.
    Ok,
    /// Son yedek 36 saatten eski.
    Stale,
    /// Yedek dizininde yedek dosyası yok.
    Missing,
    /// Yedek dizini tanımlı değil ya da okunamadı.
    #[default]
    Unknown,
}

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct BackupStatus {
    pub state: BackupState,
    /// En yeni yedeğin zamanı, firmanın saat diliminde: "30.11.2026 02:30".
    #[serde(default)]
    pub last_backup_at: Option<String>,
    #[serde(default)]
    pub file_name: Option<String>,
    /// Özet hazırlanırken yedek kaç saatlikti.
    #[serde(default)]
    pub age_hours: Option<i64>,
    /// Yedeklerin durduğu diskin doluluğu (Pi'de veritabanı ve ekler de aynı kartta).
    /// Okunamazsa ya da yedek dizini tanımlı değilse `None`.
    #[serde(default)]
    pub disk: Option<DiskSpace>,
}

/// Boş yer bu yüzdenin altına inince ana sayfa ve haftalık özet uyarır.
pub const DISK_LOW_PERCENT: u64 = 20;

/// Diskin boş ve toplam yeri (bayt).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskSpace {
    pub free_bytes: u64,
    pub total_bytes: u64,
}

impl DiskSpace {
    /// Boş yerin yüzdesi, aşağı yuvarlanmış.
    pub fn free_percent(&self) -> u64 {
        if self.total_bytes == 0 {
            return 0;
        }
        u64::try_from(u128::from(self.free_bytes) * 100 / u128::from(self.total_bytes))
            .unwrap_or(100)
    }

    pub fn is_low(&self) -> bool {
        self.free_percent() < DISK_LOW_PERCENT
    }

    /// "51 GB boş / 58 GB (%88)". GB 10⁹ bayt değil 2³⁰ bayttır (`df -h` gibi); bir
    /// GB'tan az kalınca MB yazılır.
    pub fn describe(&self) -> String {
        format!(
            "{} boş / {} (%{})",
            size(self.free_bytes),
            size(self.total_bytes),
            self.free_percent()
        )
    }
}

fn size(bytes: u64) -> String {
    const MB: u64 = 1024 * 1024;
    const GB: u64 = 1024 * MB;
    if bytes >= GB {
        format!("{} GB", bytes / GB)
    } else {
        format!("{} MB", bytes / MB)
    }
}

#[cfg(test)]
mod disk_tests {
    use super::*;

    #[test]
    fn low_disk_is_below_twenty_percent_free() {
        const GB: u64 = 1024 * 1024 * 1024;
        let pi = DiskSpace {
            free_bytes: 51 * GB,
            total_bytes: 58 * GB,
        };
        assert_eq!(pi.free_percent(), 87);
        assert!(!pi.is_low());
        assert_eq!(pi.describe(), "51 GB boş / 58 GB (%87)");
        let low = DiskSpace {
            free_bytes: 11 * GB,
            total_bytes: 58 * GB,
        };
        assert_eq!(low.free_percent(), 18);
        assert!(low.is_low());
        let edge = DiskSpace {
            free_bytes: 20,
            total_bytes: 100,
        };
        assert!(!edge.is_low());
        let tiny = DiskSpace {
            free_bytes: 300 * 1024 * 1024,
            total_bytes: 0,
        };
        assert_eq!(tiny.free_percent(), 0);
        assert!(tiny.describe().starts_with("300 MB boş"));
    }
}

/// Haftalık özet: `GET /api/v1/weekly-reports/{week_start}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyReport {
    /// Özetin haftası (pazartesi). Özet bu haftanın başında hazırlanır.
    pub week_start: Date,
    /// Ciro ve tahsilatların dönemi: geçen hafta, pazartesi–pazar.
    pub period_start: Date,
    pub period_end: Date,
    /// Vade ve SKT hesaplarının günü: hazırlandığı gün (hafta içindeyse), yoksa pazartesi.
    pub as_of: Date,
    /// Hazırlandığı an, firmanın saat diliminde: "30.11.2026 07:00".
    pub generated_at: String,
    /// Geçen haftanın cirosu: kesinleşmiş (iptal edilmemiş) faturalar, KDV hariç.
    #[serde(default)]
    pub sales: Totals,
    /// Geçen haftanın tahsilatları.
    #[serde(default)]
    pub collections: Totals,
    /// Brüt kâr; yalnızca `cost.view` iznine gösterilir.
    #[serde(default)]
    pub profit: Option<WeeklyProfit>,
    #[serde(default)]
    pub overdue: Vec<WeeklyReceivable>,
    #[serde(default)]
    pub overdue_totals: Totals,
    /// Bu hafta (özet günü – pazar) vadesi dolacak alacaklar.
    #[serde(default)]
    pub due_this_week: Vec<WeeklyReceivable>,
    #[serde(default)]
    pub due_this_week_totals: Totals,
    /// Portföydeki, vadesi pazara kadar dolan çekler.
    #[serde(default)]
    pub cheques_due: Vec<WeeklyCheque>,
    /// SKT uyarı eşikleri (gün, büyükten küçüğe; ör. 180, 90).
    #[serde(default)]
    pub expiry_warn_days: Vec<u32>,
    /// SKT'si en büyük eşiğe giren ya da geçmiş partiler, SKT sırasıyla.
    #[serde(default)]
    pub expiring_lots: Vec<WeeklyLot>,
    #[serde(default)]
    pub low_stock: Vec<WeeklyLowStock>,
    /// Geçen hafta iptal edilen faturalar ve nedenleri.
    #[serde(default)]
    pub cancellations: Vec<WeeklyCancellation>,
    #[serde(default)]
    pub pending_sales: Vec<WeeklyPendingSale>,
    #[serde(default)]
    pub backup: BackupStatus,
}

/// Geçmiş haftaların listesi: `GET /api/v1/weekly-reports`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct WeeklyReportSummary {
    pub week_start: Date,
    pub period_start: Date,
    pub period_end: Date,
    pub generated_at: String,
    /// Bu haftanın özeti mi (ana sayfadaki "yeni özet" bandı için).
    pub is_current: bool,
    pub sales_eur: Decimal,
    pub collections_eur: Decimal,
    pub overdue_count: u32,
}

/// "Şimdi üret": `POST /api/v1/weekly-reports/generate`. Tarih yoksa bugünün haftası.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct GenerateWeeklyReport {
    #[serde(default)]
    pub date: Option<Date>,
}
