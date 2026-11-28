//! Satış faturası: 120 / 600 / 391 ve parti bazında 621 / 153 (PLAN.md 4.2).

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::invoice::{self, LineAmounts};
use crate::stock::UnitCost;
use crate::{DocumentRates, Quantity};

/// Satış faturası, muhasebeleştirmeye gereken kadarıyla.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesInvoice {
    pub customer_id: Uuid,
    /// Fatura tarihindeki kurlar; fatura para birimi bunun içinde.
    pub rates: DocumentRates,
    pub lines: Vec<SalesLine>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesLine {
    /// Kalemin fatura para birimindeki tutarları (`invoice::Line::amounts`).
    pub amounts: LineAmounts,
    /// Kalemin düştüğü partiler. Hizmette ve stoğu bekleyen satışta boştur; maliyet o zaman
    /// mal gelip eşlenince yazılır.
    pub lots: Vec<LotIssue>,
}

/// Bir partiden çıkan miktar ve o partinin birim maliyeti.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LotIssue {
    pub lot_id: Uuid,
    pub quantity: Quantity,
    pub unit_cost: UnitCost,
}

/// Satırlar:
/// - 600 alacak: KDV hariç toplam.
/// - 391 alacak: her KDV oranı için bir satır (%0 satırı yazılmaz).
/// - 120 borç (cari): orijinal tutarı faturanın KDV dahil toplamı; TL ve EUR karşılığı 600 ve
///   391 satırlarının karşılıklarının toplamı. Alacak satırları ayrı ayrı çevrildiği için
///   kuruş farkı 120'de toplanır ve fiş her zaman dengelidir. Faturanın `gross_try` ve
///   `gross_eur` alanları bu satırdan alınmalıdır.
/// - Her parti için 621 borç ve 153 alacak (partiyle): `miktar × birim maliyet`, partinin
///   maliyet para biriminde.
impl Post for SalesInvoice {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        self.entry(RuleKey::SalesRevenue)
    }
}

impl SalesInvoice {
    /// Satış fişi; gelir satırı `revenue` hesabına (satışta 600, iadede 610 ters yönde).
    fn entry(&self, revenue: RuleKey) -> Result<JournalEntry, PostingError> {
        if self.lines.is_empty() {
            return Err(PostingError::NoLines);
        }
        let currency = self.rates.currency();
        let amounts: Vec<LineAmounts> = self.lines.iter().map(|line| line.amounts).collect();
        let totals = invoice::totals(currency, &amounts)?;

        let mut credits = Lines::default();
        credits.push(
            AccountRef::Rule(revenue),
            Side::Credit,
            self.rates.amounts(totals.net)?,
            None,
            None,
        )?;
        for (_, vat) in &totals.vat_by_rate {
            credits.push(
                AccountRef::Rule(RuleKey::VatOutput),
                Side::Credit,
                self.rates.amounts(*vat)?,
                None,
                None,
            )?;
        }
        let mut receivable = credits.sum(Side::Credit, currency)?;
        receivable.original = totals.gross;

        let mut lines = Lines::default();
        lines.push(
            AccountRef::Rule(RuleKey::SalesReceivable),
            Side::Debit,
            receivable,
            Some(self.customer_id),
            None,
        )?;
        lines.0.extend(credits.0);
        for issue in self.lines.iter().flat_map(|line| &line.lots) {
            let cost = issue.unit_cost.total(issue.quantity)?;
            lines.push(
                AccountRef::Rule(RuleKey::Cogs),
                Side::Debit,
                cost,
                None,
                None,
            )?;
            lines.push(
                AccountRef::Rule(RuleKey::StockGoods),
                Side::Credit,
                cost,
                None,
                Some(issue.lot_id),
            )?;
        }
        lines.finish()
    }
}

/// Satış iadesi faturası: müşterinin geri verdiği mal ya da sonradan yapılan indirim.
/// Kilitli döneme düşen ya da kısmi iadeler içindir; kilitsiz dönemde tam iade için fatura
/// iptali (`JournalEntry::reversal`) yeterlidir. Kesin kural müşavirin 5. cevabına bağlı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SalesReturn {
    pub customer_id: Uuid,
    /// İade faturasının tarihindeki kurlar.
    pub rates: DocumentRates,
    /// İade edilen kalemler. `lots`: mal geri geliyorsa girdiği partiler ve o partilerin
    /// maliyeti (satıştaki maliyet); indirimde ya da mal dönmüyorsa boş.
    pub lines: Vec<SalesLine>,
}

