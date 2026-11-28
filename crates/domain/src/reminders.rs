//! Vade hatırlatmaları ve tekrarlayan giderler (Faz 5 3.1, 3.2): hatırlatma günleri, gider
//! şablonunun dönemleri, müşteriye elle gönderilecek hazır mesaj ve WhatsApp bağlantısı.
//!
//! Hatırlatma günleri kalemin vadesine bağlıdır: vadeden birkaç gün önce, vade günü ve vade
//! geçtikten sonra belirli aralıkla. Kalem işlem görünce ("hatırlatıldı") sıradaki hatırlatma
//! gününe kadar listeden düşer; ertelenen kalem seçilen güne kadar görünmez. Tekrarlayan giderin
//! her dönemi bir kez hatırlatılır ve fişi açılana (ya da dönem atlanana) kadar listede kalır.

use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::{Date, Duration, Month};

use crate::{Currency, format};

// ---------------------------------------------------------------------------
// Hatırlatma günleri
// ---------------------------------------------------------------------------

/// Bir kalemin hatırlatma günleri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cadence {
    /// Vadeden `before` gün önce, vade günü ve vade geçtikçe her `every` günde bir (`every` 0
    /// ise vadeden sonra yeniden hatırlatılmaz). `before` 0 ise ilk hatırlatma vade günüdür.
    Due { due: Date, before: u32, every: u32 },
    /// Bir kez: `from` gününden başlayarak işlem görene kadar (tekrarlayan giderin dönemi).
    Once { from: Date },
}

impl Cadence {
    /// İlk hatırlatma günü.
    pub fn first(self) -> Date {
        match self {
            Cadence::Due { due, before, .. } => {
                due.saturating_sub(Duration::days(i64::from(before)))
            }
            Cadence::Once { from } => from,
        }
    }

    /// `day` gününden sonraki (o gün hariç) ilk hatırlatma günü; kalmadıysa `None`. Kalem `day`
    /// günü işlem görünce bir sonraki hatırlatma bu gündür.
    pub fn next_after(self, day: Date) -> Option<Date> {
        let first = self.first();
        if day < first {
            return Some(first);
        }
        match self {
            Cadence::Once { .. } => None,
            Cadence::Due { due, every, .. } => {
                if day < due {
                    return Some(due);
                }
                if every == 0 {
                    return None;
                }
                let every = i64::from(every);
                let passed = (day - due).whole_days();
                Some(due.saturating_add(Duration::days((passed / every + 1) * every)))
            }
        }
    }

    /// Kalem `day` günü listede mi. `last` kalemin son kaydındaki sonraki hatırlatma günüdür:
    /// kayıt yoksa (`None`) ilk günden başlayarak görünür; kayıt varsa o günden başlayarak, kayıtta
    /// gün yoksa (`Some(None)`: atlandı ya da tekrar kalmadı) hiç.
    pub fn shows_on(self, day: Date, last: Option<Option<Date>>) -> bool {
        match last {
            None => self.first() <= day,
            Some(next) => next.is_some_and(|next| next <= day),
        }
    }
}

// ---------------------------------------------------------------------------
// Tekrarlayan gider şablonunun dönemleri
// ---------------------------------------------------------------------------

/// Tekrarlayan giderin dönemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Frequency {
    Monthly,
    /// Üç ayda bir; dönemler başlangıç ayından sayılır.
    Quarterly,
    /// Yılda bir; başlangıç ayında.
    Yearly,
}

impl Frequency {
    pub const ALL: [Frequency; 3] = [Frequency::Monthly, Frequency::Quarterly, Frequency::Yearly];

    /// Dönemin ay sayısı.
    pub const fn months(self) -> i32 {
        match self {
            Frequency::Monthly => 1,
            Frequency::Quarterly => 3,
            Frequency::Yearly => 12,
        }
    }

