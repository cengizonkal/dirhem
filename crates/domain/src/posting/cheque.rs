//! Alınan çekler (101): alma, bankada tahsil, tedarikçiye ciro, karşılıksız ya da iade
//! (PLAN.md 4.2 ve 6.3).
//!
//! Çek alınırken müşterinin borcu kapanır, ama kur farkı çekin tahsil edildiği gün hesaplanır
//! (PLAN.md 4.2). Bu yüzden çek 101'e kapattığı alacağın **defter değeriyle** girer; o değer
//! çekin `cheque_value`'sudur ve sonraki her işlem (tahsil, ciro, karşılıksız) bu değerle
//! 101'den çıkar. Sunucu bunu çekle birlikte saklamalıdır ([`ChequeReceipt::cheque_value`]).

use uuid::Uuid;

use super::settlement::{push_party, split};
use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Settlement, Side};
use crate::amounts::Amounts;
use crate::{Currency, DocumentRates, ExchangeRate, Money};

const CHEQUES: AccountRef = AccountRef::Rule(RuleKey::ChequesReceived);

/// Müşteriden çek alınması: 101 borç / 120 alacak.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChequeReceipt {
    pub customer_id: Uuid,
    /// Çekin tutarı, kendi para biriminde.
    pub amount: Money,
    /// Çekin alındığı günün kurları; para birimi çekinkiyle aynı.
    pub rates: DocumentRates,
    /// Çekle kapatılan faturalar. Kapanmayan kısım müşterinin hesabında avans olarak kalır.
    pub settlements: Vec<Settlement>,
    /// Fatura ile çek para birimi farklıysa fişe yazılan çevirme kuru.
    pub conversion: Option<ExchangeRate>,
}

impl ChequeReceipt {
    /// Çekin 101'deki değeri. Orijinal tutar çekin tutarıdır; TL ve EUR karşılığı kapattığı
    /// alacakların defter değeri (kapanmayan kısım alındığı günün kuruyla). Kur farkı tahsil
    /// günü çıkar.
    ///
    /// İstisna: TL çekin TL değeri tutarın kendisidir. TL çekle döviz faturası kapatılırsa
    /// fark çekin alındığı gün 646 / 656'ya yazılır.
    pub fn cheque_value(&self) -> Result<Amounts, PostingError> {
        let parts = split(self.amount, self.rates, &self.settlements, self.conversion)?;
        let booked = parts.all()?.into_iter().try_fold(
            (Money::zero(Currency::Try), Money::zero(Currency::Eur)),
            |(try_sum, eur_sum), amounts| {
                Ok::<_, PostingError>((
                    try_sum.checked_add(amounts.try_amount)?,
                    eur_sum.checked_add(amounts.eur_amount)?,
                ))
            },
        )?;
        let today = self.rates.amounts(self.amount)?;
        Ok(match self.amount.currency() {
            Currency::Try => today,
            Currency::Eur => Amounts {
                original: self.amount,
                try_amount: booked.0,
                eur_amount: self.amount,
            },
            Currency::Usd => Amounts {
                original: self.amount,
                try_amount: booked.0,
                eur_amount: booked.1,
            },
        })
    }
}

impl Post for ChequeReceipt {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let parts = split(self.amount, self.rates, &self.settlements, self.conversion)?;
        let mut lines = Lines::default();
        lines.push(CHEQUES, Side::Debit, self.cheque_value()?, None, None)?;
        push_party(
            &mut lines,
            AccountRef::Rule(RuleKey::SalesReceivable),
            Side::Credit,
            self.customer_id,
            &parts.all()?,
        )?;
        lines.balance_with_fx()?;
        lines.finish()
    }
}

/// Çekin bankada tahsili: kasa/banka borç (tahsil günü kuruyla) / 101 alacak (çekin
/// değeriyle); fark kur farkıdır.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChequeCollection {
    pub money_account_id: Uuid,
    /// Çekin 101'deki değeri ([`ChequeReceipt::cheque_value`]).
    pub cheque_value: Amounts,
    /// Tahsil günü kurları; para birimi çekinkiyle aynı.
    pub rates: DocumentRates,
}

impl Post for ChequeCollection {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let mut lines = Lines::default();
        lines.push(
            AccountRef::MoneyAccount(self.money_account_id),
            Side::Debit,
            self.rates.amounts(self.cheque_value.original)?,
            None,
            None,
        )?;
        lines.push(CHEQUES, Side::Credit, self.cheque_value, None, None)?;
        lines.balance_with_fx()?;
        lines.finish()
    }
}

