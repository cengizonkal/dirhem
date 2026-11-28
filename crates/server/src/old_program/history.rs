//! Geçiş öncesi kayıtlar: maaşlar, sigorta ve ihtiyat sandığı primleri, masraflar.
//!
//! Şirketin kuruluşundan geçiş gününe kadarki bu kayıtlar eski tarihleriyle deftere girer
//! ([`BeforeOpening`]): gider borç / açılış hesabı (`opening.equity`, 500) alacak. Ödemeleri kasa
//! ve banka açılış bakiyelerinin içindedir; kasa, banka, cari ve personel bakiyeleri değişmez.
//! Böylece kâr/zarar, gider dağılımı ve personel maliyeti raporları geçişten öncesini de gösterir.
//!
//! - Sınır geçiş günüdür: ilk açılış fişinin tarihi; açılış yazılmadıysa yedeğin alındığı günün
//!   ertesi. O gün ve sonrası Dirhem'e aittir: aktarılmaz, "Kontrol edin" listesinde çıkar.
//! - Maaş: ödenmiş aylar, ayın son günü tarihiyle (`payroll_accruals`). O ay için yazılmış maaş
//!   varsa (Dirhem'de ya da önceki aktarımda) eklenmez.
//! - Prim: ödenmiş kayıtlar, dönemin son günü tarihiyle; kuruma göre "Sosyal sigorta primleri" ya
//!   da "İhtiyat sandığı primleri" (ikisi de personel maliyeti). Personel, dönem ve kurum aynıysa
//!   ikinci kez eklenmez; eski program prim kayıtlarını yeniden numaraladığı için kimliğe
//!   bakılmaz.
//! - Masraf: iptal edilmemiş kayıtlar. Eski kategori Dirhem kategorisine eşlenir; Dirhem'de yoksa
//!   açılır. Tutar KDV ayrılmadan gidere yazılır. Ödenmemiş görünenler de girer: hâlâ borçsa
//!   açılışın açık kalemlerinde ayrıca girilir (500 borç / 320 alacak), sonuç doğru olur.

use std::collections::{HashMap, HashSet};

use dirhem_domain::posting::{AccountRef, BeforeOpening, Post, RuleKey, Side};
use dirhem_domain::{Currency, DocumentRates, format};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::{Date, Duration};
use uuid::Uuid;

use super::source::{Expense, Premium, Salary};
use super::{Import, fold, link, links, round2, section};
use crate::cash::{internal, money};
use crate::error::ApiError;
use crate::payroll::{month_end, month_label};
use crate::{ledger, settings};

/// Masraf ve prim fişinin kaynak türü (`expenses.rs` ile aynı).
const EXPENSE: &str = "expense";
const ACCRUAL: &str = "payroll_accrual";
const NOTE: &str = "Eski programdan aktarıldı. Geçiş öncesi kaydıdır: ödemesi açılış \
                    bakiyelerindedir.";
/// Listeyi uzatmamak için notta gösterilen en çok kayıt.
const SHOWN: usize = 12;

/// Hangi kayıtların deftere gireceği.
#[derive(Clone, Copy)]
struct Window {
    /// Bu günden önceki kayıtlar girer.
    until: Date,
    /// Geçiş günü yazıldıysa; yoksa sınır yedeğin günüdür.
    opening: Option<Date>,
    /// Dönem kilidi: bu gün ve öncesine kayıt atılmaz.
    lock: Option<Date>,
}

impl Window {
    fn admits(&self, date: Date) -> Result<(), Refusal> {
        if date >= self.until {
            return Err(Refusal::Later);
        }
        if self.lock.is_some_and(|lock| date <= lock) {
            return Err(Refusal::Locked);
        }
        Ok(())
    }
}

enum Refusal {
    Later,
    Locked,
}

fn refused(refusal: Refusal, later: &mut Left, locked: &mut Left, label: String) {
    match refusal {
        Refusal::Later => later.push(label),
        Refusal::Locked => locked.push(label),
    }
}

#[derive(Clone)]
struct Category {
    id: Uuid,
    name: String,
    account_id: Uuid,
}