    /// Veritabanındaki adı.
    pub const fn as_str(self) -> &'static str {
        match self {
            Frequency::Monthly => "monthly",
            Frequency::Quarterly => "quarterly",
            Frequency::Yearly => "yearly",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|f| f.as_str() == text)
    }

    /// Ekrandaki adı.
    pub const fn label(self) -> &'static str {
        match self {
            Frequency::Monthly => "Aylık",
            Frequency::Quarterly => "Üç aylık",
            Frequency::Yearly => "Yıllık",
        }
    }
}

/// Gider şablonunun takvimi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Schedule {
    pub frequency: Frequency,
    /// Ayın günü (1–31); ay daha kısaysa ayın son günü.
    pub day_of_month: u8,
    /// Bu günden önceki dönem yoktur.
    pub starts_on: Date,
    /// Bu günden sonraki dönem yoktur.
    pub ends_on: Option<Date>,
}

/// Şablonun bir dönemi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Occurrence {
    /// Dönemin ilk günü (ayın 1'i); şablon ve dönem birlikte tekildir.
    pub period: Date,
    /// Giderin günü (ödeme ya da fatura günü).
    pub due: Date,
}

/// Ay sırası: yıl × 12 + ay − 1.
fn month_index(date: Date) -> i32 {
    date.year() * 12 + i32::from(u8::from(date.month())) - 1
}

/// Ay sırasının ilk günü.
fn month_start(index: i32) -> Option<Date> {
    let year = index.div_euclid(12);
    let month = Month::try_from(u8::try_from(index.rem_euclid(12) + 1).ok()?).ok()?;
    Date::from_calendar_date(year, month, 1).ok()
}

impl Schedule {
    /// Ay sırası `index` olan ayda bir dönem varsa onu döndürür.
    fn at(self, index: i32) -> Option<Occurrence> {
        let step = self.frequency.months();
        if (index - month_index(self.starts_on)).rem_euclid(step) != 0 {
            return None;
        }
        let period = month_start(index)?;
        let day = self
            .day_of_month
            .clamp(1, period.month().length(period.year()));
        let due = period.replace_day(day).ok()?;
        let inside = due >= self.starts_on && self.ends_on.is_none_or(|end| due <= end);
        inside.then_some(Occurrence { period, due })
    }

    /// `period` bu şablonun bir dönemiyse (ayın 1'i, adımı tutan ay, başlangıç ve bitiş
    /// arasında) o dönem.
    pub fn occurrence(self, period: Date) -> Option<Occurrence> {
        if period.day() != 1 {
            return None;
        }
        self.at(month_index(period))
    }

    /// Giderin günü `from` ile `to` arasında (ikisi dahil) olan dönemler, sırayla.
    pub fn occurrences(self, from: Date, to: Date) -> Vec<Occurrence> {
        let mut found = Vec::new();
        let first = month_index(from.max(self.starts_on));
        let last = month_index(match self.ends_on {
            Some(end) => to.min(end),
            None => to,
        });
        for index in first..=last {
            if let Some(occurrence) = self.at(index)
                && occurrence.due >= from
                && occurrence.due <= to
            {
                found.push(occurrence);
            }
        }
        found
    }
}

const MONTHS: [&str; 12] = [
    "Ocak", "Şubat", "Mart", "Nisan", "Mayıs", "Haziran", "Temmuz", "Ağustos", "Eylül", "Ekim",
    "Kasım", "Aralık",
];

fn month_name(date: Date) -> &'static str {
    MONTHS[usize::from(u8::from(date.month())) - 1]
}

/// Dönemin adı: aylıkta "Kasım 2026", üç aylıkta "Kasım 2026 – Ocak 2027", yıl içinde kalırsa
/// "Ocak – Mart 2026".
pub fn period_label(frequency: Frequency, period: Date) -> String {
    let months = frequency.months();
    if months == 1 {
        return format!("{} {}", month_name(period), period.year());
    }
    let Some(end) = month_start(month_index(period) + months - 1) else {
        return format!("{} {}", month_name(period), period.year());
    };
    if end.year() == period.year() {
        format!(
            "{} – {} {}",
            month_name(period),
            month_name(end),
            end.year()
        )
    } else {
        format!(
            "{} {} – {} {}",
            month_name(period),
            period.year(),
            month_name(end),
            end.year()
        )
    }
}

