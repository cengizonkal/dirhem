//! Açılış önerisi: eski programın yedeğinden geçiş günü açık kalemleri ve stoğu.
//!
//! Öneri yalnızca hesaplanır; açılış sayfası formları bununla doldurur ve kullanıcı sayıma ve
//! ekstreye göre düzeltip gönderir.
//!
//! - **Alacaklar:** iptal edilmemiş satış faturası − tahsilatlar. Faturaya bağlı tahsilat önce
//!   o faturayı kapatır; bağsız tahsilat (ve faturadan artan) aynı müşterinin aynı para
//!   birimindeki en eski açık faturasından başlayarak dağıtılır.
//! - **Borçlar:** iptal edilmemiş alış − tedarikçi ödemeleri, aynı kuralla.
//! - **Stok:** kalanı olan partiler; ürün, SKT ve birim maliyete göre toplanır. Eksi kalan
//!   aynı ürünün en eski partilerinden düşülür. Maliyet partiden (eski programın yerel alış
//!   kur hatası düzeltilerek, bkz. [`reprice`]); yoksa aynı ürünün maliyeti bilinen son
//!   partisinden ya da eski alış fiyatından (tahmini); o da yoksa satır toplu bedelden pay alır.

use std::collections::{BTreeMap, HashMap};

use dirhem_api_types::{
    OpeningDirection, OpeningProposal, ProposedAccount, ProposedItem, ProposedStock,
};
use dirhem_domain::{Currency, format};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use time::{Date, Duration};
use uuid::Uuid;

use super::source::{Lot, PurchaseLine, Source};

/// Eski programdaki ürünün Dirhem'deki karşılığı.
#[derive(Debug, Clone)]
pub struct MappedProduct {
    pub id: Uuid,
    pub label: String,
    /// Hizmetin stoğu olmaz.
    pub goods: bool,
    pub expiry_tracked: bool,
    /// EUR liste fiyatı (tipik fiyatın son çaresi).
    pub list_price_eur: Option<Decimal>,
}

/// Eski programdaki carinin Dirhem'deki karşılığı.
#[derive(Debug, Clone)]
pub struct MappedParty {
    pub id: Uuid,
    pub name: String,
    pub payment_term_days: Option<i32>,
}

#[derive(Debug, Default)]
pub struct Maps {
    pub products: HashMap<i64, MappedProduct>,
    pub customers: HashMap<i64, MappedParty>,
    pub suppliers: HashMap<i64, MappedParty>,
}

const CENT: Decimal = Decimal::from_parts(1, 0, 0, false, 2);

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn round4(value: Decimal) -> Decimal {
    value
        .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
        .normalize()
}

/// Birim fiyat: en az 2, en çok 4 ondalık.
fn price_text(price: Decimal) -> String {
    let price = round4(price);
    format::decimal(price, price.scale().max(2))
}

fn amount_text(amount: Decimal, currency: &str) -> String {
    format!("{} {currency}", format::decimal(round2(amount), 2))
}

/// Açık bir belge (fatura ya da alış).
struct Open {
    party: i64,
    doc_no: Option<String>,
    date: Date,
    currency: String,
    amount: Decimal,
    remaining: Decimal,
    note: Option<String>,
}

/// Belgelere ödemeleri dağıtır: önce bağlı ödeme kendi belgesine, artan ve bağsız ödemeler
/// aynı cari ve para birimindeki en eski açık belgeye. Belgeler tarih sırasıyla verilmelidir.
/// Dönen: (cari, para birimi) → dağıtılamayan fazla ödeme.
fn settle(
    docs: &mut [Open],
    by_id: &HashMap<i64, usize>,
    payments: impl IntoIterator<Item = (Option<i64>, Option<i64>, String, Decimal)>,
) -> BTreeMap<(i64, String), Decimal> {
    let mut pool: BTreeMap<(i64, String), Decimal> = BTreeMap::new();
    for (party, doc, currency, amount) in payments {
        let mut left = amount;
        let mut party = party;
        if let Some(&index) = doc.and_then(|doc| by_id.get(&doc)) {
            let open = &mut docs[index];
            party = party.or(Some(open.party));
            if open.currency == currency && Some(open.party) == party {
                let take = left.min(open.remaining);
                open.remaining -= take;
                left -= take;
            }
        }
        if let Some(party) = party
            && left > Decimal::ZERO
        {
            *pool.entry((party, currency)).or_default() += left;
        }
    }
    for ((party, currency), amount) in &mut pool {
        for open in docs
            .iter_mut()
            .filter(|open| open.party == *party && open.currency == *currency)
        {
            if amount.is_zero() {
                break;
            }
            let take = (*amount).min(open.remaining);
            open.remaining -= take;
            *amount -= take;
        }
    }
    pool.retain(|_, amount| *amount >= CENT);
    pool
}

