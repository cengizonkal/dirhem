//! Yerel alış faturası: 153 (parti bazında) / 191 / 320.

use uuid::Uuid;

use super::{AccountRef, JournalEntry, Lines, Post, PostingError, RuleKey, Side};
use crate::invoice::{self, LineAmounts};
use crate::{DocumentRates, Money};

/// Türkiye ya da KKTC'den mal alışı. İthalat (avans, masraf dağıtımı) Faz 2'dedir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseInvoice {
    pub supplier_id: Uuid,
    /// Fatura tarihindeki kurlar; fatura para birimi bunun içinde.
    pub rates: DocumentRates,
    pub lines: Vec<PurchaseLine>,
}

/// Bir alış kalemi. Her kalem bir parti açar (ürün + SKT + maliyet).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PurchaseLine {
    /// Kalemin açtığı parti.
    pub lot_id: Uuid,
    /// Kalemin fatura para birimindeki tutarları.
    pub amounts: LineAmounts,
}

/// Satırlar:
/// - Her kalem için 153 borç (partiyle): kalemin KDV hariç tutarı. Partinin birim maliyeti
///   aynı tutardan çıkar (`UnitCost::from_total`).
/// - 191 borç: her KDV oranı için bir satır (%0 yazılmaz).
/// - 320 alacak (cari): orijinal tutarı faturanın KDV dahil toplamı; TL ve EUR karşılığı borç
///   satırlarının toplamı. Kuruş farkı 320'de toplanır, fiş her zaman dengelidir.
impl Post for PurchaseInvoice {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let (mut lines, gross) = goods_debits(self.rates, &self.lines)?;
        let mut payable = lines.sum(Side::Debit, self.rates.currency())?;
        payable.original = gross;
        lines.push(
            AccountRef::Rule(RuleKey::PurchasePayable),
            Side::Credit,
            payable,
            Some(self.supplier_id),
            None,
        )?;
        lines.finish()
    }
}

/// Alış ve ithalat faturasının borç tarafı: kalem başına 153 (partiyle) ve KDV oranı başına
/// 191. İkincisi faturanın KDV dahil toplamıdır.
pub(super) fn goods_debits(
    rates: DocumentRates,
    purchase_lines: &[PurchaseLine],
) -> Result<(Lines, Money), PostingError> {
    if purchase_lines.is_empty() {
        return Err(PostingError::NoLines);
    }
    let amounts: Vec<LineAmounts> = purchase_lines.iter().map(|line| line.amounts).collect();
    let totals = invoice::totals(rates.currency(), &amounts)?;

    let mut lines = Lines::default();
    for line in purchase_lines {
        lines.push(
            AccountRef::Rule(RuleKey::StockGoods),
            Side::Debit,
            rates.amounts(line.amounts.net)?,
            None,
            Some(line.lot_id),
        )?;
    }
    for (_, vat) in &totals.vat_by_rate {
        lines.push(
            AccountRef::Rule(RuleKey::VatInput),
            Side::Debit,
            rates.amounts(*vat)?,
            None,
            None,
        )?;
    }
    Ok((lines, totals.gross))
}

/// Alış iadesi: tedarikçiye geri verilen mal için alınan iade faturası. Alış faturasının tersi:
/// 320 borç / 153 alacak (iade edilen partiden, iade belgesindeki tutarla) / 191 alacak.
///
/// İade tutarı partinin maliyetinden (masraf payları dahil) farklıysa fark partide kalır;
/// müşavirin cevabına göre ayrı bir satıra alınabilir.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PurchaseReturn {
    pub supplier_id: Uuid,
    /// İade belgesinin tarihindeki kurlar.
    pub rates: DocumentRates,
    /// İade edilen kalemler; `lot_id` malın çıktığı partidir.
    pub lines: Vec<PurchaseLine>,
}