// ---------------------------------------------------------------------------
// Müşteriye hazır mesaj
// ---------------------------------------------------------------------------

/// Hatırlatma mesajındaki bir alacak.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DueLine {
    /// Fatura numarası; yoksa (eski programdan kalan kalem) tarihiyle anılır.
    pub document_no: Option<String>,
    pub document_date: Option<Date>,
    pub amount: Decimal,
    pub currency: Currency,
    pub due: Date,
}

impl DueLine {
    /// "2026-000123 numaralı" ya da "24.10.2026 tarihli".
    fn reference(&self) -> String {
        match (&self.document_no, self.document_date) {
            (Some(no), _) => format!("{no} numaralı"),
            (None, Some(date)) => format!("{} tarihli", format::date(date)),
            (None, None) => "açık".to_owned(),
        }
    }
}

/// Mesajdaki tutar: "1.050,00 EUR", "25.000,00 TL".
fn amount_text(amount: Decimal, currency: Currency) -> String {
    let code = match currency {
        Currency::Try => "TL",
        other => other.code(),
    };
    format!("{} {code}", format::decimal(amount, 2))
}

/// Vade cümlesinin sonu: "01.12.2026 tarihindedir", "bugündür (24.11.2026)", "17.11.2026
/// tarihinde dolmuştur".
fn due_phrase(due: Date, today: Date) -> String {
    match due.cmp(&today) {
        std::cmp::Ordering::Greater => format!("{} tarihindedir", format::date(due)),
        std::cmp::Ordering::Equal => format!("bugündür ({})", format::date(due)),
        std::cmp::Ordering::Less => format!("{} tarihinde dolmuştur", format::date(due)),
    }
}

fn closing(company: &str) -> String {
    let company = company.trim();
    if company.is_empty() {
        "İyi çalışmalar dileriz.".to_owned()
    } else {
        format!("İyi çalışmalar dileriz.\n{company}")
    }
}

/// Müşteriye açık faturalarının vadesini hatırlatan nazik metin. Program göndermez; kullanıcı
/// WhatsApp'a ya da e-postaya kendisi yapıştırır. `today` vade cümlesini seçer (yaklaşan, bugün,
/// geçmiş).
pub fn receivable_message(party: &str, lines: &[DueLine], today: Date, company: &str) -> String {
    let mut text = format!("Sayın {},\n\n", party.trim());
    let overdue = lines.iter().any(|line| line.due < today);
    match lines {
        [line] => {
            text.push_str(&format!(
                "{} faturanızın {} tutarındaki ödemesinin vadesi {}.",
                line.reference(),
                amount_text(line.amount, line.currency),
                due_phrase(line.due, today)
            ));
        }
        _ => {
            text.push_str("Aşağıdaki faturalarınızın ödeme vadesini hatırlatmak isteriz:\n");
            let mut totals: Vec<(Currency, Decimal)> = Vec::new();
            for line in lines {
                let state = match line.due.cmp(&today) {
                    std::cmp::Ordering::Less => " (vadesi geçti)",
                    std::cmp::Ordering::Equal => " (vadesi bugün)",
                    std::cmp::Ordering::Greater => "",
                };
                text.push_str(&format!(
                    "- {} fatura: {} · vade {}{state}\n",
                    line.reference(),
                    amount_text(line.amount, line.currency),
                    format::date(line.due)
                ));
                match totals.iter_mut().find(|(c, _)| *c == line.currency) {
                    Some((_, sum)) => *sum += line.amount,
                    None => totals.push((line.currency, line.amount)),
                }
            }
            let totals: Vec<String> = totals
                .into_iter()
                .map(|(currency, sum)| amount_text(sum, currency))
                .collect();
            text.push_str(&format!("Toplam: {}", totals.join(" + ")));
        }
    }
    if overdue {
        text.push_str("\n\nÖdemeyi yaptıysanız bu mesajı dikkate almayınız.");
    } else {
        text.push_str("\n\nBilgilerinize sunarız.");
    }
    text.push_str("\n\n");
    text.push_str(&closing(company));
    text
}

