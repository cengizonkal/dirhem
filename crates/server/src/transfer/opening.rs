//! Dosyanın açılışları: kasa ve banka bakiyeleri, açık kalemler, stok, portföydeki çekler,
//! devam eden krediler ve öteki bilanço hesapları. Her sayfanın açılışı geçiş günü tarihli tek
//! bir fiştir (kredide kredi başına bir fiş); karşı hesap açılış hesabıdır (`opening.equity`).
//!
//! Yeniden yükleme: sayfanın satırlarının özeti (`fingerprint`) `transfer_openings`ta durur.
//! Satırlar aynıysa hiçbir şey yazılmaz. Değiştiyse ve açılış Dirhem'de işlem görmediyse eski
//! fiş ters kayıtla kapanır, eski açık kalemler ve çekler silinir, eski partilerin stoğu
//! sıfırlanır, eski kredi kullandırımı iptal edilir ve yenisi yazılır. İşlem görmüşse (açık
//! kaleme tahsilat ya da ödeme eşlenmiş, partiden mal çıkmış, çek tahsil ya da ciro edilmiş,
//! krediye ödeme girilmiş; açık kalem Dirhem'de düzeltilmiş ya da silinmiş) açılış değişmez:
//! düzeltme Dirhem'de yapılır. Kasa, banka ve öteki
//! hesapların bakiyesi her zaman değişebilir; sonraki hareketler yerinde kalır. Boş sayfa
//! açılışa dokunmaz.

use std::collections::BTreeMap;

use dirhem_api_types::{OpeningStockInput, OpeningStockLine, TransferControl};
use dirhem_domain::amounts::{Amounts, DocumentRates};
use dirhem_domain::posting::{OpeningAccount, OpeningBalance, OpeningBalances, Post, Side};
use dirhem_domain::{Currency, Money, format};
use rust_decimal::{Decimal, RoundingStrategy};
use sha2::{Digest, Sha256};
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use super::apply::{Apply, section};
use super::model::{
    Cheque, ControlItem, Direction, Info, Loan, OpenItem, OtherBalance, SheetRow, StockLine,
};
use super::problems::At;
use crate::error::ApiError;
use crate::ledger;
use crate::old_program::fold;

/// Fişlerin kaynağı: açılış sayfasındaki açılışlarla aynı.
const SOURCE: &str = "opening";
/// Kredinin açılış fişi kullandırımın kaynağıyla yazılır (`loans`).
const DISBURSEMENT: &str = "loan_disbursement";

/// Yazılan açılışların toplamları: Kontrol sayfasıyla karşılaştırılır.
#[derive(Debug, Default)]
pub struct Totals {
    receivables: BTreeMap<Currency, Decimal>,
    payables: BTreeMap<Currency, Decimal>,
    money: BTreeMap<Currency, Decimal>,
    stock_eur: Option<Decimal>,
    cheques: BTreeMap<Currency, Decimal>,
    loans: BTreeMap<Currency, Decimal>,
}

/// Açılışın yapılacak işi.
enum Plan {
    /// Satırlar değişmedi.
    Same,
    /// Yazılacak; eski açılış varsa önce kapanır.
    Write { old: Option<Uuid> },
}

fn fingerprint(day: Date, parts: impl IntoIterator<Item = String>) -> String {
    let mut hash = Sha256::new();
    hash.update(day.to_string());
    for part in parts {
        hash.update([0x1e]);
        hash.update(part);
    }
    hash.finalize()
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect()
}

fn internal(error: impl std::fmt::Display) -> ApiError {
    ApiError::internal(error.to_string())
}

fn amounts(
    currency: Currency,
    amount: Decimal,
    rate: Decimal,
    eur: Decimal,
) -> Result<Amounts, ApiError> {
    DocumentRates::new(currency, rate, eur)
        .map_err(internal)?
        .amounts(Money::new(amount, currency).map_err(internal)?)
        .map_err(internal)
}

fn add(totals: &mut BTreeMap<Currency, Decimal>, currency: Currency, amount: Decimal) {
    *totals.entry(currency).or_default() += amount;
}

