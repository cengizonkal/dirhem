//! Hesap bildirisi: açık faturanın bekleme günü, gecikmesi ve durumu.
//!
//! Bekleme, faturanın tarihinden bugüne geçen gündür. Eşikler eski programdakiyle aynıdır:
//! 0–30 gün BEKLİYOR, 31–60 DİKKAT, 61–90 GECİKMİŞ, 91 ve üstü KRİTİK. Gecikme ayrı bir
//! bilgidir: vadeden bu yana geçen gün; vadesi gelmemiş faturada yoktur.

use serde::{Deserialize, Serialize};
use time::Date;

/// Açık faturanın bekleme günüyle seçilen durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AgingStatus {
    /// 0–30 gün.
    Waiting,
    /// 31–60 gün.
    Attention,
    /// 61–90 gün.
    Late,
    /// 91 gün ve üstü.
    Critical,
}

impl AgingStatus {
    /// Bu günden başlayarak DİKKAT.
    pub const ATTENTION_FROM: i32 = 31;
    /// Bu günden başlayarak GECİKMİŞ.
    pub const LATE_FROM: i32 = 61;
    /// Bu günden başlayarak KRİTİK.
    pub const CRITICAL_FROM: i32 = 91;

    pub fn from_waiting_days(days: i32) -> Self {
        if days >= Self::CRITICAL_FROM {
            Self::Critical
        } else if days >= Self::LATE_FROM {
            Self::Late
        } else if days >= Self::ATTENTION_FROM {
            Self::Attention
        } else {
            Self::Waiting
        }
    }

    /// Ekranda ve baskıda yazılan ad (eski programdaki gibi büyük harfle).
    pub fn label(self) -> &'static str {
        match self {
            Self::Waiting => "BEKLİYOR",
            Self::Attention => "DİKKAT",
            Self::Late => "GECİKMİŞ",
            Self::Critical => "KRİTİK",
        }
    }
}

/// Faturanın tarihinden `today`'e geçen gün. Bugün kesilen fatura 0 gündür.
pub fn waiting_days(document_date: Date, today: Date) -> i32 {
    days_between(document_date, today).max(0)
}

/// Vadeden bu yana geçen gün; vade bugün ya da ilerideyse `None`.
pub fn overdue_days(due_date: Date, today: Date) -> Option<i32> {
    let days = days_between(due_date, today);
    (days > 0).then_some(days)
}

fn days_between(from: Date, to: Date) -> i32 {
    i32::try_from((to - from).whole_days()).unwrap_or(i32::MAX)
}

/// Yaşlandırma dilimleri, sırasıyla: vadeden bu yana geçen güne göre. Yaşlandırma raporu ve ana
/// sayfadaki "Açık alacaklar" kartı aynı dilimleri kullanır.
pub const DUE_BUCKETS: [&str; 5] = [
    "Vadesi gelmemiş",
    "0–30 gün",
    "31–60 gün",
    "61–90 gün",
    "90+ gün",
];

/// Vadeden bu yana geçen güne göre dilim (`DUE_BUCKETS` sırası): eksi gün vadesi gelmemiştir;
/// vade günü 0'dır.
pub fn due_bucket(days: i64) -> usize {
    match days {
        ..0 => 0,
        0..=30 => 1,
        31..=60 => 2,
        61..=90 => 3,
        _ => 4,
    }
}

/// Hesap bildirisinin altındaki açıklama; ekranda ve PDF'te aynı metin.
pub const NOTE: &str = "Bekleme, faturanın tarihinden bugüne geçen gündür. Bekleme 31–60 gün \
                        ise DİKKAT, 61–90 gün ise GECİKMİŞ, 91 gün ve üstü ise KRİTİK yazar. \
                        Gecikme, vadeden bu yana geçen gündür.";

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    fn the_status_changes_on_the_first_day_past_each_limit() {
        let status = AgingStatus::from_waiting_days;
        assert_eq!(status(0), AgingStatus::Waiting);
        assert_eq!(status(30), AgingStatus::Waiting);
        assert_eq!(status(31), AgingStatus::Attention);
        assert_eq!(status(60), AgingStatus::Attention);
        assert_eq!(status(61), AgingStatus::Late);
        assert_eq!(status(90), AgingStatus::Late);
        assert_eq!(status(91), AgingStatus::Critical);
        assert_eq!(status(400), AgingStatus::Critical);
    }

    #[test]
    fn waiting_counts_from_the_invoice_date_as_in_the_old_program() {
        // Eski programın hesap bildirisi: 19.11.2026 raporunda 09.09.2026 faturası 71 gün.
        let today = date!(2026 - 11 - 19);
        assert_eq!(waiting_days(date!(2026 - 09 - 09), today), 71);
        assert_eq!(waiting_days(date!(2026 - 09 - 19), today), 61);
        assert_eq!(waiting_days(date!(2026 - 10 - 05), today), 45);
        assert_eq!(waiting_days(date!(2026 - 11 - 18), today), 1);
        assert_eq!(waiting_days(today, today), 0);
        // İleri tarihli fatura eksi gün beklemez.
        assert_eq!(waiting_days(date!(2026 - 11 - 20), today), 0);
    }

    #[test]
    fn due_buckets_follow_the_plan() {
        assert_eq!(due_bucket(-1), 0);
        assert_eq!(due_bucket(0), 1);
        assert_eq!(due_bucket(30), 1);
        assert_eq!(due_bucket(31), 2);
        assert_eq!(due_bucket(60), 2);
        assert_eq!(due_bucket(61), 3);
        assert_eq!(due_bucket(90), 3);
        assert_eq!(due_bucket(91), 4);
    }

    #[test]
    fn overdue_counts_only_after_the_due_date() {
        let today = date!(2026 - 11 - 19);
        assert_eq!(overdue_days(date!(2026 - 10 - 09), today), Some(41));
        assert_eq!(overdue_days(date!(2026 - 11 - 18), today), Some(1));
        assert_eq!(overdue_days(today, today), None);
        assert_eq!(overdue_days(date!(2026 - 12 - 19), today), None);
    }
}