/// Yedekteki kurdan: o gün ya da önceki en yakın gün.
fn dump_rate(source: &Source, date: Date, currency: &str) -> Option<Decimal> {
    if currency == "TRY" {
        return Some(Decimal::ONE);
    }
    source
        .rates
        .range(..=(date, "~".to_owned()))
        .rev()
        .find(|((_, code), _)| code == currency)
        .map(|(_, rate)| *rate)
}

fn items(source: &Source, maps: &Maps, notes: &mut Vec<String>) -> Vec<ProposedItem> {
    let mut result = Vec::new();

    // --- Alacaklar ------------------------------------------------------------
    let mut sales: Vec<_> = source.sales.iter().filter(|sale| !sale.cancelled).collect();
    sales.sort_by_key(|sale| (sale.at, sale.id));
    let mut docs = Vec::new();
    let mut by_id = HashMap::new();
    let mut unmapped = Vec::new();
    for sale in sales {
        let Some(customer) = sale
            .customer_id
            .filter(|id| maps.customers.contains_key(id))
        else {
            unmapped.push(sale.number.clone());
            continue;
        };
        by_id.insert(sale.id, docs.len());
        let amount = round2(sale.gross);
        docs.push(Open {
            party: customer,
            doc_no: Some(sale.number.clone()),
            date: sale.at.date(),
            currency: sale.currency.clone(),
            amount,
            remaining: amount,
            note: None,
        });
    }
    let mut collections: Vec<_> = source.collections.iter().collect();
    collections.sort_by_key(|c| (c.at, c.id));
    let credits = settle(
        &mut docs,
        &by_id,
        collections.into_iter().map(|c| {
            (
                c.customer_id,
                c.sale_id,
                c.currency.clone(),
                round2(c.amount),
            )
        }),
    );
    if !unmapped.is_empty() {
        notes.push(format!(
            "Müşterisi bulunamayan {} fatura açılışa alınmadı: {}.",
            unmapped.len(),
            unmapped.join(", ")
        ));
    }
    for ((customer, currency), amount) in &credits {
        if let Some(party) = maps.customers.get(customer) {
            notes.push(format!(
                "{}: tahsilatlar faturalardan {} fazla (avans ya da hatalı kayıt). Açılışa \
                 alınmadı; gerekiyorsa elle girin.",
                party.name,
                amount_text(*amount, currency)
            ));
        }
    }
    push_open(
        &mut result,
        docs,
        &maps.customers,
        OpeningDirection::Receivable,
    );

    // --- Borçlar --------------------------------------------------------------
    let mut purchases: Vec<_> = source.purchases.iter().filter(|p| !p.cancelled).collect();
    purchases.sort_by_key(|p| (p.date, p.id));
    let mut docs = Vec::new();
    let mut by_id = HashMap::new();
    let mut unmapped = 0;
    for purchase in purchases {
        let Some(supplier) = purchase
            .supplier_id
            .filter(|id| maps.suppliers.contains_key(id))
        else {
            unmapped += 1;
            continue;
        };
        by_id.insert(purchase.id, docs.len());
        let amount = round2(purchase.total);
        // İthalat dosyasının maliyetiyle çok farklı alış tutarı: para birimi ya da tutar
        // yanlış girilmiş olabilir.
        let file = source.import_files.iter().find(|file| {
            purchase
                .note
                .as_deref()
                .is_some_and(|note| note.contains(&file.file_no))
                || (file.invoice_no.is_some() && file.invoice_no == purchase.doc_no)
        });
        let note = file.and_then(|file| {
            if file.cancelled {
                return Some(format!(
                    "{} dosyası eski programda iptal edilmiş ama alışı açık görünüyor; \
                     kontrol edin.",
                    file.file_no
                ));
            }
            let cost_eur = file.cost_eur.filter(|cost| *cost > Decimal::ZERO)?;
            let in_eur = match purchase.currency.as_str() {
                "EUR" => amount,
                currency => {
                    let rate = dump_rate(source, purchase.date, currency)?;
                    let eur = dump_rate(source, purchase.date, "EUR")?;
                    amount * rate / eur
                }
            };
            let off = in_eur > cost_eur * Decimal::TWO || in_eur * Decimal::TWO < cost_eur;
            off.then(|| {
                format!(
                    "{} dosyasının maliyeti {}; alışın tutarını ve para birimini kontrol edin.",
                    file.file_no,
                    amount_text(cost_eur, "EUR")
                )
            })
        });
        docs.push(Open {
            party: supplier,
            doc_no: purchase.doc_no.clone(),
            date: purchase.date,
            currency: purchase.currency.clone(),
            amount,
            remaining: amount,
            note,
        });
    }
    let mut payments: Vec<_> = source.supplier_payments.iter().collect();
    payments.sort_by_key(|p| (p.at, p.id));
    let credits = settle(
        &mut docs,
        &by_id,
        payments.into_iter().map(|p| {
            (
                p.supplier_id,
                p.purchase_id,
                p.currency.clone(),
                round2(p.amount),
            )
        }),
    );
    if unmapped > 0 {
        notes.push(format!(
            "Tedarikçisi bulunamayan {unmapped} alış açılışa alınmadı."
        ));
    }
    for ((supplier, currency), amount) in &credits {
        if let Some(party) = maps.suppliers.get(supplier) {
            notes.push(format!(
                "{}: ödemeler alışlardan {} fazla. Açılışa alınmadı; gerekiyorsa elle girin.",
                party.name,
                amount_text(*amount, currency)
            ));
        }
    }
    let before = result.len();
    push_open(
        &mut result,
        docs,
        &maps.suppliers,
        OpeningDirection::Payable,
    );
    let doubtful: Vec<String> = result[before..]
        .iter()
        .filter_map(|item| {
            let note = item.note.as_deref()?;
            Some(format!(
                "{} {}, {}: {note}",
                item.party,
                item.doc_no.as_deref().unwrap_or("belgesiz"),
                amount_text(item.amount, item.currency.code())
            ))
        })
        .collect();
    if !doubtful.is_empty() {
        notes.push(format!(
            "Tutarı şüpheli {} alış: {}",
            doubtful.len(),
            doubtful.join(" ")
        ));
    }
    if result.len() > before {
        notes.push(
            "Tedarikçi ödemeleri eski programa her zaman girilmemiş olabilir. Borçları \
             tedarikçinin ekstresiyle karşılaştırın; ödenmiş olanları silin."
                .to_owned(),
        );
    }
    result
}

