//! Geçiş öncesi kayıtlar: geçmiş satışlar ve geçmiş giderler (maaş ve primler dahil).
//!
//! Kayıtlar eski tarihleriyle deftere girer, karşı hesap açılış hesabıdır (`opening.equity`):
//! kasa, banka, cari ve stok bakiyeleri değişmez; kâr/zarar ve gider raporları geçişten öncesini
//! de gösterir. Eski programdan aktarımdaki kuralların aynısı (`old_program::history`).
//!
//! - Geçmiş satış (Bilgi: "Geçmiş satışlar deftere" evet): iptal edilmemiş geçmiş fatura KDV
//!   hariç tutarıyla 600 alacak / açılış hesabı borç. Satılan malın maliyeti 621 borç / açılış
//!   hesabı alacak: kalemin birim maliyetinden; maliyeti olmayan malın payına oran uygulanır
//!   (Bilgi: "Maliyet oranı", yoksa dosyada maliyeti bilinen kalemlerden). Hizmetin maliyeti
//!   yoktur. Tutar ya da maliyet değişirse fiş ters kayıtla kapanır ve yenisi yazılır;
//!   "hayır" yazılırsa yazılmış fişler geri alınır.
//! - Geçmiş gider: gider kategorisine; maaş personel maaşı olarak (yalnız TL); sigorta ve
//!   ihtiyat sandığı primi personel maliyeti kategorisine. Satır içeriğinin özeti
//!   `import_links`te durur: aynı satır ikinci kez yazılmaz. Sayfa doluysa sayfa geçmiş
//!   giderlerin tamamıdır: dosyadan silinen ya da değişen satırın eski kaydı iptal edilir.
//!   Tutar KDV hariçtir; KDV o dönemde ödenmiştir, deftere girmez (notta yazar).
//! - Geçmiş tahsilat ve ödemeler: salt okunur arşiv (`legacy_payments`), muhasebe kaydı yok.
//!   Cari ekstresinde devrin üstünde, geçmiş faturalarla birlikte bilgi için görünür.
//! - Geçmiş alışlar: salt okunur arşiv (`legacy_purchases`), muhasebe kaydı ve stok hareketi
//!   yok (stok ve borç açılışta, satılan malın maliyeti geçmiş satışlarda). Alış faturaları
//!   listesinde bilgi için görünür.

use std::collections::{HashMap, HashSet};

use dirhem_domain::posting::{AccountRef, BeforeOpening, Post, RuleKey, SaleBeforeOpening, Side};
use dirhem_domain::{Currency, DocumentRates, Money, format};
use rust_decimal::Decimal;
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use super::apply::{Apply, section};
use super::model::{
    ExpenseKind, PastExpense, PastInvoice, PastInvoiceLine, PastPayment, PastPurchase,
    PaymentDirection, SheetRow,
};
use super::problems::At;
use crate::error::ApiError;
use crate::ledger;
use crate::old_program::fold;
use crate::payroll::month_label;

const LEGACY_SALE: &str = "legacy_invoice";
const EXPENSE: &str = "expense";
const ACCRUAL: &str = "payroll_accrual";
const NOTE: &str = "Aktarım dosyasından. Geçiş öncesi kaydıdır: ödemesi açılış bakiyelerindedir.";

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

fn money(amount: Decimal, currency: Currency) -> Result<Money, ApiError> {
    Money::new(amount, currency).map_err(internal)
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
}

/// Dosyada maliyeti ve fiyatı bilinen kalemlerden maliyet oranı: toplam maliyet / toplam satış.
/// Birim maliyeti fiyatın %10'undan az ya da 1,5 katından çok kalem sayılmaz (birim hatası).
pub fn ratio_from_lines(lines: &[PastInvoiceLine]) -> Option<Decimal> {
    let (mut cost, mut sale) = (Decimal::ZERO, Decimal::ZERO);
    for line in lines {
        let (Some(price), Some(unit)) = (line.unit_price, line.unit_cost) else {
            continue;
        };
        if price.0 <= Decimal::ZERO || line.quantity <= 0 {
            continue;
        }
        let share = unit.0 / price.0;
        if share < Decimal::new(1, 1) || share > Decimal::new(15, 1) {
            continue;
        }
        let quantity = Decimal::from(line.quantity);
        cost += quantity * unit.0;
        sale += quantity * price.0;
    }
    (sale > Decimal::ZERO).then(|| (cost / sale).round_dp(4))
}

