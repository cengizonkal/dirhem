//! Dönem sonu (Faz 5 3.3 ve 3.5): kur değerlemesi ve yıl sonu kapanışı. Bütün uçlar
//! `period.lock` izni ister.

use dirhem_domain::Currency;
use dirhem_domain::rates::RateKind;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Değerlemede kullanılan kur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevaluationRate {
    pub currency: Currency,
    pub rate: Decimal,
    /// Kurun günü; dönem sonu günü kur yoksa (hafta sonu) önceki iş günü.
    pub rate_date: Date,
    /// Kur, beklenen günden eski.
    pub stale: bool,
}

/// Değerlemenin bir satırı: hesap, cari ve para birimi bazında dövizli bakiye.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevaluationLine {
    pub account_code: String,
    pub account_name: String,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub currency: Currency,
    /// Döviz bakiyesi, kendi para biriminde; borç artı.
    pub balance: Decimal,
    pub rate: Decimal,
    /// Olması gereken TL: döviz bakiyesi × kur.
    pub target_try: Decimal,
    /// Defterdeki TL bakiyesi; borç artı.
    pub book_try: Decimal,
    /// Fark (olması gereken − defterdeki): artı 646 kâr, eksi 656 zarar.
    pub difference_try: Decimal,
}

/// Kesinleşmiş değerleme: liste ve ayrıntı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Revaluation {
    pub id: Uuid,
    pub date: Date,
    /// Ters kaydın günü: değerleme gününün ertesi.
    pub reversal_date: Date,
    pub rate_kind: RateKind,
    pub gain_try: Decimal,
    pub loss_try: Decimal,
    /// Ayrıntıda dolu; listede boş.
    pub lines: Vec<RevaluationLine>,
    /// `24.11.2026 14:05`
    pub created_at: String,
    pub created_by: String,
    /// İptal edildiyse zamanı ve eden.
    pub cancelled_at: Option<String>,
    pub cancelled_by: Option<String>,
}

/// Kur değerlemesi önizlemesi: `GET /api/v1/period-end/revaluation?date=2026-11-30`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevaluationPreview {
    pub date: Date,
    pub reversal_date: Date,
    pub rate_kind: RateKind,
    pub rates: Vec<RevaluationRate>,
    /// Değerlenen bakiyeler; farkı olmayanlar da (bilgi için).
    pub lines: Vec<RevaluationLine>,
    pub gain_try: Decimal,
    pub loss_try: Decimal,
    /// Değerlenen hesap grupları (kod önekleri).
    pub account_groups: Vec<String>,
    /// Bu gün için kesinleşmiş değerleme; varsa yenisi yapılamaz.
    pub existing: Option<Revaluation>,
    /// Gün kilitli (dönem kilidi ya da kapanmış yıl): değerleme yazılamaz, iptal edilemez.
    pub locked: bool,
    /// Kesinleştirmeyi engelleyen durumlar (dönem kilitli, kur yok …).
    pub problems: Vec<String>,
    /// Engellemeyen uyarılar (dönem bitmedi, kur eski …).
    pub warnings: Vec<String>,
    /// Yapılacak bir şey yoksa bunu söyleyen bilgi ("Değerlenecek dövizli bakiye yok."). Sorun
    /// değildir, hata gibi gösterilmez; doluyken de kesinleştirilemez.
    #[serde(default)]
    pub nothing_to_do: Option<String>,
}

/// `POST /api/v1/period-end/revaluations`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct RevaluationInput {
    pub date: Date,
}

/// Değerlenen hesap grupları: `GET`/`PUT /api/v1/period-end/settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PeriodEndSettings {
    /// Hesap kodu önekleri, ör. `["10", "12", "30", "32"]`.
    pub account_groups: Vec<String>,
}

/// Kapanışta sıfırlanan gelir ya da gider hesabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ClosingAccount {
    pub code: String,
    pub name: String,
    /// TL bakiyesi; borç artı (gider), alacak eksi (gelir).
    pub balance_try: Decimal,
}

/// Yeni yıla devreden bilanço bakiyesi (hesap, cari ve para birimi bazında).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CarriedBalance {
    pub code: String,
    pub name: String,
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    pub currency: Currency,
    /// Kendi para birimindeki bakiye; borç artı.
    pub balance: Decimal,
    pub balance_try: Decimal,
    pub balance_eur: Decimal,
}

/// Kesinleşmiş yıl sonu kapanışı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearEndClosing {
    pub id: Uuid,
    pub year: i32,
    pub closing_date: Date,
    pub income_try: Decimal,
    pub expense_try: Decimal,
    /// Artı kâr, eksi zarar.
    pub net_try: Decimal,
    pub created_at: String,
    pub created_by: String,
}

/// Yıl sonu kapanışı önizlemesi: `GET /api/v1/period-end/year-end?year=2026`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearEndPreview {
    pub year: i32,
    /// 31.12
    pub closing_date: Date,
    /// Yeni yılın ilk günü: devrin günü.
    pub opening_date: Date,
    /// Kapatılacak gelir ve gider hesapları (kapanmışsa boş).
    pub accounts: Vec<ClosingAccount>,
    pub income_try: Decimal,
    pub expense_try: Decimal,
    /// Dönemin sonucu: artı kâr, eksi zarar.
    pub net_try: Decimal,
    /// Sonucun aktarıldığı hesap: "590 Dönem Net Kârı" ya da "591 Dönem Net Zararı (-)".
    pub result_account: String,
    /// Yeni yıla devreden bilanço bakiyeleri (kapanış sonrası).
    pub carried: Vec<CarriedBalance>,
    /// Yeni yılın ilk günü geçmiş yıllara devir (590 → 570, 591 → 580), birer cümle:
    /// "590 Dönem Net Kârı → 570 Geçmiş Yıllar Kârları: 47.116,00 TL". Devredecek bakiye
    /// yoksa boş.
    #[serde(default)]
    pub carry_forward: Vec<String>,
    /// Kapanmışsa kaydı.
    pub closed: Option<YearEndClosing>,
    /// Kapanışı engelleyen durumlar (önceki yıl açık, yıl bitmedi, dönem kilitli …).
    pub problems: Vec<String>,
    pub warnings: Vec<String>,
    /// Kapatılacak bir şey yoksa bunu söyleyen bilgi ("2025 yılında kayıt yok …"). Sorun
    /// değildir, hata gibi gösterilmez; doluyken de yıl kapatılamaz.
    #[serde(default)]
    pub nothing_to_do: Option<String>,
}

/// `POST /api/v1/period-end/year-end`
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct YearEndInput {
    pub year: i32,
}