fn push_open(
    result: &mut Vec<ProposedItem>,
    docs: Vec<Open>,
    parties: &HashMap<i64, MappedParty>,
    direction: OpeningDirection,
) {
    for open in docs {
        let remaining = round2(open.remaining);
        if remaining < CENT {
            continue;
        }
        let Ok(currency) = open.currency.parse::<Currency>() else {
            continue;
        };
        let Some(party) = parties.get(&open.party) else {
            continue;
        };
        let due_date = party
            .payment_term_days
            .and_then(|days| open.date.checked_add(Duration::days(i64::from(days))))
            .unwrap_or(open.date);
        result.push(ProposedItem {
            party_id: party.id,
            party: party.name.clone(),
            direction,
            doc_no: open.doc_no,
            doc_date: open.date,
            due_date,
            currency,
            amount: remaining,
            doc_amount: open.amount,
            note: open.note,
        });
    }
}

/// Ürünün eski programdaki ortalama EUR satış fiyatı (iptal edilmemiş faturalardan).
fn typical_prices(source: &Source) -> HashMap<i64, Decimal> {
    let eur_sales: HashMap<i64, ()> = source
        .sales
        .iter()
        .filter(|sale| !sale.cancelled && sale.currency == "EUR")
        .map(|sale| (sale.id, ()))
        .collect();
    let mut sums: HashMap<i64, (Decimal, Decimal)> = HashMap::new();
    for line in &source.sale_lines {
        let (Some(product), Some(price)) = (line.product_id, line.unit_price) else {
            continue;
        };
        if !eur_sales.contains_key(&line.sale_id) || price <= Decimal::ZERO {
            continue;
        }
        let quantity = line.quantity.max(Decimal::ONE);
        let entry = sums.entry(product).or_default();
        entry.0 += quantity * price;
        entry.1 += quantity;
    }
    sums.into_iter()
        .filter(|(_, (_, quantity))| !quantity.is_zero())
        .map(|(product, (total, quantity))| (product, round2(total / quantity)))
        .collect()
}

