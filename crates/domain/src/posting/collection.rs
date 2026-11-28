//! Cariyle para hareketi: tahsilat, tedarikçiye ödeme, maaş ödemesi, ithalat ön ödemesi.
//! Kapatılan belgelerin defter değeri ile günün kuru arasındaki fark 646 / 656'ya gider
//! (PLAN.md 4.2, 6.3).

use uuid::Uuid;

use super::settlement::{push_party, split};
use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::{DocumentRates, ExchangeRate, Money};

pub use super::settlement::Settlement;

/// Müşteriden tahsilat (kasa ya da bankaya). [`PartyPayment`]'ın kısa yolu: yön içeri,
/// hesap 120, belge ile tahsilat aynı para biriminde.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Collection {
    pub customer_id: Uuid,
    /// Paranın girdiği kasa ya da banka hesabı (`money_accounts.id`).
    pub money_account_id: Uuid,
    /// Tahsil edilen tutar.
    pub amount: Money,
    /// Tahsilat günü kurları; para birimi `amount`'unkiyle aynı.
    pub rates: DocumentRates,
    /// Bu tahsilatla kapatılan faturalar. Toplamı tahsilatı aşamaz; artan kısım müşterinin
    /// hesabına avans olarak geçer.
    pub settlements: Vec<Settlement>,
}

impl Post for Collection {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        PartyPayment {
            direction: Direction::In,
            party_id: self.customer_id,
            party_account: RuleKey::SalesReceivable,
            money_account_id: self.money_account_id,
            amount: self.amount,
            rates: self.rates,
            settlements: self.settlements.clone(),
            conversion: None,
        }
        .post()
    }
}

/// Paranın yönü.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    /// Kasa ya da bankaya giriş (tahsilat, tedarikçiden iade).
    In,
    /// Kasa ya da bankadan çıkış (tedarikçiye ödeme, maaş, ithalat ön ödemesi, müşteriye iade).
    Out,
}

/// Bir cariyle kasa/banka arasındaki para hareketi (`payments`).
///
/// | Belge | yön | `party_account` |
/// |---|---|---|
/// | Tahsilat | `In` | `SalesReceivable` (120) |
/// | Tedarikçiye ödeme | `Out` | `PurchasePayable` (320) |
/// | Maaş ödemesi | `Out` | `PayrollPayable` (335) |
/// | İthalat ön ödemesi | `Out` | `AdvancesGiven` (159), kapatma yok |
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PartyPayment {
    pub direction: Direction,
    pub party_id: Uuid,
    /// Carinin hesabı.
    pub party_account: RuleKey,
    /// Kasa ya da banka hesabı (`money_accounts.id`).
    pub money_account_id: Uuid,
    /// Ödenen ya da tahsil edilen tutar.
    pub amount: Money,
    /// İşlem günü kurları; para birimi `amount`'unkiyle aynı.
    pub rates: DocumentRates,
    /// Kapatılan belgeler. Kapanmayan kısım carinin hesabında avans olarak kalır.
    pub settlements: Vec<Settlement>,
    /// Belge ile ödeme para birimi farklıysa fişe elle yazılan çevirme kuru (PLAN.md 6.3).
    pub conversion: Option<ExchangeRate>,
}

/// Satırlar (tahsilatta; ödemede taraflar terstir):
/// - Kasa/banka borç: tutar, işlem günü kuruyla.
/// - Cari alacak: para birimi başına bir satır. Kapatılan kısımlar belgedeki değeriyle,
///   kapanmayan kısım işlem günü kuruyla. Carinin o para birimindeki bakiyesi kapatılan
///   kısım kadar (kapanmayan kısım dahil, tahsil edilen tutarın tamamı kadar) değişir.
/// - Kur farkı: TL'de eksik kalan taraf 646 (alacak) ya da 656 (borç) ile dengelenir. EUR
///   alacağın EUR tahsilatında EUR karşılığı sıfırdır.
impl Post for PartyPayment {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let parts = split(self.amount, self.rates, &self.settlements, self.conversion)?;
        let money = self.rates.amounts(self.amount)?;
        let money_account = AccountRef::MoneyAccount(self.money_account_id);
        let party_account = AccountRef::Rule(self.party_account);

