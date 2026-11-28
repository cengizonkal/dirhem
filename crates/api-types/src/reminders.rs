//! Vade hatırlatmaları ve tekrarlayan giderler (Faz 5 3.1, 3.2).

use dirhem_domain::Currency;
pub use dirhem_domain::reminders::Frequency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentKind;

/// Hatırlatma kuralı (firma ayarı; `company_settings`). Gün sayıları 0–365. Firma ayarlarının
/// içinde düz alanlar olarak gelir; eski istemci göndermezse varsayılanlar geçerlidir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct ReminderRules {
    /// Alacak: vadesine kaç gün kala ilk hatırlatma (0: vade günü).
    pub receivable_days_before: u32,
    /// Vadesi geçen alacak ve çek kaç günde bir yeniden hatırlatılır (vade günü ve sonra her N
    /// günde bir; 0: vade gününden sonra yeniden hatırlatılmaz).
    pub overdue_repeat_days: u32,
    /// Portföydeki alınan çek: vadesine kaç gün kala.
    pub cheque_days_before: u32,
    /// Tekrarlayan gider: giderin gününe kaç gün kala.
    pub recurring_days_before: u32,
}

impl Default for ReminderRules {
    fn default() -> Self {
        Self {
            receivable_days_before: 7,
            overdue_repeat_days: 7,
            cheque_days_before: 3,
            recurring_days_before: 3,
        }
    }
}

/// Hatırlatmanın kaynağı. Yeni bir kaynak (ör. kredi taksiti) bir değer ve sunucuda bir kaynak
/// işleviyle eklenir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderKind {
    /// Müşterinin açık faturası (satış faturası ya da geçişte devralınan açık kalem).
    Receivable,
    /// Portföydeki alınan çek.
    Cheque,
    /// Dönemi gelen tekrarlayan gider.
    RecurringExpense,
    /// Banka kredisinin taksiti (yalnızca `cost.view` iznine görünür).
    LoanInstallment,
}

impl ReminderKind {
    /// Veritabanındaki adı (`reminder_log.kind`).
    pub const fn as_str(self) -> &'static str {
        match self {
            ReminderKind::Receivable => "receivable",
            ReminderKind::Cheque => "cheque",
            ReminderKind::RecurringExpense => "recurring_expense",
            ReminderKind::LoanInstallment => "loan_installment",
        }
    }
}

/// Hatırlatmayla yapılan iş.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ReminderAction {
    /// Hatırlatıldı (müşteri arandı, mesaj gönderildi): kural gününe kadar listeden düşer.
    Reminded,
    /// Ertelendi: seçilen güne kadar listeden düşer.
    Snoozed,
    /// Atlandı: bu kalem (tekrarlayan giderde bu dönem) bir daha hatırlatılmaz.
    Skipped,
}

impl ReminderAction {
    pub const fn as_str(self) -> &'static str {
        match self {
            ReminderAction::Reminded => "reminded",
            ReminderAction::Snoozed => "snoozed",
            ReminderAction::Skipped => "skipped",
        }
    }

    pub fn from_db(text: &str) -> Option<Self> {
        [Self::Reminded, Self::Snoozed, Self::Skipped]
            .into_iter()
            .find(|a| a.as_str() == text)
    }

    /// Ekrandaki adı.
    pub const fn label(self) -> &'static str {
        match self {
            ReminderAction::Reminded => "hatırlatıldı",
            ReminderAction::Snoozed => "ertelendi",
            ReminderAction::Skipped => "atlandı",
        }
    }
}

/// Hatırlatma kaydı: `POST /api/v1/reminders/log`. Kimliği arayüz üretir; tekrar gelen istek
/// ikinci kayıt açmaz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderLogInput {
    pub id: Uuid,
    pub kind: ReminderKind,
    pub source_id: Uuid,
    /// Hatırlatmanın `item_date` alanı.
    pub item_date: Date,
    pub action: ReminderAction,
    /// Ertelemede kalemin yeniden görüneceği gün (bugün ya da sonrası).
    #[serde(default)]
    pub snooze_until: Option<Date>,
    #[serde(default)]
    pub note: Option<String>,
}

/// Bir kalemin hatırlatma kaydı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ReminderLogEntry {
    pub id: Uuid,
    pub action: ReminderAction,
    pub note: Option<String>,
    /// Kalemin yeniden görüneceği gün; boşsa bir daha hatırlatılmaz.
    pub next_on: Option<Date>,
    pub user_name: String,
    /// Firmanın saatine göre "24.11.2026 14:05".
    pub at: String,
}