/// Eski programın yerel alıştaki maliyet hatası düzeltilince partinin maliyeti.
enum Repriced {
    /// Fatura kalemi dövizli: maliyet kalemin fiyatından.
    Invoice(Decimal),
    /// Kalem TL yazılı ama fiyat EUR: maliyet tahmini.
    Guess(Decimal),
}

/// Eski program yerel alış faturalarında kalemin kurunu hep 1 aldı: dövizli fiyatı TL saydı ve
/// partinin maliyeti kur kadar (EUR'da ~55 kat) düşük kaldı.
/// - Kalem dövizliyse maliyet kalemin fiyatından yeniden hesaplanır.
/// - Kalem TL yazılıysa ve fiyat EUR sayılınca satış fiyatını geçmiyor, eski maliyet satış
///   fiyatının %10'undan az kalıyorsa kalem gerçekte EUR'dur (aynı ürün başka faturalarda
///   aynı fiyatla EUR yazılı); maliyet tahmini olur.
///
/// İthalat partilerinin maliyeti ithalat dosyasından gelir, onlara dokunulmaz.
fn reprice(
    source: &Source,
    lot: &Lot,
    line: &PurchaseLine,
    date: Option<Date>,
    typical: Option<Decimal>,
) -> Option<Repriced> {
    if lot
        .source
        .as_deref()
        .is_some_and(|kind| super::fold(kind).contains("ithalat"))
    {
        return None;
    }
    if line.rate.is_some_and(|rate| rate != Decimal::ONE) || line.unit_tl <= Decimal::ZERO {
        return None;
    }
    let price = line.unit_tl;
    match line.currency.as_str() {
        "TRY" | "TL" => {
            let old = lot.unit_cost_eur?;
            let typical = typical?;
            (price <= typical && old * Decimal::TEN < typical).then_some(Repriced::Guess(price))
        }
        "EUR" => Some(Repriced::Invoice(price)),
        currency => {
            let date = date?;
            let rate = dump_rate(source, date, currency)?;
            let eur = dump_rate(source, date, "EUR")?;
            (!eur.is_zero()).then(|| Repriced::Invoice(price * rate / eur))
        }
    }
}

/// Partilerin maliyeti: lot → (EUR, tahmini mi, not, düzeltildi mi). Eski programın yerel alış
/// hatası düzeltilir ([`reprice`]); maliyeti bilinmeyen parti listede yoktur.
type LotCosts = HashMap<i64, (Decimal, bool, String, bool)>;

fn lot_costs(source: &Source, typical: &HashMap<i64, Decimal>) -> LotCosts {
    let purchases: HashMap<i64, _> = source.purchases.iter().map(|p| (p.id, p)).collect();
    let purchase_lines: HashMap<i64, &PurchaseLine> = source
        .purchase_lines
        .iter()
        .map(|line| (line.lot_id, line))
        .collect();
    // Partinin maliyeti: (EUR, tahmini mi, not, düzeltildi mi). Eski programın yerel alış
    // hatası düzeltilir.
    let mut costs: LotCosts = HashMap::new();
    for lot in &source.lots {
        let line = purchase_lines.get(&lot.id).copied();
        let purchase = line.and_then(|line| purchases.get(&line.purchase_id));
        let doc = purchase
            .and_then(|p| p.doc_no.clone())
            .map(|doc| format!("{doc} faturasında"))
            .unwrap_or_else(|| "Faturada".to_owned());
        let fixed = line.and_then(|line| {
            reprice(
                source,
                lot,
                line,
                purchase.map(|p| p.date),
                typical.get(&lot.product_id).copied(),
            )
            .map(|fixed| (line, fixed))
        });
        let imported = lot
            .source
            .as_deref()
            .is_some_and(|kind| super::fold(kind).contains("ithalat"));
        let cost = match (fixed, lot.unit_cost_eur) {
            (Some((line, Repriced::Invoice(cost))), old) => Some((
                round4(cost),
                false,
                format!(
                    "Maliyet alış faturasından: {doc} {} {}.{}",
                    price_text(line.unit_tl),
                    line.currency,
                    old.map(|old| format!(
                        " Eski program kuru 1 almış, {} EUR yazmıştı.",
                        price_text(old)
                    ))
                    .unwrap_or_default()
                ),
                true,
            )),
            (Some((line, Repriced::Guess(cost))), _) => Some((
                round4(cost),
                true,
                format!(
                    "Tahmini: {doc} {} TRY yazılı; satış fiyatına göre EUR sayıldı. Faturaya \
                     bakın.",
                    price_text(line.unit_tl)
                ),
                true,
            )),
            (None, Some(cost)) => Some((
                round4(cost),
                false,
                match line {
                    _ if imported => "Maliyet ithalat dosyasından.".to_owned(),
                    // Fiyat gösterilir: TL yazılı EUR fiyat gözle görülsün.
                    Some(line) => format!(
                        "Maliyet alış faturasından: {doc} {} {}.",
                        price_text(line.unit_tl),
                        line.currency
                    ),
                    None => "Maliyet alış faturasından.".to_owned(),
                },
                false,
            )),
            (None, None) => None,
        };
        if let Some(cost) = cost {
            costs.insert(lot.id, cost);
        }
    }

    costs
}

