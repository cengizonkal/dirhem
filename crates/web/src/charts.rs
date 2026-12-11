//! Grafik parçaları: sütun grafik (aylara göre gidiş) ve bölmeli çubuk (bir bütünün payları).
//!
//! Kurallar (`docs/arayuz-standardi.md` 3.7):
//! - Grafiğin her sayısı bir tabloda da vardır; grafik yalnız bakışı hızlandırır. Tabloyu
//!   grafiği kullanan sayfa verir (`table_details` ya da raporun kendi tablosu).
//! - Grafik `role="img"` ve içindekini söyleyen bir adla çizilir.
//! - Renk tek işaret değildir: serinin ve bölmenin adı göstergede yazar.
//! - Serilerin renkleri sabittir; bir seri gizlenince ötekinin rengi değişmez.
//! - Yer ve boyutlar yüzdedir, `Decimal` ile hesaplanır (kayan nokta yok); grafik her
//!   genişlikte kendi kutusuna sığar.
//! - İmleç bir sütunun ya da bölmenin üstüne gelince değerleri küçük bir kutuda yazar. Kutu
//!   yalnız kolaylıktır: aynı sayılar tablodadır.

use dirhem_domain::format;
use leptos::prelude::*;
use rust_decimal::{Decimal, RoundingStrategy};

/// Grafiğin dış sınıfı: zemin renkleri yazdırmada ve yüksek karşıtlık kipinde de çizilir
/// (`input.css`).
const CHART: &str = "grafik forced-color-adjust-none";

/// İmleçle açılan değer kutusu. `hidden` olduğu için sayfanın genişliğine katılmaz.
const TIP: &str = "pointer-events-none absolute z-10 hidden w-max max-w-[16rem] rounded-lg \
                   bg-slate-900 px-3 py-2 text-left text-xs font-normal text-white shadow-lg \
                   group-hover:block";

fn round(value: Decimal, places: u32) -> Decimal {
    value.round_dp_with_strategy(places, RoundingStrategy::MidpointAwayFromZero)
}

/// CSS'e yazılan yüzde: bir ondalık basamak, noktayla.
fn css_percent(value: Decimal) -> String {
    format!("{}%", round(value, 1).normalize())
}

// ---------------------------------------------------------------------------
// Eksen
// ---------------------------------------------------------------------------

/// Dikey eksen: alt ve üst sınır, çizgi aralığı.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Scale {
    pub low: Decimal,
    pub high: Decimal,
    pub step: Decimal,
}

impl Scale {
    /// Değerleri içine alan eksen. Sıfırdan başlar; eksi değer varsa sıfırın altına iner. Artı
    /// ve eksi yönün toplamı en çok `lines` aralıktır; aralık 1, 2, 2,5 ya da 5 × 10ⁿ olur.
    pub fn fit(values: impl IntoIterator<Item = Decimal>, lines: u32) -> Self {
        let (mut min, mut max) = (Decimal::ZERO, Decimal::ZERO);
        for value in values {
            min = min.min(value);
            max = max.max(value);
        }
        if max == min {
            max = Decimal::ONE;
        }
        let step = nice_step((max - min) / Decimal::from(lines.max(1)));
        Self {
            low: (min / step).floor() * step,
            high: (max / step).ceil() * step,
            step,
        }
    }

    /// Çizgilerin değerleri, alttan üste.
    pub fn ticks(&self) -> Vec<Decimal> {
        let mut ticks = Vec::new();
        let mut value = self.low;
        while value <= self.high && ticks.len() < 20 {
            ticks.push(value);
            value += self.step;
        }
        ticks
    }

    /// Değerin eksendeki yeri: alttan yüzde (0–100).
    pub fn percent(&self, value: Decimal) -> Decimal {
        (value - self.low) * Decimal::ONE_HUNDRED / (self.high - self.low)
    }

    /// Çizginin etiketi: 10.000'e varan eksende "20 bin", milyona varan eksende "1,5 mn";
    /// daha küçük eksende sayının tamamı.
    pub fn label(&self, value: Decimal) -> String {
        if value.is_zero() {
            return "0".to_owned();
        }
        let top = self.high.abs().max(self.low.abs());
        let (unit, suffix) = if top >= Decimal::from(1_000_000) {
            (Decimal::from(1_000_000), " mn")
        } else if top >= Decimal::from(10_000) {
            (Decimal::from(1_000), " bin")
        } else {
            (Decimal::ONE, "")
        };
        let shown = value / unit;
        format!(
            "{}{suffix}",
            format::decimal(shown, shown.normalize().scale().min(2))
        )
    }
}