        let mut lines = Lines::default();
        match self.direction {
            Direction::In => {
                lines.push(money_account, Side::Debit, money, None, None)?;
                push_party(
                    &mut lines,
                    party_account,
                    Side::Credit,
                    self.party_id,
                    &parts.all()?,
                )?;
            }
            Direction::Out => {
                push_party(
                    &mut lines,
                    party_account,
                    Side::Debit,
                    self.party_id,
                    &parts.all()?,
                )?;
                lines.push(money_account, Side::Credit, money, None, None)?;
            }
        }
        lines.balance_with_fx()?;
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::Currency;
    use crate::amounts::Amounts;
    use crate::posting::sales::tests::{customer, plan_example};
    use crate::posting::tests::{money, summary, tl};

    fn bank() -> Uuid {
        Uuid::from_u128(0xB0)
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    /// PLAN.md 4.2'deki faturanın 120 satırı: 1.050 EUR = 52.500 TL.
    fn plan_invoice_open() -> Amounts {
        plan_example().post().unwrap().lines()[0].amounts()
    }

    fn collect_at(rate: Decimal, amount: Money, settlements: Vec<Settlement>) -> Collection {
        Collection {
            customer_id: customer(),
            money_account_id: bank(),
            amount,
            rates: DocumentRates::new(amount.currency(), rate, rate).unwrap(),
            settlements,
        }
    }

    fn receivable_original(entry: &JournalEntry, side: Side) -> Money {
        Money::sum(
            Currency::Eur,
            entry
                .lines()
                .iter()
                .filter(|line| {
                    line.account() == AccountRef::Rule(RuleKey::SalesReceivable)
                        && line.side() == side
                })
                .map(|line| line.amounts().original),
        )
        .unwrap()
    }

    #[test]
    fn the_collection_of_the_plan_books_an_fx_gain() {
        let open = plan_invoice_open();
        assert_eq!(open.try_amount, tl(dec!(52500)));
        let collection = collect_at(
            dec!(51),
            eur(dec!(1050)),
            vec![Settlement {
                open,
                settled: eur(dec!(1050)),
            }],
        );
        let entry = collection.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Debit,
                    dec!(53550),
                    eur(dec!(1050))
                ),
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
        assert_eq!(entry.lines()[1].party_id(), Some(customer()));
        // EUR raporunda kur farkı yok.
        assert!(entry.lines()[2].amounts().eur_amount.is_zero());

        // Kabul ölçütü: müşterinin EUR bakiyesi sıfırlanır.
        let invoice = plan_example().post().unwrap();
        assert_eq!(
            receivable_original(&invoice, Side::Debit),
            receivable_original(&entry, Side::Credit)
        );
    }