/// Eski satışların tahmini maliyet oranı (brüt kâr yöntemi).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CostRatio {
    /// Maliyet / satış (KDV hariç), 4 basamak.
    pub ratio: Decimal,
    /// Oranın hesaplandığı kalem sayısı.
    pub lines: usize,
    /// Birim maliyeti akla yatmadığı için sayılmayan kalem sayısı.
    pub dropped: usize,
}

/// Eski programda maliyeti bilinen ürünlerin EUR satış kalemlerinde maliyetin satışa oranı.
/// Ürünün maliyeti, partilerinin (açılış önerisindeki gibi düzeltilmiş) miktar ağırlıklı
/// ortalamasıdır. Birim maliyeti satış fiyatının %10'undan az ya da 1,5 katından çok olan kalem
/// sayılmaz: bu çoğunlukla birim (kutu/adet) ya da para birimi karışıklığıdır.
pub fn cost_ratio(source: &Source) -> Option<CostRatio> {
    let costs = lot_costs(source, &typical_prices(source));
    let mut sums: HashMap<i64, (Decimal, Decimal)> = HashMap::new();
    for lot in &source.lots {
        let Some((cost, ..)) = costs.get(&lot.id) else {
            continue;
        };
        if lot.quantity <= Decimal::ZERO {
            continue;
        }
        let entry = sums.entry(lot.product_id).or_default();
        entry.0 += lot.quantity * cost;
        entry.1 += lot.quantity;
    }
    let unit_cost: HashMap<i64, Decimal> = sums
        .into_iter()
        .map(|(product, (total, quantity))| (product, total / quantity))
        .collect();
    let eur_sales: HashMap<i64, ()> = source
        .sales
        .iter()
        .filter(|sale| !sale.cancelled && sale.currency == "EUR")
        .map(|sale| (sale.id, ()))
        .collect();
    let (mut revenue, mut cost, mut lines, mut dropped) = (Decimal::ZERO, Decimal::ZERO, 0, 0);
    for line in &source.sale_lines {
        let (Some(product), Some(price)) = (line.product_id, line.unit_price) else {
            continue;
        };
        let Some(unit) = unit_cost.get(&product) else {
            continue;
        };
        if !eur_sales.contains_key(&line.sale_id)
            || price <= Decimal::ZERO
            || line.quantity <= Decimal::ZERO
        {
            continue;
        }
        if *unit * Decimal::TEN < price || *unit > price * Decimal::new(15, 1) {
            dropped += 1;
            continue;
        }
        revenue += line.quantity * price;
        cost += line.quantity * unit;
        lines += 1;
    }
    (revenue > Decimal::ZERO).then(|| CostRatio {
        ratio: (cost / revenue).round_dp(4),
        lines,
        dropped,
    })
}