/// `raw`dan küçük olmayan en küçük "yuvarlak" aralık: 1, 2, 2,5 ya da 5 × 10ⁿ.
fn nice_step(raw: Decimal) -> Decimal {
    if raw <= Decimal::ZERO {
        return Decimal::ONE;
    }
    let ten = Decimal::TEN;
    let mut power = Decimal::ONE;
    for _ in 0..24 {
        if power * ten > raw {
            break;
        }
        power *= ten;
    }
    for _ in 0..12 {
        if power <= raw {
            break;
        }
        power /= ten;
    }
    [
        Decimal::ONE,
        Decimal::TWO,
        Decimal::new(25, 1),
        Decimal::from(5),
    ]
    .into_iter()
    .map(|factor| power * factor)
    .find(|step| *step >= raw)
    .unwrap_or(power * ten)
}

// ---------------------------------------------------------------------------
// Sütun grafik
// ---------------------------------------------------------------------------

/// Sütun grafiğin bir serisi: adı ve sütununun rengi.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Series {
    pub name: &'static str,
    /// Zemin sınıfı (`bg-…`).
    pub fill: &'static str,
}

/// Birinci seri (ana ölçü): arayüzün vurgu mavisi.
pub const SERIES_1: &str = "bg-sky-600";
/// İkinci seri. Mavinin yanında renk körlüğünde de ayrışır; beyaz zeminde karşıtlığı 3:1'i
/// geçer. Uyarı sarısından koyudur: durum rengi sanılmaz.
pub const SERIES_2: &str = "bg-amber-600";

/// Sütun grafiğin bir grubu (bir ay): eksendeki kısa adı, değer kutusundaki tam adı ve her
/// serinin değeri (`Series` sırasıyla).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnGroup {
    /// Eksenin altındaki kısa ad: "Ara".
    pub label: String,
    /// Kısa adın altındaki ikinci satır (yıl); yalnız yıl değişince yazar.
    pub sub: Option<String>,
    /// Değer kutusundaki ad: "Aralık 2026".
    pub title: String,
    pub values: Vec<Decimal>,
    /// Dönem bitmedi: sütun soluk çizilir.
    pub partial: bool,
}

/// Seri adları, renk örnekleriyle. Tek seride gösterge gerekmez: başlık seriyi söyler.
pub fn legend(series: &[Series]) -> Option<AnyView> {
    (series.len() > 1).then(|| {
        view! {
            <ul aria-label="Gösterge" class="mt-2 flex flex-wrap gap-x-4 gap-y-1 text-xs text-slate-700">
                {series
                    .iter()
                    .map(|s| {
                        view! {
                            <li class="flex items-center gap-1.5">
                                <span aria-hidden="true" class=format!("{CHART} h-2.5 w-2.5 rounded-sm {}", s.fill)></span>
                                {s.name}
                            </li>
                        }
                    })
                    .collect_view()}
            </ul>
        }
        .into_any()
    })
}