    #[test]
    fn a_lower_rate_books_an_fx_loss() {
        let collection = collect_at(
            dec!(49),
            eur(dec!(1050)),
            vec![Settlement {
                open: plan_invoice_open(),
                settled: eur(dec!(1050)),
            }],
        );
        let entry = collection.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Debit,
                    dec!(51450),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(52500),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(1050),
                    tl(dec!(1050))
                ),
            ]
        );
    }

    #[test]
    fn the_same_rate_books_no_fx_difference() {
        let collection = collect_at(
            dec!(50),
            eur(dec!(1050)),
            vec![Settlement {
                open: plan_invoice_open(),
                settled: eur(dec!(1050)),
            }],
        );
        assert_eq!(collection.post().unwrap().lines().len(), 2);
    }

    #[test]
    fn two_partial_payments_close_the_invoice_to_the_cent() {
        // 1.050 EUR'nun 333,33'ü 51'den, kalanı 52'den.
        let open = plan_invoice_open();
        let first = collect_at(
            dec!(51),
            eur(dec!(333.33)),
            vec![Settlement {
                open,
                settled: eur(dec!(333.33)),
            }],
        )
        .post()
        .unwrap();
        let booked_first = first.lines()[1].amounts();
        // 52.500 × 333,33 / 1.050 = 16.666,50
        assert_eq!(booked_first.try_amount, tl(dec!(16666.50)));

        let rest = open.checked_sub(booked_first).unwrap();
        assert_eq!(rest.original, eur(dec!(716.67)));
        let second = collect_at(
            dec!(52),
            eur(dec!(716.67)),
            vec![Settlement {
                open: rest,
                settled: eur(dec!(716.67)),
            }],
        )
        .post()
        .unwrap();
        let booked = booked_first
            .checked_add(second.lines()[1].amounts())
            .unwrap();
        assert_eq!(booked, open);
    }

    #[test]
    fn an_unapplied_remainder_is_booked_at_todays_rate() {
        // 1.100 EUR geldi, 1.050'si faturayı kapattı; 50 EUR avans 51 kurundan.
        let collection = collect_at(
            dec!(51),
            eur(dec!(1100)),
            vec![Settlement {
                open: plan_invoice_open(),
                settled: eur(dec!(1050)),
            }],
        );
        let entry = collection.post().unwrap();
        let receivable = entry.lines()[1].amounts();
        assert_eq!(receivable.original, eur(dec!(1100)));
        assert_eq!(receivable.try_amount, tl(dec!(55050))); // 52.500 + 2.550
        assert_eq!(entry.lines()[2].amounts().try_amount, tl(dec!(1050)));
    }

    #[test]
    fn invalid_settlements_are_refused() {
        let open = plan_invoice_open();
        let post = |amount, settled| {
            collect_at(dec!(51), amount, vec![Settlement { open, settled }]).post()
        };
        assert_eq!(
            post(eur(dec!(2000)), eur(dec!(1050.01))),
            Err(PostingError::InvalidSettlement)
        );
        assert_eq!(
            post(eur(dec!(1000)), eur(dec!(1050))),
            Err(PostingError::SettlementsExceedPayment)
        );
        assert_eq!(
            post(eur(dec!(1000)), eur(dec!(0))),
            Err(PostingError::InvalidSettlement)
        );
        assert_eq!(
            collect_at(
                dec!(40),
                money(dec!(1050), Currency::Usd),
                vec![Settlement {
                    open,
                    settled: eur(dec!(1050))
                }]
            )
            .post(),
            Err(PostingError::SettlementCurrency {
                payment: Currency::Usd,
                invoice: Currency::Eur
            })
        );
    }

    proptest! {
        #[test]
        fn every_collection_is_balanced_and_clears_what_was_paid(
            rates in crate::posting::sales::tests::arbitrary_rates(),
            invoice_rate in 1_000_000_i64..100_000_000,
            invoices in proptest::collection::vec((1_i64..10_000_000, 1_i64..=100), 0..5),
            extra in 0_i64..1_000_000,
        ) {
            let currency = rates.currency();
            let invoice_rates = match currency {
                Currency::Try => DocumentRates::lira(Decimal::new(invoice_rate, 6)).unwrap(),
                _ => DocumentRates::new(currency, Decimal::new(invoice_rate, 6), Decimal::new(invoice_rate, 6)).unwrap(),
            };
            let mut settlements = Vec::new();
            let mut total = Money::zero(currency);
            for (gross, percent) in invoices {
                let open = invoice_rates.amounts(money(Decimal::new(gross, 2), currency)).unwrap();
                let settled = money(open.original.amount() * Decimal::from(percent) / dec!(100), currency);
                if settled.is_zero() {
                    continue;
                }
                total = total.checked_add(settled).unwrap();
                settlements.push(Settlement { open, settled });
            }
            let amount = total.checked_add(money(Decimal::new(extra, 2), currency)).unwrap();
            prop_assume!(!amount.is_zero());
            let collection = Collection {
                customer_id: customer(),
                money_account_id: bank(),
                amount,
                rates,
                settlements,
            };
            let entry = collection.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
            let credited: Vec<Money> = entry
                .lines()
                .iter()
                .filter(|line| line.account() == AccountRef::Rule(RuleKey::SalesReceivable))
                .map(|line| line.amounts().original)
                .collect();
            prop_assert_eq!(credited, vec![amount]);
        }
    }
}

