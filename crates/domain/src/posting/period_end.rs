//! Dönem sonu fişleri (Faz 5 3.3 ve 3.5): kur değerlemesi ve yıl sonu kapanışı.
//!
//! **Kur değerlemesi:** dövizli parasal bir bakiyenin (kasa, banka, cari, portföydeki çek,
//! kredi) defterdeki TL değeri dönem sonu kuruyla düzeltilir: `döviz bakiyesi × kur − defterdeki
//! TL bakiyesi`. Fark satırı yalnızca TL taşır: orijinal tutarı ve EUR karşılığı sıfırdır, yani
//! döviz bakiyesi ve EUR raporu değişmez. Borç yönündeki farklar (varlık arttı ya da borç
//! azaldı) 646 Kambiyo Kârları'na, alacak yönündekiler 656 Kambiyo Zararları'na gider. Mali
//! borçların (banka kredisi) kur zararı ise KKTC Tek Düzen Hesap Planı Kılavuzu gereği 656'ya
//! değil finansman giderine (`loan.fx_loss`, 780) yazılır.
//!
//! **Yıl sonu kapanışı** (kılavuzun 7/A seçeneği ve 69 grubu):
//! 1. 7 grubundaki giderler yansıtma hesapları üzerinden gelir tablosuna aktarılır: 631 borç /
//!    761 alacak, 632 / 771, 660 / 781 ([`CostTransfer`]).
//! 2. 7 grubu kapanır: gider hesabı yansıtma hesabıyla karşılaştırılır (761 borç / 760 alacak).
//! 3. Gelir tablosu hesapları 690 Dönem Kârı veya Zararı'na kapatılır.
//! 4. 690'ın bakiyesi 692 Dönem Net Kârı veya Zararı'na devredilir.
//! 5. 692, 590 Dönem Net Kârı'na ya da 591 Dönem Net Zararı'na aktarılır.
//!
//! Vergi karşılığı (691) ayrılmaz; müşavir yapar.
//!
//! **Geçmiş yıllara devir** (yeni yılın ilk günü): 590 yalnız dönemin net kârıdır; önceki
//! yılların kârı 570 Geçmiş Yıllar Kârları'nda, zararı 580 Geçmiş Yıllar Zararları'nda izlenir
//! ([`ResultCarryForward`]).

use rust_decimal::Decimal;
use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::amounts::Amounts;
use crate::{Currency, ExchangeRate, Money};

// ---------------------------------------------------------------------------
// Kur değerlemesi
// ---------------------------------------------------------------------------

/// Değerlenecek dövizli bakiye: hesap, cari ve para birimi bazında, dönem sonu günü akşamı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ForeignBalance {
    pub account: AccountRef,
    /// Cari zorunlu hesaplarda (120, 320 …) carinin kimliği.
    pub party_id: Option<Uuid>,
    /// Döviz bakiyesi, kendi para biriminde; borç artı.
    pub balance: Money,
    /// Defterdeki TL bakiyesi; borç artı.
    pub book_try: Money,
    /// Mali borç (banka kredisi): kur zararı 656'ya değil finansman giderine yazılır.
    pub borrowing: bool,
}

/// Bir bakiyenin değerlemesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Revalued {
    pub balance: ForeignBalance,
    /// Kullanılan kur: 1 birim döviz kaç TL.
    pub rate: Decimal,
    /// Olması gereken TL bakiyesi: döviz bakiyesi × kur, kuruşa yuvarlanmış.
    pub target_try: Money,
    /// Fark: olması gereken − defterdeki. Artı borç (kâr), eksi alacak (zarar).
    pub difference: Money,
}

impl ForeignBalance {
    /// Bakiyeyi dönem sonu kuruyla değerler. Kurun para birimi bakiyeninkiyle aynı olmalıdır.
    pub fn revalue(self, rate: ExchangeRate) -> Result<Revalued, PostingError> {
        if self.balance.currency() == Currency::Try
            || rate.base() != self.balance.currency()
            || rate.quote() != Currency::Try
            || self.book_try.currency() != Currency::Try
        {
            return Err(PostingError::WrongCurrency);
        }
        let target_try = rate.convert(self.balance)?;
        let difference = target_try.checked_sub(self.book_try)?;
        Ok(Revalued {
            balance: self,
            rate: rate.rate(),
            target_try,
            difference,
        })
    }
}

/// Kur değerlemesi fişi: farkı olan her bakiye için bir satır, karşılığında 646, 656 ve (mali
/// borçların zararı) 780.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FxRevaluation {
    pub items: Vec<Revalued>,
}

impl FxRevaluation {
    /// Fark üreten bakiye yoksa doğru: fiş yazılmaz.
    pub fn is_empty(&self) -> bool {
        self.items.iter().all(|item| item.difference.is_zero())
    }

    /// Mali borçların kur zararı (finansman gideri), TL; [`Self::totals`] zararının bir parçası.
    pub fn borrowing_loss(&self) -> Result<Money, PostingError> {
        let mut loss = Money::zero(Currency::Try);
        for item in self.items.iter().filter(|item| item.balance.borrowing) {
            if item.difference.is_negative() {
                loss = loss.checked_sub(item.difference)?;
            }
        }
        Ok(loss)
    }

    /// Kâr (646) ve zarar (656 ile mali borçlarınki) toplamları, TL.
    pub fn totals(&self) -> Result<(Money, Money), PostingError> {
        let mut gain = Money::zero(Currency::Try);
        let mut loss = Money::zero(Currency::Try);
        for item in &self.items {
            if item.difference.is_negative() {
                loss = loss.checked_sub(item.difference)?;
            } else {
                gain = gain.checked_add(item.difference)?;
            }
        }
        Ok((gain, loss))
    }
}