/// Defterde yazılacak geçiş öncesi masrafı.
struct PriorExpense {
    date: Date,
    category: Category,
    description: String,
    document_no: Option<String>,
    currency: Currency,
    amount: Decimal,
    notes: String,
}

/// Aktarılmayan kayıtların listesi; notta ilk [`SHOWN`] tanesi yazar.
#[derive(Default)]
struct Left(Vec<String>);

impl Left {
    fn push(&mut self, label: impl Into<String>) {
        self.0.push(label.into());
    }

    fn text(&self) -> String {
        let mut text = self
            .0
            .iter()
            .take(SHOWN)
            .cloned()
            .collect::<Vec<_>>()
            .join(", ");
        if self.0.len() > SHOWN {
            text.push_str(&format!(" ve {} kayıt daha", self.0.len() - SHOWN));
        }
        text
    }
}

/// Eski programın masraf kategorisinin Dirhem karşılığı: kategori adı ve Dirhem'de yoksa açılırken
/// kullanılacak hesap (770 genel yönetim, 760 pazarlama). Dirhem'de aynı adlı kategori varsa onun
/// hesabı geçerlidir.
pub fn category_for(old: &str) -> (&'static str, &'static str) {
    let folded = fold(old);
    let has = |words: &[&str]| words.iter().any(|word| folded.contains(word));
    if has(&["arac", "benzin", "mazot", "yakit"]) {
        ("Araç", "760")
    } else if has(&["kira"]) {
        ("Kira", "770")
    } else if has(&["elektronik", "ofis", "kirtasiye", "yardimci malzeme"]) {
        ("Ofis", "770")
    } else if has(&["elektrik", "isinma", "aydinlatma"]) {
        ("Elektrik", "770")
    } else if has(&["temsil", "agirlama"]) {
        ("Temsil ve ağırlama", "760")
    } else if has(&["yemek", "gida"]) {
        ("Yemek", "770")
    } else if has(&["bakim", "onarim", "tamir", "bina"]) {
        ("Tamir ve bakım", "770")
    } else if has(&["vergi", "harc"]) {
        ("Vergi, resim ve harçlar", "770")
    } else if has(&["telefon", "internet"]) {
        ("Telefon ve internet", "770")
    } else if has(&["muhasebe", "murakabe", "musavir"]) {
        ("Muhasebe ve müşavirlik", "770")
    } else if has(&["meslek oda", "aidat"]) {
        ("Meslek odası aidatları", "770")
    } else if has(&["reklam", "tanitim", "pazarlama", "organizasyon"]) {
        ("Reklam ve tanıtım", "760")
    } else if has(&["iscilik", "hizmet"]) {
        ("Dışarıdan hizmet", "770")
    } else if has(&["sigorta"]) {
        ("Sosyal sigorta primleri", "770")
    } else if has(&["banka"]) {
        ("Banka masrafları", "770")
    } else {
        ("Diğer", "770")
    }
}