/// Faturanın satılan malının maliyeti (faturanın para biriminde). `service`: hizmet olan ürün
/// kodu mu.
fn invoice_cost(
    invoice: &PastInvoice,
    lines: &[&PastInvoiceLine],
    ratio: Option<Decimal>,
    service: impl Fn(&PastInvoiceLine) -> bool,
) -> Option<Decimal> {
    if lines.is_empty() {
        return ratio.map(|ratio| round2(invoice.net.0 * ratio));
    }
    let mut known = Decimal::ZERO;
    let mut unknown_value = Decimal::ZERO;
    let mut any = false;
    for line in lines {
        if service(line) {
            continue;
        }
        let quantity = Decimal::from(line.quantity);
        match (line.unit_cost, line.unit_price) {
            (Some(cost), _) => {
                known += quantity * cost.0;
                any = true;
            }
            (None, Some(price)) => unknown_value += quantity * price.0,
            (None, None) => {}
        }
    }
    let estimated = ratio.map(|ratio| unknown_value * ratio);
    if estimated.is_some() {
        any = true;
    }
    let cost = round2(known + estimated.unwrap_or_default());
    (any && cost > Decimal::ZERO).then_some(cost)
}

/// Satırın içeriğinin özeti ve sayfada kaçıncı kez geçtiği: aynı satır ikinci kez yazılmaz.
fn expense_key(expense: &PastExpense, nth: usize) -> String {
    let mut hash = Sha256::new();
    hash.update(format!(
        "{}|{}|{}|{}|{}|{:?}|{}|{}|{:?}|{}|{nth}",
        expense.record_no.as_deref().map(fold).unwrap_or_default(),
        expense.date,
        expense.kind.label(),
        expense.category.as_deref().map(fold).unwrap_or_default(),
        expense.employee.as_deref().map(fold).unwrap_or_default(),
        expense.period.map(|p| p.0),
        expense.currency.code(),
        expense.amount.0.normalize(),
        expense.vat.map(|v| v.0.normalize()),
        expense.description.as_deref().unwrap_or_default(),
    ));
    let digest: String = hash
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("h:{digest}")
}

/// Yazılmayan satırın nedeni.
enum Skip {
    /// O günün kuru yok (uyarı sayfa başında toplanır).
    NoRate,
    /// Nedeni satırın uyarısında.
    Other,
}

fn payment_key(payment: &PastPayment, nth: usize) -> String {
    let mut hash = Sha256::new();
    hash.update(format!(
        "{}|{}|{}|{}|{}|{}|{}|{nth}",
        fold(&payment.party),
        payment.date,
        payment.direction.label(),
        payment.currency.code(),
        payment.amount.0.normalize(),
        payment.doc_no.as_deref().unwrap_or_default(),
        payment.description.as_deref().unwrap_or_default(),
    ));
    let digest: String = hash
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("p:{digest}")
}

fn purchase_key(purchase: &PastPurchase, nth: usize) -> String {
    let mut hash = Sha256::new();
    hash.update(format!(
        "{}|{}|{}|{}|{}|{}|{}|{nth}",
        fold(&purchase.party),
        purchase.doc_no.as_deref().map(fold).unwrap_or_default(),
        purchase.date,
        purchase.currency.code(),
        purchase.net.0.normalize(),
        purchase.vat.map(|v| v.0.normalize()).unwrap_or_default(),
        purchase.description.as_deref().unwrap_or_default(),
    ));
    let digest: String = hash
        .finalize()
        .iter()
        .take(16)
        .map(|byte| format!("{byte:02x}"))
        .collect();
    format!("a:{digest}")
}

#[derive(Clone)]
struct Category {
    id: Uuid,
    name: String,
    account_id: Uuid,
}