impl Apply<'_> {
    /// Açılışlar ve Kontrol sayfasıyla karşılaştırma. Geçiş günü yoksa (denetim hata verir)
    /// hiçbir şey yazılmaz.
    pub async fn openings(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let Some(day) = self.file.info.transition_day else {
            return Ok(());
        };
        let mut totals = Totals::default();
        self.money_opening(tx, day, &mut totals).await?;
        self.items_opening(tx, day, &mut totals).await?;
        self.stock_opening(tx, day, &mut totals).await?;
        self.cheques_opening(tx, day).await?;
        self.loans_opening(tx, day).await?;
        self.other_opening(tx, day).await?;
        let file = self.file;
        for cheque in &file.cheques {
            add(&mut totals.cheques, cheque.currency, cheque.amount.0);
        }
        for loan in &file.loans {
            add(&mut totals.loans, loan.currency, loan.remaining.0);
        }
        self.compare(tx, day, &totals).await
    }

    /// Sayfanın açılışı yazılacak mı?
    async fn plan(
        &self,
        tx: &mut PgConnection,
        sheet: &str,
        fingerprint: &str,
    ) -> Result<Plan, ApiError> {
        let old: Option<(Uuid, String)> =
            sqlx::query_as("SELECT source_id, fingerprint FROM transfer_openings WHERE sheet = $1")
                .bind(sheet)
                .fetch_optional(&mut *tx)
                .await?;
        Ok(match old {
            Some((_, same)) if same == fingerprint => Plan::Same,
            Some((id, _)) => Plan::Write { old: Some(id) },
            None => Plan::Write { old: None },
        })
    }

    async fn remember(
        &self,
        tx: &mut PgConnection,
        sheet: &str,
        source_id: Uuid,
        fingerprint: &str,
    ) -> Result<(), ApiError> {
        sqlx::query(
            "INSERT INTO transfer_openings (sheet, source_id, fingerprint, written_by)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (sheet) DO UPDATE
                SET source_id = EXCLUDED.source_id, fingerprint = EXCLUDED.fingerprint,
                    written_at = now(), written_by = EXCLUDED.written_by",
        )
        .bind(sheet)
        .bind(source_id)
        .bind(fingerprint)
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        Ok(())
    }

    /// Geçiş günü kuru; yoksa hata yazılır ve `None` döner.
    async fn day_rate(
        &mut self,
        tx: &mut PgConnection,
        day: Date,
        currency: Currency,
        sheet: &'static str,
    ) -> Result<Option<Decimal>, ApiError> {
        let rate = self.rate(tx, day, currency).await?;
        if rate.is_none() {
            self.problems.error(
                At::sheet(sheet),
                format!(
                    "Geçiş günü ({}) için {} kuru yok. Kuru Kurlar sayfasına yazın ya da Dirhem'in \
                     Kurlar ekranından girin.",
                    format::date(day),
                    currency.code()
                ),
            );
        }
        Ok(rate)
    }

    async fn reverse(&self, tx: &mut PgConnection, old: Uuid, what: &str) -> Result<(), ApiError> {
        ledger::reverse_source(
            tx,
            self.user,
            SOURCE,
            old,
            &format!("Aktarım dosyası: {what} değişti, eski açılış geri alındı"),
        )
        .await
    }

    // -------------------------------------------------------------------------
    // Kasa ve banka bakiyeleri
    // -------------------------------------------------------------------------

    async fn money_opening(
        &mut self,
        tx: &mut PgConnection,
        day: Date,
        totals: &mut Totals,
    ) -> Result<(), ApiError> {
        let file = self.file;
        let rows: Vec<_> = file
            .money_accounts
            .iter()
            .filter_map(|account| {
                let amount = account.opening_balance?.0;
                (!amount.is_zero()).then_some((account, amount))
            })
            .collect();
        if rows.is_empty() {
            return Ok(());
        }
        for (account, amount) in &rows {
            add(&mut totals.money, account.currency, *amount);
        }
        let print = fingerprint(
            day,
            rows.iter().map(|(account, amount)| {
                format!(
                    "{}|{}|{}",
                    fold(&account.name),
                    account.currency.code(),
                    amount.normalize()
                )
            }),
        );
        let mut section = section("Açılış: kasa ve banka");
        let old = match self.plan(tx, "money", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        let Some(eur) = self
            .day_rate(tx, day, Currency::Eur, "Kasa ve banka")
            .await?
        else {
            return Ok(());
        };
        let mut balances = OpeningBalances::default();
        for (account, amount) in &rows {
            let Some(&(id, _)) = self.money_accounts.get(&fold(&account.name)) else {
                continue;
            };
            let Some(rate) = self
                .day_rate(tx, day, account.currency, "Kasa ve banka")
                .await?
            else {
                return Ok(());
            };
            balances.money.push(OpeningBalance {
                id,
                amounts: amounts(account.currency, *amount, rate, eur)?,
            });
        }
        if let Some(old) = old {
            self.reverse(tx, old, "kasa ve banka bakiyeleri").await?;
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let id = Uuid::now_v7();
        let description = format!(
            "Aktarım dosyası: kasa ve banka bakiyeleri ({})",
            format::date(day)
        );
        crate::opening::write_opening(tx, self.user, id, day, &description, &balances).await?;
        self.remember(tx, "money", id, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Açık kalemler
    // -------------------------------------------------------------------------

    async fn items_opening(
        &mut self,
        tx: &mut PgConnection,
        day: Date,
        totals: &mut Totals,
    ) -> Result<(), ApiError> {
        let file = self.file;
        let rows = &file.open_items;
        if rows.is_empty() {
            return Ok(());
        }
        for item in rows {
            match item.direction {
                Direction::Receivable => add(&mut totals.receivables, item.currency, item.amount.0),
                Direction::Payable => add(&mut totals.payables, item.currency, item.amount.0),
            }
        }
        let print = fingerprint(
            day,
            rows.iter().map(|item| {
                format!(
                    "{}|{}|{}|{}|{}|{}|{}",
                    fold(&item.party),
                    item.direction.label(),
                    item.doc_no.as_deref().unwrap_or_default(),
                    item.doc_date,
                    item.due_date,
                    item.currency.code(),
                    item.amount.0.normalize()
                )
            }),
        );
        let mut section = section("Açılış: açık kalemler");
        let old = match self.plan(tx, "items", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        if let Some(old) = old {
            let touched: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM payment_allocations a
                                  JOIN opening_items o ON o.id = a.opening_item_id
                                 WHERE o.source_id = $1)",
            )
            .bind(old)
            .fetch_one(&mut *tx)
            .await?;
            if touched {
                self.problems.error(
                    At::sheet(OpenItem::TITLE),
                    "Açık kalemler değişti, ama aktarılan açık kalemlerden en az biri Dirhem'de \
                     tahsil edildi ya da ödendi. Açık kalemler dosyayla değişmez. Düzeltmeyi \
                     Dirhem'de yapın ve bu sayfayı eski haline getirin.",
                );
                return Ok(());
            }
            // Kalem Dirhem'de düzeltildiyse düzeltme fişi vardır; silindiyse açılış fişindeki
            // cari satırı kalem sayısından fazladır. Eski açılışı geri almak bu düzeltmeleri
            // karşılıksız bırakır.
            let corrected: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM journal_entries e
                                  JOIN opening_items o ON o.id = e.source_id
                                 WHERE e.source_type = $2 AND o.source_id = $1)
                     OR (SELECT count(*) FROM opening_items WHERE source_id = $1)
                        <> (SELECT count(*) FROM journal_lines l
                              JOIN journal_entries e ON e.id = l.entry_id
                             WHERE e.source_type = $3 AND e.source_id = $1
                               AND e.reverses_id IS NULL AND l.party_id IS NOT NULL)",
            )
            .bind(old)
            .bind(crate::opening::ITEM_SOURCE)
            .bind(SOURCE)
            .fetch_one(&mut *tx)
            .await?;
            if corrected {
                self.problems.error(
                    At::sheet(OpenItem::TITLE),
                    "Açık kalemler değişti, ama aktarılan açık kalemlerden en az biri Dirhem'de \
                     düzeltildi ya da silindi. Açık kalemler dosyayla değişmez. Öteki \
                     düzeltmeleri de Dirhem'de yapın ve bu sayfayı eski haline getirin.",
                );
                return Ok(());
            }
        }
        let Some(eur) = self
            .day_rate(tx, day, Currency::Eur, OpenItem::TITLE)
            .await?
        else {
            return Ok(());
        };
        if let Some(old) = old {
            self.reverse(tx, old, "açık kalemler").await?;
            sqlx::query("DELETE FROM opening_items WHERE source_id = $1")
                .bind(old)
                .execute(&mut *tx)
                .await?;
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let id = Uuid::now_v7();
        let mut balances = OpeningBalances::default();
        for item in rows {
            let Some(party) = self.party(&item.party) else {
                continue;
            };
            let receivable = item.direction == Direction::Receivable;
            self.ensure_role(tx, party, receivable).await?;
            let Some(rate) = self
                .day_rate(tx, day, item.currency, OpenItem::TITLE)
                .await?
            else {
                return Ok(());
            };
            sqlx::query(
                "INSERT INTO opening_items (id, party_id, direction, doc_no, doc_date, due_date,
                                            currency, amount, rate_try, created_by, source_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(Uuid::now_v7())
            .bind(party)
            .bind(if receivable { "receivable" } else { "payable" })
            .bind(crate::input::optional(item.doc_no.clone()))
            .bind(item.doc_date)
            .bind(item.due_date)
            .bind(item.currency.code())
            .bind(item.amount.0)
            .bind(rate)
            .bind(self.user.id)
            .bind(id)
            .execute(&mut *tx)
            .await?;
            let balance = OpeningBalance {
                id: party,
                amounts: amounts(item.currency, item.amount.0, rate, eur)?,
            };
            if receivable {
                balances.receivables.push(balance);
            } else {
                balances.payables.push(balance);
            }
        }
        let description = format!(
            "Aktarım dosyası: {} açık kalem ({})",
            rows.len(),
            format::date(day)
        );
        crate::opening::write_opening(tx, self.user, id, day, &description, &balances).await?;
        self.remember(tx, "items", id, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Stok
    // -------------------------------------------------------------------------

    async fn stock_opening(
        &mut self,
        tx: &mut PgConnection,
        day: Date,
        totals: &mut Totals,
    ) -> Result<(), ApiError> {
        let file = self.file;
        let rows = &file.stock;
        if rows.is_empty() {
            return Ok(());
        }
        let needs_total = rows.iter().any(|line| line.unit_cost.is_none());
        let total_cost = if needs_total {
            file.info
                .stock_cost_eur
                .map_or(Decimal::ZERO, |cost| cost.0)
        } else {
            if file
                .info
                .stock_cost_eur
                .is_some_and(|cost| !cost.0.is_zero())
            {
                self.problems.warning(
                    At::sheet(Info::TITLE),
                    "Bütün stok satırlarının birim maliyeti var. Toplu stok bedeli kullanılmadı.",
                );
            }
            Decimal::ZERO
        };
        let print = fingerprint(
            day,
            std::iter::once(total_cost.normalize().to_string()).chain(rows.iter().map(|line| {
                format!(
                    "{}|{:?}|{}|{}|{:?}|{:?}|{:?}|{:?}",
                    line.product,
                    line.expiry,
                    line.lot_no.as_deref().unwrap_or_default(),
                    line.quantity,
                    line.unit_cost.map(|c| c.0.normalize()),
                    line.cost_currency.map(Currency::code),
                    line.estimated,
                    line.typical_price.map(|p| p.0.normalize()),
                )
            })),
        );
        let mut section = section("Açılış: stok");
        let old = match self.plan(tx, "stock", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                let written: Option<Decimal> = sqlx::query_scalar(
                    "SELECT sum(l.unit_cost_eur * m.quantity)
                       FROM transfer_openings t
                       JOIN lots l ON l.source_type = 'opening' AND l.source_id = t.source_id
                       JOIN stock_movements m ON m.lot_id = l.id AND m.movement_type = 'opening'
                                             AND m.quantity > 0
                      WHERE t.sheet = 'stock'",
                )
                .fetch_one(&mut *tx)
                .await?;
                totals.stock_eur = written.map(|eur| eur.round_dp(2));
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        if let Some(old) = old {
            let touched: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM stock_movements m
                                  JOIN lots l ON l.id = m.lot_id
                                 WHERE l.source_type = 'opening' AND l.source_id = $1
                                   AND m.movement_type <> 'opening')",
            )
            .bind(old)
            .fetch_one(&mut *tx)
            .await?;
            if touched {
                self.problems.error(
                    At::sheet(StockLine::TITLE),
                    "Stok değişti, ama aktarılan partilerden en az birinden Dirhem'de mal çıktı. \
                     Açılış stoğu dosyayla değişmez. Farkı Dirhem'de sayımla düzeltin ve bu \
                     sayfayı eski haline getirin.",
                );
                return Ok(());
            }
        }
        let Some(eur) = self
            .day_rate(tx, day, Currency::Eur, StockLine::TITLE)
            .await?
        else {
            return Ok(());
        };
        // Satırların ürünleri ve EUR birim maliyetleri.
        let mut lines = Vec::with_capacity(rows.len());
        for line in rows {
            let Some(&product_id) = self.products.get(&line.product) else {
                continue;
            };
            let currency = line.cost_currency.unwrap_or(Currency::Eur);
            let unit_cost_eur = match line.unit_cost {
                None => None,
                Some(cost) if currency == Currency::Eur => Some(cost.0),
                Some(cost) => {
                    let Some(rate) = self.day_rate(tx, day, currency, StockLine::TITLE).await?
                    else {
                        return Ok(());
                    };
                    Some(
                        (cost.0 * rate / eur)
                            .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero),
                    )
                }
            };
            lines.push((
                line,
                OpeningStockLine {
                    product_id,
                    expiry_date: line.expiry,
                    quantity: line.quantity,
                    typical_price: line.typical_price.map(|p| p.0),
                    unit_cost_eur,
                    cost_is_estimated: line.estimated.unwrap_or(false),
                },
            ));
        }
        let id = Uuid::now_v7();
        let input = OpeningStockInput {
            id,
            counted_on: day,
            total_cost_eur: total_cost,
            lines: lines.iter().map(|(_, line)| line.clone()).collect(),
        };
        let plan = match crate::opening::plan_stock(tx, &input).await {
            Ok(plan) => plan,
            Err(ApiError::Validation(errors)) => {
                for error in errors {
                    let row = error
                        .field
                        .strip_prefix("lines[")
                        .and_then(|rest| rest.strip_suffix(']'))
                        .and_then(|index| index.parse::<usize>().ok())
                        .and_then(|index| lines.get(index))
                        .map(|(line, _)| line.row);
                    let at = match row {
                        Some(row) => At::row(StockLine::TITLE, row),
                        None => At::sheet(StockLine::TITLE),
                    };
                    self.problems.error(at, error.message);
                }
                return Ok(());
            }
            Err(other) => return Err(other),
        };
        if let Some(old) = old {
            self.reverse(tx, old, "açılış stoğu").await?;
            // Eski partilerin stoğu sıfırlanır (hareketler silinmez, eksi açılış hareketi).
            sqlx::query(
                "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                              unit_cost_eur, source_type, source_id, moved_on,
                                              created_by)
                 SELECT gen_random_uuid(), l.id, 'opening', -b.quantity, l.unit_cost_try,
                        l.unit_cost_eur, 'opening', l.source_id, $2, $3
                   FROM lots l JOIN lot_balances b ON b.lot_id = l.id
                  WHERE l.source_type = 'opening' AND l.source_id = $1 AND b.quantity > 0",
            )
            .bind(old)
            .bind(day)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let mut stock = Vec::with_capacity(plan.len());
        for ((line, _), cost) in lines.iter().zip(&plan) {
            let unit_try = (cost.unit_cost_eur * eur)
                .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
            // Bilinen maliyet kendi para birimiyle saklanır; dağıtılan maliyet EUR'dur.
            let (cost_currency, unit_orig) = match (line.unit_cost, line.cost_currency) {
                (Some(cost), Some(currency)) => (currency, cost.0),
                _ => (Currency::Eur, cost.unit_cost_eur),
            };
            let lot_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO lots (id, product_id, expiry_date, lot_no, source_type, source_id,
                                   received_on, cost_currency, unit_cost_orig, unit_cost_try,
                                   unit_cost_eur, cost_is_estimated)
                 VALUES ($1, $2, $3, $4, 'opening', $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(lot_id)
            .bind(cost.product_id)
            .bind(line.expiry)
            .bind(crate::input::optional(line.lot_no.clone()))
            .bind(id)
            .bind(day)
            .bind(cost_currency.code())
            .bind(unit_orig)
            .bind(unit_try)
            .bind(cost.unit_cost_eur)
            .bind(cost.estimated)
            .execute(&mut *tx)
            .await?;
            sqlx::query(
                "INSERT INTO stock_movements (id, lot_id, movement_type, quantity, unit_cost_try,
                                              unit_cost_eur, source_type, source_id, moved_on,
                                              created_by)
                 VALUES ($1, $2, 'opening', $3, $4, $5, 'opening', $6, $7, $8)",
            )
            .bind(Uuid::now_v7())
            .bind(lot_id)
            .bind(i32::try_from(line.quantity).unwrap_or(i32::MAX))
            .bind(unit_try)
            .bind(cost.unit_cost_eur)
            .bind(id)
            .bind(day)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            let share = Money::new(cost.share_eur, Currency::Eur).map_err(internal)?;
            stock.push(OpeningBalance {
                id: lot_id,
                amounts: Amounts {
                    original: share,
                    try_amount: Money::new(
                        (cost.share_eur * eur)
                            .round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero),
                        Currency::Try,
                    )
                    .map_err(internal)?,
                    eur_amount: share,
                },
            });
        }
        let total_eur: Decimal = plan.iter().map(|cost| cost.share_eur).sum();
        let estimated_eur: Decimal = plan
            .iter()
            .filter(|cost| cost.estimated)
            .map(|cost| cost.share_eur)
            .sum();
        totals.stock_eur = Some(total_eur);
        let description = format!(
            "Aktarım dosyası: açılış stoğu {}, {} kalem, bedel {} EUR (tahmini {} EUR)",
            format::date(day),
            plan.len(),
            format::decimal(total_eur, 2),
            format::decimal(estimated_eur, 2)
        );
        crate::opening::write_opening(
            tx,
            self.user,
            id,
            day,
            &description,
            &OpeningBalances {
                stock,
                ..OpeningBalances::default()
            },
        )
        .await?;
        self.remember(tx, "stock", id, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Portföydeki çekler
    // -------------------------------------------------------------------------

    async fn cheques_opening(&mut self, tx: &mut PgConnection, day: Date) -> Result<(), ApiError> {
        let file = self.file;
        let rows = &file.cheques;
        if rows.is_empty() {
            return Ok(());
        }
        let print = fingerprint(
            day,
            rows.iter().map(|cheque| {
                format!(
                    "{}|{}|{}|{}|{}|{}|{}",
                    fold(&cheque.party),
                    fold(&cheque.bank),
                    cheque.cheque_no.trim(),
                    cheque.drawer.as_deref().unwrap_or_default(),
                    cheque.due_date,
                    cheque.currency.code(),
                    cheque.amount.0.normalize()
                )
            }),
        );
        let mut section = section("Açılış: çekler");
        let old = match self.plan(tx, "cheques", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        if let Some(old) = old {
            let touched: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cheques c WHERE c.opening_id = $1
                                   AND (c.status <> 'portfolio'
                                        OR EXISTS (SELECT 1 FROM payments p WHERE p.cheque_id = c.id)))",
            )
            .bind(old)
            .fetch_one(&mut *tx)
            .await?;
            if touched {
                self.problems.error(
                    At::sheet(Cheque::TITLE),
                    "Çekler değişti, ama aktarılan çeklerden en az biri Dirhem'de tahsil ya da \
                     ciro edildi. Çekler dosyayla değişmez. Düzeltmeyi Dirhem'de yapın ve bu \
                     sayfayı eski haline getirin.",
                );
                return Ok(());
            }
        }
        let Some(eur) = self.day_rate(tx, day, Currency::Eur, Cheque::TITLE).await? else {
            return Ok(());
        };
        if let Some(old) = old {
            self.reverse(tx, old, "çekler").await?;
            sqlx::query("DELETE FROM cheques WHERE opening_id = $1")
                .bind(old)
                .execute(&mut *tx)
                .await?;
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let id = Uuid::now_v7();
        let mut balances = OpeningBalances::default();
        for cheque in rows {
            let Some(party) = self.party(&cheque.party) else {
                continue;
            };
            self.ensure_role(tx, party, true).await?;
            let exists: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM cheques WHERE bank_name = $1 AND cheque_no = $2)",
            )
            .bind(cheque.bank.trim())
            .bind(cheque.cheque_no.trim())
            .fetch_one(&mut *tx)
            .await?;
            if exists {
                self.problems.error(
                    At::cell(Cheque::TITLE, cheque.row, "Çek no").with_value(&cheque.cheque_no),
                    "Bu bankanın bu numaralı çeki Dirhem'de var. Satırı silin.",
                );
                continue;
            }
            let Some(rate) = self
                .day_rate(tx, day, cheque.currency, Cheque::TITLE)
                .await?
            else {
                return Ok(());
            };
            let value = amounts(cheque.currency, cheque.amount.0, rate, eur)?;
            let cheque_id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO cheques (id, party_id, cheque_no, bank_name, drawer, due_date, currency,
                                      amount, status, status_date, notes, created_by, value_try,
                                      value_eur, opening_id)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'portfolio', $9, $10, $11, $12, $13, $14)",
            )
            .bind(cheque_id)
            .bind(party)
            .bind(cheque.cheque_no.trim())
            .bind(cheque.bank.trim())
            .bind(crate::input::optional(cheque.drawer.clone()))
            .bind(cheque.due_date)
            .bind(cheque.currency.code())
            .bind(cheque.amount.0)
            .bind(day)
            .bind("Aktarım dosyasından: geçiş günü portföyde.")
            .bind(self.user.id)
            .bind(value.try_amount.amount())
            .bind(value.eur_amount.amount())
            .bind(id)
            .execute(&mut *tx)
            .await?;
            balances.cheques.push(OpeningBalance {
                id: cheque_id,
                amounts: value,
            });
        }
        if balances.cheques.is_empty() {
            return Ok(());
        }
        let description = format!(
            "Aktarım dosyası: portföydeki {} çek ({})",
            balances.cheques.len(),
            format::date(day)
        );
        crate::opening::write_opening(tx, self.user, id, day, &description, &balances).await?;
        self.remember(tx, "cheques", id, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Krediler
    // -------------------------------------------------------------------------

    /// Devam eden kredi: kredi kartı kalan anaparayla ve kalan taksitlerle açılır, kullandırımı
    /// geçiş günü tarihlidir; fişi kredinin anapara hesabı alacak, açılış hesabı borçtur (para
    /// kasa ve banka açılış bakiyesindedir). Fiş kullandırımın kaynağıyla yazılır: kredi
    /// ekranındaki iptal ve ödemeler bugünkü gibi çalışır.
    async fn loans_opening(&mut self, tx: &mut PgConnection, day: Date) -> Result<(), ApiError> {
        let file = self.file;
        let rows = &file.loans;
        if rows.is_empty() {
            return Ok(());
        }
        let print = fingerprint(
            day,
            rows.iter()
                .map(|loan| {
                    format!(
                        "{}|{}|{}|{}|{}|{}|{}|{:?}|{}",
                        fold(&loan.name),
                        fold(&loan.lender),
                        loan.reference.as_deref().unwrap_or_default(),
                        fold(&loan.account),
                        loan.currency.code(),
                        loan.principal.0.normalize(),
                        loan.remaining.0.normalize(),
                        loan.interest_rate.map(|r| r.0.normalize()),
                        loan.disbursed_on
                    )
                })
                .chain(file.installments.iter().map(|installment| {
                    format!(
                        "{}|{}|{}|{}|{:?}",
                        fold(&installment.loan),
                        installment.due_date,
                        installment.principal.0.normalize(),
                        installment.interest.0.normalize(),
                        installment.charges.map(|c| c.0.normalize())
                    )
                })),
        );
        let mut section = section("Açılış: krediler");
        let old = match self.plan(tx, "loans", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        if let Some(old) = old {
            let touched: bool = sqlx::query_scalar(
                "SELECT EXISTS (SELECT 1 FROM loan_payments p
                                  JOIN loan_disbursements d ON d.loan_id = p.loan_id
                                 WHERE d.opening_id = $1 AND p.status = 'posted')",
            )
            .bind(old)
            .fetch_one(&mut *tx)
            .await?;
            if touched {
                self.problems.error(
                    At::sheet(Loan::TITLE),
                    "Krediler değişti, ama aktarılan kredilerden en az birine Dirhem'de ödeme \
                     girildi. Krediler dosyayla değişmez. Düzeltmeyi Dirhem'in Krediler \
                     ekranında yapın ve bu sayfayı eski haline getirin.",
                );
                return Ok(());
            }
        }
        let Some(eur) = self.day_rate(tx, day, Currency::Eur, Loan::TITLE).await? else {
            return Ok(());
        };
        if let Some(old) = old {
            let disbursements: Vec<(Uuid, Uuid)> = sqlx::query_as(
                "SELECT id, loan_id FROM loan_disbursements
                  WHERE opening_id = $1 AND status = 'posted'",
            )
            .bind(old)
            .fetch_all(&mut *tx)
            .await?;
            for (disbursement, _) in &disbursements {
                ledger::reverse_source(
                    tx,
                    self.user,
                    DISBURSEMENT,
                    *disbursement,
                    "Aktarım dosyası: krediler değişti, eski açılış geri alındı",
                )
                .await?;
                sqlx::query(
                    "UPDATE loan_disbursements
                        SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2,
                            cancel_reason = 'Aktarım dosyası değişti.'
                      WHERE id = $1",
                )
                .bind(disbursement)
                .bind(self.user.id)
                .execute(&mut *tx)
                .await?;
            }
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let batch = Uuid::now_v7();
        for loan in rows {
            let Some(&(account_id, _)) = self.money_accounts.get(&fold(&loan.account)) else {
                continue;
            };
            let Some(rate) = self.day_rate(tx, day, loan.currency, Loan::TITLE).await? else {
                return Ok(());
            };
            let key = fold(&loan.name);
            let mut loan_id = None;
            if let Some(found) = self.link_of(tx, "loan", &key).await? {
                let exists: bool =
                    sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM loans WHERE id = $1)")
                        .bind(found)
                        .fetch_one(&mut *tx)
                        .await?;
                if exists {
                    loan_id = Some(found);
                }
            }
            let notes = format!(
                "Aktarım dosyasından: ilk anapara {} {}, geçiş günü ({}) kalan anapara {} {}.",
                format::decimal(loan.principal.0, 2),
                loan.currency.code(),
                format::date(day),
                format::decimal(loan.remaining.0, 2),
                loan.currency.code()
            );
            let id = match loan_id {
                Some(id) => {
                    sqlx::query(
                        "UPDATE loans SET name = $2, reference = $3, lender_name = $4,
                                money_account_id = $5, currency = $6, principal = $7,
                                disbursement_fee = 0, interest_rate = $8, disbursed_on = $9,
                                notes = $10
                          WHERE id = $1",
                    )
                    .bind(id)
                    .bind(loan.name.trim())
                    .bind(crate::input::optional(loan.reference.clone()))
                    .bind(loan.lender.trim())
                    .bind(account_id)
                    .bind(loan.currency.code())
                    .bind(loan.remaining.0)
                    .bind(loan.interest_rate.map(|r| r.0))
                    .bind(loan.disbursed_on)
                    .bind(&notes)
                    .execute(&mut *tx)
                    .await?;
                    sqlx::query("DELETE FROM loan_installments WHERE loan_id = $1")
                        .bind(id)
                        .execute(&mut *tx)
                        .await?;
                    id
                }
                None => {
                    let id = Uuid::now_v7();
                    sqlx::query(
                        "INSERT INTO loans (id, name, reference, lender_name, money_account_id,
                                            currency, principal, disbursement_fee, interest_rate,
                                            disbursed_on, notes, created_by)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, 0, $8, $9, $10, $11)",
                    )
                    .bind(id)
                    .bind(loan.name.trim())
                    .bind(crate::input::optional(loan.reference.clone()))
                    .bind(loan.lender.trim())
                    .bind(account_id)
                    .bind(loan.currency.code())
                    .bind(loan.remaining.0)
                    .bind(loan.interest_rate.map(|r| r.0))
                    .bind(loan.disbursed_on)
                    .bind(&notes)
                    .bind(self.user.id)
                    .execute(&mut *tx)
                    .await?;
                    Self::link(tx, "loan", &key, id).await?;
                    id
                }
            };
            let mut plan: Vec<_> = file
                .installments
                .iter()
                .filter(|installment| fold(&installment.loan) == key)
                .collect();
            plan.sort_by_key(|installment| installment.due_date);
            for (index, installment) in plan.iter().enumerate() {
                sqlx::query(
                    "INSERT INTO loan_installments (id, loan_id, seq, due_date, principal, interest,
                                                    charges)
                     VALUES ($1, $2, $3, $4, $5, $6, $7)",
                )
                .bind(Uuid::now_v7())
                .bind(id)
                .bind(i32::try_from(index + 1).unwrap_or(i32::MAX))
                .bind(installment.due_date)
                .bind(installment.principal.0)
                .bind(installment.interest.0)
                .bind(installment.charges.map_or(Decimal::ZERO, |c| c.0))
                .execute(&mut *tx)
                .await?;
            }
            let value = amounts(loan.currency, loan.remaining.0, rate, eur)?;
            let disbursement = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO loan_disbursements (id, loan_id, disbursed_on, money_account_id,
                                                 currency, principal, fee, rate_try, eur_rate_try,
                                                 principal_try, principal_eur, created_by,
                                                 opening_id)
                 VALUES ($1, $2, $3, $4, $5, $6, 0, $7, $8, $9, $10, $11, $12)",
            )
            .bind(disbursement)
            .bind(id)
            .bind(day)
            .bind(account_id)
            .bind(loan.currency.code())
            .bind(loan.remaining.0)
            .bind(rate)
            .bind(eur)
            .bind(value.try_amount.amount())
            .bind(value.eur_amount.amount())
            .bind(self.user.id)
            .bind(batch)
            .execute(&mut *tx)
            .await?;
            let entry = OpeningBalances {
                loans: vec![OpeningBalance { id, amounts: value }],
                ..OpeningBalances::default()
            }
            .post()
            .map_err(internal)?;
            let description = format!(
                "Aktarım dosyası: kredi açılışı {} · kalan anapara {} {}",
                loan.name,
                format::decimal(loan.remaining.0, 2),
                loan.currency.code()
            );
            ledger::write(
                tx,
                self.user,
                ledger::Header {
                    date: day,
                    description: &description,
                    source_type: DISBURSEMENT,
                    source_id: disbursement,
                },
                &entry,
            )
            .await?;
        }
        self.remember(tx, "loans", batch, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Diğer bakiyeler
    // -------------------------------------------------------------------------

    async fn other_opening(&mut self, tx: &mut PgConnection, day: Date) -> Result<(), ApiError> {
        let file = self.file;
        let rows = &file.other_balances;
        if rows.is_empty() {
            return Ok(());
        }
        let print = fingerprint(
            day,
            rows.iter().map(|balance| {
                format!(
                    "{}|{:?}|{:?}|{}",
                    balance.account.trim(),
                    balance.debit.map(|a| a.0.normalize()),
                    balance.credit.map(|a| a.0.normalize()),
                    balance.currency.unwrap_or(Currency::Try).code()
                )
            }),
        );
        let mut section = section("Açılış: diğer bakiyeler");
        let old = match self.plan(tx, "other", &print).await? {
            Plan::Same => {
                section.unchanged = rows.len() as u32;
                self.sections.push(section);
                return Ok(());
            }
            Plan::Write { old } => old,
        };
        let Some(eur) = self
            .day_rate(tx, day, Currency::Eur, OtherBalance::TITLE)
            .await?
        else {
            return Ok(());
        };
        let mut balances = OpeningBalances::default();
        for balance in rows {
            let account_id: Option<Uuid> =
                sqlx::query_scalar("SELECT id FROM accounts WHERE code = $1")
                    .bind(balance.account.trim())
                    .fetch_optional(&mut *tx)
                    .await?;
            let Some(account_id) = account_id else {
                continue;
            };
            let currency = balance.currency.unwrap_or(Currency::Try);
            let Some(rate) = self
                .day_rate(tx, day, currency, OtherBalance::TITLE)
                .await?
            else {
                return Ok(());
            };
            let (side, amount) = match (balance.debit, balance.credit) {
                (Some(debit), _) if !debit.0.is_zero() => (Side::Debit, debit.0),
                (_, Some(credit)) => (Side::Credit, credit.0),
                _ => continue,
            };
            balances.accounts.push(OpeningAccount {
                account_id,
                side,
                amounts: amounts(currency, amount, rate, eur)?,
            });
        }
        if let Some(old) = old {
            self.reverse(tx, old, "diğer bakiyeler").await?;
            section.updated = rows.len() as u32;
        } else {
            section.added = rows.len() as u32;
        }
        let id = Uuid::now_v7();
        let description = format!("Aktarım dosyası: diğer bakiyeler ({})", format::date(day));
        crate::opening::write_opening(tx, self.user, id, day, &description, &balances).await?;
        self.remember(tx, "other", id, &print).await?;
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Kontrol sayfası
    // -------------------------------------------------------------------------

    async fn compare(
        &mut self,
        tx: &mut PgConnection,
        day: Date,
        totals: &Totals,
    ) -> Result<(), ApiError> {
        let file = self.file;
        for control in &file.controls {
            let currency = control.currency;
            let found = match control.item {
                ControlItem::Receivables => totals.receivables.get(&currency).copied(),
                ControlItem::Payables => totals.payables.get(&currency).copied(),
                ControlItem::Money => totals.money.get(&currency).copied(),
                ControlItem::Cheques => totals.cheques.get(&currency).copied(),
                ControlItem::Loans => totals.loans.get(&currency).copied(),
                ControlItem::Stock => match (totals.stock_eur, currency) {
                    (None, _) => None,
                    (Some(eur), Currency::Eur) => Some(eur),
                    (Some(eur), other) => {
                        let (Some(rate_eur), Some(rate)) = (
                            self.rate(tx, day, Currency::Eur).await?,
                            self.rate(tx, day, other).await?,
                        ) else {
                            continue;
                        };
                        Some((eur * rate_eur / rate).round_dp(2))
                    }
                },
            }
            .unwrap_or(Decimal::ZERO);
            let expected = control.amount.0;
            let ok = (found - expected).abs() < Decimal::new(1, 2);
            if !ok {
                self.problems.warning(
                    At::row(super::model::Control::TITLE, control.row),
                    format!(
                        "{} ({}) eski programda {}, Dirhem'de {}. Fark {}.",
                        control.item.label(),
                        currency.code(),
                        format::decimal(expected, 2),
                        format::decimal(found, 2),
                        format::decimal(found - expected, 2)
                    ),
                );
            }
            self.controls.push(TransferControl {
                item: control.item.label().to_owned(),
                currency: currency.code().to_owned(),
                expected: format::decimal(expected, 2),
                found: format::decimal(found, 2),
                ok,
            });
        }
        Ok(())
    }
}