/// Müşteriden alınan çekin vadesini hatırlatan nazik metin.
#[allow(clippy::too_many_arguments)]
pub fn cheque_message(
    party: &str,
    bank: &str,
    cheque_no: &str,
    amount: Decimal,
    currency: Currency,
    due: Date,
    today: Date,
    company: &str,
) -> String {
    format!(
        "Sayın {},\n\n{} {} numaralı, {} tutarındaki çekinizin vadesi {}. Karşılığının hesabınızda \
         hazır bulunmasını rica ederiz.\n\n{}",
        party.trim(),
        bank.trim(),
        cheque_no.trim(),
        amount_text(amount, currency),
        due_phrase(due, today),
        closing(company)
    )
}

// ---------------------------------------------------------------------------
// Telefon ve WhatsApp
// ---------------------------------------------------------------------------

/// Telefonun ilk numarası, yalnız rakamlarla ve ülke koduyla: "0533 123 45 67" →
/// "905331234567", "+44 7700 900123" → "447700900123". Kartta birden çok numara varsa ("/", ",",
/// ";" ile ayrılmış) ilki alınır. Numara tanınmazsa `None`.
pub fn international_number(phone: &str) -> Option<String> {
    let first = phone.split(['/', ',', ';']).next()?.trim();
    let digits: String = first.chars().filter(char::is_ascii_digit).collect();
    let number = if first.starts_with('+') {
        digits
    } else if let Some(rest) = digits.strip_prefix("00") {
        rest.to_owned()
    } else if let Some(rest) = digits.strip_prefix('0') {
        // Yurt içi biçim (KKTC ve Türkiye): 0533…, 0392…
        format!("90{rest}")
    } else if digits.len() == 10 {
        format!("90{digits}")
    } else {
        digits
    };
    (11..=15).contains(&number.len()).then_some(number)
}

/// URL bileşeni kodlama: RFC 3986 ayrılmamış karakterler dışındaki her UTF-8 baytı `%XX`.
pub fn url_encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len() * 3);
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-_.~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// WhatsApp'ta mesaj yazılmış sohbet: `https://wa.me/905331234567?text=…`. Numara
/// tanınmazsa `None` (arayüz yalnız metni kopyalatır).
pub fn whatsapp_link(phone: &str, text: &str) -> Option<String> {
    let number = international_number(phone)?;
    Some(format!("https://wa.me/{number}?text={}", url_encode(text)))
}