/// Yalnızca TL taşıyan fark satırının tutarları: orijinal tutar (kendi para biriminde) ve EUR
/// karşılığı sıfırdır.
fn lira_only(currency: Currency, amount: Money) -> Result<Amounts, PostingError> {
    let try_amount = Money::new(amount.amount().abs(), Currency::Try)?;
    Ok(Amounts {
        original: if currency == Currency::Try {
            try_amount
        } else {
            Money::zero(currency)
        },
        try_amount,
        eur_amount: Money::zero(Currency::Eur),
    })
}

impl Post for FxRevaluation {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let mut lines = Lines::default();
        for item in &self.items {
            if item.difference.is_zero() {
                continue;
            }
            let side = if item.difference.is_negative() {
                Side::Credit
            } else {
                Side::Debit
            };
            lines.push(
                item.balance.account,
                side,
                lira_only(item.balance.balance.currency(), item.difference)?,
                item.balance.party_id,
                None,
            )?;
        }
        if lines.0.is_empty() {
            return Err(PostingError::NoLines);
        }
        let (gain, loss) = self.totals()?;
        let borrowing_loss = self.borrowing_loss()?;
        lines.push(
            AccountRef::Rule(RuleKey::FxGain),
            Side::Credit,
            lira_only(Currency::Try, gain)?,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::FxLoss),
            Side::Debit,
            lira_only(Currency::Try, loss.checked_sub(borrowing_loss)?)?,
            None,
            None,
        )?;
        lines.push(
            AccountRef::Rule(RuleKey::LoanFxLoss),
            Side::Debit,
            lira_only(Currency::Try, borrowing_loss)?,
            None,
            None,
        )?;
        lines.finish()
    }
}

// ---------------------------------------------------------------------------
// Yıl sonu kapanışı
// ---------------------------------------------------------------------------

/// Gelir tablosu hesabının yıl sonu bakiyesi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultBalance {
    pub account: AccountRef,
    /// TL bakiyesi; borç artı (gider), alacak eksi (gelir).
    pub try_balance: Money,
    /// EUR karşılıklarının bakiyesi; borç artı.
    pub eur_balance: Money,
}

/// 7/A seçeneğinde bir gider hesabının yıl sonu aktarımı (KKTC Tek Düzen Hesap Planı
/// Kılavuzu): fonksiyon esasına göre 7 grubunda toplanan gider (760, 770, 780), yansıtma
/// hesabının (761, 771, 781) alacağı karşılığında gelir tablosu hesabına (631, 632, 660)
/// aktarılır; sonra gider hesabı yansıtma hesabıyla karşılaştırılarak kapatılır.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostTransfer {
    /// Giderin toplandığı hesap (760, 770, 780).
    pub cost: AccountRef,
    /// Yansıtma hesabı (761, 771, 781).
    pub reflection: AccountRef,
    /// Giderin aktarıldığı gelir tablosu hesabı (631, 632, 660).
    pub target: AccountRef,
}

/// Yıl sonu kapanışı: gelir, gider ve maliyet hesaplarının bakiyeleri ve kapanış hesapları.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct YearEndClosing {
    pub balances: Vec<ResultBalance>,
    /// 7 grubunun aktarımları; bir hesap en çok bir aktarımda gider ya da yansıtma hesabıdır.
    pub transfers: Vec<CostTransfer>,
    /// Dönem kârı veya zararı (690).
    pub result_account: AccountRef,
    /// Dönem net kârı veya zararı (692).
    pub net_account: AccountRef,
    /// Dönem net kârı (590).
    pub profit_account: AccountRef,
    /// Dönem net zararı (591).
    pub loss_account: AccountRef,
}

/// Kapanış fişleri, yazılma sırasıyla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClosingEntries {
    /// 7 grubundaki giderlerin gelir tablosuna aktarılması (631 / 761 …); gider yoksa yok.
    pub cost_transfer: Option<JournalEntry>,
    /// 7 grubunun kapanışı (761 / 760 …); gider yoksa yok.
    pub cost_close: Option<JournalEntry>,
    /// Gelir tablosu hesaplarının 690'a kapatılması; bakiyeli hesap yoksa yok.
    pub income_statement: Option<JournalEntry>,
    /// 690'ın 692'ye devri; sonuç sıfırsa yok.
    pub result: Option<JournalEntry>,
    /// 692'nin 590'a (kâr) ya da 591'e (zarar) aktarılması; sonuç sıfırsa yok.
    pub net_result: Option<JournalEntry>,
    /// Dönemin sonucu, TL: artı kâr, eksi zarar.
    pub net: Money,
    /// Alacak bakiyeli hesapların (gelirler) toplamı, TL.
    pub income: Money,
    /// Borç bakiyeli hesapların (giderler) toplamı, TL.
    pub expense: Money,
}

impl ClosingEntries {
    /// Yazılacak fişler, sırayla.
    pub fn written(&self) -> Vec<&JournalEntry> {
        [
            &self.cost_transfer,
            &self.cost_close,
            &self.income_statement,
            &self.result,
            &self.net_result,
        ]
        .into_iter()
        .flatten()
        .collect()
    }
}

/// Kapanış satırının EUR karşılığı: EUR bakiyesi TL bakiyesiyle aynı yöndeyse onun mutlak
/// değeri, değilse sıfır (bir satır iki yöne yazılamaz; EUR raporu bu fişleri saymaz).
fn closing_eur(try_balance: Money, eur_balance: Money) -> Result<Money, PostingError> {
    let same_direction = !eur_balance.is_zero()
        && !try_balance.is_zero()
        && eur_balance.is_negative() == try_balance.is_negative();
    Ok(if same_direction {
        Money::new(eur_balance.amount().abs(), Currency::Eur)?
    } else {
        Money::zero(Currency::Eur)
    })
}

fn lira_amounts(try_amount: Money, eur_amount: Money) -> Result<Amounts, PostingError> {
    let try_amount = Money::new(try_amount.amount().abs(), Currency::Try)?;
    Ok(Amounts {
        original: try_amount,
        try_amount,
        eur_amount,
    })
}

