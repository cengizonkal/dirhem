//! İthalat: mal girişi (avansın kapanması) ve ithalat masrafları (PLAN.md 4.2, 6.6).
//!
//! Ön ödeme bir [`PartyPayment`](super::PartyPayment)'tır: yön dışarı, hesap 159.

use rust_decimal::Decimal;
use uuid::Uuid;

use super::purchase::{PurchaseLine, goods_debits};
use super::settlement::{push_party, split};
use super::{
    AccountRef, JournalEntry, Lines, PaidWith, Post, PostingError, RuleKey, Settlement, Side,
};
use crate::amounts::Amounts;
use crate::distribution::{CostShare, distribute_cost};
use crate::{Currency, DocumentRates, Money};

/// İthal malın gelmesi: tedarikçinin faturası stoğa girer, verilen avans kapanır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportReceipt {
    pub supplier_id: Uuid,
    /// Tedarikçi faturasının tarihindeki kurlar; fatura para birimi bunun içinde.
    pub rates: DocumentRates,
    /// Faturanın kalemleri; her kalem bir parti açar. Yalnızca mal bedeli: masraflar
    /// [`ImportCost`] ile ayrıca yazılır.
    pub lines: Vec<PurchaseLine>,
    /// Faturaya kapanan avanslar: avans ödemesinin açık kısmı (159 satırındaki defter değeri,
    /// önceki kullanımlar düşülmüş) ve bu faturada kullanılan tutar. Avans ile fatura aynı
    /// para biriminde olmalıdır.
    pub advances: Vec<Settlement>,
}

/// Satırlar:
/// - Her kalem için 153 borç (partiyle) ve varsa KDV oranı başına 191 borç: fatura kuruyla,
///   alış faturasıyla aynı.
/// - 159 alacak (tedarikçi): kullanılan avansların defter değeri (ödendiği günün kuru).
/// - 320 alacak (tedarikçi): faturanın avansı aşan kısmı, fatura kuruyla.
/// - Kur farkı: kullanılan avansın fatura kuruyla değeri ile defter değeri arasındaki fark
///   646 / 656'ya gider. Kalemlerin ayrı çevrilmesinden doğan kuruş farkı 320'dedir; fatura
///   tamamen avansla kapanıyorsa kur farkına karışır.
impl Post for ImportReceipt {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let currency = self.rates.currency();
        let (mut lines, gross) = goods_debits(self.rates, &self.lines)?;
        let (debit_try, debit_eur) = lines.totals(Side::Debit)?;
        let parts = split(gross, self.rates, &self.advances, None)?;

        let used = Money::sum(currency, self.advances.iter().map(|a| a.settled))?;
        let rest = gross.checked_sub(used)?;
        push_party(
            &mut lines,
            AccountRef::Rule(RuleKey::AdvancesGiven),
            Side::Credit,
            self.supplier_id,
            &parts.settled,
        )?;
        if !rest.is_zero() {
            let used_now = self.rates.amounts(used)?;
            let payable = Amounts {
                original: rest,
                try_amount: debit_try.checked_sub(used_now.try_amount)?,
                eur_amount: debit_eur.checked_sub(used_now.eur_amount)?,
            };
            lines.push(
                AccountRef::Rule(RuleKey::PurchasePayable),
                Side::Credit,
                payable,
                Some(self.supplier_id),
                None,
            )?;
        }
        lines.balance_with_fx()?;
        lines.finish()
    }
}

/// Bir masrafın bir partiye düşen payı.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LotShare {
    pub lot_id: Uuid,
    pub share: CostShare,
}

