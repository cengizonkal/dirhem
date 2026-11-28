//! Belge eşleştirme (kapatma): bir ödemenin, çekin ya da avansın kapattığı belgelerin
//! defterdeki değeri. Tahsilat, tedarikçi ödemesi, çek ve ithalat avansı bunu paylaşır
//! (PLAN.md 6.3).
//!
//! Kapatılan kısım defterde belgenin kendi kuruyla durur; ödeme ise günün kuruyla gelir.
//! Aradaki fark kur farkıdır ve satır bu iki değer yan yana yazılınca kendiliğinden çıkar
//! (`Lines::balance_with_fx`).

use std::collections::BTreeMap;

use uuid::Uuid;

use super::{AccountRef, Lines, PostingError, Side};
use crate::amounts::Amounts;
use crate::{Currency, DocumentRates, ExchangeRate, Money};

/// Bir belgenin (ya da bir kısmının) kapatılması.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settlement {
    /// Belgenin henüz kapanmamış kısmı: kendi para biriminde ve defterdeki TL ile EUR
    /// değerleriyle (belgenin kuruyla). Belgenin cari satırından (120, 320, 159 …), o güne
    /// kadarki kapatmalar düşülerek bulunur.
    pub open: Amounts,
    /// Bu işlemle kapanan kısım, belgenin para biriminde.
    pub settled: Money,
}

/// Kapatmanın sonucu.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Split {
    /// Kapatılan belgelerin defter değeri, belge para birimine göre toplanmış (para birimi
    /// sırasıyla). Kısmi kapatmada açık kısmın orantılı payı; kalanın tamamı kapanıyorsa açık
    /// değerin kendisi (kuruş kalmaz).
    pub settled: Vec<Amounts>,
    /// Hiçbir belgeye kapanmayan kısım, işlem günü kuruyla (avans ya da sonra eşlenecek tutar).
    pub unapplied: Option<Amounts>,
}

impl Split {
    /// Kapatılan ve kapanmayan kısımlar birlikte, para birimine göre toplanmış.
    pub fn all(&self) -> Result<Vec<Amounts>, PostingError> {
        by_currency(self.settled.iter().copied().chain(self.unapplied))
    }
}

/// `amount`'un (işlemin para biriminde, `rates` günün kurları) `settlements`'ı kapatmasını
/// hesaplar.
///
/// Belge ile işlemin para birimi farklıysa (ör. EUR fatura TL ile ödendi) çevirme kuru
/// `conversion` ile verilir; kapanan tutarın işlemdeki karşılığı bu kurla bulunur (PLAN.md 6.3:
/// kur fişe elle yazılır). Kapatılanların işlemdeki karşılığı işlem tutarını aşamaz.
pub(super) fn split(
    amount: Money,
    rates: DocumentRates,
    settlements: &[Settlement],
    conversion: Option<ExchangeRate>,
) -> Result<Split, PostingError> {
    let currency = rates.currency();
    if amount.is_zero() || amount.is_negative() {
        return Err(PostingError::NotPositive);
    }
    let mut used = Money::zero(currency);
    let mut settled = Vec::with_capacity(settlements.len());
    for settlement in settlements {
        let document_currency = settlement.open.original.currency();
        let part = settlement.settled;
        if part.currency() != document_currency {
            return Err(PostingError::InvalidSettlement);
        }
        let over = part.checked_sub(settlement.open.original)?;
        if part.is_zero() || part.is_negative() || !(over.is_negative() || over.is_zero()) {
            return Err(PostingError::InvalidSettlement);
        }
        let paid = if document_currency == currency {
            part
        } else {
            let mismatch = PostingError::SettlementCurrency {
                payment: currency,
                invoice: document_currency,
            };
            let Some(rate) = conversion else {
                return Err(mismatch);
            };
            if ![rate.base(), rate.quote()].contains(&document_currency)
                || ![rate.base(), rate.quote()].contains(&currency)
            {
                return Err(mismatch);
            }
            rate.convert(part)?
        };
        used = used.checked_add(paid)?;
        settled.push(settlement.open.portion(part)?);
    }
    let rest = amount.checked_sub(used)?;
    if rest.is_negative() {
        return Err(PostingError::SettlementsExceedPayment);
    }
    Ok(Split {
        settled: by_currency(settled)?,
        unapplied: if rest.is_zero() {
            None
        } else {
            Some(rates.amounts(rest)?)
        },
    })
}