/// Kapanış sırasında hesapların bakiyesi (TL, EUR; borç artı), ilk görülme sırasıyla.
#[derive(Default)]
struct Balances(Vec<(AccountRef, Money, Money)>);

impl Balances {
    fn position(&mut self, account: AccountRef) -> usize {
        match self.0.iter().position(|(a, ..)| *a == account) {
            Some(index) => index,
            None => {
                self.0.push((
                    account,
                    Money::zero(Currency::Try),
                    Money::zero(Currency::Eur),
                ));
                self.0.len() - 1
            }
        }
    }

    fn get(&mut self, account: AccountRef) -> (Money, Money) {
        let index = self.position(account);
        (self.0[index].1, self.0[index].2)
    }

    fn add(
        &mut self,
        account: AccountRef,
        try_amount: Money,
        eur: Money,
    ) -> Result<(), PostingError> {
        let index = self.position(account);
        let row = &mut self.0[index];
        row.1 = row.1.checked_add(try_amount)?;
        row.2 = row.2.checked_add(eur)?;
        Ok(())
    }
}

/// Bir tutarı iki satırla `from` hesabından `to` hesabına taşır: tutar borç yönündeyse (artı)
/// `to` borç, `from` alacak; alacak yönündeyse tersi. Borç satırı önce yazılır. Yazılan tutar
/// döner (TL ve EUR, borç artı): `to` hesabına eklenen.
fn carry(
    lines: &mut Lines,
    from: AccountRef,
    to: AccountRef,
    (try_balance, eur_balance): (Money, Money),
) -> Result<(Money, Money), PostingError> {
    if try_balance.is_zero() {
        return Ok((Money::zero(Currency::Try), Money::zero(Currency::Eur)));
    }
    let eur = closing_eur(try_balance, eur_balance)?;
    let amounts = lira_amounts(try_balance, eur)?;
    let (debit, credit) = if try_balance.is_negative() {
        (from, to)
    } else {
        (to, from)
    };
    lines.push(debit, Side::Debit, amounts, None, None)?;
    lines.push(credit, Side::Credit, amounts, None, None)?;
    let eur = if try_balance.is_negative() {
        Money::zero(Currency::Eur).checked_sub(eur)?
    } else {
        eur
    };
    Ok((try_balance, eur))
}

/// Yeni yılın ilk günü: kapanan yılın sonucu (590 / 591'in 31.12 bakiyesi) geçmiş yıllar
/// hesaplarına (570 / 580) aktarılır. Daha önce devredilmemiş bir bakiye varsa (ör. açılışta
/// 590'a yazılmış eski kâr) o da devreder.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ResultCarryForward {
    /// Dönem net kârı hesabı (590) ve bakiyesi: TL, EUR; borç artı.
    pub profit: (AccountRef, Money, Money),
    /// Dönem net zararı hesabı (591) ve bakiyesi.
    pub loss: (AccountRef, Money, Money),
    /// Geçmiş yıllar kârları (570).
    pub retained_profit: AccountRef,
    /// Geçmiş yıllar zararları (580).
    pub retained_loss: AccountRef,
}

impl ResultCarryForward {
    /// Devir fişi; iki hesabın da bakiyesi yoksa yok. Kâr ve zarar hesabı aynıysa (eşleme
    /// öyleyse) bakiye bir kez devreder.
    pub fn entry(&self) -> Result<Option<JournalEntry>, PostingError> {
        let mut lines = Lines::default();
        let (profit, profit_try, profit_eur) = self.profit;
        if profit != self.retained_profit {
            carry(
                &mut lines,
                profit,
                self.retained_profit,
                (profit_try, profit_eur),
            )?;
        }
        let (loss, loss_try, loss_eur) = self.loss;
        if loss != profit && loss != self.retained_loss {
            carry(&mut lines, loss, self.retained_loss, (loss_try, loss_eur))?;
        }
        finish_if_any(lines)
    }
}

fn finish_if_any(lines: Lines) -> Result<Option<JournalEntry>, PostingError> {
    if lines.0.is_empty() {
        Ok(None)
    } else {
        lines.finish().map(Some)
    }
}