fn stock(source: &Source, maps: &Maps, notes: &mut Vec<String>) -> Vec<ProposedStock> {
    let typical = typical_prices(source);
    let products: HashMap<i64, _> = source.products.iter().map(|p| (p.id, p)).collect();
    let costs = lot_costs(source, &typical);

    // Maliyeti bilinen en son parti, ürün başına (tahmini maliyet için).
    let mut latest_cost: HashMap<i64, (&Lot, Decimal)> = HashMap::new();
    for lot in &source.lots {
        let Some((cost, _, _, _)) = costs.get(&lot.id) else {
            continue;
        };
        let entry = latest_cost.entry(lot.product_id).or_insert((lot, *cost));
        if (lot.received, lot.id) > (entry.0.received, entry.0.id) {
            *entry = (lot, *cost);
        }
    }

    // Eski programda bazı partilerin kalanı eksi: satış partide olandan fazla düşülmüş. Eksi
    // miktar aynı ürünün en eski partilerinden düşülür; böylece toplam eski programın
    // stoğuyla tutar.
    let mut left: HashMap<i64, Decimal> = source
        .lots
        .iter()
        .map(|lot| (lot.id, lot.remaining.max(Decimal::ZERO)))
        .collect();
    let mut deducted: HashMap<i64, Decimal> = HashMap::new();
    let mut deficits: BTreeMap<i64, Decimal> = BTreeMap::new();
    for lot in &source.lots {
        if lot.remaining < Decimal::ZERO {
            *deficits.entry(lot.product_id).or_default() -= lot.remaining;
        }
    }
    let mut netted = Vec::new();
    let mut below_zero = Vec::new();
    for (product, deficit) in deficits {
        let Some(mapped) = maps.products.get(&product).filter(|p| p.goods) else {
            continue;
        };
        let mut lots: Vec<&Lot> = source
            .lots
            .iter()
            .filter(|lot| lot.product_id == product && lot.remaining > Decimal::ZERO)
            .collect();
        lots.sort_by_key(|lot| (lot.received, lot.id));
        let mut owed = deficit;
        for lot in lots {
            if owed.is_zero() {
                break;
            }
            let have = left.entry(lot.id).or_default();
            let take = owed.min(*have);
            *have -= take;
            owed -= take;
            *deducted.entry(lot.id).or_default() += take;
        }
        let deficit = format::decimal(deficit.normalize(), 0);
        if owed > Decimal::ZERO {
            below_zero.push(format!("{} (eksi {deficit})", mapped.label));
        } else {
            netted.push(format!("{} ({deficit})", mapped.label));
        }
    }

    // (ürün, SKT, maliyet, tahmini mi) → (adet, not, eksi için düşülen)
    type Key = (i64, Option<Date>, Option<Decimal>, bool);
    let mut grouped: BTreeMap<Key, (Decimal, Option<String>, Decimal)> = BTreeMap::new();
    let mut lot_sums: HashMap<i64, Decimal> = HashMap::new();
    let mut fractional = 0;
    let mut repriced = 0;
    let mut guessed = 0;
    for lot in &source.lots {
        *lot_sums.entry(lot.product_id).or_default() += lot.remaining;
        if !maps.products.get(&lot.product_id).is_some_and(|p| p.goods) {
            continue;
        }
        let remaining = left.get(&lot.id).copied().unwrap_or_default();
        if remaining <= Decimal::ZERO {
            continue;
        }
        if !remaining.fract().is_zero() {
            fractional += 1;
        }
        let (cost, estimated, note) = match costs.get(&lot.id) {
            Some((cost, estimated, note, fixed)) => {
                if *fixed {
                    if *estimated {
                        guessed += 1;
                    } else {
                        repriced += 1;
                    }
                }
                (Some(*cost), *estimated, Some(note.clone()))
            }
            None => match latest_cost.get(&lot.product_id) {
                Some((other, cost)) => (
                    Some(*cost),
                    true,
                    Some(match other.received {
                        Some(at) => format!(
                            "Tahmini: aynı ürünün {} alışındaki maliyet.",
                            format::date(at.date())
                        ),
                        None => "Tahmini: aynı ürünün başka bir alışındaki maliyet.".to_owned(),
                    }),
                ),
                None => match products.get(&lot.product_id).and_then(|p| {
                    p.purchase_price
                        .filter(|price| *price > Decimal::ZERO)
                        .filter(|_| p.currency.as_deref() == Some("EUR"))
                }) {
                    Some(price) => (
                        Some(round4(price)),
                        true,
                        Some("Tahmini: eski programdaki alış fiyatı.".to_owned()),
                    ),
                    None => (
                        None,
                        true,
                        Some("Maliyet bilinmiyor: toplu bedelden pay alır.".to_owned()),
                    ),
                },
            },
        };
        let entry = grouped
            .entry((lot.product_id, lot.expiry, cost, estimated))
            .or_insert((Decimal::ZERO, note, Decimal::ZERO));
        entry.0 += remaining;
        entry.2 += deducted.get(&lot.id).copied().unwrap_or_default();
    }

    let mut lines = Vec::new();
    let mut missing_expiry = 0;
    for ((product, expiry, cost, estimated), (quantity, note, deducted)) in grouped {
        let Some(mapped) = maps.products.get(&product) else {
            continue;
        };
        let Some(quantity) = quantity
            .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
            .to_u32()
        else {
            continue;
        };
        if quantity == 0 {
            continue;
        }
        if mapped.expiry_tracked && expiry.is_none() {
            missing_expiry += 1;
        }
        lines.push(ProposedStock {
            product_id: mapped.id,
            product: mapped.label.clone(),
            expiry_date: expiry,
            quantity,
            unit_cost_eur: cost,
            cost_is_estimated: estimated,
            typical_price: typical.get(&product).copied().or(mapped.list_price_eur),
            note: if deducted > Decimal::ZERO {
                let text = format!(
                    "Eksi kalan için {} adet düşüldü.",
                    format::decimal(deducted.normalize(), 0)
                );
                Some(match note {
                    Some(note) => format!("{note} {text}"),
                    None => text,
                })
            } else {
                note
            },
        });
    }
    lines.sort_by(|a, b| {
        format::turkish_cmp(&a.product, &b.product).then(a.expiry_date.cmp(&b.expiry_date))
    });

    // Maliyeti bilinmeyen satırlar toplu bedeli "adet × tipik fiyat" oranında paylaşır. Eski
    // programda bazı ürünler adetle sayılıp kutuyla satılmış: kutu fiyatı tipik fiyat olursa
    // satır bedelin çoğunu alır. Böyle satırlar ve tipik fiyatı olmayanlar işaretlenir.
    let weight = |line: &ProposedStock| {
        line.typical_price
            .filter(|_| line.unit_cost_eur.is_none())
            .map(|price| Decimal::from(line.quantity) * price)
    };
    let total_weight: Decimal = lines.iter().filter_map(weight).sum();
    // Tek satır payın tamamını alır: uyarı gerekmez.
    let weighted = lines.iter().filter_map(weight).count();
    let mut heavy = Vec::new();
    let mut no_price = 0;
    for line in &mut lines {
        if line.unit_cost_eur.is_some() {
            continue;
        }
        match weight(line) {
            None => no_price += 1,
            Some(weight) if !total_weight.is_zero() => {
                let share = (weight * Decimal::ONE_HUNDRED / total_weight).round();
                if weighted > 1 && share >= Decimal::from(20) {
                    line.note = Some(format!(
                        "Toplu bedelden payı %{share}: tipik fiyat kutu fiyatı olabilir. Adet \
                         fiyatını ya da birim maliyeti yazın."
                    ));
                    heavy.push(format!("{} (%{share})", line.product));
                }
            }
            Some(_) => {}
        }
    }
    let shared = lines
        .iter()
        .filter(|line| line.unit_cost_eur.is_none())
        .count();
    if shared > 0 {
        notes.push(format!(
            "{shared} stok satırının maliyeti bilinmiyor: toplu alımın bedeli bunlara \
             \"adet × tipik fiyat\" oranında dağıtılır. Tipik fiyat eski faturalardan geldi; eski \
             programda bazı ürünler kutuyla satılıp adetle sayılmış, fiyatı adet fiyatına \
             çevirin ya da bildiğiniz birim maliyeti yazın.{}{}",
            if no_price > 0 {
                format!(" {no_price} satırda tipik fiyat yok.")
            } else {
                String::new()
            },
            if heavy.is_empty() {
                String::new()
            } else {
                format!(
                    " Bedelin büyük kısmını alacak satırlar: {}.",
                    heavy.join("; ")
                )
            }
        ));
    }
    // İlk stok aktarımının (kaynağı boş partiler) adetçe ne kadarı duruyor: toplu bedelin
    // tahmini için.
    let (first_total, first_left) = source.lots.iter().filter(|lot| lot.source.is_none()).fold(
        (Decimal::ZERO, Decimal::ZERO),
        |(total, left), lot| {
            (
                total + lot.quantity,
                left + lot.remaining.max(Decimal::ZERO),
            )
        },
    );
    if first_total > Decimal::ZERO && shared > 0 {
        let first_date = source
            .lots
            .iter()
            .filter(|lot| lot.source.is_none())
            .filter_map(|lot| lot.received)
            .min();
        notes.push(format!(
            "İlk stok aktarımının{} partilerinden adetçe kalan: %{}.",
            first_date
                .map(|at| format!(" ({})", format::date(at.date())))
                .unwrap_or_default(),
            (first_left * Decimal::ONE_HUNDRED / first_total).round()
        ));
    }

    // Eski programın ürün stoğu partilerle tutmuyorsa (eksi stok, silinen partiler) sayım şart.
    let mut mismatched = Vec::new();
    for product in &source.products {
        let Some(mapped) = maps.products.get(&product.id).filter(|p| p.goods) else {
            continue;
        };
        let lots = lot_sums.get(&product.id).copied().unwrap_or_default();
        if product.stock != lots {
            mismatched.push(format!(
                "{} (stok {}, partiler {})",
                mapped.label,
                format::decimal(product.stock.normalize(), 0),
                format::decimal(lots.normalize(), 0)
            ));
        }
    }
    if repriced + guessed > 0 {
        notes.push(format!(
            "Eski program yerel alış faturalarında kuru hep 1 aldı: EUR fiyatı TL saydı, maliyet \
             ~55 kat düşük kaldı. {repriced} partinin maliyeti faturadaki fiyattan yeniden \
             hesaplandı.{}",
            if guessed > 0 {
                format!(
                    " {guessed} partide fatura TRY yazılı ama fiyat satış fiyatına göre EUR: \
                     bunlar \"tahmini\", faturaya bakın."
                )
            } else {
                String::new()
            }
        ));
    }
    if !netted.is_empty() {
        notes.push(format!(
            "{} üründe eski programda partinin kalanı eksiydi (satış partide olandan fazla \
             düşülmüş). Eksi miktar aynı ürünün en eski partilerinden düşüldü: {}.",
            netted.len(),
            netted.join("; ")
        ));
    }
    if !below_zero.is_empty() {
        notes.push(format!(
            "{} ürünün eski programdaki stoğu eksi; öneriye konmadı. Bunları sayın: {}.",
            below_zero.len(),
            below_zero.join("; ")
        ));
    }
    if !mismatched.is_empty() {
        notes.push(format!(
            "{} üründe eski programın gösterdiği stok partilerin toplamıyla tutmuyor; öneri \
             partilerden alındı. Bu ürünleri sayın: {}.",
            mismatched.len(),
            mismatched.join("; ")
        ));
    }
    if missing_expiry > 0 {
        notes.push(format!(
            "{missing_expiry} stok satırında SKT yok (eski program alışlarda SKT tutmuyordu). \
             Sayımda kutunun üstündeki SKT'yi yazın."
        ));
    }
    if fractional > 0 {
        notes.push(format!(
            "{fractional} partide kalan miktar küsuratlı; tam sayıya yuvarlandı."
        ));
    }
    lines
}