/// Sütun grafik: her grupta seri başına bir sütun, hepsi aynı eksende. `unit` değerlerin
/// birimidir ("EUR"); `summary` grafiğin ekran okuyucuya söylenen adıdır.
pub fn column_chart(
    series: &[Series],
    groups: Vec<ColumnGroup>,
    unit: &'static str,
    summary: String,
) -> AnyView {
    let scale = Scale::fit(groups.iter().flat_map(|g| g.values.iter().copied()), 4);
    let zero = scale.percent(Decimal::ZERO);
    let count = groups.len().max(1);
    let columns = format!("grid-template-columns: repeat({count}, minmax(0, 1fr))");
    // Tek seride sütun daha kalın; hiçbir sütun 24 pikseli geçmez.
    let width = if series.len() > 1 {
        "w-2 sm:w-3 lg:w-5"
    } else {
        "w-3 sm:w-5 lg:w-6"
    };
    let ticks = scale.ticks();
    let tick_labels = ticks
        .iter()
        .map(|tick| {
            view! {
                <span class="flex h-0 items-center justify-end whitespace-nowrap">{scale.label(*tick)}</span>
            }
        })
        .collect_view();
    let lines = ticks
        .iter()
        .map(|tick| {
            let baseline = tick.is_zero();
            view! {
                <div
                    class="absolute inset-x-0 border-t"
                    class=("border-slate-300", baseline)
                    class=("border-slate-200", !baseline)
                    style=format!("bottom: {}", css_percent(scale.percent(*tick)))
                ></div>
            }
        })
        .collect_view();
    let half = count / 2;
    let bars = groups
        .iter()
        .enumerate()
        .map(|(index, group)| {
            let top = group
                .values
                .iter()
                .map(|v| scale.percent(*v))
                .fold(zero, Decimal::max);
            let columns = group
                .values
                .iter()
                .zip(series)
                .map(|(value, s)| {
                    let height = (scale.percent(*value) - zero).abs();
                    let negative = value.is_sign_negative() && !value.is_zero();
                    // Sütun sıfır çizgisinden büyür: uç yuvarlak, taban düz.
                    let (place, round_end) = if negative {
                        (
                            format!("top: {}", css_percent(Decimal::ONE_HUNDRED - zero)),
                            "rounded-b-sm sm:rounded-b",
                        )
                    } else {
                        (
                            format!("bottom: {}", css_percent(zero)),
                            "rounded-t-sm sm:rounded-t",
                        )
                    };
                    view! {
                        <div class=format!("relative h-full {width}")>
                            <div
                                class=format!("absolute inset-x-0 {round_end} {}", s.fill)
                                class=("min-h-px", !value.is_zero())
                                class=("opacity-50", group.partial)
                                style=format!("{place}; height: {}", css_percent(height))
                            ></div>
                        </div>
                    }
                })
                .collect_view();
            let rows = group
                .values
                .iter()
                .zip(series)
                .map(|(value, s)| {
                    view! {
                        <p class="mt-1 flex items-center gap-2">
                            <span class=format!("{CHART} h-0.5 w-3 shrink-0 rounded {}", s.fill)></span>
                            <span class="font-semibold tabular-nums">
                                {format!("{} {unit}", format::decimal(*value, 2))}
                            </span>
                            <span class="text-slate-300">{s.name}</span>
                        </p>
                    }
                })
                .collect_view();
            // Kutu sütunun üstünde açılır; sol yarıda sağa, sağ yarıda sola uzar.
            let side = if index < half { "left-0" } else { "right-0" };
            view! {
                <div class="group relative flex justify-center gap-0.5 hover:bg-slate-500/10">
                    {columns}
                    <div
                        class=format!("{TIP} mb-1.5 {side}")
                        style=format!("bottom: {}", css_percent(top))
                    >
                        <p class="font-semibold">{group.title.clone()}</p>
                        {rows}
                    </div>
                </div>
            }
        })
        .collect_view();
    let names = groups
        .iter()
        .map(|group| {
            view! {
                <div class="min-w-0">
                    <span class="block">{group.label.clone()}</span>
                    <span class="block text-slate-500">{group.sub.clone()}</span>
                </div>
            }
        })
        .collect_view();
    view! {
        <div
            role="img"
            aria-label=summary
            class=format!("{CHART} mt-4 grid grid-cols-[auto_minmax(0,1fr)] gap-x-2 text-[10px] text-slate-600 sm:text-xs")
        >
            <div class="flex h-44 flex-col-reverse justify-between tabular-nums">{tick_labels}</div>
            <div class="relative h-44">
                {lines}
                <div class="absolute inset-0 grid" style=columns.clone()>{bars}</div>
            </div>
            <div></div>
            <div class="mt-1.5 grid text-center leading-tight" style=columns>{names}</div>
        </div>
    }
    .into_any()
}

// ---------------------------------------------------------------------------
// Bölmeli çubuk
// ---------------------------------------------------------------------------