/// Çekin tedarikçiye cirosu: 320 borç / 101 alacak. Tedarikçi tarafı tedarikçi ödemesi gibi
/// kapanır (faturalar defter değeriyle, kapanmayan kısım ciro günü kuruyla); fark kur farkıdır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChequeEndorsement {
    pub supplier_id: Uuid,
    /// Çekin 101'deki değeri.
    pub cheque_value: Amounts,
    /// Ciro günü kurları; para birimi çekinkiyle aynı.
    pub rates: DocumentRates,
    /// Çekle kapatılan alış faturaları.
    pub settlements: Vec<Settlement>,
    /// Fatura ile çek para birimi farklıysa fişe yazılan çevirme kuru.
    pub conversion: Option<ExchangeRate>,
}

impl Post for ChequeEndorsement {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let parts = split(
            self.cheque_value.original,
            self.rates,
            &self.settlements,
            self.conversion,
        )?;
        let mut lines = Lines::default();
        push_party(
            &mut lines,
            AccountRef::Rule(RuleKey::PurchasePayable),
            Side::Debit,
            self.supplier_id,
            &parts.all()?,
        )?;
        lines.push(CHEQUES, Side::Credit, self.cheque_value, None, None)?;
        lines.balance_with_fx()?;
        lines.finish()
    }
}

/// Karşılıksız çıkan ya da müşteriye iade edilen çek: 120 borç / 101 alacak, çekin değeriyle.
/// Müşterinin borcu çekin tutarı kadar geri açılır; açılan borç sonraki tahsilatta bu değerle
/// kapanır.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ChequeBounce {
    pub customer_id: Uuid,
    /// Çekin 101'deki değeri.
    pub cheque_value: Amounts,
}

impl Post for ChequeBounce {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let mut lines = Lines::default();
        lines.push(
            AccountRef::Rule(RuleKey::SalesReceivable),
            Side::Debit,
            self.cheque_value,
            Some(self.customer_id),
            None,
        )?;
        lines.push(CHEQUES, Side::Credit, self.cheque_value, None, None)?;
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::posting::tests::{balance, money, summary, tl};

    fn customer() -> Uuid {
        Uuid::from_u128(0xC0)
    }

    fn supplier() -> Uuid {
        Uuid::from_u128(0x5A)
    }