impl Apply<'_> {
    /// Geçmiş satışlar ve geçmiş giderler.
    pub async fn history(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        self.past_sales(tx).await?;
        self.past_expenses(tx).await?;
        self.past_payments(tx).await?;
        self.past_purchases(tx).await
    }

    // -------------------------------------------------------------------------
    // Geçmiş tahsilat ve ödemeler (salt okunur arşiv)
    // -------------------------------------------------------------------------

    /// Dolu sayfa geçmiş tahsilat ve ödemelerin tamamıdır: dosyada olmayan arşiv satırları
    /// silinir, yeniler eklenir. Muhasebe kaydı yazılmaz.
    async fn past_payments(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let file = self.file;
        if file.past_payments.is_empty() {
            return Ok(());
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut wanted = Vec::with_capacity(file.past_payments.len());
        for payment in &file.past_payments {
            let base = payment_key(payment, 0);
            let nth = seen.entry(base).or_default();
            *nth += 1;
            wanted.push((payment_key(payment, *nth - 1), payment));
        }
        let keys: Vec<String> = wanted.iter().map(|(key, _)| key.clone()).collect();
        let removed = sqlx::query("DELETE FROM legacy_payments WHERE NOT (import_key = ANY($1))")
            .bind(&keys)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        let mut section = section("Geçmiş tahsilat ve ödemeler");
        section.updated = u32::try_from(removed).unwrap_or(u32::MAX);
        for (key, payment) in wanted {
            let party = self.party(&payment.party);
            let name = match party {
                Some(id) => {
                    sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?
                }
                None => payment.party.trim().to_owned(),
            };
            let added = sqlx::query(
                "INSERT INTO legacy_payments (id, party_id, party_name, payment_date, direction,
                                              currency, amount, doc_no, description, import_key)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)
                 ON CONFLICT (import_key) DO NOTHING",
            )
            .bind(Uuid::now_v7())
            .bind(party)
            .bind(&name)
            .bind(payment.date)
            .bind(match payment.direction {
                PaymentDirection::Collection => "in",
                PaymentDirection::Payment => "out",
            })
            .bind(payment.currency.code())
            .bind(payment.amount.0)
            .bind(crate::input::optional(payment.doc_no.clone()))
            .bind(crate::input::optional(payment.description.clone()))
            .bind(&key)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if added > 0 {
                section.added += 1;
            } else {
                section.unchanged += 1;
            }
        }
        self.sections.push(section);
        Ok(())
    }

    /// Dolu sayfa geçmiş alışların tamamıdır: dosyada olmayan arşiv satırları silinir, yeniler
    /// eklenir. Muhasebe kaydı ve stok hareketi yazılmaz.
    async fn past_purchases(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let file = self.file;
        if file.past_purchases.is_empty() {
            return Ok(());
        }
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut wanted = Vec::with_capacity(file.past_purchases.len());
        for purchase in &file.past_purchases {
            let nth = seen.entry(purchase_key(purchase, 0)).or_default();
            *nth += 1;
            wanted.push((purchase_key(purchase, *nth - 1), purchase));
        }
        let keys: Vec<String> = wanted.iter().map(|(key, _)| key.clone()).collect();
        let removed = sqlx::query("DELETE FROM legacy_purchases WHERE NOT (import_key = ANY($1))")
            .bind(&keys)
            .execute(&mut *tx)
            .await?
            .rows_affected();
        let mut section = section("Geçmiş alışlar");
        section.updated = u32::try_from(removed).unwrap_or(u32::MAX);
        for (key, purchase) in wanted {
            let party = self.party(&purchase.party);
            let name = match party {
                Some(id) => {
                    sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
                        .bind(id)
                        .fetch_one(&mut *tx)
                        .await?
                }
                None => purchase.party.trim().to_owned(),
            };
            let vat = purchase.vat.map(|v| v.0).unwrap_or_default();
            let added = sqlx::query(
                "INSERT INTO legacy_purchases (id, party_id, party_name, doc_no, purchase_date,
                                               currency, net_amount, vat_amount, gross_amount,
                                               description, import_key)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)
                 ON CONFLICT (import_key) DO NOTHING",
            )
            .bind(Uuid::now_v7())
            .bind(party)
            .bind(&name)
            .bind(crate::input::optional(purchase.doc_no.clone()))
            .bind(purchase.date)
            .bind(purchase.currency.code())
            .bind(purchase.net.0)
            .bind(vat)
            .bind(purchase.net.0 + vat)
            .bind(crate::input::optional(purchase.description.clone()))
            .bind(&key)
            .execute(&mut *tx)
            .await?
            .rows_affected();
            if added > 0 {
                section.added += 1;
            } else {
                section.unchanged += 1;
            }
        }
        self.sections.push(section);
        Ok(())
    }

    fn locked(&self, date: Date) -> bool {
        self.period_lock.is_some_and(|lock| date <= lock)
    }

    // -------------------------------------------------------------------------
    // Geçmiş satışlar
    // -------------------------------------------------------------------------

    async fn past_sales(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let file = self.file;
        let Some(post) = file.info.post_past_sales else {
            return Ok(());
        };
        if file.past_invoices.is_empty() {
            return Ok(());
        }
        let mut lines_of: HashMap<&str, Vec<&PastInvoiceLine>> = HashMap::new();
        for line in &file.past_lines {
            lines_of.entry(line.doc_no.as_str()).or_default().push(line);
        }
        let services: HashSet<String> =
            sqlx::query_scalar("SELECT code FROM products WHERE kind = 'service'")
                .fetch_all(&mut *tx)
                .await?
                .into_iter()
                .collect();
        let names: HashSet<String> = file
            .products
            .iter()
            .filter(|product| services.contains(&product.code))
            .map(|product| fold(&product.name))
            .collect();
        let is_service = |line: &PastInvoiceLine| {
            line.product
                .as_ref()
                .is_some_and(|code| services.contains(code))
                || (line.product.is_none() && names.contains(&fold(&line.product_name)))
        };
        let ratio = file
            .info
            .cost_ratio
            .map(|percent| percent.0 / Decimal::ONE_HUNDRED)
            .or_else(|| ratio_from_lines(&file.past_lines));
        let mut section = section("Geçmiş satışlar");
        let (mut no_cost, mut no_rate, mut locked) = (0, Vec::new(), Vec::new());
        for invoice in &file.past_invoices {
            let row: Option<(Uuid, Option<Decimal>, Option<Decimal>)> = sqlx::query_as(
                "SELECT i.id,
                        (SELECT sum(l.amount_orig) FROM journal_entries e
                           JOIN journal_lines l ON l.entry_id = e.id
                           JOIN posting_rules r ON r.account_id = l.account_id
                          WHERE e.source_type = $2 AND e.source_id = i.id
                            AND e.reverses_id IS NULL AND r.rule_key = 'sales.revenue'
                            AND NOT EXISTS (SELECT 1 FROM journal_entries x WHERE x.reverses_id = e.id)),
                        (SELECT sum(l.amount_orig) FROM journal_entries e
                           JOIN journal_lines l ON l.entry_id = e.id
                           JOIN posting_rules r ON r.account_id = l.account_id
                          WHERE e.source_type = $2 AND e.source_id = i.id
                            AND e.reverses_id IS NULL AND r.rule_key = 'cogs'
                            AND NOT EXISTS (SELECT 1 FROM journal_entries x WHERE x.reverses_id = e.id))
                   FROM legacy_invoices i WHERE i.legacy_no = $1",
            )
            .bind(invoice.doc_no.trim())
            .bind(LEGACY_SALE)
            .fetch_optional(&mut *tx)
            .await?;
            let Some((id, posted_revenue, posted_cost)) = row else {
                section.skipped += 1;
                continue;
            };
            let lines = lines_of
                .get(invoice.doc_no.as_str())
                .cloned()
                .unwrap_or_default();
            let cost = invoice_cost(invoice, &lines, ratio, is_service);
            let wanted =
                post && !invoice.cancelled.unwrap_or(false) && invoice.net.0 > Decimal::ZERO;
            let same = posted_revenue == Some(invoice.net.0) && posted_cost == cost;
            if posted_revenue.is_some() && wanted && same {
                section.unchanged += 1;
                continue;
            }
            if posted_revenue.is_none() && !wanted {
                continue;
            }
            if self.locked(invoice.date) {
                section.skipped += 1;
                locked.push(invoice.doc_no.clone());
                continue;
            }
            if posted_revenue.is_some() {
                ledger::reverse_source(
                    tx,
                    self.user,
                    LEGACY_SALE,
                    id,
                    &format!(
                        "Geri alındı: satış faturası {} · geçiş öncesi",
                        invoice.doc_no
                    ),
                )
                .await?;
                if !wanted {
                    section.updated += 1;
                    continue;
                }
            }
            let (Some(rate), Some(eur)) = (
                self.rate(tx, invoice.date, invoice.currency).await?,
                self.rate(tx, invoice.date, Currency::Eur).await?,
            ) else {
                section.skipped += 1;
                no_rate.push(invoice.doc_no.clone());
                continue;
            };
            // Yalnız hizmet satan faturanın maliyeti yoktur; bilinmiyor sayılmaz.
            let only_services = !lines.is_empty() && lines.iter().all(|line| is_service(line));
            if cost.is_none() && !only_services {
                no_cost += 1;
            }
            let entry = SaleBeforeOpening {
                rates: DocumentRates::new(invoice.currency, rate, eur).map_err(internal)?,
                revenue: money(invoice.net.0, invoice.currency)?,
                cost: cost.map(|cost| money(cost, invoice.currency)).transpose()?,
            }
            .post()
            .map_err(internal)?;
            ledger::write(
                tx,
                self.user,
                ledger::Header {
                    date: invoice.date,
                    description: &format!(
                        "Satış faturası {} · {} · geçiş öncesi",
                        invoice.doc_no, invoice.party
                    ),
                    source_type: LEGACY_SALE,
                    source_id: id,
                },
                &entry,
            )
            .await?;
            if posted_revenue.is_some() {
                section.updated += 1;
            } else {
                section.added += 1;
            }
        }
        if no_cost > 0 {
            self.problems.warning(
                At::sheet(PastInvoice::TITLE),
                format!(
                    "{no_cost} geçmiş satışın maliyeti bilinmiyor: kâr/zarar raporu geçiş öncesinin \
                     kârını fazla gösterir. Kalemlere birim maliyet ya da Bilgi sayfasına \
                     maliyet oranı yazın."
                ),
            );
        }
        if !no_rate.is_empty() {
            self.problems.warning(
                At::sheet(PastInvoice::TITLE),
                format!(
                    "Kuru bulunmayan {} geçmiş satış deftere yazılmadı: {}. O günlerin kurunu \
                     Kurlar sayfasına yazın.",
                    no_rate.len(),
                    no_rate.join(", ")
                ),
            );
        }
        if !locked.is_empty() {
            self.problems.warning(
                At::sheet(PastInvoice::TITLE),
                format!(
                    "Dönem kilitli olduğu için {} geçmiş satış yazılmadı: {}.",
                    locked.len(),
                    locked.join(", ")
                ),
            );
        }
        if section.added + section.updated + section.unchanged + section.skipped > 0 {
            self.sections.push(section);
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Geçmiş giderler
    // -------------------------------------------------------------------------

    async fn past_expenses(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let file = self.file;
        if file.past_expenses.is_empty() {
            return Ok(());
        }
        let existing: Vec<(String, Uuid)> =
            sqlx::query_as("SELECT key, target_id FROM import_links WHERE kind = 'past_expense'")
                .fetch_all(&mut *tx)
                .await?;
        let mut existing: HashMap<String, Uuid> = existing.into_iter().collect();
        let mut seen: HashMap<String, usize> = HashMap::new();
        let mut section = section("Geçmiş giderler");
        let mut no_rate = Vec::new();
        let mut wanted: Vec<(String, &PastExpense)> = Vec::new();
        for expense in &file.past_expenses {
            let base = expense_key(expense, 0);
            let nth = seen.entry(base).or_default();
            *nth += 1;
            wanted.push((expense_key(expense, *nth - 1), expense));
        }
        let keys: HashSet<&str> = wanted.iter().map(|(key, _)| key.as_str()).collect();
        // Dosyada artık olmayan (silinen ya da değişen) satırların kayıtları iptal edilir.
        let stale: Vec<(String, Uuid)> = existing
            .iter()
            .filter(|(key, _)| !keys.contains(key.as_str()))
            .map(|(key, id)| (key.clone(), *id))
            .collect();
        for (key, id) in stale {
            if self.cancel_past(tx, id).await? {
                section.updated += 1;
            }
            sqlx::query("DELETE FROM import_links WHERE kind = 'past_expense' AND key = $1")
                .bind(&key)
                .execute(&mut *tx)
                .await?;
            existing.remove(&key);
        }
        for (key, expense) in wanted {
            if let Some(&id) = existing.get(&key)
                && self.past_alive(tx, id).await?
            {
                section.unchanged += 1;
                continue;
            }
            if self.locked(expense.date) {
                section.skipped += 1;
                self.problems.warning(
                    At::row(PastExpense::TITLE, expense.row),
                    "Dönem kilitli. Gider yazılmadı.",
                );
                continue;
            }
            let written = match expense.kind {
                ExpenseKind::Salary => self.past_salary(tx, expense).await?,
                _ => self.past_expense(tx, expense).await?,
            };
            match written {
                Ok(id) => {
                    Self::link(tx, "past_expense", &key, id).await?;
                    section.added += 1;
                }
                Err(Skip::NoRate) => {
                    section.skipped += 1;
                    no_rate.push(expense.row.to_string());
                }
                Err(Skip::Other) => section.skipped += 1,
            }
        }
        if !no_rate.is_empty() {
            self.problems.warning(
                At::sheet(PastExpense::TITLE),
                format!(
                    "Kuru bulunmayan {} gider yazılmadı (satır {}). O günlerin kurunu Kurlar \
                     sayfasına yazın.",
                    no_rate.len(),
                    no_rate.join(", ")
                ),
            );
        }
        self.sections.push(section);
        Ok(())
    }

    /// Kayıt (masraf ya da maaş) iptal edilmemiş mi.
    async fn past_alive(&self, tx: &mut PgConnection, id: Uuid) -> Result<bool, ApiError> {
        Ok(sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM expenses WHERE id = $1 AND status <> 'cancelled')
                 OR EXISTS (SELECT 1 FROM payroll_accruals WHERE id = $1 AND status <> 'cancelled')",
        )
        .bind(id)
        .fetch_one(&mut *tx)
        .await?)
    }

    /// Dosyadan yazılmış geçmiş gideri ya da maaşı iptal eder (ters kayıt). İptal edildiyse `true`.
    async fn cancel_past(&self, tx: &mut PgConnection, id: Uuid) -> Result<bool, ApiError> {
        let reason = "Aktarım dosyasında değişti ya da silindi.";
        let expense = sqlx::query(
            "UPDATE expenses SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2,
                    cancel_reason = $3
              WHERE id = $1 AND status = 'posted'",
        )
        .bind(id)
        .bind(self.user.id)
        .bind(reason)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if expense > 0 {
            ledger::reverse_source(tx, self.user, EXPENSE, id, &format!("İptal: {reason}")).await?;
            return Ok(true);
        }
        let accrual = sqlx::query(
            "UPDATE payroll_accruals SET status = 'cancelled', cancelled_at = now(),
                    cancelled_by = $2, cancel_reason = $3
              WHERE id = $1 AND status = 'posted'",
        )
        .bind(id)
        .bind(self.user.id)
        .bind(reason)
        .execute(&mut *tx)
        .await?
        .rows_affected();
        if accrual > 0 {
            ledger::reverse_source(tx, self.user, ACCRUAL, id, &format!("İptal: {reason}")).await?;
            return Ok(true);
        }
        Ok(false)
    }

    async fn find_category(
        &self,
        tx: &mut PgConnection,
        name: &str,
    ) -> Result<Option<Category>, ApiError> {
        let all: Vec<(Uuid, String, Uuid)> =
            sqlx::query_as("SELECT id, name, account_id FROM expense_categories")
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

    /// Adı aynı kategori; yoksa genel yönetim giderleri (770) ile açılır.
    async fn category(
        &mut self,
        tx: &mut PgConnection,
        name: &str,
        personnel_cost: bool,
    ) -> Result<Category, ApiError> {
        if let Some(found) = self.find_category(tx, name).await? {
            return Ok(found);
        }
        let account_id: Uuid = sqlx::query_scalar(
            "SELECT coalesce((SELECT id FROM accounts WHERE code = '770'),
                             (SELECT account_id FROM posting_rules WHERE rule_key = $1))",
        )
        .bind(RuleKey::PayrollExpense.as_str())
        .fetch_one(&mut *tx)
        .await?;
        let id = Uuid::now_v7();
        // Personel maliyeti kategorisi primdir: KDV'sizdir, oranı %0 açılır.
        sqlx::query(
            "INSERT INTO expense_categories (id, name, account_id, personnel_cost, vat_percent)
             VALUES ($1, $2, $3, $4, CASE WHEN $4 THEN 0 END)",
        )
        .bind(id)
        .bind(name.trim())
        .bind(account_id)
        .bind(personnel_cost)
        .execute(&mut *tx)
        .await?;
        self.problems.warning(
            At::sheet(PastExpense::TITLE),
            format!(
                "\"{}\" gider kategorisi Dirhem'de yoktu ve açıldı (hesap 770). Hesabı \
                 Giderler → Kategoriler'de değiştirebilirsiniz.",
                name.trim()
            ),
        );
        Ok(Category {
            id,
            name: name.trim().to_owned(),
            account_id,
        })
    }

    /// Gider ya da prim: masraf fişi olarak.
    async fn past_expense(
        &mut self,
        tx: &mut PgConnection,
        expense: &PastExpense,
    ) -> Result<Result<Uuid, Skip>, ApiError> {
        let (category, description) = match expense.kind {
            ExpenseKind::Expense => {
                let name = expense
                    .category
                    .clone()
                    .unwrap_or_else(|| "Diğer".to_owned());
                let category = self.category(tx, &name, false).await?;
                let description = expense
                    .description
                    .clone()
                    .unwrap_or_else(|| category.name.clone());
                (category, description)
            }
            ExpenseKind::SocialSecurity | ExpenseKind::Provident => {
                let name = if expense.kind == ExpenseKind::Provident {
                    "İhtiyat sandığı primleri"
                } else {
                    "Sosyal sigorta primleri"
                };
                let category = self.category(tx, name, true).await?;
                let who = expense.employee.clone().unwrap_or_default();
                let period = expense.period.map(|p| month_label(p.0)).unwrap_or_default();
                let mut description = format!("{} · {who} · {period}", expense.kind.label());
                if let Some(text) = &expense.description {
                    description.push_str(&format!(" · {text}"));
                }
                (category, description)
            }
            ExpenseKind::Salary => unreachable!("maaş past_salary ile yazılır"),
        };
        let (Some(rate), Some(eur)) = (
            self.rate(tx, expense.date, expense.currency).await?,
            self.rate(tx, expense.date, Currency::Eur).await?,
        ) else {
            return Ok(Err(Skip::NoRate));
        };
        let rates = DocumentRates::new(expense.currency, rate, eur).map_err(internal)?;
        let amount = expense.amount.0;
        let entry = BeforeOpening {
            account: AccountRef::Account(category.account_id),
            side: Side::Debit,
            rates,
            amount: money(amount, expense.currency)?,
        }
        .post()
        .map_err(internal)?;
        let amounts = entry.lines()[0].amounts();
        // Primin personeli (`expenses.employee_id`): fiş personelin sayfasında da görünür.
        let employee = match expense.kind {
            ExpenseKind::SocialSecurity | ExpenseKind::Provident => expense
                .employee
                .as_deref()
                .and_then(|text| self.employee(text)),
            ExpenseKind::Expense | ExpenseKind::Salary => None,
        };
        let mut notes = NOTE.to_owned();
        if let Some(vat) = expense.vat.filter(|vat| !vat.0.is_zero()) {
            notes.push_str(&format!(
                " KDV {} {} o dönemde ödendi; deftere yazılmadı.",
                format::decimal(vat.0, 2),
                expense.currency.code()
            ));
        }
        let id = Uuid::now_v7();
        sqlx::query(
            "INSERT INTO expenses (id, status, expense_date, category_id, description, document_no,
                                   currency, net_amount, vat_percent, vat_amount, gross_amount,
                                   rate_try, eur_rate_try, gross_try, gross_eur, vat_deductible,
                                   notes, created_by, before_opening, employee_id)
             VALUES ($1, 'posted', $2, $3, $4, $5, $6, $7, 0, 0, $7, $8, $9, $10, $11, true, $12,
                     $13, true, $14)",
        )
        .bind(id)
        .bind(expense.date)
        .bind(category.id)
        .bind(&description)
        .bind(crate::input::optional(expense.record_no.clone()))
        .bind(expense.currency.code())
        .bind(amount)
        .bind(rates.rate_try())
        .bind(rates.eur_rate_try())
        .bind(amounts.try_amount.amount())
        .bind(amounts.eur_amount.amount())
        .bind(&notes)
        .bind(self.user.id)
        .bind(employee)
        .execute(&mut *tx)
        .await?;
        ledger::write(
            tx,
            self.user,
            ledger::Header {
                date: expense.date,
                description: &format!(
                    "Masraf ({}): {description} · {} {} · geçiş öncesi",
                    category.name,
                    format::decimal(amount, 2),
                    expense.currency.code()
                ),
                source_type: EXPENSE,
                source_id: id,
            },
            &entry,
        )
        .await?;
        Ok(Ok(id))
    }

    /// Maaş: personelin o ayın maaşı (TL).
    async fn past_salary(
        &mut self,
        tx: &mut PgConnection,
        expense: &PastExpense,
    ) -> Result<Result<Uuid, Skip>, ApiError> {
        let at = At::row(PastExpense::TITLE, expense.row);
        let (Some(employee), Some(period)) = (
            expense
                .employee
                .as_deref()
                .and_then(|text| self.employee(text)),
            expense.period,
        ) else {
            return Ok(Err(Skip::Other));
        };
        if expense.currency != Currency::Try {
            self.problems
                .warning(at, "Dirhem'de maaş TL yazılır. Bu maaş yazılmadı.");
            return Ok(Err(Skip::Other));
        }
        let taken: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM payroll_accruals
                             WHERE employee_id = $1 AND period = $2 AND status = 'posted')",
        )
        .bind(employee)
        .bind(period.0)
        .fetch_one(&mut *tx)
        .await?;
        if taken {
            self.problems.warning(
                at,
                format!(
                    "Personelin {} maaşı Dirhem'de zaten yazılı. Bu satır yazılmadı.",
                    month_label(period.0)
                ),
            );
            return Ok(Err(Skip::Other));
        }
        let Some(eur) = self.rate(tx, expense.date, Currency::Eur).await? else {
            return Ok(Err(Skip::NoRate));
        };
        let amount = expense.amount.0;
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
            "INSERT INTO payroll_accruals (id, employee_id, period, net_salary, extras, currency,
                                           notes, created_by, before_opening)
             VALUES ($1, $2, $3, $4, 0, 'TRY', $5, $6, true)",
        )
        .bind(id)
        .bind(employee)
        .bind(period.0)
        .bind(amount)
        .bind(NOTE)
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        let who: String = sqlx::query_scalar("SELECT name FROM parties WHERE id = $1")
            .bind(employee)
            .fetch_one(&mut *tx)
            .await?;
        ledger::write(
            tx,
            self.user,
            ledger::Header {
                date: expense.date,
                description: &format!(
                    "{} maaşı · {who} · {} TL · geçiş öncesi",
                    month_label(period.0),
                    format::decimal(amount, 2)
                ),
                source_type: ACCRUAL,
                source_id: id,
            },
            &entry,
        )
        .await?;
        Ok(Ok(id))
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::super::cells::{Money as Amount, Price};
    use super::*;

    fn line(price: Decimal, cost: Option<Decimal>, quantity: i32) -> PastInvoiceLine {
        PastInvoiceLine {
            row: 2,
            doc_no: "F-1".to_owned(),
            product: None,
            product_name: "Ürün".to_owned(),
            quantity,
            unit_price: Some(Price(price)),
            vat: None,
            unit_cost: cost.map(Price),
        }
    }

    #[test]
    fn the_ratio_comes_from_lines_with_both_price_and_cost() {
        let lines = vec![
            line(dec!(10), Some(dec!(6)), 2),
            line(dec!(20), Some(dec!(14)), 1),
            // Birim hatası: sayılmaz.
            line(dec!(10), Some(dec!(500)), 1),
            line(dec!(10), None, 5),
        ];
        // (12 + 14) / (20 + 20)
        assert_eq!(ratio_from_lines(&lines), Some(dec!(0.65)));
        assert_eq!(ratio_from_lines(&[line(dec!(10), None, 1)]), None);
    }

    #[test]
    fn the_cost_uses_known_unit_costs_and_the_ratio_for_the_rest() {
        let invoice = PastInvoice {
            row: 2,
            doc_no: "F-1".to_owned(),
            form_no: None,
            party: "C".to_owned(),
            date: Date::MIN,
            currency: Currency::Eur,
            net: Amount(dec!(100)),
            vat: Amount(dec!(0)),
            gross: None,
            cancelled: None,
            cancel_reason: None,
        };
        let known = line(dec!(10), Some(dec!(4)), 3);
        let unknown = line(dec!(20), None, 2);
        let lines = vec![&known, &unknown];
        let goods = |_: &PastInvoiceLine| false;
        // 3 × 4 + 2 × 20 × 0,5
        assert_eq!(
            invoice_cost(&invoice, &lines, Some(dec!(0.5)), goods),
            Some(dec!(32))
        );
        assert_eq!(invoice_cost(&invoice, &lines, None, goods), Some(dec!(12)));
        // Kalemsiz fatura: satış × oran.
        assert_eq!(
            invoice_cost(&invoice, &[], Some(dec!(0.6)), goods),
            Some(dec!(60))
        );
        assert_eq!(invoice_cost(&invoice, &[], None, goods), None);
        // Hizmetin maliyeti yok.
        assert_eq!(
            invoice_cost(&invoice, &[&unknown], Some(dec!(0.5)), |_| true),
            None
        );
    }
}