/// Bölmelerin renkleri, sırayla: ilki nötr gri, sonrakiler tek renkte açıktan koyuya (sıralı
/// dilimler: yaş arttıkça koyulaşır). İkinci öğe bölmenin içindeki yazının rengidir; her
/// çiftin karşıtlığı 4,5:1'i geçer. Komşu bölmeler renk körlüğünde de ayrışır; aralarında
/// 2 piksel boşluk vardır.
const SEGMENTS: [(&str, &str); 5] = [
    ("bg-slate-400", "text-slate-950"),
    ("bg-red-400", "text-slate-950"),
    ("bg-red-600", "text-white"),
    ("bg-red-800", "text-white"),
    ("bg-red-950", "text-white"),
];

fn segment_style(index: usize) -> (&'static str, &'static str) {
    SEGMENTS[index.min(SEGMENTS.len() - 1)]
}

/// Payı bu yüzdenin altında kalan bölmenin içine yüzde yazılmaz: yazı dar telefonda sığmaz.
/// O pay değer kutusunda ve tabloda okunur.
const LABEL_FROM: i64 = 14;

/// Bölme adları, renk örnekleriyle; bölmelerin sırasıyla.
pub fn segment_legend(names: &[String]) -> AnyView {
    view! {
        <ul aria-label="Gösterge" class="mt-3 flex flex-wrap gap-x-4 gap-y-1 text-xs text-slate-700">
            {names
                .iter()
                .enumerate()
                .map(|(index, name)| {
                    view! {
                        <li class="flex items-center gap-1.5">
                            <span
                                aria-hidden="true"
                                class=format!("{CHART} h-2.5 w-2.5 rounded-sm {}", segment_style(index).0)
                            ></span>
                            {name.clone()}
                        </li>
                    }
                })
                .collect_view()}
        </ul>
    }
    .into_any()
}

/// Bölmeli çubuk: bir bütün (`label`, ör. bir para biriminin açık alacağı) ve payları.
/// `parts` bölmelerin adı ve tutarıdır, göstergedeki sırayla; sıfır tutarlı bölme çizilmez.
/// Genişlikler tutarla orantılıdır. Toplam sıfırsa çubuk çizilmez (`None`). Çubukların
/// arasındaki boşluğu kullanan sayfa verir.
pub fn segmented_bar(label: &str, unit: &str, parts: &[(String, Decimal)]) -> Option<AnyView> {
    let values: Vec<Decimal> = parts.iter().map(|(_, v)| (*v).max(Decimal::ZERO)).collect();
    let total: Decimal = values.iter().copied().sum();
    if total.is_zero() {
        return None;
    }
    let share = |value: Decimal| round(value * Decimal::ONE_HUNDRED / total, 0);
    let described = parts
        .iter()
        .zip(&values)
        .filter(|(_, value)| !value.is_zero())
        .map(|((name, _), value)| {
            format!(
                "{name} {} (%{})",
                format::decimal(*value, 2),
                format::decimal(share(*value), 0)
            )
        })
        .collect::<Vec<_>>()
        .join(", ");
    let summary = format!(
        "{label}: toplam {} {unit}. {described}.",
        format::decimal(total, 2)
    );
    let mut before = Decimal::ZERO;
    let blocks = parts
        .iter()
        .zip(&values)
        .enumerate()
        .filter(|(_, (_, value))| !value.is_zero())
        .map(|(index, ((name, _), value))| {
            let (fill, ink) = segment_style(index);
            let percent = share(*value);
            // Kutu bölmenin üstünde açılır; çubuğun sol yarısında sağa, sağ yarısında sola uzar.
            let middle = (before + *value / Decimal::TWO) * Decimal::ONE_HUNDRED / total;
            before += *value;
            let side = if middle < Decimal::from(50) {
                "left-0"
            } else {
                "right-0"
            };
            let text = format!("%{}", format::decimal(percent, 0));
            let inside = (percent >= Decimal::from(LABEL_FROM)).then(|| {
                view! { <span class="px-1.5 text-[11px] font-semibold leading-none">{text.clone()}</span> }
            });
            // Genişlik binde payla orantılı; çok küçük pay da görünür kalır.
            let weight = round(*value * Decimal::from(1000) / total, 0).max(Decimal::ONE);
            view! {
                <div
                    class=format!("group relative flex min-w-[3px] items-center rounded hover:brightness-110 {fill} {ink}")
                    style=format!("flex: {} 1 0%", weight.normalize())
                >
                    {inside}
                    <div class=format!("{TIP} bottom-full mb-1.5 {side}")>
                        <p class="font-semibold tabular-nums">
                            {format!("{} {unit}", format::decimal(*value, 2))}
                        </p>
                        <p class="mt-0.5 text-slate-300">{format!("{name} · {text}")}</p>
                    </div>
                </div>
            }
        })
        .collect_view();
    Some(
        view! {
            <div>
                <p class="flex items-baseline justify-between gap-3 text-sm">
                    <span class="font-medium">{label.to_owned()}</span>
                    <span class="whitespace-nowrap tabular-nums text-slate-700">
                        {format!("{} {unit}", format::decimal(total, 2))}
                    </span>
                </p>
                <div role="img" aria-label=summary class=format!("{CHART} mt-1 flex h-7 gap-0.5")>
                    {blocks}
                </div>
            </div>
        }
        .into_any(),
    )
}