/// Öneriyi hesaplar.
pub fn build(
    source: &Source,
    maps: &Maps,
    accounts: Vec<ProposedAccount>,
    as_of: Date,
    taken_at: String,
) -> OpeningProposal {
    let mut notes = Vec::new();
    let items = items(source, maps, &mut notes);
    let stock = stock(source, maps, &mut notes);
    if !accounts.is_empty() {
        notes.push(
            "Kasa ve banka bakiyeleri eski programda tutulmuyordu: geçiş günü bakiyelerini \
             banka ekstresinden ve kasadan yazın."
                .to_owned(),
        );
    }
    OpeningProposal {
        as_of,
        taken_at,
        items,
        stock,
        accounts,
        notes,
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn open(party: i64, date: Date, amount: Decimal) -> Open {
        Open {
            party,
            doc_no: None,
            date,
            currency: "EUR".to_owned(),
            amount,
            remaining: amount,
            note: None,
        }
    }

    #[test]
    fn payments_settle_own_document_first_then_oldest() {
        use time::macros::date;
        let mut docs = vec![
            open(1, date!(2026 - 10 - 01), dec!(100)),
            open(1, date!(2026 - 10 - 02), dec!(200)),
            open(2, date!(2026 - 10 - 03), dec!(50)),
        ];
        let by_id = HashMap::from([(10, 0), (11, 1), (12, 2)]);
        let credits = settle(
            &mut docs,
            &by_id,
            [
                // 2. belgeye bağlı 250: 200'ü kapatır, 50 artar ve en eski belgeye gider.
                (Some(1), Some(11), "EUR".to_owned(), dec!(250)),
                // Bağsız 30: en eski belgeye.
                (Some(1), None, "EUR".to_owned(), dec!(30)),
                // Başka müşterinin belgesine bağlı ama bu müşterinin ödemesi: belgeye gitmez.
                (Some(1), Some(12), "EUR".to_owned(), dec!(40)),
                // TL ödeme EUR belgeyi kapatmaz.
                (Some(2), Some(12), "TRY".to_owned(), dec!(10)),
            ],
        );
        assert_eq!(docs[0].remaining, dec!(0));
        assert_eq!(docs[1].remaining, dec!(0));
        assert_eq!(docs[2].remaining, dec!(50));
        assert_eq!(
            credits,
            BTreeMap::from([
                ((1, "EUR".to_owned()), dec!(20)),
                ((2, "TRY".to_owned()), dec!(10)),
            ])
        );
    }
}