/// Satırlar (satışın tersi, gelir yerine 610): 120 alacak (cari) / 610 borç / 391 borç; mal
/// dönüyorsa her parti için 153 borç (partiyle) / 621 alacak.
impl Post for SalesReturn {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let invoice = SalesInvoice {
            customer_id: self.customer_id,
            rates: self.rates,
            lines: self.lines.clone(),
        };
        Ok(invoice.entry(RuleKey::SalesReturns)?.reversal())
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::invoice::Line;
    use crate::posting::JournalLine;
    use crate::posting::tests::{money, summary, tl};
    use crate::{Currency, Money, UnitPrice, VatRate};

    pub fn customer() -> Uuid {
        Uuid::from_u128(0xC0)
    }

    pub fn lot() -> Uuid {
        Uuid::from_u128(0x10)
    }

    fn line_amounts(
        quantity: u32,
        price: Decimal,
        vat: Decimal,
        currency: Currency,
    ) -> LineAmounts {
        Line {
            quantity,
            unit_price: price,
            discount_percent: Decimal::ZERO,
            vat_rate: VatRate::from_percent(vat).unwrap(),
        }
        .amounts(currency)
        .unwrap()
    }

    /// Açılışta 29.400 TL olarak kaydedilmiş, 600 EUR maliyetli 10 adet: birim 60 EUR / 2.940 TL.
    fn opening_cost() -> UnitCost {
        UnitCost::new(
            UnitPrice::new(dec!(60), Currency::Eur).unwrap(),
            UnitPrice::new(dec!(2940), Currency::Try).unwrap(),
            UnitPrice::new(dec!(60), Currency::Eur).unwrap(),
        )
        .unwrap()
    }

    pub fn plan_example() -> SalesInvoice {
        // PLAN.md 4.2: 1.000 EUR + %5 KDV = 1.050 EUR, kur 50; maliyet 600 EUR / 29.400 TL.
        SalesInvoice {
            customer_id: customer(),
            rates: DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap(),
            lines: vec![SalesLine {
                amounts: line_amounts(10, dec!(100), dec!(5), Currency::Eur),
                lots: vec![LotIssue {
                    lot_id: lot(),
                    quantity: Quantity::new(10).unwrap(),
                    unit_cost: opening_cost(),
                }],
            }],
        }
    }