/// Grafiğin sayılarını veren tablo, açılıp kapanan bir bölümde: grafik yalnız bakış içindir,
/// sayılar buradan okunur.
pub fn table_details(summary: &'static str, table: impl IntoView + 'static) -> AnyView {
    view! {
        <details class="mt-3 text-sm">
            <summary class="w-fit cursor-pointer rounded text-sm font-medium text-sky-800 hover:underline">
                {summary}
            </summary>
            <div class="mt-2 overflow-x-auto">{table}</div>
        </details>
    }
    .into_any()
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    #[test]
    fn the_axis_uses_round_steps_and_starts_at_zero() {
        let scale = Scale::fit([dec!(9000), dec!(120)], 4);
        assert_eq!(
            (scale.low, scale.high, scale.step),
            (dec!(0), dec!(10000), dec!(2500))
        );
        assert_eq!(scale.ticks().len(), 5);
        let scale = Scale::fit([dec!(37450.25)], 4);
        assert_eq!((scale.high, scale.step), (dec!(40000), dec!(10000)));
        let scale = Scale::fit([dec!(801)], 4);
        assert_eq!((scale.high, scale.step), (dec!(1000), dec!(250)));
        let scale = Scale::fit([dec!(0.8)], 4);
        assert_eq!((scale.high, scale.step), (dec!(0.8), dec!(0.2)));
        // Değer yoksa ya da hepsi sıfırsa eksen yine çizilir.
        let scale = Scale::fit([], 4);
        assert_eq!((scale.low, scale.high), (dec!(0), dec!(1)));
    }

    #[test]
    fn a_negative_value_extends_the_axis_below_zero() {
        let scale = Scale::fit([dec!(900), dec!(-150)], 4);
        assert_eq!(
            (scale.low, scale.high, scale.step),
            (dec!(-500), dec!(1000), dec!(500))
        );
        assert_eq!(scale.ticks(), [dec!(-500), dec!(0), dec!(500), dec!(1000)]);
        assert_eq!(round(scale.percent(dec!(0)), 1), dec!(33.3));
        assert_eq!(scale.percent(dec!(1000)), dec!(100));
    }

    #[test]
    fn axis_labels_are_short() {
        let small = Scale::fit([dec!(801)], 4);
        assert_eq!(small.label(dec!(0)), "0");
        assert_eq!(small.label(dec!(750)), "750");
        let plain = Scale::fit([dec!(8000)], 4);
        assert_eq!(plain.label(dec!(6000)), "6.000");
        let thousands = Scale::fit([dec!(9100)], 4);
        assert_eq!(thousands.high, dec!(10000));
        assert_eq!(thousands.label(dec!(2500)), "2,5 bin");
        assert_eq!(thousands.label(dec!(10000)), "10 bin");
        let millions = Scale::fit([dec!(1_800_000)], 4);
        assert_eq!(millions.label(dec!(500_000)), "0,5 mn");
        assert_eq!(millions.label(dec!(2_000_000)), "2 mn");
        let negative = Scale::fit([dec!(900), dec!(-150)], 4);
        assert_eq!(negative.label(dec!(-500)), "-500");
    }

    #[test]
    fn css_percentages_use_a_dot() {
        assert_eq!(css_percent(dec!(33.333)), "33.3%");
        assert_eq!(css_percent(dec!(100)), "100%");
        assert_eq!(css_percent(dec!(0)), "0%");
    }
}