/// İthalat masrafı: navlun, gümrük, nakliye, gümrükçü hizmet bedeli (`import_costs`).
/// Masraf partilerin maliyetine eklenir (153); KDV'si indirilebiliyorsa 191'e yazılır.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ImportCost {
    /// Masrafı kesen cariye borç (320) ya da kasa/bankadan peşin.
    pub paid_with: PaidWith,
    /// Masrafın KDV hariç tutarı, masraf belgesinin kuruyla üç haliyle.
    pub net: Amounts,
    /// Masrafın KDV'si (gümrükte ödenen ithalat KDV'si dahil), aynı para biriminde; yoksa sıfır.
    pub vat: Amounts,
    /// İthalatta ödenen KDV indirilebiliyor mu? Müşavirle netleşecek; varsayılan `true`.
    /// `true`: KDV 191'e. `false`: KDV de masraf gibi partilere dağıtılır ve maliyete girer.
    pub vat_deductible: bool,
    /// Net tutarın partilere dağılımı (`distribution::distribute_cost` sonucu).
    pub allocations: Vec<LotShare>,
}

impl ImportCost {
    /// Partilerin maliyetine eklenecek tutarlar: net payı ve KDV indirilemiyorsa KDV payı.
    /// Parti maliyeti `distribution::landed_amounts`'a bu paylar verilerek hesaplanır.
    pub fn lot_costs(&self) -> Result<Vec<LotShare>, PostingError> {
        if self.allocations.is_empty() {
            return Err(PostingError::NoLines);
        }
        let try_sum = Money::sum(
            Currency::Try,
            self.allocations.iter().map(|a| a.share.try_amount),
        )?;
        let eur_sum = Money::sum(
            Currency::Eur,
            self.allocations.iter().map(|a| a.share.eur_amount),
        )?;
        if try_sum != self.net.try_amount || eur_sum != self.net.eur_amount {
            return Err(PostingError::AllocationMismatch);
        }
        if self.vat_deductible || self.vat.is_zero() {
            return Ok(self.allocations.clone());
        }
        // KDV, net masrafın dağıldığı oranda dağıtılır.
        let weights: Vec<Decimal> = self
            .allocations
            .iter()
            .map(|a| a.share.try_amount.amount().abs())
            .collect();
        let vat_shares = distribute_cost(self.vat.try_amount, self.vat.eur_amount, &weights)?;
        self.allocations
            .iter()
            .zip(vat_shares)
            .map(|(allocation, vat)| {
                Ok(LotShare {
                    lot_id: allocation.lot_id,
                    share: CostShare {
                        try_amount: allocation.share.try_amount.checked_add(vat.try_amount)?,
                        eur_amount: allocation.share.eur_amount.checked_add(vat.eur_amount)?,
                    },
                })
            })
            .collect()
    }
}

/// Satırlar:
/// - Her parti için 153 borç (partiyle): masraf payı (ve indirilemeyen KDV payı). Satır EUR
///   masrafta EUR, diğerlerinde TL'dir; partinin kendi para birimindeki maliyeti
///   `landed_amounts`'ta hesaplanır.
/// - KDV indirilebiliyorsa 191 borç.
/// - Masrafın KDV dahil tutarı: 320 alacak (cari) ya da kasa/banka alacak.
impl Post for ImportCost {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let total = self.net.checked_add(self.vat)?;
        let euro = self.net.original.currency() == Currency::Eur;
        let mut lines = Lines::default();
        for lot in self.lot_costs()? {
            let original = if euro {
                lot.share.eur_amount
            } else {
                lot.share.try_amount
            };
            lines.push_signed(
                AccountRef::Rule(RuleKey::StockGoods),
                Side::Debit,
                Amounts {
                    original,
                    try_amount: lot.share.try_amount,
                    eur_amount: lot.share.eur_amount,
                },
                None,
                Some(lot.lot_id),
            )?;
        }
        if self.vat_deductible {
            lines.push_signed(
                AccountRef::Rule(RuleKey::VatInput),
                Side::Debit,
                self.vat,
                None,
                None,
            )?;
        }
        let (account, party) = self.paid_with.account();
        lines.push_signed(account, Side::Credit, total, party, None)?;
        lines.finish()
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::dec;