impl YearEndClosing {
    pub fn entries(&self) -> Result<ClosingEntries, PostingError> {
        let mut balances = Balances::default();
        for balance in &self.balances {
            balances.add(balance.account, balance.try_balance, balance.eur_balance)?;
        }

        // 1–2. 7 grubu: henüz yansıtılmamış gider (gider + yansıtma bakiyesi) gelir tablosu
        // hesabına aktarılır, sonra gider hesabı yansıtma hesabıyla kapatılır.
        let mut transfer = Lines::default();
        let mut close = Lines::default();
        for t in &self.transfers {
            let cost = balances.get(t.cost);
            let reflection = balances.get(t.reflection);
            let open = (
                cost.0.checked_add(reflection.0)?,
                cost.1.checked_add(reflection.1)?,
            );
            // Aktarım yansıtma hesabını alacaklandırır: hedefe yazılan, yansıtmadan düşer.
            let (moved_try, moved_eur) = carry(&mut transfer, t.reflection, t.target, open)?;
            balances.add(t.target, moved_try, moved_eur)?;
            carry(&mut close, t.cost, t.reflection, cost)?;
            let zero = (Money::zero(Currency::Try), Money::zero(Currency::Eur));
            for account in [t.cost, t.reflection] {
                let index = balances.position(account);
                (balances.0[index].1, balances.0[index].2) = zero;
            }
        }
        let cost_transfer = finish_if_any(transfer)?;
        let cost_close = finish_if_any(close)?;

        // 3. Gelir tablosu hesapları 690'a: gelirler 690 alacağa, giderler 690 borca.
        let mut closing = Lines::default();
        let mut income = (Money::zero(Currency::Try), Money::zero(Currency::Eur));
        let mut expense = (Money::zero(Currency::Try), Money::zero(Currency::Eur));
        for (account, try_balance, eur_balance) in &balances.0 {
            if try_balance.is_zero() {
                continue;
            }
            let eur = closing_eur(*try_balance, *eur_balance)?;
            let amounts = lira_amounts(*try_balance, eur)?;
            let (side, total) = if try_balance.is_negative() {
                (Side::Debit, &mut income)
            } else {
                (Side::Credit, &mut expense)
            };
            closing.push(*account, side, amounts, None, None)?;
            total.0 = total.0.checked_add(amounts.try_amount)?;
            total.1 = total.1.checked_add(amounts.eur_amount)?;
        }
        let net = income.0.checked_sub(expense.0)?;
        let empty = |cost_transfer, cost_close| ClosingEntries {
            cost_transfer,
            cost_close,
            income_statement: None,
            result: None,
            net_result: None,
            net,
            income: income.0,
            expense: expense.0,
        };
        if closing.0.is_empty() {
            return Ok(empty(cost_transfer, cost_close));
        }
        closing.push(
            self.result_account,
            Side::Credit,
            lira_amounts(income.0, income.1)?,
            None,
            None,
        )?;
        closing.push(
            self.result_account,
            Side::Debit,
            lira_amounts(expense.0, expense.1)?,
            None,
            None,
        )?;
        let income_statement = Some(closing.finish()?);

        // 4–5. 690 → 692 → 590 / 591. 690'ın bakiyesi alacak (kâr) ise eksi.
        let (result, net_result) = if net.is_zero() {
            (None, None)
        } else {
            let result_balance = (
                Money::zero(Currency::Try).checked_sub(net)?,
                expense.1.checked_sub(income.1)?,
            );
            let mut result = Lines::default();
            let moved = carry(
                &mut result,
                self.result_account,
                self.net_account,
                result_balance,
            )?;
            let carried_to = if net.is_negative() {
                self.loss_account
            } else {
                self.profit_account
            };
            let mut net_lines = Lines::default();
            carry(&mut net_lines, self.net_account, carried_to, moved)?;
            (Some(result.finish()?), Some(net_lines.finish()?))
        };
        Ok(ClosingEntries {
            income_statement,
            result,
            net_result,
            ..empty(cost_transfer, cost_close)
        })
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::dec;

    use super::*;
    use crate::posting::tests::{balance, money, summary, tl};

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn account(n: u128) -> AccountRef {
        AccountRef::Account(Uuid::from_u128(n))
    }

    fn rate(currency: Currency, value: Decimal) -> ExchangeRate {
        ExchangeRate::new(currency, Currency::Try, value).unwrap()
    }

    const BANK: u128 = 102;
    const RECEIVABLE: u128 = 120;
    const PAYABLE: u128 = 320;
    const LOAN: u128 = 300;

    /// Bir ayın sonundaki dövizli bakiyeler ("bir ay" senaryosu, 30 Kasım):
    /// banka 5.890 EUR (287.390 TL), K1 168 EUR (8.400 TL), gümrükçü −100 EUR (−5.000 TL).
    fn month_end() -> Vec<ForeignBalance> {
        vec![
            ForeignBalance {
                account: account(BANK),
                party_id: None,
                balance: eur(dec!(5890)),
                book_try: tl(dec!(287390)),
                borrowing: false,
            },
            ForeignBalance {
                account: account(RECEIVABLE),
                party_id: Some(Uuid::from_u128(1)),
                balance: eur(dec!(168)),
                book_try: tl(dec!(8400)),
                borrowing: false,
            },
            ForeignBalance {
                account: account(PAYABLE),
                party_id: Some(Uuid::from_u128(2)),
                balance: eur(dec!(-100)),
                book_try: tl(dec!(-5000)),
                borrowing: false,
            },
        ]
    }

    fn revalue(balances: &[ForeignBalance], value: Decimal) -> FxRevaluation {
        FxRevaluation {
            items: balances
                .iter()
                .map(|b| b.revalue(rate(b.balance.currency(), value)).unwrap())
                .collect(),
        }
    }

    /// Fişin bir bakiyeye etkisi: aynı hesap ve carideki satırların TL ve orijinal tutarı.
    fn apply(balances: &[ForeignBalance], entry: &JournalEntry) -> Vec<ForeignBalance> {
        balances
            .iter()
            .map(|b| {
                let mut book = b.book_try;
                let mut original = b.balance;
                for line in entry.lines() {
                    if line.account() == b.account && line.party_id() == b.party_id {
                        book = book
                            .checked_add(line.debit_try())
                            .and_then(|m| m.checked_sub(line.credit_try()))
                            .unwrap();
                        let own = line.amounts().original;
                        original = match line.side() {
                            Side::Debit => original.checked_add(own),
                            Side::Credit => original.checked_sub(own),
                        }
                        .unwrap();
                    }
                }
                ForeignBalance {
                    book_try: book,
                    balance: original,
                    ..*b
                }
            })
            .collect()
    }

    #[test]
    fn revaluation_moves_only_the_lira_value_to_646_and_656() {
        // Kur 51: banka 300.390 (+13.000), K1 8.568 (+168), gümrükçü −5.100 (−100).
        let revaluation = revalue(&month_end(), dec!(51));
        let differences: Vec<Decimal> = revaluation
            .items
            .iter()
            .map(|item| item.difference.amount())
            .collect();
        assert_eq!(differences, [dec!(13000), dec!(168), dec!(-100)]);
        assert_eq!(
            revaluation.totals().unwrap(),
            (tl(dec!(13168)), tl(dec!(100)))
        );
        let entry = revaluation.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (account(BANK), Side::Debit, dec!(13000), eur(dec!(0))),
                (account(RECEIVABLE), Side::Debit, dec!(168), eur(dec!(0))),
                (account(PAYABLE), Side::Credit, dec!(100), eur(dec!(0))),
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(13168),
                    tl(dec!(13168))
                ),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(100),
                    tl(dec!(100))
                ),
            ]
        );
        // Cari satırı carisini taşır; EUR karşılığı hiçbir satırda yok.
        assert_eq!(entry.lines()[1].party_id(), Some(Uuid::from_u128(1)));
        assert!(
            entry
                .lines()
                .iter()
                .all(|l| l.amounts().eur_amount.is_zero())
        );
        // Defterdeki TL değeri olması gerekene eşit; döviz bakiyesi değişmedi.
        let after = apply(&month_end(), &entry);
        for (before, after) in month_end().iter().zip(&after) {
            assert_eq!(after.balance, before.balance);
            assert_eq!(
                after.book_try,
                rate(Currency::Eur, dec!(51))
                    .convert(after.balance)
                    .unwrap()
            );
        }
    }

    #[test]
    fn a_second_revaluation_of_the_same_day_finds_nothing() {
        let first = revalue(&month_end(), dec!(51)).post().unwrap();
        let after = apply(&month_end(), &first);
        let second = revalue(&after, dec!(51));
        assert!(second.is_empty());
        assert_eq!(second.post(), Err(PostingError::NoLines));
    }

    #[test]
    fn a_falling_rate_turns_gains_into_losses_and_usd_works_too() {
        // Kredi: −10.000 USD, defterde −420.000 TL; kur 43 → −430.000: 10.000 zarar. Mali
        // borcun kur zararı finansman gideridir (kılavuz, 656: "Borçlanma ile ilgili kur
        // farkları bu hesaba alınmaz").
        let loan = ForeignBalance {
            account: account(LOAN),
            party_id: None,
            balance: money(dec!(-10000), Currency::Usd),
            book_try: tl(dec!(-420000)),
            borrowing: true,
        };
        let revaluation = FxRevaluation {
            items: vec![
                loan.revalue(rate(Currency::Usd, dec!(43))).unwrap(),
                month_end()[0]
                    .revalue(rate(Currency::Eur, dec!(48)))
                    .unwrap(),
            ],
        };
        // Banka 5.890 × 48 = 282.720: 4.670 zarar.
        assert_eq!(
            revaluation.totals().unwrap(),
            (tl(dec!(0)), tl(dec!(14670)))
        );
        assert_eq!(revaluation.borrowing_loss().unwrap(), tl(dec!(10000)));
        let entry = revaluation.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    account(LOAN),
                    Side::Credit,
                    dec!(10000),
                    money(dec!(0), Currency::Usd)
                ),
                (account(BANK), Side::Credit, dec!(4670), eur(dec!(0))),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(4670),
                    tl(dec!(4670))
                ),
                (
                    AccountRef::Rule(RuleKey::LoanFxLoss),
                    Side::Debit,
                    dec!(10000),
                    tl(dec!(10000))
                ),
            ]
        );
        // Kredinin kur kârı ise 646'ya gider.
        let gain = loan.revalue(rate(Currency::Usd, dec!(41))).unwrap();
        let entry = FxRevaluation { items: vec![gain] }.post().unwrap();
        assert_eq!(
            summary(&entry)[1],
            (
                AccountRef::Rule(RuleKey::FxGain),
                Side::Credit,
                dec!(10000),
                tl(dec!(10000))
            )
        );
    }

    #[test]
    fn a_zero_foreign_balance_clears_a_leftover_lira_value() {
        // Eşlenmemiş tahsilat: döviz bakiyesi sıfır, TL'de 200 alacak kalmış.
        let leftover = ForeignBalance {
            account: account(RECEIVABLE),
            party_id: Some(Uuid::from_u128(3)),
            balance: eur(dec!(0)),
            book_try: tl(dec!(-200)),
            borrowing: false,
        };
        let item = leftover.revalue(rate(Currency::Eur, dec!(50))).unwrap();
        assert_eq!(item.target_try, tl(dec!(0)));
        assert_eq!(item.difference, tl(dec!(200)));
    }

    #[test]
    fn a_rate_of_another_currency_or_a_lira_balance_is_refused() {
        let bank = month_end()[0];
        assert_eq!(
            bank.revalue(rate(Currency::Usd, dec!(42))),
            Err(PostingError::WrongCurrency)
        );
        let lira = ForeignBalance {
            balance: tl(dec!(100)),
            ..bank
        };
        assert_eq!(
            lira.revalue(rate(Currency::Eur, dec!(50))),
            Err(PostingError::WrongCurrency)
        );
    }

    proptest! {
        /// Her değerleme fişi dengelidir; uygulandıktan sonra aynı kurla ikinci değerleme fark
        /// üretmez ve döviz bakiyeleri değişmez.
        #[test]
        fn revaluation_balances_and_is_idempotent(
            rows in prop::collection::vec((-5_000_000i64..5_000_000, -300_000_000i64..300_000_000, 0usize..2, any::<bool>()), 1..6),
            rate_cents in 1_000i64..9_000_000,
        ) {
            let value = Decimal::new(rate_cents, 4);
            let balances: Vec<ForeignBalance> = rows
                .iter()
                .enumerate()
                .map(|(i, (own, book, currency, borrowing))| ForeignBalance {
                    account: account(i as u128),
                    party_id: None,
                    balance: money(Decimal::new(*own, 2), [Currency::Eur, Currency::Usd][*currency]),
                    book_try: tl(Decimal::new(*book, 2)),
                    borrowing: *borrowing,
                })
                .collect();
            let revaluation = revalue(&balances, value);
            if revaluation.is_empty() {
                prop_assert_eq!(revaluation.post(), Err(PostingError::NoLines));
            } else {
                let entry = revaluation.post().unwrap();
                prop_assert_eq!(entry.total_debit().unwrap(), entry.total_credit().unwrap());
                // Zarar 656 ile 780 arasında bölünür; mali borçların zararı 780'de.
                let (_, loss) = revaluation.totals().unwrap();
                let fx_loss = balance(&[&entry], AccountRef::Rule(RuleKey::FxLoss));
                let borrowing_loss = balance(&[&entry], AccountRef::Rule(RuleKey::LoanFxLoss));
                prop_assert_eq!(fx_loss.checked_add(borrowing_loss).unwrap(), loss);
                prop_assert_eq!(borrowing_loss, revaluation.borrowing_loss().unwrap());
                let after = apply(&balances, &entry);
                for (before, after) in balances.iter().zip(&after) {
                    prop_assert_eq!(after.balance, before.balance);
                }
                prop_assert!(revalue(&after, value).is_empty());
            }
        }
    }

    // --- Kapanış ---

    const SALES: u128 = 600;
    const COGS: u128 = 621;
    const GAIN: u128 = 646;
    const LOSS: u128 = 656;
    const RESULT: u128 = 690;
    const NET: u128 = 692;
    const PROFIT: u128 = 590;
    const DEFICIT: u128 = 591;

    fn result(n: u128, try_balance: Decimal, eur_balance: Decimal) -> ResultBalance {
        ResultBalance {
            account: account(n),
            try_balance: tl(try_balance),
            eur_balance: eur(eur_balance),
        }
    }

    fn closing(balances: Vec<ResultBalance>) -> YearEndClosing {
        YearEndClosing {
            balances,
            transfers: Vec::new(),
            result_account: account(RESULT),
            net_account: account(NET),
            profit_account: account(PROFIT),
            loss_account: account(DEFICIT),
        }
    }

    /// 7/A aktarımları: 760 → 761 → 631, 770 → 771 → 632, 780 → 781 → 660.
    fn transfers() -> Vec<CostTransfer> {
        [(760, 761, 631), (770, 771, 632), (780, 781, 660)]
            .into_iter()
            .map(|(cost, reflection, target)| CostTransfer {
                cost: account(cost),
                reflection: account(reflection),
                target: account(target),
            })
            .collect()
    }

    #[test]
    fn income_and_expenses_close_to_690_and_the_profit_goes_to_590() {
        let year = closing(vec![
            result(SALES, dec!(-101000), dec!(-2020)),
            result(COGS, dec!(66200), dec!(1370)),
            result(GAIN, dec!(-22116), dec!(0)),
            result(LOSS, dec!(200), dec!(0)),
            result(689, dec!(9600), dec!(200)),
            result(632, dec!(0), dec!(0)),
        ]);
        let entries = year.entries().unwrap();
        assert_eq!(entries.income, tl(dec!(123116)));
        assert_eq!(entries.expense, tl(dec!(76000)));
        assert_eq!(entries.net, tl(dec!(47116)));
        let first = entries.income_statement.clone().unwrap();
        assert_eq!(
            summary(&first),
            vec![
                (account(SALES), Side::Debit, dec!(101000), tl(dec!(101000))),
                (account(COGS), Side::Credit, dec!(66200), tl(dec!(66200))),
                (account(GAIN), Side::Debit, dec!(22116), tl(dec!(22116))),
                (account(LOSS), Side::Credit, dec!(200), tl(dec!(200))),
                (account(689), Side::Credit, dec!(9600), tl(dec!(9600))),
                (
                    account(RESULT),
                    Side::Credit,
                    dec!(123116),
                    tl(dec!(123116))
                ),
                (account(RESULT), Side::Debit, dec!(76000), tl(dec!(76000))),
            ]
        );
        // EUR karşılıkları da kapanır: gelir 2.020, gider 1.570.
        assert_eq!(first.lines()[0].amounts().eur_amount, eur(dec!(2020)));
        assert_eq!(first.lines()[5].amounts().eur_amount, eur(dec!(2020)));
        assert_eq!(first.lines()[6].amounts().eur_amount, eur(dec!(1570)));
        assert_eq!(
            (&entries.cost_transfer, &entries.cost_close),
            (&None, &None)
        );
        // 690 → 692 → 590 (kılavuz: 692, 690 ile 691'in farkıdır; 590'a devredilir).
        let second = entries.result.clone().unwrap();
        assert_eq!(
            summary(&second),
            vec![
                (account(RESULT), Side::Debit, dec!(47116), tl(dec!(47116))),
                (account(NET), Side::Credit, dec!(47116), tl(dec!(47116))),
            ]
        );
        let third = entries.net_result.clone().unwrap();
        assert_eq!(
            summary(&third),
            vec![
                (account(NET), Side::Debit, dec!(47116), tl(dec!(47116))),
                (account(PROFIT), Side::Credit, dec!(47116), tl(dec!(47116))),
            ]
        );
        assert_eq!(third.lines()[1].amounts().eur_amount, eur(dec!(450)));
        // Kapanıştan sonra gelir, gider, 690 ve 692 sıfır; kâr 590'da.
        let written = entries.written();
        assert_eq!(written.len(), 3);
        for b in &year.balances {
            let after = balance(&written, b.account)
                .checked_add(b.try_balance)
                .unwrap();
            assert!(after.is_zero(), "{:?}", b.account);
        }
        assert!(balance(&written, account(RESULT)).is_zero());
        assert!(balance(&written, account(NET)).is_zero());
        assert_eq!(balance(&written, account(PROFIT)), tl(dec!(-47116)));
    }

    #[test]
    fn a_loss_goes_to_591() {
        let entries = closing(vec![
            result(SALES, dec!(-1000), dec!(-20)),
            result(632, dec!(1500), dec!(30)),
        ])
        .entries()
        .unwrap();
        assert_eq!(entries.net, tl(dec!(-500)));
        assert_eq!(
            summary(&entries.result.unwrap()),
            vec![
                (account(NET), Side::Debit, dec!(500), tl(dec!(500))),
                (account(RESULT), Side::Credit, dec!(500), tl(dec!(500))),
            ]
        );
        assert_eq!(
            summary(&entries.net_result.unwrap()),
            vec![
                (account(DEFICIT), Side::Debit, dec!(500), tl(dec!(500))),
                (account(NET), Side::Credit, dec!(500), tl(dec!(500))),
            ]
        );
    }

    /// 570 Geçmiş Yıllar Kârları, 580 Geçmiş Yıllar Zararları.
    const RETAINED_PROFIT: u128 = 570;
    const RETAINED_LOSS: u128 = 580;

    fn carry_forward(profit: Decimal, loss: Decimal) -> ResultCarryForward {
        ResultCarryForward {
            profit: (account(PROFIT), tl(profit), eur(Decimal::ZERO)),
            loss: (account(DEFICIT), tl(loss), eur(Decimal::ZERO)),
            retained_profit: account(RETAINED_PROFIT),
            retained_loss: account(RETAINED_LOSS),
        }
    }

    #[test]
    fn next_year_moves_590_to_570_and_591_to_580() {
        // Kâr yılı: 590 alacak bakiyesi 570'e.
        let mut entry = carry_forward(dec!(-47116), Decimal::ZERO);
        entry.profit.2 = eur(dec!(-450));
        let entry = entry.entry().unwrap().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (account(PROFIT), Side::Debit, dec!(47116), tl(dec!(47116))),
                (
                    account(RETAINED_PROFIT),
                    Side::Credit,
                    dec!(47116),
                    tl(dec!(47116))
                ),
            ]
        );
        assert_eq!(entry.lines()[1].amounts().eur_amount, eur(dec!(450)));
        // Zarar yılı: 591 borç bakiyesi 580'e. Devredilmemiş eski kâr da 570'e gider.
        let entry = carry_forward(dec!(-1000), dec!(500))
            .entry()
            .unwrap()
            .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (account(PROFIT), Side::Debit, dec!(1000), tl(dec!(1000))),
                (
                    account(RETAINED_PROFIT),
                    Side::Credit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
                (
                    account(RETAINED_LOSS),
                    Side::Debit,
                    dec!(500),
                    tl(dec!(500))
                ),
                (account(DEFICIT), Side::Credit, dec!(500), tl(dec!(500))),
            ]
        );
        // Bakiye yoksa fiş yok.
        assert_eq!(
            carry_forward(Decimal::ZERO, Decimal::ZERO).entry().unwrap(),
            None
        );
        // Kâr ve zarar aynı hesaba eşlenmişse bakiye bir kez devreder.
        let mut same = carry_forward(dec!(-300), dec!(-300));
        same.loss.0 = account(PROFIT);
        assert_eq!(same.entry().unwrap().unwrap().lines().len(), 2);
    }

    #[test]
    fn an_empty_or_break_even_year_writes_only_what_it_must() {
        let empty = closing(Vec::new()).entries().unwrap();
        assert!(empty.written().is_empty());
        assert!(empty.net.is_zero());
        let even = closing(vec![
            result(SALES, dec!(-500), dec!(-10)),
            result(632, dec!(500), dec!(10)),
        ])
        .entries()
        .unwrap();
        assert!(even.income_statement.is_some());
        assert_eq!((even.result, even.net_result), (None, None));
        assert!(even.net.is_zero());
    }

    #[test]
    fn costs_in_group_7_reach_the_income_statement_through_reflection_accounts() {
        // Satış 10.000; 760'ta 1.000 (20 EUR), 770'te 3.000, 780'de 500 faiz; eski düzenden
        // doğrudan 632'ye yazılmış 200.
        let year = YearEndClosing {
            transfers: transfers(),
            ..closing(vec![
                result(SALES, dec!(-10000), dec!(-200)),
                result(632, dec!(200), dec!(4)),
                result(760, dec!(1000), dec!(20)),
                result(770, dec!(3000), dec!(60)),
                result(780, dec!(500), dec!(10)),
            ])
        };
        let entries = year.entries().unwrap();
        // 1. Yansıtma: 631 / 761, 632 / 771, 660 / 781.
        assert_eq!(
            summary(&entries.cost_transfer.clone().unwrap()),
            vec![
                (account(631), Side::Debit, dec!(1000), tl(dec!(1000))),
                (account(761), Side::Credit, dec!(1000), tl(dec!(1000))),
                (account(632), Side::Debit, dec!(3000), tl(dec!(3000))),
                (account(771), Side::Credit, dec!(3000), tl(dec!(3000))),
                (account(660), Side::Debit, dec!(500), tl(dec!(500))),
                (account(781), Side::Credit, dec!(500), tl(dec!(500))),
            ]
        );
        // 2. 7 grubunun kapanışı: 761 / 760 …
        assert_eq!(
            summary(&entries.cost_close.clone().unwrap()),
            vec![
                (account(761), Side::Debit, dec!(1000), tl(dec!(1000))),
                (account(760), Side::Credit, dec!(1000), tl(dec!(1000))),
                (account(771), Side::Debit, dec!(3000), tl(dec!(3000))),
                (account(770), Side::Credit, dec!(3000), tl(dec!(3000))),
                (account(781), Side::Debit, dec!(500), tl(dec!(500))),
                (account(780), Side::Credit, dec!(500), tl(dec!(500))),
            ]
        );
        // 3. 690'a yalnızca 6 grubu kapanır: 632 iki kaynağın toplamıyla (3.200).
        let first = entries.income_statement.clone().unwrap();
        assert_eq!(
            summary(&first),
            vec![
                (account(SALES), Side::Debit, dec!(10000), tl(dec!(10000))),
                (account(632), Side::Credit, dec!(3200), tl(dec!(3200))),
                (account(631), Side::Credit, dec!(1000), tl(dec!(1000))),
                (account(660), Side::Credit, dec!(500), tl(dec!(500))),
                (account(RESULT), Side::Credit, dec!(10000), tl(dec!(10000))),
                (account(RESULT), Side::Debit, dec!(4700), tl(dec!(4700))),
            ]
        );
        // EUR karşılığı aktarımla taşınır: 632'nin 4 + 60 EUR'su.
        assert_eq!(first.lines()[1].amounts().eur_amount, eur(dec!(64)));
        assert_eq!(entries.income, tl(dec!(10000)));
        assert_eq!(entries.expense, tl(dec!(4700)));
        assert_eq!(entries.net, tl(dec!(5300)));
        let written = entries.written();
        assert_eq!(written.len(), 5);
        for code in [
            600, 631, 632, 660, 760, 761, 770, 771, 780, 781, RESULT, NET,
        ] {
            let opening = year
                .balances
                .iter()
                .find(|b| b.account == account(code))
                .map_or(tl(dec!(0)), |b| b.try_balance);
            let after = balance(&written, account(code))
                .checked_add(opening)
                .unwrap();
            assert!(after.is_zero(), "{code}");
        }
        assert_eq!(balance(&written, account(PROFIT)), tl(dec!(-5300)));
    }

    #[test]
    fn an_already_reflected_part_is_not_transferred_twice() {
        // 770'te 3.000; ay içinde 1.000'i elle 632 / 771 ile yansıtılmış.
        let year = YearEndClosing {
            transfers: transfers(),
            ..closing(vec![
                result(632, dec!(1000), dec!(0)),
                result(770, dec!(3000), dec!(0)),
                result(771, dec!(-1000), dec!(0)),
            ])
        };
        let entries = year.entries().unwrap();
        assert_eq!(
            summary(&entries.cost_transfer.clone().unwrap()),
            vec![
                (account(632), Side::Debit, dec!(2000), tl(dec!(2000))),
                (account(771), Side::Credit, dec!(2000), tl(dec!(2000))),
            ]
        );
        assert_eq!(
            summary(&entries.cost_close.clone().unwrap()),
            vec![
                (account(771), Side::Debit, dec!(3000), tl(dec!(3000))),
                (account(770), Side::Credit, dec!(3000), tl(dec!(3000))),
            ]
        );
        assert_eq!(entries.expense, tl(dec!(3000)));
        assert_eq!(entries.net, tl(dec!(-3000)));
    }

    #[test]
    fn an_eur_balance_against_the_lira_direction_is_not_carried() {
        // TL'de kâr, EUR'da zarar (kur farkı): EUR karşılığı satıra yazılamaz.
        let entries = closing(vec![result(GAIN, dec!(-300), dec!(5))])
            .entries()
            .unwrap();
        let first = entries.income_statement.unwrap();
        assert!(
            first
                .lines()
                .iter()
                .all(|l| l.amounts().eur_amount.is_zero())
        );
    }

    proptest! {
        /// Kapanış fişleri her zaman dengelidir ve gelir/gider hesaplarını sıfırlar.
        #[test]
        fn closing_balances_and_zeroes_every_result_account(
            rows in prop::collection::vec((-100_000_000i64..100_000_000, -2_000_000i64..2_000_000), 0..8),
        ) {
            let balances: Vec<ResultBalance> = rows
                .iter()
                .enumerate()
                .map(|(i, (lira, euro))| ResultBalance {
                    account: account(1000 + i as u128),
                    try_balance: tl(Decimal::new(*lira, 2)),
                    eur_balance: eur(Decimal::new(*euro, 2)),
                })
                .collect();
            let entries = closing(balances.clone()).entries().unwrap();
            let written = entries.written();
            for entry in &written {
                prop_assert_eq!(entry.total_debit().unwrap(), entry.total_credit().unwrap());
            }
            for b in &balances {
                let after = balance(&written, b.account).checked_add(b.try_balance).unwrap();
                prop_assert!(after.is_zero());
            }
            prop_assert!(balance(&written, account(RESULT)).is_zero());
            prop_assert!(balance(&written, account(NET)).is_zero());
            let total: Decimal = balances.iter().map(|b| b.try_balance.amount()).sum();
            prop_assert_eq!(entries.net.amount(), -total);
            let carried = balance(&written, account(PROFIT))
                .checked_add(balance(&written, account(DEFICIT)))
                .unwrap();
            prop_assert_eq!(carried.amount(), total);
        }

        /// 7 grubunun aktarımıyla da: fişler dengeli, 6 ve 7 grubu ile 690/692 sıfırlanır,
        /// sonuç bakiyelerin toplamıdır.
        #[test]
        fn closing_with_transfers_zeroes_groups_6_and_7(
            rows in prop::collection::vec((0usize..10, -100_000_000i64..100_000_000, -2_000_000i64..2_000_000), 0..12),
        ) {
            const CODES: [u128; 10] = [600, 621, 631, 632, 660, 760, 761, 770, 771, 780];
            let mut balances: Vec<ResultBalance> = Vec::new();
            for (code, lira, euro) in rows {
                let account = account(CODES[code]);
                if balances.iter().any(|b| b.account == account) {
                    continue;
                }
                balances.push(ResultBalance {
                    account,
                    try_balance: tl(Decimal::new(lira, 2)),
                    eur_balance: eur(Decimal::new(euro, 2)),
                });
            }
            let year = YearEndClosing { transfers: transfers(), ..closing(balances.clone()) };
            let entries = year.entries().unwrap();
            let written = entries.written();
            for entry in &written {
                prop_assert_eq!(entry.total_debit().unwrap(), entry.total_credit().unwrap());
            }
            for code in CODES.into_iter().chain([781, RESULT, NET]) {
                let opening = balances
                    .iter()
                    .find(|b| b.account == account(code))
                    .map_or(tl(dec!(0)), |b| b.try_balance);
                let after = balance(&written, account(code)).checked_add(opening).unwrap();
                prop_assert!(after.is_zero(), "{}", code);
            }
            let total: Decimal = balances.iter().map(|b| b.try_balance.amount()).sum();
            prop_assert_eq!(entries.net.amount(), -total);
            let carried = balance(&written, account(PROFIT))
                .checked_add(balance(&written, account(DEFICIT)))
                .unwrap();
            prop_assert_eq!(carried.amount(), total);
        }
    }
}