impl Post for PurchaseReturn {
    fn post(&self) -> Result<JournalEntry, PostingError> {
        let invoice = PurchaseInvoice {
            supplier_id: self.supplier_id,
            rates: self.rates,
            lines: self.lines.clone(),
        };
        Ok(invoice.post()?.reversal())
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::invoice::Line;
    use crate::posting::tests::{money, summary, tl};
    use crate::stock::UnitCost;
    use crate::{Currency, Quantity, VatRate};

    fn supplier() -> Uuid {
        Uuid::from_u128(0x5A)
    }

    fn lot(n: u128) -> Uuid {
        Uuid::from_u128(0x100 + n)
    }

    fn line(
        n: u128,
        quantity: u32,
        price: Decimal,
        vat: Decimal,
        currency: Currency,
    ) -> PurchaseLine {
        PurchaseLine {
            lot_id: lot(n),
            amounts: Line {
                quantity,
                unit_price: price,
                discount_percent: Decimal::ZERO,
                vat_rate: VatRate::from_percent(vat).unwrap(),
            }
            .amounts(currency)
            .unwrap(),
        }
    }

    #[test]
    fn a_local_purchase_in_lira() {
        // 20 × 150 TL %16 + 5 × 40 TL %5 → 153: 3.000 + 200; 191: 480 + 10; 320: 3.690
        let invoice = PurchaseInvoice {
            supplier_id: supplier(),
            rates: DocumentRates::lira(dec!(50)).unwrap(),
            lines: vec![
                line(1, 20, dec!(150), dec!(16), Currency::Try),
                line(2, 5, dec!(40), dec!(5), Currency::Try),
            ],
        };
        let entry = invoice.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(3000),
                    tl(dec!(3000))
                ),
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Debit,
                    dec!(200),
                    tl(dec!(200))
                ),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Debit,
                    dec!(10),
                    tl(dec!(10))
                ),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Debit,
                    dec!(480),
                    tl(dec!(480))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Credit,
                    dec!(3690),
                    tl(dec!(3690))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].lot_id(), Some(lot(1)));
        assert_eq!(entry.lines()[1].lot_id(), Some(lot(2)));
        assert_eq!(entry.lines()[4].party_id(), Some(supplier()));
        // 3.690 / 50 = 73,80 EUR
        assert_eq!(
            entry.lines()[4].amounts().eur_amount,
            money(dec!(73.80), Currency::Eur)
        );

        // Partinin birim maliyeti kalemin 153 tutarından: 3.000 / 20 = 150 TL, 60 / 20 = 3 EUR.
        let cost =
            UnitCost::from_total(entry.lines()[0].amounts(), Quantity::new(20).unwrap()).unwrap();
        assert_eq!(cost.try_cost().amount(), dec!(150));
        assert_eq!(cost.eur_cost().amount(), dec!(3));
    }

    #[test]
    fn a_purchase_in_euro_keeps_the_euro_cost() {
        let invoice = PurchaseInvoice {
            supplier_id: supplier(),
            rates: DocumentRates::new(Currency::Eur, dec!(49.5), dec!(49.5)).unwrap(),
            lines: vec![line(1, 10, dec!(60), dec!(5), Currency::Eur)],
        };
        let entry = invoice.post().unwrap();
        let stock = entry.lines()[0].amounts();
        assert_eq!(stock.original, money(dec!(600), Currency::Eur));
        assert_eq!(stock.eur_amount, money(dec!(600), Currency::Eur));
        assert_eq!(stock.try_amount, tl(dec!(29700)));
        assert_eq!(
            entry.lines()[2].amounts().original,
            money(dec!(630), Currency::Eur)
        );
    }

    #[test]
    fn a_vat_included_purchase_owes_the_total_on_the_invoice() {
        // 250 × 0,60 EUR, KDV %5 dahil = 150,00 EUR → 153: 142,86; 191: 7,14; 320: 150,00.
        let invoice = PurchaseInvoice {
            supplier_id: supplier(),
            rates: DocumentRates::new(Currency::Eur, dec!(50), dec!(50)).unwrap(),
            lines: vec![PurchaseLine {
                lot_id: lot(1),
                amounts: Line {
                    quantity: 250,
                    unit_price: dec!(0.60),
                    discount_percent: Decimal::ZERO,
                    vat_rate: VatRate::from_percent(dec!(5)).unwrap(),
                }
                .amounts_vat_included(Currency::Eur)
                .unwrap(),
            }],
        };
        let entry = invoice.post().unwrap();
        let originals: Vec<Money> = entry.lines().iter().map(|l| l.amounts().original).collect();
        assert_eq!(
            originals,
            vec![
                money(dec!(142.86), Currency::Eur),
                money(dec!(7.14), Currency::Eur),
                money(dec!(150), Currency::Eur),
            ]
        );
        assert_eq!(entry.total_debit(), entry.total_credit());
    }

    #[test]
    fn a_purchase_return_reverses_the_invoice_lines() {
        let returned = PurchaseReturn {
            supplier_id: supplier(),
            rates: DocumentRates::lira(dec!(50)).unwrap(),
            lines: vec![line(1, 2, dec!(150), dec!(16), Currency::Try)],
        };
        let entry = returned.post().unwrap();
        assert_eq!(
            summary(&entry),
            vec![
                (
                    AccountRef::Rule(RuleKey::StockGoods),
                    Side::Credit,
                    dec!(300),
                    tl(dec!(300))
                ),
                (
                    AccountRef::Rule(RuleKey::VatInput),
                    Side::Credit,
                    dec!(48),
                    tl(dec!(48))
                ),
                (
                    AccountRef::Rule(RuleKey::PurchasePayable),
                    Side::Debit,
                    dec!(348),
                    tl(dec!(348))
                ),
            ]
        );
        assert_eq!(entry.lines()[0].lot_id(), Some(lot(1)));
        assert_eq!(entry.lines()[2].party_id(), Some(supplier()));
    }

    proptest! {
        #[test]
        fn every_purchase_entry_is_balanced(
            rates in crate::posting::sales::tests::arbitrary_rates(),
            raw in proptest::collection::vec(
                (1_u32..1000, 100_i64..100_000_000, prop_oneof![Just(dec!(0)), Just(dec!(5)), Just(dec!(16))]),
                1..15,
            ),
        ) {
            let currency = rates.currency();
            let lines: Vec<PurchaseLine> = raw
                .into_iter()
                .enumerate()
                .map(|(n, (quantity, price, vat))| line(n as u128, quantity, Decimal::new(price, 4), vat, currency))
                .collect();
            let invoice = PurchaseInvoice { supplier_id: supplier(), rates, lines };
            let entry = invoice.post().unwrap();
            prop_assert_eq!(entry.total_debit(), entry.total_credit());
        }
    }
}