/// Tutarları orijinal para birimine göre toplar; sonuç para birimi sırasındadır.
fn by_currency(items: impl IntoIterator<Item = Amounts>) -> Result<Vec<Amounts>, PostingError> {
    let mut groups: BTreeMap<Currency, Amounts> = BTreeMap::new();
    for item in items {
        let currency = item.original.currency();
        let sum = match groups.get(&currency) {
            Some(sum) => sum.checked_add(item)?,
            None => item,
        };
        groups.insert(currency, sum);
    }
    Ok(groups.into_values().collect())
}

/// Carinin satırları: her para birimi için bir satır.
pub(super) fn push_party(
    lines: &mut Lines,
    account: AccountRef,
    side: Side,
    party_id: Uuid,
    groups: &[Amounts],
) -> Result<(), PostingError> {
    for amounts in groups {
        lines.push(account, side, *amounts, Some(party_id), None)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use rust_decimal::{Decimal, dec};

    use super::*;
    use crate::posting::tests::{money, tl};

    fn eur(amount: Decimal) -> Money {
        money(amount, Currency::Eur)
    }

    fn eur_at(rate: Decimal) -> DocumentRates {
        DocumentRates::new(Currency::Eur, rate, rate).unwrap()
    }

    #[test]
    fn a_full_settlement_takes_the_booked_value_and_the_rest_todays_value() {
        let open = eur_at(dec!(50)).amounts(eur(dec!(1050))).unwrap();
        let split = split(
            eur(dec!(1100)),
            eur_at(dec!(51)),
            &[Settlement {
                open,
                settled: eur(dec!(1050)),
            }],
            None,
        )
        .unwrap();
        assert_eq!(split.settled, vec![open]);
        assert_eq!(split.unapplied.unwrap().try_amount, tl(dec!(2550)));
        assert_eq!(split.all().unwrap()[0].try_amount, tl(dec!(55050)));
    }

    #[test]
    fn a_lira_payment_closes_a_euro_invoice_with_a_conversion_rate() {
        // 1.050 EUR'luk fatura 53.550 TL ile ödendi; fişe yazılan kur 51.
        let open = eur_at(dec!(50)).amounts(eur(dec!(1050))).unwrap();
        let settlements = [Settlement {
            open,
            settled: eur(dec!(1050)),
        }];
        let lira = DocumentRates::lira(dec!(51)).unwrap();
        assert_eq!(
            split(tl(dec!(53550)), lira, &settlements, None),
            Err(PostingError::SettlementCurrency {
                payment: Currency::Try,
                invoice: Currency::Eur
            })
        );
        let rate = ExchangeRate::new(Currency::Eur, Currency::Try, dec!(51)).unwrap();
        let split = split(tl(dec!(53550)), lira, &settlements, Some(rate)).unwrap();
        assert_eq!(split.settled, vec![open]);
        assert_eq!(split.unapplied, None);

        let usd = ExchangeRate::new(Currency::Usd, Currency::Try, dec!(40)).unwrap();
        assert!(matches!(
            super::split(tl(dec!(53550)), lira, &settlements, Some(usd)),
            Err(PostingError::SettlementCurrency { .. })
        ));
    }

    #[test]
    fn settlements_cannot_exceed_the_payment_or_the_open_amount() {
        let open = eur_at(dec!(50)).amounts(eur(dec!(100))).unwrap();
        let rates = eur_at(dec!(51));
        assert_eq!(
            split(
                eur(dec!(50)),
                rates,
                &[Settlement {
                    open,
                    settled: eur(dec!(60))
                }],
                None
            ),
            Err(PostingError::SettlementsExceedPayment)
        );
        assert_eq!(
            split(
                eur(dec!(500)),
                rates,
                &[Settlement {
                    open,
                    settled: eur(dec!(100.01))
                }],
                None
            ),
            Err(PostingError::InvalidSettlement)
        );
        assert_eq!(
            split(eur(dec!(0)), rates, &[], None),
            Err(PostingError::NotPositive)
        );
    }
}