    use super::*;
    use crate::invoice::Line;
    use crate::posting::tests::{money, summary, tl};
    use crate::{Quantity, VatRate, stock::UnitCost};

    fn supplier() -> Uuid {
        Uuid::from_u128(0x5A)
    }

    fn carrier() -> Uuid {
        Uuid::from_u128(0xCA)
    }

    fn lot(n: u128) -> Uuid {
        Uuid::from_u128(0x100 + n)
    }

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn eur_at(rate: Decimal) -> DocumentRates {
        DocumentRates::new(Currency::Eur, rate, rate).unwrap()
    }

    fn goods(n: u128, quantity: u32, price: Decimal) -> PurchaseLine {
        PurchaseLine {
            lot_id: lot(n),
            amounts: Line {
                quantity,
                unit_price: price,
                discount_percent: Decimal::ZERO,
                vat_rate: VatRate::ZERO,
            }
            .amounts(Currency::Eur)
            .unwrap(),
        }
    }

    /// 1.000 EUR avans, 49 kurundan ödenmiş: 49.000 TL.
    fn advance(amount: Decimal) -> Amounts {
        eur_at(dec!(49)).amounts(eur(amount)).unwrap()
    }

    fn receipt(advances: Vec<Settlement>) -> ImportReceipt {
        // 1.200 EUR'luk fatura, kur 50: 8 × 100 ve 4 × 100.
        ImportReceipt {
            supplier_id: supplier(),
            rates: eur_at(dec!(50)),
            lines: vec![goods(1, 8, dec!(100)), goods(2, 4, dec!(100))],
            advances,
        }
    }