/// Bir hatırlatma.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminder {
    pub kind: ReminderKind,
    /// Kaynağın kimliği: fatura ya da açılış kalemi, çek, gider şablonu.
    pub source_id: Uuid,
    /// Kalemin günü: vade (alacak, çek) ya da dönemin ilk günü (tekrarlayan gider). Hatırlatma
    /// kaydı buna bağlanır; faturanın vadesi değişirse kalem baştan hatırlatılır.
    pub item_date: Date,
    /// Vade ya da giderin günü.
    pub due_date: Date,
    /// Vadeye kalan gün: bugün 0, geçtiyse eksi.
    pub days_left: i32,
    /// Kısa başlık: "Fatura 2026-000123", "Çek 123456 · İş Bankası", "Kira · Kasım 2026".
    pub title: String,
    /// Alacakta belgenin türü (satış faturası ya da açılış kalemi).
    pub document_kind: Option<DocumentKind>,
    pub document_no: Option<String>,
    pub document_date: Option<Date>,
    /// Müşteri (alacak, çek) ya da tedarikçi (veresiye gider).
    pub party_id: Option<Uuid>,
    pub party_name: Option<String>,
    /// Carinin kartındaki telefon.
    pub phone: Option<String>,
    pub currency: Currency,
    /// Alacakta açık kalan, çekte çekin tutarı, giderde şablonun KDV dahil tutarı.
    pub amount: Decimal,
    /// Tekrarlayan giderde dönem (dönemin ilk günü).
    pub period: Option<Date>,
    /// Kalemin son hatırlatma kaydı.
    pub last: Option<ReminderLogEntry>,
}

/// `GET /api/v1/reminders?date=`: o günün hatırlatmaları (varsayılan bugün).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Reminders {
    pub date: Date,
    /// O gün gösterilecekler; vade sırasıyla.
    pub today: Vec<Reminder>,
    /// Hatırlatılmış ya da ertelenmiş, sırası sonra gelecekler (`last.next_on` > `date`).
    pub later: Vec<Reminder>,
}

/// Tekrarlayan gider şablonu: `PUT /api/v1/recurring-expenses/{id}` (`card.write` izni).
/// Peşinse kasa/banka, veresiyeyse tedarikçi (yalnızca biri); alanlar masraf fişininkilerdir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringExpenseInput {
    pub category_id: Uuid,
    pub description: String,
    #[serde(default)]
    pub payee_id: Option<Uuid>,
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    pub currency: Currency,
    /// KDV hariç tutar; fiş açılırken düzeltilebilir.
    pub net_amount: Decimal,
    #[serde(default)]
    pub vat_percent: Decimal,
    /// Sabit KDV tutarı; boşsa net × oran.
    #[serde(default)]
    pub vat_amount: Option<Decimal>,
    #[serde(default = "yes")]
    pub vat_deductible: bool,
    pub frequency: Frequency,
    /// Ayın günü (1–31); ay daha kısaysa ayın son günü.
    pub day_of_month: u8,
    /// İlk dönem bu günden sonraki ilk gider günüdür.
    pub starts_on: Date,
    #[serde(default)]
    pub ends_on: Option<Date>,
    /// Durdurulan şablon hatırlatılmaz.
    pub is_active: bool,
    #[serde(default)]
    pub notes: Option<String>,
}

fn yes() -> bool {
    true
}

/// Şablonun son açılan fişi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringExpenseLast {
    pub expense_id: Uuid,
    pub period: Date,
    pub expense_date: Date,
    pub gross_amount: Decimal,
}

/// `GET /api/v1/recurring-expenses`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringExpense {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: RecurringExpenseInput,
    pub category_name: String,
    pub payee_name: Option<String>,
    pub money_account_name: Option<String>,
    /// Fişi açılmamış ve atlanmamış ilk dönem ve giderin günü (son bir yıl içinden); kalmadıysa yok.
    pub next_period: Option<Date>,
    pub next_due: Option<Date>,
    pub last_expense: Option<RecurringExpenseLast>,
}

/// Şablonun bir döneminin masraf fişi: `POST /api/v1/recurring-expenses/{id}/expense`.
/// Fiş kaydedilince kesinleşir; aynı dönem için ikinci fiş açılmaz (iptal edilen fiş dönemi
/// boşaltır).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RecurringExpenseRun {
    /// Açılacak fişin kimliği (arayüz üretir); tekrar gelen istek ikinci fiş açmaz.
    pub expense_id: Uuid,
    /// Dönemin ilk günü.
    pub period: Date,
    pub expense_date: Date,
    /// KDV hariç tutar (ör. bu ayın elektrik faturası).
    pub net_amount: Decimal,
    pub vat_percent: Decimal,
    #[serde(default)]
    pub vat_amount: Option<Decimal>,
    #[serde(default)]
    pub document_no: Option<String>,
    #[serde(default)]
    pub notes: Option<String>,
}