#[cfg(test)]
mod payment_tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::Currency;
    use crate::amounts::Amounts;
    use crate::posting::tests::{money, summary, tl};

    fn party() -> Uuid {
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

    fn pay(
        direction: Direction,
        party_account: RuleKey,
        amount: Money,
        rates: DocumentRates,
        settlements: Vec<Settlement>,
    ) -> PartyPayment {
        PartyPayment {
            direction,
            party_id: party(),
            party_account,
            money_account_id: bank(),
            amount,
            rates,
            settlements,
            conversion: None,
        }
    }

    /// 49 kurundan kaydedilmiş 1.050 EUR'luk alış faturası: 51.450 TL.
    fn supplier_invoice() -> Amounts {
        eur_at(dec!(49)).amounts(eur(dec!(1050))).unwrap()
    }

    #[test]
    fn paying_a_supplier_at_a_higher_rate_books_an_fx_loss() {
        let open = supplier_invoice();
        let entry = pay(
            Direction::Out,
            RuleKey::PurchasePayable,
            eur(dec!(1050)),
            eur_at(dec!(51)),
            vec![Settlement {
                open,
                settled: eur(dec!(1050)),
            }],
        )
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Debit,
                    dec!(51450),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(53550),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(2100),
                    tl(dec!(2100))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].party_id(), Some(party()));
        // Tedarikçinin EUR bakiyesi kapanır: faturadaki 320 alacağı = ödemedeki 320 borcu.
        assert_eq!(entry.lines()[0].amounts().original, open.original);
    }

    #[test]
    fn a_partial_payment_with_an_advance_part() {
        // 600 EUR ödendi: 500'ü faturayı kısmen kapatır, 100'ü avans (51 kurundan).
        let entry = pay(
            Direction::Out,
            RuleKey::PurchasePayable,
            eur(dec!(600)),
            eur_at(dec!(51)),
            vec![Settlement {
                open: supplier_invoice(),
                settled: eur(dec!(500)),
            }],
        )
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                // 500 × 49 + 100 × 51 = 24.500 + 5.100
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Debit,
                    dec!(29600),
                    eur(dec!(600))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(30600),
                    eur(dec!(600))
                ),
                (
                    AccountRef::Rule(RuleKey::FxLoss),
                    Side::Debit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
            ]
        );
    }

    #[test]
    fn salary_is_paid_against_the_accrual() {
        let lira = DocumentRates::lira(dec!(50)).unwrap();
        let accrual = lira.amounts(tl(dec!(30000))).unwrap();
        let entry = pay(
            Direction::Out,
            RuleKey::PayrollPayable,
            tl(dec!(30000)),
            lira,
            vec![Settlement {
                open: accrual,
                settled: tl(dec!(30000)),
            }],
        )
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::PayrollPayable),
                    Side::Debit,
                    dec!(30000),
                    tl(dec!(30000))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(30000),
                    tl(dec!(30000))
                ),
            ]
        );
    }

    #[test]
    fn an_import_prepayment_goes_to_advances() {
        // PLAN.md 4.2 ithalat 1: 159 borç, 102 alacak.
        let entry = pay(
            Direction::Out,
            RuleKey::AdvancesGiven,
            eur(dec!(1000)),
            eur_at(dec!(49)),
            Vec::new(),
        )
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::AdvancesGiven),
                    Side::Debit,
                    dec!(49000),
                    eur(dec!(1000))
                ),
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Credit,
                    dec!(49000),
                    eur(dec!(1000))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].party_id(), Some(party()));
    }

    #[test]
    fn a_euro_invoice_paid_in_lira_with_a_written_rate() {
        // 1.050 EUR (kur 50) müşteriden 53.550 TL alındı; fişe yazılan kur 51.
        let open = eur_at(dec!(50)).amounts(eur(dec!(1050))).unwrap();
        let mut payment = pay(
            Direction::In,
            RuleKey::SalesReceivable,
            tl(dec!(53550)),
            DocumentRates::lira(dec!(51)).unwrap(),
            vec![Settlement {
                open,
                settled: eur(dec!(1050)),
            }],
        );
        payment.conversion =
            Some(ExchangeRate::new(Currency::Eur, Currency::Try, dec!(51)).unwrap());
        let entry = payment.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::MoneyAccount(bank()),
                    Side::Debit,
                    dec!(53550),
                    tl(dec!(53550))
                ),
                // Müşterinin EUR bakiyesi 1.050 EUR düşer.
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

    fn arbitrary_rates(currency: Currency) -> impl Strategy<Value = DocumentRates> {
        (1_000_000_i64..100_000_000, 1_000_000_i64..100_000_000).prop_map(
            move |(rate, eur_rate)| {
                let (rate, eur_rate) = (Decimal::new(rate, 6), Decimal::new(eur_rate, 6));
                match currency {
                    Currency::Try => DocumentRates::lira(eur_rate),
                    Currency::Eur => DocumentRates::new(currency, eur_rate, eur_rate),
                    Currency::Usd => DocumentRates::new(currency, rate, eur_rate),
                }
                .unwrap()
            },
        )
    }

    fn arbitrary_currency() -> impl Strategy<Value = Currency> {
        prop_oneof![
            Just(Currency::Try),
            Just(Currency::Eur),
            Just(Currency::Usd)
        ]
    }

    proptest! {
        #[test]
        fn every_party_payment_is_balanced(
            (payment_currency, document_currency) in (arbitrary_currency(), arbitrary_currency()),
            seed in (arbitrary_rates(Currency::Try), arbitrary_rates(Currency::Eur), arbitrary_rates(Currency::Usd)),
            today in (arbitrary_rates(Currency::Try), arbitrary_rates(Currency::Eur), arbitrary_rates(Currency::Usd)),
            documents in proptest::collection::vec((1_i64..10_000_000, 1_i64..=100), 0..5),
            extra in 0_i64..1_000_000,
            conversion in 1_000_i64..100_000_000,
            outgoing in any::<bool>(),
        ) {
            let pick = |(t, e, u): &(DocumentRates, DocumentRates, DocumentRates), c| match c {
                Currency::Try => *t,
                Currency::Eur => *e,
                Currency::Usd => *u,
            };
            let document_rates = pick(&seed, document_currency);
            let rates = pick(&today, payment_currency);
            let conversion = (payment_currency != document_currency).then(|| {
                ExchangeRate::new(document_currency, payment_currency, Decimal::new(conversion, 4)).unwrap()
            });
            let mut settlements = Vec::new();
            let mut paid = Money::zero(payment_currency);
            for (gross, percent) in documents {
                let open = document_rates.amounts(money(Decimal::new(gross, 2), document_currency)).unwrap();
                let settled = money(open.original.amount() * Decimal::from(percent) / dec!(100), document_currency);
                if settled.is_zero() {
                    continue;
                }
                let in_payment = match conversion {
                    Some(rate) => rate.convert(settled).unwrap(),
                    None => settled,
                };
                paid = paid.checked_add(in_payment).unwrap();
                settlements.push(Settlement { open, settled });
            }
            let amount = paid.checked_add(money(Decimal::new(extra, 2), payment_currency)).unwrap();
            prop_assume!(!amount.is_zero());
            let payment = PartyPayment {
                direction: if outgoing { Direction::Out } else { Direction::In },
                party_id: party(),
                party_account: if outgoing { RuleKey::PurchasePayable } else { RuleKey::SalesReceivable },
                money_account_id: bank(),
                amount,
                rates,
                settlements: settlements.clone(),
                conversion,
            };
            let entry = payment.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
            // Belge para birimindeki cari satırı kapatılan tutarların toplamını taşır.
            let settled_total = Money::sum(document_currency, settlements.iter().map(|s| s.settled)).unwrap();
            let party_in_document_currency: Vec<Money> = entry
                .lines()
                .iter()
                .filter(|line| line.party_id().is_some() && line.amounts().original.currency() == document_currency)
                .map(|line| line.amounts().original)
                .collect();
            if document_currency != payment_currency && !settled_total.is_zero() {
                prop_assert_eq!(party_in_document_currency, vec![settled_total]);
            }
        }
    }
}
