//! Belge tarihine göre kur seçimi (PLAN.md 6.4).
//!
//! Kurlar KKTC Merkez Bankası'nın günlük bülteninden gelir. Her günün bir kuru vardır: cuma
//! bülteni hafta sonunu ve pazartesiyi, tatil öncesi bülten tatil günlerini de kapsar. Elle
//! girilen kurlarda boş gün olabilir; o zaman önceki son kur kullanılır. Hangi kur türünün (döviz alış / satış) ve hangi günün kurunun
//! kullanılacağı firma ayarıdır; müşavirin cevabıyla kesinleşir.

use serde::{Deserialize, Serialize};
use time::{Date, Duration};

/// Kur türü (KKTC Merkez Bankası bülteninde döviz alış / döviz satış).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateKind {
    /// Döviz alış.
    Buying,
    /// Döviz satış.
    Selling,
}

impl RateKind {
    pub const ALL: [RateKind; 2] = [RateKind::Buying, RateKind::Selling];

    /// Veritabanındaki adı.
    pub const fn as_str(self) -> &'static str {
        match self {
            RateKind::Buying => "buying",
            RateKind::Selling => "selling",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        RateKind::ALL.into_iter().find(|kind| kind.as_str() == text)
    }
}

/// Belge tarihine hangi günün kurunun uygulanacağı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateDateRule {
    /// Belge gününde geçerli kur; o güne kur yoksa ondan önceki son kur.
    SameDay,
    /// Belge gününden önceki günde geçerli kur (ör. salı faturasına pazartesi kuru).
    PreviousBusinessDay,
}

impl RateDateRule {
    pub const ALL: [RateDateRule; 2] = [RateDateRule::SameDay, RateDateRule::PreviousBusinessDay];

    pub const fn as_str(self) -> &'static str {
        match self {
            RateDateRule::SameDay => "same_day",
            RateDateRule::PreviousBusinessDay => "previous_business_day",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        RateDateRule::ALL
            .into_iter()
            .find(|rule| rule.as_str() == text)
    }
}

/// Belgeye uygulanabilecek en geç bülten tarihi. Kullanılacak kur, bu tarih ve öncesindeki
/// en son kurdur: hafta sonu ve tatiller böylece kendiliğinden atlanır.
pub fn latest_rate_date(document_date: Date, rule: RateDateRule) -> Date {
    match rule {
        RateDateRule::SameDay => document_date,
        RateDateRule::PreviousBusinessDay => document_date.saturating_sub(Duration::days(1)),
    }
}

/// Bulunan kurun gecikme sınırı (gün). Hafta sonu ve bir günlük tatil bu sınırın içinde kalır;
/// daha eski kur, kaynağın cevap vermediğini ya da kurun girilmediğini gösterir.
pub const STALE_AFTER_DAYS: i64 = 4;

/// Bulunan kur beklenenden eski mi? Eskiyse kur yine kullanılır ama kullanıcı uyarılır.
pub fn is_stale(rate_date: Date, latest_allowed: Date) -> bool {
    (latest_allowed - rate_date).whole_days() > STALE_AFTER_DAYS
}

#[cfg(test)]
mod tests {
    use time::macros::date;

    use super::*;

    #[test]
    fn same_day_rule_allows_the_document_date() {
        assert_eq!(
            latest_rate_date(date!(2026 - 11 - 24), RateDateRule::SameDay),
            date!(2026 - 11 - 24)
        );
    }

    #[test]
    fn previous_business_day_rule_stops_the_day_before() {
        // Pazartesi faturası: pazar ve öncesine bakılır; son bülten cumadır.
        assert_eq!(
            latest_rate_date(date!(2026 - 11 - 23), RateDateRule::PreviousBusinessDay),
            date!(2026 - 11 - 22)
        );
    }

    #[test]
    fn a_weekend_gap_is_not_stale_but_a_week_is() {
        // Cuma bülteni pazartesi için güncel; on gün önceki değil.
        assert!(!is_stale(date!(2026 - 11 - 20), date!(2026 - 11 - 23)));
        assert!(!is_stale(date!(2026 - 11 - 20), date!(2026 - 11 - 24)));
        assert!(is_stale(date!(2026 - 11 - 14), date!(2026 - 11 - 24)));
    }

    #[test]
    fn names_match_the_database() {
        for kind in RateKind::ALL {
            assert_eq!(RateKind::from_db(kind.as_str()), Some(kind));
        }
        for rule in RateDateRule::ALL {
            assert_eq!(RateDateRule::from_db(rule.as_str()), Some(rule));
        }
        assert_eq!(
            serde_json::to_string(&RateDateRule::PreviousBusinessDay).unwrap(),
            "\"previous_business_day\""
        );
    }
}
