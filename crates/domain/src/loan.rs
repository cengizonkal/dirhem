//! Kredi ödeme planı (Faz 5 3.4): eşit taksitli ya da eşit anaparalı planın üretilmesi.
//!
//! Bankanın planı esastır. Burada üretilen plan bir başlangıçtır; kullanıcı tutarları bankanın
//! planına göre düzeltir (ör. bankanın gün sayısıyla hesapladığı faiz, BSİV, masraf).
//!
//! **Hesap:**
//! - Dönem faizi = dönem başındaki kalan anapara × yıllık oran ÷ yıldaki dönem sayısı; kuruşa
//!   yuvarlanır (yarım, sıfırdan uzağa).
//! - Eşit taksitte taksit tutarı anüite formülüyle bulunur ve kuruşa yuvarlanır:
//!   `A = P · r · (1 + r)ⁿ / ((1 + r)ⁿ − 1)`. Taksitin anapara payı `A − faiz`dir.
//! - Eşit anaparada her taksitin anaparası `P ÷ n` (kuruşa yuvarlanmış).
//! - Son taksit kalan anaparanın tamamını kapatır: anapara toplamı kredi tutarına kuruşu
//!   kuruşuna eşittir.
//! - Vade günleri ilk taksit gününden sıklık kadar ay eklenerek bulunur; ayın o günü yoksa ayın
//!   son günü alınır (31 Ocak → 28 Şubat → 31 Mart).

use rust_decimal::{Decimal, RoundingStrategy};
use serde::{Deserialize, Serialize};
use time::{Date, Month};

/// Bir planda en çok taksit: 50 yıl, aylık.
pub const MAX_INSTALLMENTS: u32 = 600;

/// Planın yöntemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanMethod {
    /// Eşit taksit (anüite): taksit toplamları eşit; faiz azaldıkça anapara payı artar.
    EqualInstallment,
    /// Eşit anapara: her taksitte aynı anapara, üstüne kalan anaparanın faizi.
    EqualPrincipal,
}

impl PlanMethod {
    pub const ALL: [PlanMethod; 2] = [PlanMethod::EqualInstallment, PlanMethod::EqualPrincipal];

    pub const fn label(self) -> &'static str {
        match self {
            PlanMethod::EqualInstallment => "Eşit taksit",
            PlanMethod::EqualPrincipal => "Eşit anapara",
        }
    }
}

/// Taksit sıklığı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlanFrequency {
    Monthly,
    Quarterly,
    SemiAnnual,
    Annual,
}

impl PlanFrequency {
    pub const ALL: [PlanFrequency; 4] = [
        PlanFrequency::Monthly,
        PlanFrequency::Quarterly,
        PlanFrequency::SemiAnnual,
        PlanFrequency::Annual,
    ];

    /// İki taksit arasındaki ay.
    pub const fn months(self) -> u32 {
        match self {
            PlanFrequency::Monthly => 1,
            PlanFrequency::Quarterly => 3,
            PlanFrequency::SemiAnnual => 6,
            PlanFrequency::Annual => 12,
        }
    }

    pub const fn label(self) -> &'static str {
        match self {
            PlanFrequency::Monthly => "Aylık",
            PlanFrequency::Quarterly => "3 ayda bir",
            PlanFrequency::SemiAnnual => "6 ayda bir",
            PlanFrequency::Annual => "Yıllık",
        }
    }
}

/// Plan isteği.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlanRequest {
    /// Plana yayılacak anapara (kredinin para biriminde).
    pub principal: Decimal,
    /// Yıllık faiz oranı, yüzde (24 → %24). Sıfırsa faizsiz.
    pub annual_rate: Decimal,
    pub count: u32,
    pub first_due: Date,
    pub frequency: PlanFrequency,
    pub method: PlanMethod,
}

/// Üretilen taksit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PlannedInstallment {
    pub due_date: Date,
    pub principal: Decimal,
    pub interest: Decimal,
}