impl Import<'_> {
    /// Geçiş öncesi maaş, prim ve masrafları deftere yazar.
    pub(super) async fn history(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let source = self.source;
        if source.salaries.is_empty() && source.premiums.is_empty() && source.expenses.is_empty() {
            return Ok(());
        }
        let opening: Option<Date> = sqlx::query_scalar(
            "SELECT min(e.entry_date) FROM journal_entries e
              WHERE e.source_type = 'opening' AND e.reverses_id IS NULL
                AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)",
        )
        .fetch_one(&mut *tx)
        .await?;
        let window = Window {
            until: opening.unwrap_or_else(|| {
                self.as_of()
                    .checked_add(Duration::days(1))
                    .unwrap_or(Date::MAX)
            }),
            opening,
            lock: settings::load(&self.state.db).await?.period_lock_date,
        };
        self.info(match opening {
            Some(day) => format!(
                "Maaşlar, primler ve giderler eski tarihleriyle deftere girer. Geçiş günü {}: \
                 bu gün ve sonrası aktarılmaz. Karşı hesap 500'dür: kasa, banka, cari ve personel \
                 bakiyeleri değişmez.",
                format::date(day)
            ),
            None => format!(
                "Maaşlar, primler ve giderler eski tarihleriyle deftere girer: yedeğin günü ({}) \
                 dahil. Karşı hesap 500'dür: kasa, banka, cari ve personel bakiyeleri değişmez.",
                format::date(self.as_of())
            ),
        });
        let staff = self.staff_names(tx).await?;
        self.salaries(tx, window, &staff).await?;
        self.premiums(tx, window, &staff).await?;
        self.old_expenses(tx, window).await?;
        Ok(())
    }

    /// Eski personel kimliği → Dirhem'deki kartı ve adı.
    async fn staff_names(
        &self,
        tx: &mut PgConnection,
    ) -> Result<HashMap<i64, (Uuid, String)>, ApiError> {
        let linked = links(tx, "employee").await?;
        let names: HashMap<Uuid, String> =
            sqlx::query_as::<_, (Uuid, String)>("SELECT id, name FROM parties WHERE is_employee")
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
        Ok(linked
            .into_iter()
            .filter_map(|(legacy, id)| Some((legacy, (id, names.get(&id)?.clone()))))
            .collect())
    }

    fn later_note(&mut self, window: Window, href: &str, what: &str, left: &Left, todo: &str) {
        if left.0.is_empty() {
            return;
        }
        let day = match window.opening {
            Some(day) => format!("geçiş günü ({}) ya da sonrasında", format::date(day)),
            None => "yedeğin gününden sonra".to_owned(),
        };
        self.warn(
            href,
            format!(
                "{} {what} aktarılmadı: tarihi {day}. {todo}: {}.",
                left.0.len(),
                left.text()
            ),
        );
    }

    fn locked_note(&mut self, what: &str, left: &Left) {
        if left.0.is_empty() {
            return;
        }
        self.warn(
            "/donem-sonu",
            format!(
                "Dönem kilitli olduğu için {} {what} aktarılmadı: {}.",
                left.0.len(),
                left.text()
            ),
        );
    }

    fn no_rate_note(&mut self, what: &str, left: &Left) {
        if left.0.is_empty() {
            return;
        }
        self.warn(
            "/kurlar",
            format!(
                "Kuru bulunamayan {} {what} aktarılmadı. Kurlar ekranından o günün kurunu girip \
                 yedeği yeniden yükleyin: {}.",
                left.0.len(),
                left.text()
            ),
        );
    }

    // -------------------------------------------------------------------------
    // Maaşlar
    // -------------------------------------------------------------------------

    async fn salaries(
        &mut self,
        tx: &mut PgConnection,
        window: Window,
        staff: &HashMap<i64, (Uuid, String)>,
    ) -> Result<(), ApiError> {
        let source = self.source;
        if source.salaries.is_empty() {
            return Ok(());
        }
        let mut written: HashSet<(Uuid, Date)> = sqlx::query_as::<_, (Uuid, Date)>(
            "SELECT employee_id, period FROM payroll_accruals WHERE status = 'posted'",
        )
        .fetch_all(&mut *tx)
        .await?
        .into_iter()
        .collect();
        let mut rows: Vec<&Salary> = source.salaries.iter().collect();
        rows.sort_by_key(|s| (s.period, s.staff_id, s.id));
        let mut section = section("Maaşlar");
        let (mut later, mut locked, mut unpaid, mut no_rate, mut no_card, mut other) = (
            Left::default(),
            Left::default(),
            Left::default(),
            Left::default(),
            Left::default(),
            Left::default(),
        );
        for salary in rows {
            let Some((employee, name)) = staff.get(&salary.staff_id) else {
                section.skipped += 1;
                no_card.push(format!(
                    "personel {} · {}",
                    salary.staff_id,
                    month_label(salary.period)
                ));
                continue;
            };
            let label = format!("{name} · {}", month_label(salary.period));
            if written.contains(&(*employee, salary.period)) {
                section.unchanged += 1;
                continue;
            }
            // Geçiş günü ve sonrası Dirhem'indir: ödenmiş olsun olmasın.
            let date = month_end(salary.period);
            if let Err(refusal) = window.admits(date) {
                section.skipped += 1;
                refused(refusal, &mut later, &mut locked, label);
                continue;
            }
            if !salary.paid {
                section.skipped += 1;
                unpaid.push(label);
                continue;
            }
            let amount = round2(salary.net);
            if salary.currency != "TRY" || amount <= Decimal::ZERO {
                section.skipped += 1;
                other.push(format!(
                    "{label} ({} {})",
                    format::decimal(amount, 2),
                    salary.currency
                ));
                continue;
            }
            let Some(eur) = self.prior_rate(date, Currency::Eur).await else {
                section.skipped += 1;
                no_rate.push(label);
                continue;
            };
            let entry = BeforeOpening {
                account: AccountRef::Rule(RuleKey::PayrollExpense),
                side: Side::Debit,
                rates: DocumentRates::lira(eur).map_err(internal)?,
                amount: money(amount, Currency::Try)?,
            }
            .post()
            .map_err(internal)?;
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO payroll_accruals (id, employee_id, period, net_salary, extras,
                                               currency, notes, created_by, before_opening)
                 VALUES ($1, $2, $3, $4, 0, 'TRY', $5, $6, true)",
            )
            .bind(id)
            .bind(employee)
            .bind(salary.period)
            .bind(amount)
            .bind(NOTE)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            let description = format!(
                "{} maaşı · {name} · {} TL · geçiş öncesi",
                month_label(salary.period),
                format::decimal(amount, 2)
            );
            ledger::write(
                tx,
                self.user,
                ledger::Header {
                    date,
                    description: &description,
                    source_type: ACCRUAL,
                    source_id: id,
                },
                &entry,
            )
            .await?;
            self.audit(
                tx,
                ACCRUAL,
                Some(id),
                format!("Maaş eski programdan aktarıldı: {description}"),
            )
            .await?;
            link(tx, ACCRUAL, salary.id, id).await?;
            written.insert((*employee, salary.period));
            section.added += 1;
        }
        self.later_note(
            window,
            "/personel",
            "maaş",
            &later,
            "Personel sayfasında \"Ayın maaşlarını yaz\" ile yazın",
        );
        if !unpaid.0.is_empty() {
            self.warn(
                "/personel",
                format!(
                    "Eski programda ödenmemiş {} maaş aktarılmadı. Personel sayfasında yazın ve \
                     ödeyin: {}.",
                    unpaid.0.len(),
                    unpaid.text()
                ),
            );
        }
        if !no_card.0.is_empty() {
            self.warn(
                "/personel",
                format!(
                    "Personel kartı bulunamayan {} maaş aktarılmadı: {}.",
                    no_card.0.len(),
                    no_card.text()
                ),
            );
        }
        if !other.0.is_empty() {
            self.warn(
                "/personel",
                format!(
                    "TL olmayan ya da tutarı sıfır {} maaş aktarılmadı (Dirhem'de maaş TL yazılır): \
                     {}.",
                    other.0.len(),
                    other.text()
                ),
            );
        }
        self.locked_note("maaş", &locked);
        self.no_rate_note("maaş", &no_rate);
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Sigorta ve ihtiyat sandığı primleri
    // -------------------------------------------------------------------------

    async fn premiums(
        &mut self,
        tx: &mut PgConnection,
        window: Window,
        staff: &HashMap<i64, (Uuid, String)>,
    ) -> Result<(), ApiError> {
        let source = self.source;
        if source.premiums.is_empty() {
            return Ok(());
        }
        let social = self
            .category(tx, "Sosyal sigorta primleri", "770", true)
            .await?;
        let fund = self
            .category_with_account(tx, "İhtiyat sandığı primleri", social.account_id, true)
            .await?;
        let mut rows: Vec<&Premium> = source.premiums.iter().collect();
        rows.sort_by(|a, b| {
            (a.period, a.staff_id, fold(&a.institution), a.id).cmp(&(
                b.period,
                b.staff_id,
                fold(&b.institution),
                b.id,
            ))
        });
        let mut section = section("Sigorta ve ihtiyat sandığı");
        let (mut later, mut locked, mut unpaid, mut no_rate, mut no_card) = (
            Left::default(),
            Left::default(),
            Left::default(),
            Left::default(),
            Left::default(),
        );
        for premium in rows {
            let Some((_, name)) = staff.get(&premium.staff_id) else {
                section.skipped += 1;
                no_card.push(format!(
                    "personel {} · {} · {}",
                    premium.staff_id,
                    premium.institution,
                    month_label(premium.period)
                ));
                continue;
            };
            let institution = fold(&premium.institution);
            let category = if institution.contains("ihtiyat") {
                fund.clone()
            } else {
                social.clone()
            };
            let description = format!(
                "{} · {name} · {}",
                premium.institution,
                month_label(premium.period)
            );
            // Eşleme kimlikle değil, personel, dönem ve kurumla: eski program prim kayıtlarını
            // yeniden numaralıyor (aynı kimlik başka yedekte başka bir ayın primi olabilir).
            if self.same_expense(tx, category.id, &description).await? {
                section.unchanged += 1;
                continue;
            }
            let date = month_end(premium.period);
            let paid_on = premium.paid_on.map_or(date, |day| day.max(date));
            if let Err(refusal) = window.admits(paid_on).and(window.admits(date)) {
                section.skipped += 1;
                refused(refusal, &mut later, &mut locked, description);
                continue;
            }
            if !premium.paid {
                section.skipped += 1;
                unpaid.push(description);
                continue;
            }
            let Ok(currency) = premium.currency.parse::<Currency>() else {
                section.skipped += 1;
                no_rate.push(description);
                continue;
            };
            let amount = round2(premium.total);
            if amount <= Decimal::ZERO {
                section.skipped += 1;
                continue;
            }
            let mut notes = vec![NOTE.to_owned()];
            if let Some(day) = premium.paid_on {
                notes.push(format!("Ödeme günü {}.", format::date(day)));
            }
            let written = self
                .write_expense(
                    tx,
                    PriorExpense {
                        date,
                        category,
                        description: description.clone(),
                        document_no: premium.reference.clone(),
                        currency,
                        amount,
                        notes: notes.join(" "),
                    },
                )
                .await?;
            let Some(id) = written else {
                section.skipped += 1;
                no_rate.push(description);
                continue;
            };
            link(tx, "premium", premium.id, id).await?;
            section.added += 1;
        }
        self.later_note(
            window,
            "/giderler",
            "prim",
            &later,
            "Giderler sayfasında ödendiği hesapla girin",
        );
        if !unpaid.0.is_empty() {
            self.warn(
                "/giderler",
                format!(
                    "Eski programda ödenmemiş {} prim aktarılmadı. Ödeyince Giderler sayfasında \
                     girin: {}.",
                    unpaid.0.len(),
                    unpaid.text()
                ),
            );
        }
        if !no_card.0.is_empty() {
            self.warn(
                "/personel",
                format!(
                    "Personel kartı bulunamayan {} prim aktarılmadı: {}.",
                    no_card.0.len(),
                    no_card.text()
                ),
            );
        }
        self.locked_note("prim", &locked);
        self.no_rate_note("prim", &no_rate);
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Masraflar
    // -------------------------------------------------------------------------

    async fn old_expenses(
        &mut self,
        tx: &mut PgConnection,
        window: Window,
    ) -> Result<(), ApiError> {
        let source = self.source;
        if source.expenses.is_empty() {
            return Ok(());
        }
        let linked = links(tx, EXPENSE).await?;
        let mut rows: Vec<&Expense> = source.expenses.iter().collect();
        rows.sort_by_key(|e| (e.date, e.id));
        let mut section = section("Giderler");
        let mut categories: HashMap<&'static str, Category> = HashMap::new();
        let (mut later, mut locked, mut no_rate) =
            (Left::default(), Left::default(), Left::default());
        let mut cancelled = 0;
        let mut unpaid: Vec<(Currency, Decimal)> = Vec::new();
        let mut unpaid_count = 0;
        let mut converted = Vec::new();
        for expense in rows {
            let label = format!(
                "{} · {} · {} {}",
                format::date(expense.date),
                expense.payee.as_deref().unwrap_or(&expense.category),
                format::decimal(round2(expense.amount), 2),
                expense.currency
            );
            if let Some(id) = linked.get(&expense.id)
                && self.expense_exists(tx, *id).await?
            {
                section.unchanged += 1;
                continue;
            }
            if expense.cancelled {
                section.skipped += 1;
                cancelled += 1;
                continue;
            }
            if let Err(refusal) = window.admits(expense.date) {
                section.skipped += 1;
                refused(refusal, &mut later, &mut locked, label);
                continue;
            }
            let original = round2(expense.amount);
            if original <= Decimal::ZERO {
                section.skipped += 1;
                continue;
            }
            // Dirhem'in tanımadığı para birimi (ör. GBP) eski programın kuruyla TL'ye çevrilir.
            let (currency, amount, conversion) = match expense.currency.parse::<Currency>() {
                Ok(currency) => (currency, original, None),
                Err(_) => match self.old_rate(expense.date, &expense.currency) {
                    Some((day, rate)) => {
                        let rate_text = format::decimal(rate, rate.normalize().scale());
                        let text = format!(
                            "{} {} × {rate_text} = {} TL ({} kuru)",
                            format::decimal(original, 2),
                            expense.currency,
                            format::decimal(round2(original * rate), 2),
                            format::date(day)
                        );
                        (Currency::Try, round2(original * rate), Some(text))
                    }
                    None => {
                        section.skipped += 1;
                        no_rate.push(label);
                        continue;
                    }
                },
            };
            let (name, code) = category_for(&expense.category);
            let category = match categories.get(name) {
                Some(category) => category.clone(),
                None => {
                    let category = self.category(tx, name, code, false).await?;
                    categories.insert(name, category.clone());
                    category
                }
            };
            let mut notes = vec![format!(
                "{NOTE} Eski gider no {}, kategori \"{}\".",
                expense.id, expense.category
            )];
            if let Some(text) = &conversion {
                notes.push(format!("Eski programın kuruyla çevrildi: {text}."));
            }
            if let Some(text) = &expense.description {
                notes.push(text.clone());
            }
            if let Some(text) = &expense.notes {
                notes.push(text.clone());
            }
            let description = expense
                .payee
                .clone()
                .or_else(|| {
                    expense
                        .description
                        .clone()
                        .filter(|text| text.chars().count() <= 80)
                })
                .unwrap_or_else(|| expense.category.clone());
            let written = self
                .write_expense(
                    tx,
                    PriorExpense {
                        date: expense.date,
                        category,
                        description: description.chars().take(200).collect(),
                        document_no: expense
                            .doc_no
                            .as_ref()
                            .map(|no| no.chars().take(50).collect()),
                        currency,
                        amount,
                        notes: notes.join(" "),
                    },
                )
                .await?;
            let Some(id) = written else {
                section.skipped += 1;
                no_rate.push(label);
                continue;
            };
            link(tx, EXPENSE, expense.id, id).await?;
            section.added += 1;
            if let Some(text) = conversion {
                converted.push(format!("{} · {text}", format::date(expense.date)));
            }
            if expense.amount - expense.paid > Decimal::new(1, 2) {
                unpaid_count += 1;
                // Açık kalan, deftere yazılan para biriminde (çevrildiyse TL).
                let open = round2(amount * (expense.amount - expense.paid) / expense.amount);
                match unpaid.iter_mut().find(|(c, _)| *c == currency) {
                    Some((_, sum)) => *sum += open,
                    None => unpaid.push((currency, open)),
                }
            }
        }
        if cancelled > 0 {
            self.info(format!(
                "Eski programda iptal edilmiş {cancelled} gider aktarılmadı."
            ));
        }
        for text in converted {
            self.info(format!(
                "Dirhem'de olmayan para birimindeki gider eski programın kuruyla TL'ye \
                 çevrildi: {text}."
            ));
        }
        if unpaid_count > 0 {
            let total = unpaid
                .iter()
                .map(|(currency, sum)| format!("{} {currency}", format::decimal(*sum, 2)))
                .collect::<Vec<_>>()
                .join(" · ");
            self.warn(
                "/acilis",
                format!(
                    "{unpaid_count} gider eski programda ödenmemiş görünüyor ({total}). Bunlar \
                     da deftere girdi. Hâlâ borçsanız açılışın açık kalemlerine ekleyin."
                ),
            );
        }
        self.later_note(
            window,
            "/giderler",
            "gider",
            &later,
            "Giderler sayfasında girin",
        );
        self.locked_note("gider", &locked);
        self.no_rate_note("gider", &no_rate);
        self.sections.push(section);
        Ok(())
    }

    /// Eski programın kuru: o gün ya da önceki en yakın gün; yoksa sonraki ilk gün.
    fn old_rate(&self, date: Date, code: &str) -> Option<(Date, Decimal)> {
        let code = code.to_uppercase();
        let rates = &self.source.rates;
        rates
            .range(..=(date, "~".to_owned()))
            .rev()
            .find(|((_, c), _)| *c == code)
            .or_else(|| {
                rates
                    .range((date, String::new())..)
                    .find(|((_, c), _)| *c == code)
            })
            .map(|((day, _), rate)| (*day, *rate))
    }

    /// Belgenin kuru: Dirhem'deki ya da eski programdaki; o gün ve öncesinde yoksa eski
    /// programın sonraki ilk kuru (ilk ayların kuru eksik olabilir).
    async fn prior_rate(&self, date: Date, currency: Currency) -> Option<Decimal> {
        if let Some(rate) = self.rate(date, currency).await {
            return Some(rate);
        }
        self.old_rate(date, currency.code()).map(|(_, rate)| rate)
    }

    async fn expense_exists(&self, tx: &mut PgConnection, id: Uuid) -> Result<bool, ApiError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM expenses WHERE id = $1 AND status <> 'cancelled')",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?)
    }

    /// Aynı kategoride aynı açıklamalı geçiş öncesi masrafı (ör. aynı ayın primi) var mı.
    async fn same_expense(
        &self,
        tx: &mut PgConnection,
        category: Uuid,
        description: &str,
    ) -> Result<bool, ApiError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM expenses
                             WHERE before_opening AND status <> 'cancelled'
                               AND category_id = $1 AND description = $2)",
        )
        .bind(category)
        .bind(description)
        .fetch_one(&mut *tx)
        .await?)
    }

    /// Adı aynı olan kategori (büyük/küçük harf ve Türkçe harf farkı sayılmaz); yoksa verilen
    /// hesapla açılır.
    async fn category(
        &mut self,
        tx: &mut PgConnection,
        name: &str,
        code: &str,
        personnel_cost: bool,
    ) -> Result<Category, ApiError> {
        if let Some(found) = self.find_category(tx, name).await? {
            return Ok(found);
        }
        let account: Uuid = sqlx::query_scalar(
            "SELECT coalesce((SELECT id FROM accounts WHERE code = $1),
                             (SELECT account_id FROM posting_rules WHERE rule_key = $2))",
        )
        .bind(code)
        .bind(RuleKey::PayrollExpense.as_str())
        .fetch_one(&mut *tx)
        .await?;
        self.category_with_account(tx, name, account, personnel_cost)
            .await
    }

    async fn category_with_account(
        &mut self,
        tx: &mut PgConnection,
        name: &str,
        account_id: Uuid,
        personnel_cost: bool,
    ) -> Result<Category, ApiError> {
        if let Some(found) = self.find_category(tx, name).await? {
            return Ok(found);
        }
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO expense_categories (id, name, account_id, personnel_cost)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(id)
        .bind(name)
        .bind(account_id)
        .bind(personnel_cost)
        .execute(&mut *tx)
        .await?;
        let code: String = sqlx::query_scalar("SELECT code FROM accounts WHERE id = $1")
            .bind(account_id)
            .fetch_one(&mut *tx)
            .await?;
        self.audit(
            tx,
            "expense_category",
            Some(id),
            format!("Gider kategorisi eski programdan açıldı: {name} ({code})"),
        )
        .await?;
        self.info(format!(
            "\"{name}\" gider kategorisi açıldı (hesap {code}). Hesabı Giderler → Kategoriler'de \
             değiştirebilirsiniz."
        ));
        Ok(Category {
            id,
            name: name.to_owned(),
            account_id,
        })
    }

    async fn find_category(
        &self,
        tx: &mut PgConnection,
        name: &str,
    ) -> Result<Option<Category>, ApiError> {
        let all: Vec<(Uuid, String, Uuid)> =
            sqlx::query_as("SELECT id, name, account_id FROM expense_categories ORDER BY name")
                .fetch_all(&mut *tx)
                .await?;
        Ok(all
            .into_iter()
            .find(|(_, other, _)| fold(other) == fold(name))
            .map(|(id, name, account_id)| Category {
                id,
                name,
                account_id,
            }))
    }

    /// Geçiş öncesi masrafını yazar; kuru bulunamazsa `None`.
    async fn write_expense(
        &mut self,
        tx: &mut PgConnection,
        expense: PriorExpense,
    ) -> Result<Option<Uuid>, ApiError> {
        let (Some(rate), Some(eur)) = (
            self.prior_rate(expense.date, expense.currency).await,
            self.prior_rate(expense.date, Currency::Eur).await,
        ) else {
            return Ok(None);
        };
        let rates = DocumentRates::new(expense.currency, rate, eur).map_err(internal)?;
        let entry = BeforeOpening {
            account: AccountRef::Account(expense.category.account_id),
            side: Side::Debit,
            rates,
            amount: money(expense.amount, expense.currency)?,
        }
        .post()
        .map_err(internal)?;
        let amounts = entry.lines()[0].amounts();
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO expenses (id, status, expense_date, category_id, description, document_no,
                                   currency, net_amount, vat_percent, vat_amount, gross_amount,
                                   rate_try, eur_rate_try, gross_try, gross_eur, vat_deductible,
                                   notes, created_by, before_opening)
             VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, 0, 0, $7, $8, $9, $10, $11, true, $12,
                     $13, true)",
        )
        .bind(id)
        .bind(expense.date)
        .bind(expense.category.id)
        .bind(&expense.description)
        .bind(&expense.document_no)
        .bind(expense.currency.code())
        .bind(expense.amount)
        .bind(rates.rate_try())
        .bind(rates.eur_rate_try())
        .bind(amounts.try_amount.amount())
        .bind(amounts.eur_amount.amount())
        .bind(&expense.notes)
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        let description = format!(
            "Masraf ({}): {} · {} {} · geçiş öncesi",
            expense.category.name,
            expense.description,
            format::decimal(expense.amount, 2),
            expense.currency
        );
        ledger::write(
            tx,
            self.user,
            ledger::Header {
                date: expense.date,
                description: &description,
                source_type: EXPENSE,
                source_id: id,
            },
            &entry,
        )
        .await?;
        self.audit(
            tx,
            EXPENSE,
            Some(id),
            format!("Masraf eski programdan aktarıldı: {description}"),
        )
        .await?;
        Ok(Some(id))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn old_categories_map_to_a_few_dirhem_categories() {
        for (old, new) in [
            ("Benzin / Yakıt", "Araç"),
            ("BENZİN", "Araç"),
            ("Araç Bakım ve Onarım Giderleri", "Araç"),
            ("Bina Bakım ve Onarım Giderleri", "Tamir ve bakım"),
            ("bina gider", "Tamir ve bakım"),
            ("Demirbaş Bakım ve Onarım Giderleri", "Tamir ve bakım"),
            ("Ofis Giderleri", "Ofis"),
            ("KIRTASIYE", "Ofis"),
            ("elektronik eşya", "Ofis"),
            (
                "Elektrik Su, Isınma, Aydınlatma, Han/Apt.Yönetim Giderleri",
                "Elektrik",
            ),
            ("gıda", "Yemek"),
            ("Temsil ve Ağırlama Giderleri", "Temsil ve ağırlama"),
            ("Vergi / Harç", "Vergi, resim ve harçlar"),
            ("Cep Telefonu Giderleri", "Telefon ve internet"),
            ("Muhasebe ve Murakabe Giderleri", "Muhasebe ve müşavirlik"),
            ("Meslek Odaları Giderleri", "Meslek odası aidatları"),
            (
                "Reklam, Tanıtım ve Organizasyon Giderleri",
                "Reklam ve tanıtım",
            ),
            (
                "Dışardan Sağlanan İşçilik ve Hizmet Alım Giderleri",
                "Dışarıdan hizmet",
            ),
            ("Kira", "Kira"),
            ("Diğer Giderler", "Diğer"),
        ] {
            assert_eq!(category_for(old).0, new, "{old}");
        }
    }
}