    #[test]
    fn goods_arrive_and_close_the_advance() {
        // Kabul ölçütü: ön ödemeli ithalatta avans mal gelince kapanır.
        let open = advance(dec!(1000));
        let entry = receipt(vec![Settlement {
            open,
            settled: eur(dec!(1000)),
        }])
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(40000),
                    eur(dec!(800))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(20000),
                    eur(dec!(400))
                ),
                // Avans defter değeriyle kapanır; 1.000 EUR'luk 159 bakiyesi sıfırlanır.
                (
                    AccountRef::Rule(RuleKey::AdvancesGiven),
                    Side::Credit,
                    dec!(49000),
                    eur(dec!(1000))
                ),
                // Avansı aşan 200 EUR fatura kuruyla tedarikçiye borç.
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(10000),
                    eur(dec!(200))
                ),
                // Avans 49'dan ödendi, mal 50'den girdi.
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(1000),
                    tl(dec!(1000))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].lot_id(), Some(lot(1)));
        assert_eq!(entry.lines()[2].party_id(), Some(supplier()));
        assert_eq!(entry.lines()[3].party_id(), Some(supplier()));
    }

    #[test]
    fn a_larger_advance_stays_open_for_the_rest() {
        let open = advance(dec!(1500));
        let entry = receipt(vec![Settlement {
            open,
            settled: eur(dec!(1200)),
        }])
        .post()
        .unwrap();
        let credits: Vec<_> = summary(&entry).into_iter().skip(2).collect();
        assert_eq!(
            credits,
            vec![
                (
                    AccountRef::Rule(RuleKey::AdvancesGiven),
                    Side::Credit,
                    dec!(58800),
                    eur(dec!(1200))
                ),
                (
                    AccountRef::Rule(RuleKey::FxGain),
                    Side::Credit,
                    dec!(1200),
                    tl(dec!(1200))
                ),
            ]
        );
    }

    #[test]
    fn without_an_advance_it_is_a_plain_purchase() {
        let entry = receipt(Vec::new()).post().unwrap();
        assert_eq!(
            summary(&entry)[2],
            (
                AccountRef::Rule(RuleKey::PurchasePayable),
                Side::Credit,
                dec!(60000),
                eur(dec!(1200))
            )
        );
        assert_eq!(entry.lines().len(), 3);
    }

    fn freight(vat_deductible: bool) -> ImportCost {
        // Navlun 300 EUR + 48 EUR KDV, masraf günü kuru 51; partilere 2 : 1.
        let rates = eur_at(dec!(51));
        let net = rates.amounts(eur(dec!(300))).unwrap();
        let shares = distribute_cost(net.try_amount, net.eur_amount, &[dec!(2), dec!(1)]).unwrap();
        ImportCost {
            paid_with: PaidWith::Supplier(carrier()),
            net,
            vat: rates.amounts(eur(dec!(48))).unwrap(),
            vat_deductible,
            allocations: vec![
                LotShare {
                    lot_id: lot(1),
                    share: shares[0],
                },
                LotShare {
                    lot_id: lot(2),
                    share: shares[1],
                },
            ],
        }
    }

    #[test]
    fn import_costs_go_into_the_lots_and_vat_to_191() {
        let entry = freight(true).post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(10200),
                    eur(dec!(200))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(5100),
                    eur(dec!(100))
                ),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Debit,
                    dec!(2448),
                    eur(dec!(48))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(17748),
                    eur(dec!(348))
                ),
            ]
        );
        assert_eq!(entry.lines()[1].lot_id(), Some(lot(2)));
        assert_eq!(entry.lines()[3].party_id(), Some(carrier()));
    }

    #[test]
    fn non_deductible_import_vat_becomes_cost() {
        let cost = freight(false);
        let entry = cost.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(11832),
                    eur(dec!(232))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(5916),
                    eur(dec!(116))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(17748),
                    eur(dec!(348))
                ),
            ]
        );
        // Partinin maliyetine giden pay da aynıdır.
        assert_eq!(
            cost.lot_costs().unwrap()[0].share.try_amount,
            tl(dec!(11832))
        );
    }

    #[test]
    fn customs_paid_from_the_bank_in_lira() {
        let lira = DocumentRates::lira(dec!(51)).unwrap();
        let net = lira.amounts(tl(dec!(5000))).unwrap();
        let shares = distribute_cost(net.try_amount, net.eur_amount, &[dec!(1), dec!(1)]).unwrap();
        let bank = Uuid::from_u128(0xB0);
        let entry = ImportCost {
            paid_with: PaidWith::MoneyAccount(bank),
            net,
            vat: lira.amounts(tl(dec!(8000))).unwrap(),
            vat_deductible: true,
            allocations: vec![
                LotShare {
                    lot_id: lot(1),
                    share: shares[0],
                },
                LotShare {
                    lot_id: lot(2),
                    share: shares[1],
                },
            ],
        }
        .post()
        .unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(2500),
                    tl(dec!(2500))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(2500),
                    tl(dec!(2500))
                ),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Debit,
                    dec!(8000),
                    tl(dec!(8000))
                ),
                (
                    AccountRef::MoneyAccount(bank),
                    Side::Credit,
                    dec!(13000),
                    tl(dec!(13000))
                ),
            ]
        );
    }

    #[test]
    fn shares_must_add_up_to_the_cost() {
        let mut cost = freight(true);
        cost.allocations.pop();
        assert_eq!(cost.post(), Err(PostingError::AllocationMismatch));
    }

    #[test]
    fn the_lot_cost_is_goods_plus_its_share_of_costs() {
        // Kabul ölçütü: partinin birim maliyeti mal bedeli ile masraf payının toplamıdır.
        let receipt = receipt(Vec::new());
        let goods_line = receipt.rates.amounts(receipt.lines[0].amounts.net).unwrap();
        let cost = freight(true);
        let shares: Vec<CostShare> = cost
            .lot_costs()
            .unwrap()
            .into_iter()
            .filter(|s| s.lot_id == lot(1))
            .map(|s| s.share)
            .collect();
        let landed =
            crate::distribution::landed_amounts(goods_line, &shares, receipt.rates).unwrap();
        let unit = UnitCost::from_total(landed, Quantity::new(8).unwrap()).unwrap();
        // (40.000 + 10.200) / 8 = 6.275 TL; (800 + 200) / 8 = 125 EUR.
        assert_eq!(unit.try_cost().amount(), dec!(6275));
        assert_eq!(unit.eur_cost().amount(), dec!(125));
    }

    proptest! {
        #[test]
        fn every_import_receipt_is_balanced(
            rates in crate::posting::sales::tests::arbitrary_rates(),
            advance_rate in 1_000_000_i64..100_000_000,
            goods in proptest::collection::vec((1_u32..100, 100_i64..10_000_000), 1..8),
            advances in proptest::collection::vec((1_i64..10_000_000, 1_i64..=100), 0..3),
        ) {
            let currency = rates.currency();
            let lines: Vec<PurchaseLine> = goods
                .into_iter()
                .enumerate()
                .map(|(n, (quantity, price))| PurchaseLine {
                    lot_id: lot(n as u128),
                    amounts: Line {
                        quantity,
                        unit_price: Decimal::new(price, 4),
                        discount_percent: Decimal::ZERO,
                        vat_rate: VatRate::ZERO,
                    }
                    .amounts(currency)
                    .unwrap(),
                })
                .collect();
            let gross = Money::sum(currency, lines.iter().map(|l| l.amounts.net)).unwrap();
            let advance_rates = match currency {
                Currency::Try => DocumentRates::lira(Decimal::new(advance_rate, 6)).unwrap(),
                _ => DocumentRates::new(currency, Decimal::new(advance_rate, 6), Decimal::new(advance_rate, 6)).unwrap(),
            };
            let mut left = gross;
            let mut settlements = Vec::new();
            for (amount, percent) in advances {
                let open = advance_rates.amounts(money(Decimal::new(amount, 2), currency)).unwrap();
                let wanted = money(open.original.amount() * Decimal::from(percent) / dec!(100), currency);
                let settled = if wanted.checked_sub(left).unwrap().is_negative() { wanted } else { left };
                if settled.is_zero() {
                    continue;
                }
                left = left.checked_sub(settled).unwrap();
                settlements.push(Settlement { open, settled });
            }
            let receipt = ImportReceipt { supplier_id: supplier(), rates, lines, advances: settlements };
            let entry = receipt.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
        }

        #[test]
        fn every_import_cost_is_balanced(
            rates in crate::posting::sales::tests::arbitrary_rates(),
            net in 1_i64..100_000_000,
            vat_percent in prop_oneof![Just(0_i64), Just(5), Just(16)],
            weights in proptest::collection::vec(1_u32..1000, 1..10),
            vat_deductible in any::<bool>(),
            on_credit in any::<bool>(),
        ) {
            let currency = rates.currency();
            let net = rates.amounts(money(Decimal::new(net, 2), currency)).unwrap();
            let vat = rates
                .amounts(money(net.original.amount() * Decimal::from(vat_percent) / dec!(100), currency))
                .unwrap();
            let weights: Vec<Decimal> = weights.into_iter().map(Decimal::from).collect();
            let shares = distribute_cost(net.try_amount, net.eur_amount, &weights).unwrap();
            let cost = ImportCost {
                paid_with: if on_credit { PaidWith::Supplier(carrier()) } else { PaidWith::MoneyAccount(lot(999)) },
                net,
                vat,
                vat_deductible,
                allocations: shares
                    .into_iter()
                    .enumerate()
                    .map(|(n, share)| LotShare { lot_id: lot(n as u128), share })
                    .collect(),
            };
            let entry = cost.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
            let stock = Money::sum(
                Currency::Try,
                entry.lines().iter()
                    .filter(|line| line.account() == AccountRef::Rule(RuleKey::StockGoods))
                    .map(|line| line.amounts().try_amount),
            ).unwrap();
            let expected = if vat_deductible { net.try_amount } else { net.try_amount.checked_add(vat.try_amount).unwrap() };
            prop_assert_eq!(stock, expected);
        }
    }
}