impl PlannedInstallment {
    pub fn total(&self) -> Decimal {
        self.principal + self.interest
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum PlanError {
    #[error("anapara sıfırdan büyük olmalı")]
    NotPositive,
    #[error("faiz oranı eksi olamaz")]
    NegativeRate,
    #[error("taksit sayısı 1 ile {MAX_INSTALLMENTS} arasında olmalı")]
    Count,
    #[error("taksit günü takvimin dışına çıkıyor")]
    DateOutOfRange,
    #[error("faiz oranı ve taksit sayısıyla hesap sınırı aşılıyor")]
    Overflow,
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

/// Planı üretir.
pub fn plan(request: &PlanRequest) -> Result<Vec<PlannedInstallment>, PlanError> {
    let PlanRequest {
        principal,
        annual_rate,
        count,
        first_due,
        frequency,
        method,
    } = *request;
    if principal <= Decimal::ZERO {
        return Err(PlanError::NotPositive);
    }
    if annual_rate.is_sign_negative() && !annual_rate.is_zero() {
        return Err(PlanError::NegativeRate);
    }
    if count == 0 || count > MAX_INSTALLMENTS {
        return Err(PlanError::Count);
    }
    let step = frequency.months();
    let periods_per_year = Decimal::from(12 / step);
    let rate = annual_rate
        .checked_div(Decimal::ONE_HUNDRED)
        .and_then(|r| r.checked_div(periods_per_year))
        .ok_or(PlanError::Overflow)?;
    let installment = match method {
        PlanMethod::EqualInstallment if !rate.is_zero() => Some(annuity(principal, rate, count)?),
        _ => None,
    };
    let equal_principal = round2(principal / Decimal::from(count));

    let mut balance = principal;
    let mut out = Vec::with_capacity(count as usize);
    for k in 0..count {
        let due_date = add_months(first_due, k * step).ok_or(PlanError::DateOutOfRange)?;
        let interest = round2(balance.checked_mul(rate).ok_or(PlanError::Overflow)?);
        let part = if k + 1 == count {
            balance
        } else {
            match installment {
                Some(total) => (total - interest).max(Decimal::ZERO),
                None => equal_principal,
            }
            .min(balance)
        };
        balance -= part;
        out.push(PlannedInstallment {
            due_date,
            principal: part,
            interest,
        });
    }
    Ok(out)
}

/// Eşit taksit tutarı: `P · r · qⁿ / (qⁿ − 1)`, `q = 1 + r`; kuruşa yuvarlanmış.
fn annuity(principal: Decimal, rate: Decimal, count: u32) -> Result<Decimal, PlanError> {
    let q = Decimal::ONE + rate;
    let mut power = Decimal::ONE;
    for _ in 0..count {
        power = power.checked_mul(q).ok_or(PlanError::Overflow)?;
    }
    let numerator = principal
        .checked_mul(rate)
        .and_then(|n| n.checked_mul(power))
        .ok_or(PlanError::Overflow)?;
    let total = numerator
        .checked_div(power - Decimal::ONE)
        .ok_or(PlanError::Overflow)?;
    Ok(round2(total))
}

/// Tarihe ay ekler; ayın o günü yoksa ayın son günü.
pub fn add_months(date: Date, months: u32) -> Option<Date> {
    let index =
        i64::from(date.year()) * 12 + i64::from(u8::from(date.month())) - 1 + i64::from(months);
    let year = i32::try_from(index.div_euclid(12)).ok()?;
    let month = Month::try_from(u8::try_from(index.rem_euclid(12) + 1).ok()?).ok()?;
    let day = date.day().min(month.length(year));
    Date::from_calendar_date(year, month, day).ok()
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::dec;
    use time::macros::date;

    use super::*;

    fn request(principal: Decimal, rate: Decimal, count: u32, method: PlanMethod) -> PlanRequest {
        PlanRequest {
            principal,
            annual_rate: rate,
            count,
            first_due: date!(2026 - 12 - 15),
            frequency: PlanFrequency::Monthly,
            method,
        }
    }

    #[test]
    fn an_equal_installment_plan_of_twelve_months_at_twelve_percent() {
        // 120.000 TL, yıllık %12 → aylık %1; taksit 120.000 · 0,01 · 1,01¹² / (1,01¹² − 1)
        // = 10.661,85.
        let rows = plan(&request(
            dec!(120000),
            dec!(12),
            12,
            PlanMethod::EqualInstallment,
        ))
        .unwrap();
        assert_eq!(rows.len(), 12);
        assert_eq!(rows[0].interest, dec!(1200.00));
        assert_eq!(rows[0].principal, dec!(9461.85));
        assert_eq!(rows[0].total(), dec!(10661.85));
        // İkinci ay: (120.000 − 9.461,85) · 0,01 = 1.105,3815 → 1.105,38
        assert_eq!(rows[1].interest, dec!(1105.38));
        assert_eq!(rows[1].principal, dec!(9556.47));
        assert_eq!(rows[1].due_date, date!(2027 - 01 - 15));
        assert_eq!(rows[11].due_date, date!(2027 - 11 - 15));
        let principal: Decimal = rows.iter().map(|r| r.principal).sum();
        assert_eq!(principal, dec!(120000));
        // Son taksit kalan anaparayı kapatır: taksit tutarının yuvarlanmasından gelen birkaç
        // kuruş farkı o taksite biner (10.556,35 + 105,56).
        assert_eq!(rows[11].total(), dec!(10661.91));
        for row in &rows[..11] {
            assert_eq!(row.total(), dec!(10661.85));
        }
    }

    #[test]
    fn an_equal_principal_plan_pays_the_same_principal_and_falling_interest() {
        // 100.000, yıllık %24 → aylık %2; anapara 16.666,67 × 5 + 16.666,65.
        let rows = plan(&request(
            dec!(100000),
            dec!(24),
            6,
            PlanMethod::EqualPrincipal,
        ))
        .unwrap();
        assert_eq!(
            rows.iter().map(|r| r.principal).collect::<Vec<_>>(),
            [
                dec!(16666.67),
                dec!(16666.67),
                dec!(16666.67),
                dec!(16666.67),
                dec!(16666.67),
                dec!(16666.65)
            ]
        );
        assert_eq!(rows[0].interest, dec!(2000.00));
        // 83.333,33 · 0,02 = 1.666,6666 → 1.666,67
        assert_eq!(rows[1].interest, dec!(1666.67));
        // Son taksit: 16.666,65 · 0,02 = 333,333 → 333,33
        assert_eq!(rows[5].interest, dec!(333.33));
    }

    #[test]
    fn a_plan_without_interest_splits_the_principal() {
        for method in PlanMethod::ALL {
            let rows = plan(&request(dec!(1000), dec!(0), 3, method)).unwrap();
            assert_eq!(
                rows.iter()
                    .map(|r| (r.principal, r.interest))
                    .collect::<Vec<_>>(),
                [
                    (dec!(333.33), dec!(0)),
                    (dec!(333.33), dec!(0)),
                    (dec!(333.34), dec!(0))
                ]
            );
        }
    }

    #[test]
    fn quarterly_installments_use_a_quarter_of_the_annual_rate() {
        let rows = plan(&PlanRequest {
            frequency: PlanFrequency::Quarterly,
            ..request(dec!(40000), dec!(20), 4, PlanMethod::EqualPrincipal)
        })
        .unwrap();
        assert_eq!(rows[0].interest, dec!(2000.00));
        assert_eq!(rows[1].due_date, date!(2027 - 03 - 15));
        assert_eq!(rows[3].due_date, date!(2027 - 09 - 15));
    }

    #[test]
    fn bad_requests_are_refused() {
        let method = PlanMethod::EqualInstallment;
        assert_eq!(
            plan(&request(dec!(0), dec!(10), 12, method)),
            Err(PlanError::NotPositive)
        );
        assert_eq!(
            plan(&request(dec!(100), dec!(-1), 12, method)),
            Err(PlanError::NegativeRate)
        );
        assert_eq!(
            plan(&request(dec!(100), dec!(10), 0, method)),
            Err(PlanError::Count)
        );
        assert_eq!(
            plan(&request(dec!(100), dec!(10), MAX_INSTALLMENTS + 1, method)),
            Err(PlanError::Count)
        );
        assert_eq!(
            plan(&request(dec!(100), dec!(100000), MAX_INSTALLMENTS, method)),
            Err(PlanError::Overflow)
        );
    }

    #[test]
    fn months_are_added_to_the_end_of_short_months() {
        let start = date!(2027 - 01 - 31);
        assert_eq!(add_months(start, 1), Some(date!(2027 - 02 - 28)));
        assert_eq!(add_months(start, 2), Some(date!(2027 - 03 - 31)));
        assert_eq!(add_months(start, 13), Some(date!(2028 - 02 - 29)));
        assert_eq!(
            add_months(date!(2026 - 11 - 24), 0),
            Some(date!(2026 - 11 - 24))
        );
        assert_eq!(
            add_months(date!(2026 - 12 - 05), 1),
            Some(date!(2027 - 01 - 05))
        );
    }

    proptest! {
        #[test]
        fn the_principal_of_every_plan_adds_up_to_the_loan(
            cents in 1i64..10_000_000_000,
            rate in 0u32..6000,
            count in 1u32..=120,
            equal_installment in any::<bool>(),
        ) {
            let method = if equal_installment {
                PlanMethod::EqualInstallment
            } else {
                PlanMethod::EqualPrincipal
            };
            let principal = Decimal::new(cents, 2);
            let rows = plan(&request(principal, Decimal::new(i64::from(rate), 2), count, method))
                .unwrap();
            prop_assert_eq!(rows.len() as u32, count);
            let sum: Decimal = rows.iter().map(|r| r.principal).sum();
            prop_assert_eq!(sum, principal);
            for row in &rows {
                prop_assert!(row.principal >= Decimal::ZERO && row.interest >= Decimal::ZERO);
                prop_assert_eq!(row.principal.round_dp(2), row.principal);
            }
        }
    }
}