    fn bank() -> Uuid {
        Uuid::from_u128(0xB0)
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn eur_at(rate: Decimal) -> DocumentRates {
        DocumentRates::new(Currency::Eur, rate, rate).unwrap()
    }

    /// PLAN.md 4.2'deki fatura: 1.050 EUR, kur 50.
    fn invoice() -> Amounts {
        eur_at(dec!(50)).amounts(eur(dec!(1050))).unwrap()
    }

    fn receipt() -> ChequeReceipt {
        ChequeReceipt {
            customer_id: customer(),
            amount: eur(dec!(1050)),
            rates: eur_at(dec!(51)),
            settlements: vec![Settlement {
                open: invoice(),
                settled: eur(dec!(1050)),
            }],
            conversion: None,
        }
    }

    #[test]
    fn a_cheque_closes_the_debt_at_its_booked_value() {
        let entry = receipt().post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (CHEQUES, Side::Debit, dec!(52500), eur(dec!(1050))),
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(52500),
                    eur(dec!(1050))
                ),
            ]
        );
        assert_eq!(receipt().cheque_value().unwrap(), invoice());
    }

    #[test]
    fn the_fx_difference_appears_when_the_bank_collects_the_cheque() {
        let collection = ChequeCollection {
            money_account_id: bank(),
            cheque_value: receipt().cheque_value().unwrap(),
            rates: eur_at(dec!(52)),
        };
        let entry = collection.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Debit,
                    dec!(54600),
                    eur(dec!(1050))
                ),
                (CHEQUES, Side::Credit, dec!(52500), eur(dec!(1050))),
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(2100),
                    tl(dec!(2100))
                ),
            ]
        );
        // Alındı + tahsil edildi: 101 sıfırlanır.
        let received = receipt().post().unwrap();
        assert!(balance(&[&received, &entry], CHEQUES).is_zero());
    }

    #[test]
    fn endorsing_to_a_supplier_closes_the_supplier_invoice() {
        // Tedarikçi faturası 1.050 EUR, kur 49 (51.450 TL).
        let supplier_invoice = eur_at(dec!(49)).amounts(eur(dec!(1050))).unwrap();
        let endorsement = ChequeEndorsement {
            supplier_id: supplier(),
            cheque_value: receipt().cheque_value().unwrap(),
            rates: eur_at(dec!(51)),
            settlements: vec![Settlement {
                open: supplier_invoice,
                settled: eur(dec!(1050)),
            }],
            conversion: None,
        };
        let entry = endorsement.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Debit,
                    dec!(51450),
                    eur(dec!(1050))
                ),
                (CHEQUES, Side::Credit, dec!(52500), eur(dec!(1050))),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(1050),
                    tl(dec!(1050))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].party_id(), Some(supplier()));
    }

    #[test]
    fn a_bounced_cheque_reopens_the_customers_debt() {
        // Kabul ölçütü: çek karşılıksız çıkınca müşterinin borcu geri açılır.
        let received = receipt().post().unwrap();
        let bounced = ChequeBounce {
            customer_id: customer(),
            cheque_value: receipt().cheque_value().unwrap(),
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&bounced),
            vec![
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Debit,
                    dec!(52500),
                    eur(dec!(1050))
                ),
                (CHEQUES, Side::Credit, dec!(52500), eur(dec!(1050))),
            ]
        );
        assert_eq!(bounced.lines()[0].party_id(), Some(customer()));
        let receivable = AccountRef::Rule(RuleKey::SalesReceivable);
        // Çek alındığında 120 alacak, karşılıksız çıkınca aynı tutar borç: borç yeniden açık.
        assert!(balance(&[&received, &bounced], receivable).is_zero());
        assert!(balance(&[&received, &bounced], CHEQUES).is_zero());
    }

    #[test]
    fn a_lira_cheque_for_a_euro_invoice_books_the_difference_on_receipt() {
        let receipt = ChequeReceipt {
            customer_id: customer(),
            amount: tl(dec!(53550)),
            rates: DocumentRates::lira(dec!(51)).unwrap(),
            settlements: vec![Settlement {
                open: invoice(),
                settled: eur(dec!(1050)),
            }],
            conversion: Some(ExchangeRate::new(Currency::Eur, Currency::Try, dec!(51)).unwrap()),
        };
        let entry = receipt.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (CHEQUES, Side::Debit, dec!(53550), tl(dec!(53550))),
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(52500),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(1050),
                    tl(dec!(1050))
                ),
            ]
        );
    }

    proptest! {
        #[test]
        fn a_cheque_received_and_collected_is_balanced_and_clears_101(
            invoice_rate in 1_000_000_i64..100_000_000,
            receipt_rate in 1_000_000_i64..100_000_000,
            collection_rate in 1_000_000_i64..100_000_000,
            gross in 1_i64..10_000_000,
            percent in 1_i64..=100,
            extra in 0_i64..1_000_000,
            usd in any::<bool>(),
        ) {
            let currency = if usd { Currency::Usd } else { Currency::Eur };
            let rates = |rate: i64| {
                let rate = Decimal::new(rate, 6);
                DocumentRates::new(currency, rate, dec!(50)).unwrap()
            };
            let open = rates(invoice_rate).amounts(money(Decimal::new(gross, 2), currency)).unwrap();
            let settled = money(open.original.amount() * Decimal::from(percent) / dec!(100), currency);
            prop_assume!(!settled.is_zero());
            let amount = settled.checked_add(money(Decimal::new(extra, 2), currency)).unwrap();
            let receipt = ChequeReceipt {
                customer_id: customer(),
                amount,
                rates: rates(receipt_rate),
                settlements: vec![Settlement { open, settled }],
                conversion: None,
            };
            let received = receipt.post().unwrap();
            prop_assert_eq!(received.total_debit(), received.total_credit());
            let collected = ChequeCollection {
                money_account_id: bank(),
                cheque_value: receipt.cheque_value().unwrap(),
                rates: rates(collection_rate),
            }
            .post()
            .unwrap();
            prop_assert_eq!(collected.total_debit(), collected.total_credit());
            prop_assert!(balance(&[&received, &collected], CHEQUES).is_zero());
        }
    }
}