/// Arama bağlantısı: `tel:+905331234567`; numara tanınmazsa yazıldığı gibi.
pub fn tel_link(phone: &str) -> String {
    match international_number(phone) {
        Some(number) => format!("tel:+{number}"),
        None => format!(
            "tel:{}",
            phone
                .chars()
                .filter(|c| c.is_ascii_digit() || *c == '+')
                .collect::<String>()
        ),
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;
    use time::macros::date;

    use super::*;

    #[test]
    fn a_receivable_is_reminded_before_on_and_after_the_due_day() {
        let cadence = Cadence::Due {
            due: date!(2026 - 12 - 01),
            before: 7,
            every: 7,
        };
        assert_eq!(cadence.first(), date!(2026 - 11 - 24));
        assert!(!cadence.shows_on(date!(2026 - 11 - 23), None));
        assert!(cadence.shows_on(date!(2026 - 11 - 24), None));
        // Hatırlatılınca vade gününe kadar düşer, sonra her hafta.
        assert_eq!(
            cadence.next_after(date!(2026 - 11 - 24)),
            Some(date!(2026 - 12 - 01))
        );
        assert_eq!(
            cadence.next_after(date!(2026 - 12 - 01)),
            Some(date!(2026 - 12 - 08))
        );
        assert_eq!(
            cadence.next_after(date!(2026 - 12 - 03)),
            Some(date!(2026 - 12 - 08))
        );
        assert_eq!(
            cadence.next_after(date!(2026 - 12 - 08)),
            Some(date!(2026 - 12 - 15))
        );
        // İlk günden önce işlem görürse ilk gün.
        assert_eq!(
            cadence.next_after(date!(2026 - 11 - 01)),
            Some(date!(2026 - 11 - 24))
        );
    }

    #[test]
    fn without_repeat_the_due_day_is_the_last_reminder() {
        let cadence = Cadence::Due {
            due: date!(2026 - 12 - 01),
            before: 0,
            every: 0,
        };
        assert_eq!(cadence.first(), date!(2026 - 12 - 01));
        assert_eq!(cadence.next_after(date!(2026 - 12 - 01)), None);
        assert_eq!(cadence.next_after(date!(2026 - 12 - 20)), None);
    }

    #[test]
    fn a_logged_item_waits_for_its_next_day_and_a_skipped_one_never_returns() {
        let cadence = Cadence::Once {
            from: date!(2026 - 12 - 02),
        };
        assert!(cadence.shows_on(date!(2026 - 12 - 10), None));
        assert_eq!(cadence.next_after(date!(2026 - 12 - 02)), None);
        let snoozed = Some(Some(date!(2026 - 12 - 05)));
        assert!(!cadence.shows_on(date!(2026 - 12 - 04), snoozed));
        assert!(cadence.shows_on(date!(2026 - 12 - 05), snoozed));
        assert!(!cadence.shows_on(date!(2027 - 01 - 01), Some(None)));
    }

    fn schedule(frequency: Frequency, day: u8, starts_on: Date) -> Schedule {
        Schedule {
            frequency,
            day_of_month: day,
            starts_on,
            ends_on: None,
        }
    }

    #[test]
    fn a_monthly_template_falls_on_its_day_or_the_last_day_of_a_short_month() {
        let rent = schedule(Frequency::Monthly, 31, date!(2026 - 11 - 15));
        let list = rent.occurrences(date!(2026 - 01 - 01), date!(2027 - 03 - 31));
        let dues: Vec<Date> = list.iter().map(|o| o.due).collect();
        assert_eq!(
            dues,
            [
                date!(2026 - 11 - 30),
                date!(2026 - 12 - 31),
                date!(2027 - 01 - 31),
                date!(2027 - 02 - 28),
                date!(2027 - 03 - 31),
            ]
        );
        assert_eq!(list[0].period, date!(2026 - 11 - 01));
        // Başlangıçtan önceki gün dönem sayılmaz.
        let fifth = schedule(Frequency::Monthly, 5, date!(2026 - 11 - 15));
        assert_eq!(fifth.occurrence(date!(2026 - 11 - 01)), None);
        assert_eq!(
            fifth.occurrence(date!(2026 - 12 - 01)),
            Some(Occurrence {
                period: date!(2026 - 12 - 01),
                due: date!(2026 - 12 - 05)
            })
        );
        assert_eq!(fifth.occurrence(date!(2026 - 12 - 02)), None);
    }

    #[test]
    fn quarterly_and_yearly_periods_count_from_the_start_month_and_stop_at_the_end() {
        let quarterly = Schedule {
            ends_on: Some(date!(2027 - 06 - 30)),
            ..schedule(Frequency::Quarterly, 10, date!(2026 - 11 - 01))
        };
        let periods: Vec<Date> = quarterly
            .occurrences(date!(2026 - 01 - 01), date!(2028 - 01 - 01))
            .iter()
            .map(|o| o.period)
            .collect();
        assert_eq!(
            periods,
            [
                date!(2026 - 11 - 01),
                date!(2027 - 02 - 01),
                date!(2027 - 05 - 01)
            ]
        );
        assert_eq!(quarterly.occurrence(date!(2026 - 12 - 01)), None);
        let yearly = schedule(Frequency::Yearly, 1, date!(2026 - 03 - 01));
        assert_eq!(
            yearly
                .occurrences(date!(2026 - 01 - 01), date!(2028 - 12 - 31))
                .iter()
                .map(|o| o.due)
                .collect::<Vec<_>>(),
            [
                date!(2026 - 03 - 01),
                date!(2027 - 03 - 01),
                date!(2028 - 03 - 01)
            ]
        );
    }

    #[test]
    fn period_labels() {
        assert_eq!(
            period_label(Frequency::Monthly, date!(2026 - 11 - 01)),
            "Kasım 2026"
        );
        assert_eq!(
            period_label(Frequency::Quarterly, date!(2026 - 11 - 01)),
            "Kasım 2026 – Ocak 2027"
        );
        assert_eq!(
            period_label(Frequency::Quarterly, date!(2026 - 01 - 01)),
            "Ocak – Mart 2026"
        );
        assert_eq!(
            period_label(Frequency::Yearly, date!(2026 - 01 - 01)),
            "Ocak – Aralık 2026"
        );
    }

    #[test]
    fn phone_numbers_become_international() {
        for (phone, expected) in [
            ("0533 123 45 67", Some("905331234567")),
            ("+90 (533) 123-4567", Some("905331234567")),
            ("00905331234567", Some("905331234567")),
            ("533 123 45 67", Some("905331234567")),
            ("0392 444 55 66 / 0533 111 22 33", Some("903924445566")),
            ("+44 7700 900123", Some("447700900123")),
            ("123", None),
            ("", None),
        ] {
            assert_eq!(international_number(phone).as_deref(), expected, "{phone}");
        }
        assert_eq!(tel_link("0533 123 45 67"), "tel:+905331234567");
        assert_eq!(
            whatsapp_link("0533 123 45 67", "Sayın Işık, 1.050,00 EUR").unwrap(),
            "https://wa.me/905331234567?text=Say%C4%B1n%20I%C5%9F%C4%B1k%2C%201.050%2C00%20EUR"
        );
        assert_eq!(whatsapp_link("12", "x"), None);
    }

    #[test]
    fn messages_name_the_invoice_amount_and_due_day() {
        let today = date!(2026 - 11 - 24);
        let line = DueLine {
            document_no: Some("2026-000123".to_owned()),
            document_date: Some(date!(2026 - 10 - 01)),
            amount: dec!(1050),
            currency: Currency::Eur,
            due: date!(2026 - 12 - 01),
        };
        let upcoming = receivable_message(
            "Işık Tüp Bebek",
            std::slice::from_ref(&line),
            today,
            "Dirhem Ltd.",
        );
        assert_eq!(
            upcoming,
            "Sayın Işık Tüp Bebek,\n\n2026-000123 numaralı faturanızın 1.050,00 EUR tutarındaki \
             ödemesinin vadesi 01.12.2026 tarihindedir.\n\nBilgilerinize sunarız.\n\nİyi \
             çalışmalar dileriz.\nDirhem Ltd."
        );
        let old = DueLine {
            document_no: None,
            document_date: Some(date!(2026 - 09 - 10)),
            amount: dec!(200.5),
            currency: Currency::Eur,
            due: date!(2026 - 11 - 10),
        };
        let both = receivable_message("Işık", &[old, line], today, "");
        assert!(both.contains(
            "- 10.09.2026 tarihli fatura: 200,50 EUR · vade 10.11.2026 (vadesi geçti)\n"
        ));
        assert!(both.contains("- 2026-000123 numaralı fatura: 1.050,00 EUR · vade 01.12.2026\n"));
        assert!(both.contains("Toplam: 1.250,50 EUR"));
        assert!(both.contains("Ödemeyi yaptıysanız bu mesajı dikkate almayınız."));
        assert!(both.ends_with("İyi çalışmalar dileriz."));

        let cheque = cheque_message(
            "Işık",
            "İş Bankası",
            "123456",
            dec!(25000),
            Currency::Try,
            today,
            today,
            "Dirhem Ltd.",
        );
        assert!(cheque.contains(
            "İş Bankası 123456 numaralı, 25.000,00 TL tutarındaki çekinizin vadesi bugündür (24.11.2026)."
        ));
    }
}