    #[test]
    fn the_euro_sale_of_the_plan() {
        let entry = plan_example().post().unwrap();
        let eur = |amount| money(amount, Currency::Eur);
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Debit,
                    dec!(52500),
                    eur(dec!(1050))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesRevenue),
                    Side::Credit,
                    dec!(50000),
                    eur(dec!(1000))
                ),
                (
                    AccountRef::Rule(RuleKey::VatOutput),
                    Side::Credit,
                    dec!(2500),
                    eur(dec!(50))
                ),
                (
                    AccountRef::Rule(RuleKey::Cogs),
                    Side::Debit,
                    dec!(29400),
                    eur(dec!(600))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Credit,
                    dec!(29400),
                    eur(dec!(600))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].party_id(), Some(customer()));
        assert_eq!(entry.lines()[4].lot_id(), Some(lot()));
        assert_eq!(entry.total_debit(), Ok(tl(dec!(81900))));
        assert_eq!(entry.total_credit(), Ok(tl(dec!(81900))));
    }

    #[test]
    fn euro_profit_of_goods_bought_and_sold_in_euro_ignores_the_rate() {
        // Kabul ölçütü: EUR ile alınıp EUR ile satılan malın EUR kârı kurdan etkilenmez.
        let profit_in_euro = |buy_rate: Decimal, sell_rate: Decimal| -> Money {
            let bought = DocumentRates::new(Currency::Eur, buy_rate, buy_rate).unwrap();
            let cost = UnitCost::from_total(
                bought.amounts(money(dec!(600), Currency::Eur)).unwrap(),
                Quantity::new(10).unwrap(),
            )
            .unwrap();
            let mut invoice = plan_example();
            invoice.rates = DocumentRates::new(Currency::Eur, sell_rate, sell_rate).unwrap();
            invoice.lines[0].lots[0].unit_cost = cost;
            let entry = invoice.post().unwrap();
            let eur_of = |key| {
                entry
                    .lines()
                    .iter()
                    .find(|line| line.account() == AccountRef::Rule(key))
                    .map(|line| line.amounts().eur_amount)
                    .unwrap()
            };
            eur_of(RuleKey::SalesRevenue)
                .checked_sub(eur_of(RuleKey::Cogs))
                .unwrap()
        };
        for (buy, sell) in [
            (dec!(49), dec!(50)),
            (dec!(35.5), dec!(52.123456)),
            (dec!(60), dec!(40)),
        ] {
            assert_eq!(profit_in_euro(buy, sell), money(dec!(400), Currency::Eur));
        }
    }

    #[test]
    fn zero_vat_writes_no_vat_line_and_services_no_cost_lines() {
        let invoice = SalesInvoice {
            customer_id: customer(),
            rates: DocumentRates::lira(dec!(50)).unwrap(),
            lines: vec![SalesLine {
                amounts: line_amounts(1, dec!(1500), dec!(0), Currency::Try),
                lots: Vec::new(),
            }],
        };
        let entry = invoice.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Debit,
                    dec!(1500),
                    tl(dec!(1500))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesRevenue),
                    Side::Credit,
                    dec!(1500),
                    tl(dec!(1500))
                ),
            ]
        );
        // 1500 / 50 = 30 EUR
        assert_eq!(
            entry.lines()[0].amounts().eur_amount,
            money(dec!(30), Currency::Eur)
        );
    }

    #[test]
    fn rounding_differences_end_up_in_the_receivable() {
        // USD: 600 ve iki KDV oranı ayrı çevrilir; 120 onların toplamıdır.
        let invoice = SalesInvoice {
            customer_id: customer(),
            rates: DocumentRates::new(Currency::Usd, dec!(43.333333), dec!(50.5)).unwrap(),
            lines: vec![
                SalesLine {
                    amounts: line_amounts(3, dec!(19.99), dec!(16), Currency::Usd),
                    lots: Vec::new(),
                },
                SalesLine {
                    amounts: line_amounts(7, dec!(0.33), dec!(5), Currency::Usd),
                    lots: Vec::new(),
                },
            ],
        };
        let entry = invoice.post().unwrap();
        assert_eq!(entry.total_debit(), entry.total_credit());
        let receivable = entry.lines()[0].amounts();
        // 59,97 + 2,31 = 62,28 net; KDV 9,60 + 0,12 = 9,72; brüt 72,00 USD
        assert_eq!(receivable.original, money(dec!(72.00), Currency::Usd));
        let credits_try = Money::sum(
            Currency::Try,
            entry.lines()[1..]
                .iter()
                .map(|line| line.amounts().try_amount),
        )
        .unwrap();
        assert_eq!(receivable.try_amount, credits_try);
    }

    #[test]
    fn a_sales_return_debits_610_and_brings_the_goods_back() {
        // 10 kalemden 2'si iade, kur 51: 200 EUR + %5 KDV.
        let returned = SalesReturn {
            customer_id: customer(),
            rates: DocumentRates::new(Currency::Eur, dec!(51), dec!(51)).unwrap(),
            lines: vec![SalesLine {
                amounts: line_amounts(2, dec!(100), dec!(5), Currency::Eur),
                lots: vec![LotIssue {
                    lot_id: lot(),
                    quantity: Quantity::new(2).unwrap(),
                    unit_cost: opening_cost(),
                }],
            }],
        };
        let entry = returned.post().unwrap();
        let eur = |amount| money(amount, Currency::Eur);
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::SalesReceivable),
                    Side::Credit,
                    dec!(10710),
                    eur(dec!(210))
                ),
                (
                    AccountRef::Rule(RuleKey::SalesReturns),
                    Side::Debit,
                    dec!(10200),
                    eur(dec!(200))
                ),
                (
                    AccountRef::Rule(RuleKey::VatOutput),
                    Side::Debit,
                    dec!(510),
                    eur(dec!(10))
                ),
                (
                    AccountRef::Rule(RuleKey::Cogs),
                    Side::Credit,
                    dec!(5880),
                    eur(dec!(120))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(5880),
                    eur(dec!(120))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].party_id(), Some(customer()));
        assert_eq!(entry.lines()[4].lot_id(), Some(lot()));
    }

    #[test]
    fn an_invoice_without_lines_is_refused() {
        let mut invoice = plan_example();
        invoice.lines.clear();
        assert_eq!(invoice.post(), Err(PostingError::NoLines));
    }

    #[test]
    fn cancelling_a_sale_nets_every_account_to_zero() {
        use crate::posting::tests::balance;
        let entry = plan_example().post().unwrap();
        let reversal = entry.reversal();
        for line in entry.lines() {
            assert!(balance(&[&entry, &reversal], line.account()).is_zero());
        }
        assert_eq!(reversal.lines()[0].party_id(), Some(customer()));
        assert_eq!(reversal.lines()[0].side(), Side::Credit);
    }

    fn arbitrary_line(currency: Currency) -> impl Strategy<Value = SalesLine> {
        (
            1_u32..500,
            0_i64..100_000_000,
            0_i64..=10_000,
            prop_oneof![Just(dec!(0)), Just(dec!(5)), Just(dec!(16))],
            proptest::option::of((1_u32..50, 0_i64..50_000_000, 1_i64..100_000_000)),
        )
            .prop_map(move |(quantity, price, discount, vat, cost)| {
                let amounts = Line {
                    quantity,
                    unit_price: Decimal::new(price, 4),
                    discount_percent: Decimal::new(discount, 2),
                    vat_rate: VatRate::from_percent(vat).unwrap(),
                }
                .amounts(currency)
                .unwrap();
                let lots = cost
                    .map(|(count, eur_cost, try_cost)| LotIssue {
                        lot_id: lot(),
                        quantity: Quantity::new(count).unwrap(),
                        unit_cost: UnitCost::new(
                            UnitPrice::new(Decimal::new(eur_cost, 4), Currency::Eur).unwrap(),
                            UnitPrice::new(Decimal::new(try_cost, 4), Currency::Try).unwrap(),
                            UnitPrice::new(Decimal::new(eur_cost, 4), Currency::Eur).unwrap(),
                        )
                        .unwrap(),
                    })
                    .into_iter()
                    .collect();
                SalesLine { amounts, lots }
            })
    }

    pub fn arbitrary_rates() -> impl Strategy<Value = DocumentRates> {
        (
            prop_oneof![
                Just(Currency::Try),
                Just(Currency::Eur),
                Just(Currency::Usd)
            ],
            1_000_000_i64..100_000_000,
            1_000_000_i64..100_000_000,
        )
            .prop_map(|(currency, rate, eur_rate)| {
                let eur_rate = Decimal::new(eur_rate, 6);
                match currency {
                    Currency::Try => DocumentRates::lira(eur_rate),
                    Currency::Eur => DocumentRates::new(currency, eur_rate, eur_rate),
                    Currency::Usd => DocumentRates::new(currency, Decimal::new(rate, 6), eur_rate),
                }
                .unwrap()
            })
    }

    fn arbitrary_invoice() -> impl Strategy<Value = SalesInvoice> {
        arbitrary_rates().prop_flat_map(|rates| {
            proptest::collection::vec(arbitrary_line(rates.currency()), 1..15).prop_map(
                move |lines| SalesInvoice {
                    customer_id: customer(),
                    rates,
                    lines,
                },
            )
        })
    }

    proptest! {
        #[test]
        fn every_sales_entry_is_balanced(invoice in arbitrary_invoice()) {
            let amounts: Vec<LineAmounts> = invoice.lines.iter().map(|l| l.amounts).collect();
            let gross = invoice::totals(invoice.rates.currency(), &amounts).unwrap().gross;
            match invoice.post() {
                Ok(entry) => {
                    prop_assert_eq!(entry.total_debit(), entry.total_credit());
                    let receivable: Vec<&JournalLine> = entry
                        .lines()
                        .iter()
                        .filter(|line| line.account() == AccountRef::Rule(RuleKey::SalesReceivable))
                        .collect();
                    // Tamamen iskontolu ama partili fatura: yalnızca maliyet satırları kalır.
                    prop_assert_eq!(receivable.len(), usize::from(!gross.is_zero()));
                    if let Some(line) = receivable.first() {
                        prop_assert_eq!(line.amounts().original, gross);
                    }
                }
                // Tamamen iskontolu fatura: yazılacak satır kalmaz.
                Err(PostingError::TooFewLines) => prop_assert!(gross.is_zero()),
                Err(error) => prop_assert!(false, "{error}"),
            }
        }
    }
}
