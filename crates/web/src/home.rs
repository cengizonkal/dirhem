//! Ana sayfa: pano ve günün uyarıları. Başlığın yanında sık işlerin düğmeleri (yeni fatura,
//! tahsilat, teklif); yöneticiye kuruluş bitene kadar "Kuruluş adımları" kartı. Üstte özet
//! kutuları (bu ayın cirosu, brüt kâr, bugünkü kur, son yedek; `GET /api/v1/dashboard`), yedek
//! alınamadıysa ya da disk dolmak üzereyse kırmızı uyarı; altında son 12 ayın ciro ve brüt kâr
//! grafiği; altta bugünkü hatırlatmalar, SKT'si yaklaşan partiler, vadesi geçen alacaklar, açık
//! alacakların vadeye göre dağılımı, kritik stok, stoğu bekleyen satışlar ve taslak faturalar.
//! Kutular ilgili rapora, satırlar kendi belgesine bağlanır. Telefonda kutular iki sütun.
//! Grafiklerin sayıları kartın içindeki tabloda da vardır (`charts.rs`).

use std::collections::BTreeMap;

use dirhem_api_types::{
    BackupState, Dashboard, DashboardMonth, DiskSpace, DocumentKind, FormNumberReport,
    MoneyAccount, OpenItem, OpeningKind, OpeningStatus, PendingSale, Permission,
    SalesInvoiceSummary, Settings, UserSummary,
};
use dirhem_domain::{Currency, aging, format};
use leptos::prelude::*;
use leptos_router::components::A;
use rust_decimal::{Decimal, RoundingStrategy};
use time::Date;
use uuid::Uuid;

use crate::api::{self, get};
use crate::api_month;
use crate::charts::{self, ColumnGroup, Series};
use crate::ui::{LoadError, PRIMARY_BUTTON, SECONDARY_BUTTON, THEAD, can};

const CARD: &str = "rounded-xl bg-white p-5 shadow-sm";
const LINK: &str = "text-sm font-medium text-sky-800 hover:underline";
/// Kart satırındaki bağlantı: satırın adı belgeyi ya da cariyi açar.
const ROW_LINK: &str = "text-slate-900 underline decoration-slate-300 underline-offset-2 hover:text-sky-800 hover:decoration-sky-800";

#[component]
pub fn Home() -> impl IntoView {
    let rates = LocalResource::new(api::rates_status);
    let board = LocalResource::new(|| get::<Dashboard>("/api/v1/dashboard"));
    // Açık alacaklar iki kartı besler: vadesi geçenlerin listesi ve vadeye göre dağılım.
    let receivables: Receivables =
        LocalResource::new(|| get::<Vec<OpenItem>>("/api/v1/open-items?direction=receivable"));
    view! {
        <div class="flex max-w-5xl flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Ana sayfa"</h1>
            // Sık yapılan işler: her kullanıcı fatura, tahsilat ve teklif girebilir.
            <nav aria-label="Sık işler" class="flex flex-wrap gap-2">
                <A href="/satis/yeni" attr:class=PRIMARY_BUTTON>"Yeni fatura"</A>
                <A href="/tahsilat/yeni" attr:class=SECONDARY_BUTTON>"Tahsilat gir"</A>
                <A href="/teklifler/yeni" attr:class=SECONDARY_BUTTON>"Yeni teklif"</A>
            </nav>
        </div>
        <SetupCard />
        <crate::weekly_page::WeeklyBanner />
        <crate::update_page::UpdateBanner />
        <crate::e_invoice_page::EInvoiceAlertBox />
        {move || {
            rates
                .get()
                .and_then(Result::ok)
                .and_then(|status| status.warning)
                .map(|warning| {
                    view! {
                        <p role="alert" class="mt-3 max-w-5xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                            {warning}
                            " "
                            <A href="/kurlar" attr:class="font-medium underline">"Kurlar"</A>
                        </p>
                    }
                })
        }}
        {move || match board.get() {
            None => ().into_any(),
            Some(Err(error)) => {
                view! {
                    <div class="max-w-5xl">
                        <LoadError message=format!(
                            "Özet kutuları (ciro, kur, yedek) yüklenemedi: {}",
                            error.message()
                        ) />
                    </div>
                }
                    .into_any()
            }
            Some(Ok(board)) => {
                view! {
                    <BackupAlert board=board.clone() />
                    <Summary board=board.clone() />
                    <TrendCard board />
                }
                    .into_any()
            }
        }}
        <div class="mt-4 grid max-w-5xl gap-4 lg:grid-cols-2">
            <crate::reminders_page::RemindersCard />
            <ExpiryCard />
            <OverdueCard items=receivables />
            <AgingCard items=receivables />
            <LowStockCard />
            <WaitingCard />
        </div>
    }
}

/// Açık alacakların isteği: `OverdueCard` ve `AgingCard` aynı cevabı kullanır.
type Receivables = LocalResource<Result<Vec<OpenItem>, api::ApiError>>;

/// Kartın isteği başarısız olduğunda kartta görünen kısa hata satırı: kart boş kalıp
/// "uyarı yok" sanılmasın.
fn card_error(error: &api::ApiError) -> AnyView {
    view! { <LoadError message=format!("Yüklenemedi: {}", error.message()) /> }.into_any()
}

/// Panonun kutusu; `href` verilirse kutu o sayfaya (rapora) bağlanır.
fn tile(
    title: &'static str,
    value: String,
    hint: String,
    href: Option<String>,
    alarm: bool,
) -> AnyView {
    let body = view! {
        <span class="block text-xs font-medium text-slate-500">{title}</span>
        <span class="mt-1 block break-words text-lg font-semibold tabular-nums" class=("text-red-700", alarm)>
            {value}
        </span>
        <span class=if alarm { "mt-0.5 block text-xs text-red-700" } else { "mt-0.5 block text-xs text-slate-600" }>
            {hint}
        </span>
    };
    match href {
        Some(href) => view! {
            <A href=href attr:class=format!("{TILE} hover:ring-2 hover:ring-sky-200")>{body}</A>
        }
        .into_any(),
        None => view! { <div role="group" aria-label=title class=TILE>{body}</div> }.into_any(),
    }
}

const TILE: &str = "block min-w-0 rounded-xl bg-white p-4 shadow-sm";

fn eur(value: Decimal) -> String {
    format!("{} EUR", format::decimal(value, 2))
}

/// Özet kutuları: bu ayın cirosu, brüt kâr (yalnızca maliyet görene; sunucu vermez), bugünkü
/// kur, son yedek.
#[component]
fn Summary(board: Dashboard) -> impl IntoView {
    let range = format!("from={}&to={}", board.month_start, board.today);
    let turnover = tile(
        "Bu ayın cirosu",
        eur(board.turnover_eur),
        format!("{} fatura · KDV hariç", board.invoice_count),
        Some(format!("/raporlar/turnover?{range}")),
        false,
    );
    let profit = board.gross_profit_eur.map(|profit| {
        let margin = if board.turnover_eur.is_zero() {
            String::new()
        } else {
            let percent = (profit * Decimal::ONE_HUNDRED / board.turnover_eur)
                .round_dp_with_strategy(1, rust_decimal::RoundingStrategy::MidpointAwayFromZero);
            format!("marj %{} · ", format::decimal(percent, 1))
        };
        tile(
            "Bu ayın brüt kârı",
            eur(profit),
            format!("{margin}satılan malın maliyeti düşülmüş"),
            Some(format!("/raporlar/profit-loss?{range}")),
            profit.is_sign_negative() && !profit.is_zero(),
        )
    });
    let rate_text = |currency: Currency| {
        board
            .rates
            .iter()
            .find(|r| r.currency == currency)
            .map(|r| format!("{currency} {}", format::decimal(r.rate, 4)))
    };
    let stale_rate = board.rates.iter().any(|r| r.stale);
    let rates = tile(
        "Bugünkü kur (TL)",
        rate_text(Currency::Eur).unwrap_or_else(|| "Kur yok".to_owned()),
        [
            rate_text(Currency::Usd),
            board
                .rates
                .first()
                .map(|r| format!("{} bülteni", format::date(r.rate_date))),
        ]
        .into_iter()
        .flatten()
        .collect::<Vec<_>>()
        .join(" · "),
        Some("/kurlar".to_owned()),
        stale_rate || board.rates.is_empty(),
    );
    let backup = &board.backup;
    let (when, time) = backup
        .last_backup_at
        .as_deref()
        .and_then(|at| at.split_once(' '))
        .map_or((String::new(), String::new()), |(d, t)| {
            (d.to_owned(), t.to_owned())
        });
    let age = backup
        .age_hours
        .map(|h| format!("{time} · {h} saat önce"))
        .unwrap_or(time);
    let backup = match backup.state {
        BackupState::Ok => tile("Son yedek", when, age, None, false),
        BackupState::Stale => tile("Son yedek", when, format!("{age} · eski"), None, true),
        BackupState::Missing => tile(
            "Son yedek",
            "Yok".to_owned(),
            "Yedek dizininde yedek dosyası yok".to_owned(),
            None,
            true,
        ),
        BackupState::Unknown => tile(
            "Son yedek",
            "Bilinmiyor".to_owned(),
            "Yedek dizini bu sunucuda tanımlı değil".to_owned(),
            None,
            false,
        ),
    };
    view! {
        <div class="mt-4 grid max-w-5xl grid-cols-2 gap-3 lg:grid-cols-4">
            {turnover}
            {profit}
            {rates}
            {backup}
        </div>
    }
}

/// Gece yedeği alınamadıysa ya da eskiyse, disk dolmak üzereyse kırmızı uyarı (PLAN.md 8.4).
#[component]
fn BackupAlert(board: Dashboard) -> impl IntoView {
    let backup = board.backup;
    let missing = match backup.state {
        BackupState::Stale => Some(format!(
            "Gece yedeği alınamıyor: son yedek {} ({} saat önce). Geliştiriciye haber verin.",
            backup.last_backup_at.unwrap_or_default(),
            backup.age_hours.unwrap_or_default()
        )),
        BackupState::Missing => Some(
            "Gece yedeği yok: yedek dizininde yedek dosyası bulunamadı. Geliştiriciye haber verin."
                .to_owned(),
        ),
        BackupState::Ok | BackupState::Unknown => None,
    };
    // Kart dolarsa gece yedeği de, yeni kayıt da yazılamaz: yer bitmeden önce uyarılır.
    let disk = backup.disk.filter(DiskSpace::is_low).map(|disk| {
        format!(
            "Diskte yer azalıyor: {}. Yedekler ve belge ekleri sığmayabilir. Geliştiriciye haber verin.",
            disk.describe()
        )
    });
    [missing, disk]
        .into_iter()
        .flatten()
        .map(|text| {
            view! {
                <p role="alert" class="mt-3 max-w-5xl rounded-lg bg-red-50 px-3 py-2 text-sm font-medium text-red-800">
                    {text}
                </p>
            }
        })
        .collect_view()
}

/// SKT'si eşiğe giren ya da geçmiş partiler.
#[component]
fn ExpiryCard() -> impl IntoView {
    let lots = LocalResource::new(|| api::stock(String::new(), false));
    let settings = LocalResource::new(api::settings);
    view! {
        <section class=CARD>
            <div class="flex items-baseline justify-between">
                <h2 class="font-semibold">"SKT uyarıları"</h2>
                <A href="/stok" attr:class=LINK>"Stok"</A>
            </div>
            {move || {
                let lots = match lots.get()? {
                    Ok(lots) => lots,
                    Err(error) => return Some(card_error(&error)),
                };
                let largest = settings
                    .get()
                    .and_then(Result::ok)
                    .and_then(|s| s.fields.expiry_warn_days.first().copied())
                    .unwrap_or(180);
                let mut near: Vec<_> = lots
                    .into_iter()
                    .filter(|lot| lot.days_left.is_some_and(|d| d <= i32::try_from(largest).unwrap_or(i32::MAX)))
                    .collect();
                near.sort_by_key(|lot| lot.days_left);
                Some(if near.is_empty() {
                    view! { <p class="mt-2 text-sm text-slate-500">{format!("SKT'sine {largest} günden az kalan parti yok.")}</p> }.into_any()
                } else {
                    let total = near.len();
                    view! {
                        <p class="mt-1 text-sm text-slate-600">{format!("{total} parti; SKT'si en yakın olanlar:")}</p>
                        <ul class="mt-2 divide-y divide-slate-100 text-sm">
                            {near
                                .into_iter()
                                .take(6)
                                .map(|lot| {
                                    let days = lot.days_left.unwrap_or_default();
                                    let label = match &lot.product_brand {
                                        Some(brand) => format!("{} · {} · {}", lot.product_name, brand, lot.product_code),
                                        None => format!("{} · {}", lot.product_name, lot.product_code),
                                    };
                                    view! {
                                        <li class="flex justify-between gap-3 py-1.5">
                                            <span>{label}</span>
                                            <span class="whitespace-nowrap tabular-nums" class=("text-red-700", days < 0)>
                                                {format!(
                                                    "{} adet · {} · {}",
                                                    lot.quantity,
                                                    lot.expiry_date.map(format::date).unwrap_or_default(),
                                                    if days < 0 { "geçti".to_owned() } else { format!("{days} gün") }
                                                )}
                                            </span>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                        .into_any()
                })
            }}
        </section>
    }
}

/// Vadesi geçen alacaklar, para birimi bazında toplamıyla.
#[component]
fn OverdueCard(items: Receivables) -> impl IntoView {
    view! {
        <section class=CARD>
            <div class="flex items-baseline justify-between">
                <h2 class="font-semibold">"Vadesi geçen alacaklar"</h2>
                <A href="/vade" attr:class=LINK>"Vade listesi"</A>
            </div>
            {move || {
                let items = match items.get()? {
                    Ok(items) => items,
                    Err(error) => return Some(card_error(&error)),
                };
                let mut overdue: Vec<OpenItem> = items.into_iter().filter(|i| i.overdue_days > 0).collect();
                overdue.sort_by_key(|i| -i.overdue_days);
                if overdue.is_empty() {
                    return Some(view! { <p class="mt-2 text-sm text-slate-500">"Vadesi geçen alacak yok."</p> }.into_any());
                }
                let mut totals: BTreeMap<String, (Currency, Decimal)> = BTreeMap::new();
                for item in &overdue {
                    totals.entry(item.currency.to_string()).or_insert((item.currency, Decimal::ZERO)).1 += item.open_amount;
                }
                let summary = totals
                    .values()
                    .map(|(c, a)| format!("{} {c}", format::decimal(*a, 2)))
                    .collect::<Vec<_>>()
                    .join(" + ");
                Some(
                    view! {
                        <p class="mt-1 text-sm text-slate-600">{format!("{} kalem · {summary}", overdue.len())}</p>
                        <ul class="mt-2 divide-y divide-slate-100 text-sm">
                            {overdue
                                .into_iter()
                                .take(6)
                                .map(|item| {
                                    // Satış faturası da açılış kalemi de kendi sayfasında açılır.
                                    let document = match item.document_kind {
                                        DocumentKind::SalesInvoice => format!("/satis/{}", item.document_id),
                                        DocumentKind::Opening => format!("/acilis-kalemi/{}", item.document_id),
                                        DocumentKind::PurchaseInvoice => format!("/vade?ekstre={}", item.party_id),
                                    };
                                    view! {
                                        <li class="flex justify-between gap-3 py-1.5">
                                            <span class="min-w-0 break-words">
                                                <A href=format!("/cariler/{}", item.party_id) attr:class=ROW_LINK>
                                                    {item.party_name.clone()}
                                                </A>
                                                " · "
                                                <A href=document attr:class=ROW_LINK>{item.document_no.clone()}</A>
                                            </span>
                                            <span class="whitespace-nowrap tabular-nums text-red-700">
                                                {format!("{} {} · {} gün", format::decimal(item.open_amount, 2), item.currency, item.overdue_days)}
                                            </span>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                        .into_any(),
                )
            }}
        </section>
    }
}

/// Para birimlerinin sırası: EUR, TL, sonra ötekiler (yaşlandırma raporundaki gibi).
fn currency_rank(currency: Currency) -> u8 {
    match currency {
        Currency::Eur => 0,
        Currency::Try => 1,
        _ => 2,
    }
}

/// Açık alacakların vadeye göre dağılımı: her para birimi için bir bölmeli çubuk, altında
/// tutarların tablosu. Dilimler yaşlandırma raporundakilerle aynıdır (`aging::due_bucket`);
/// toplamlar raporun bugünkü ara toplamlarına eşittir.
#[component]
fn AgingCard(items: Receivables) -> impl IntoView {
    view! {
        <section class=CARD>
            <div class="flex items-baseline justify-between gap-3">
                <h2 class="font-semibold">"Açık alacaklar"</h2>
                <A href="/raporlar/aging" attr:class=LINK>"Müşterilere göre"</A>
            </div>
            {move || {
                let items = match items.get()? {
                    Ok(items) => items,
                    Err(error) => return Some(card_error(&error)),
                };
                let mut totals: BTreeMap<(u8, String), [Decimal; 5]> = BTreeMap::new();
                for item in &items {
                    let bucket = aging::due_bucket(i64::from(item.overdue_days));
                    totals
                        .entry((currency_rank(item.currency), item.currency.to_string()))
                        .or_insert([Decimal::ZERO; 5])[bucket] += item.open_amount;
                }
                let totals: Vec<(String, [Decimal; 5])> =
                    totals.into_iter().map(|((_, code), amounts)| (code, amounts)).collect();
                let names: Vec<String> = aging::DUE_BUCKETS.iter().map(|&n| n.to_owned()).collect();
                let bars: Vec<AnyView> = totals
                    .iter()
                    .filter_map(|(code, amounts)| {
                        let parts: Vec<(String, Decimal)> =
                            names.iter().cloned().zip(amounts.iter().copied()).collect();
                        charts::segmented_bar(code, code, &parts)
                    })
                    .collect();
                if bars.is_empty() {
                    return Some(view! { <p class="mt-2 text-sm text-slate-500">"Açık alacak yok."</p> }.into_any());
                }
                let table = view! {
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class="py-1.5 pr-3 font-semibold">"Vade"</th>
                                {totals
                                    .iter()
                                    .map(|(code, _)| view! { <th scope="col" class="py-1.5 pl-3 text-right font-semibold">{code.clone()}</th> })
                                    .collect_view()}
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {names
                                .iter()
                                .enumerate()
                                .map(|(bucket, name)| {
                                    view! {
                                        <tr>
                                            <th scope="row" class="py-1.5 pr-3 font-normal">{name.clone()}</th>
                                            {totals
                                                .iter()
                                                .map(|(_, amounts)| view! { <td class="py-1.5 pl-3 text-right tabular-nums">{format::decimal(amounts[bucket], 2)}</td> })
                                                .collect_view()}
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                        <tfoot class="border-t-2 border-slate-300 font-semibold">
                            <tr>
                                <th scope="row" class="py-1.5 pr-3">"Toplam"</th>
                                {totals
                                    .iter()
                                    .map(|(_, amounts)| {
                                        let total: Decimal = amounts.iter().copied().sum();
                                        view! { <td class="py-1.5 pl-3 text-right tabular-nums">{format::decimal(total, 2)}</td> }
                                    })
                                    .collect_view()}
                            </tr>
                        </tfoot>
                    </table>
                };
                Some(
                    view! {
                        <p class="mt-1 text-sm text-slate-600">
                            "Vadeden bugüne geçen güne göre. Her para biriminin çubuğu kendi toplamıdır."
                        </p>
                        <div class="mt-3 space-y-3">{bars}</div>
                        {charts::segment_legend(&names)}
                        {charts::table_details("Tutarları göster", table)}
                    }
                        .into_any(),
                )
            }}
        </section>
    }
}

/// Ayın son günü.
fn month_end(first: Date) -> Date {
    first
        .replace_day(first.month().length(first.year()))
        .unwrap_or(first)
}

/// Marj: kârın ciroya yüzdesi, bir basamak; ciro sıfırsa yok.
fn margin(profit: Decimal, turnover: Decimal) -> Option<Decimal> {
    (!turnover.is_zero()).then(|| {
        (profit * Decimal::ONE_HUNDRED / turnover)
            .round_dp_with_strategy(1, RoundingStrategy::MidpointAwayFromZero)
    })
}

/// Son 12 ayın cirosu ve (maliyeti görene) brüt kârı: aylık sütun grafik, altında sayıların
/// tablosu. Tanım özet kutularıyla aynıdır; son sütun bu aydır ve ay bitmediği için soluktur.
/// Tablodaki ay adı o ayın ciro raporunu açar.
#[component]
fn TrendCard(board: Dashboard) -> impl IntoView {
    let months: Vec<DashboardMonth> = board.months;
    let (Some(first), Some(last)) = (months.first().cloned(), months.last().cloned()) else {
        return ().into_any();
    };
    let today = board.today;
    let with_profit = months.iter().all(|m| m.gross_profit_eur.is_some());
    let mut series = vec![Series {
        name: "Ciro",
        fill: charts::SERIES_1,
    }];
    if with_profit {
        series.push(Series {
            name: "Brüt kâr",
            fill: charts::SERIES_2,
        });
    }
    let title = if with_profit {
        "Son 12 ay: ciro ve brüt kâr"
    } else {
        "Son 12 ay: ciro"
    };
    let range = format!(
        "{} – {} · EUR · KDV hariç",
        format::month_year(first.month),
        format::month_year(last.month)
    );
    let report = format!(
        "/raporlar/turnover?from={}&to={today}&by=month",
        first.month
    );
    let header = view! {
        <div class="flex items-baseline justify-between gap-3">
            <h2 class="font-semibold">{title}</h2>
            <A href=report attr:class=format!("{LINK} shrink-0 whitespace-nowrap")>"Ciro raporu"</A>
        </div>
        <p class="mt-1 text-sm text-slate-600">{range}</p>
    };
    let quiet = months
        .iter()
        .all(|m| m.turnover_eur.is_zero() && m.gross_profit_eur.is_none_or(|p| p.is_zero()));
    if quiet {
        return view! {
            <section class=format!("mt-4 max-w-5xl {CARD}")>
                {header}
                <p class="mt-2 text-sm text-slate-500">"Son 12 ayda kesilen fatura yok."</p>
            </section>
        }
        .into_any();
    }
    let groups: Vec<ColumnGroup> = months
        .iter()
        .enumerate()
        .map(|(index, m)| {
            let mut values = vec![m.turnover_eur];
            if with_profit {
                values.push(m.gross_profit_eur.unwrap_or_default());
            }
            ColumnGroup {
                label: format::month_short(m.month.month()),
                // Yıl ilk ayın ve her ocağın altında yazar.
                sub: (index == 0 || m.month.month() == time::Month::January)
                    .then(|| m.month.year().to_string()),
                title: format::month_year(m.month),
                values,
                partial: index + 1 == months.len(),
            }
        })
        .collect();
    let best = months
        .iter()
        .max_by_key(|m| m.turnover_eur)
        .map(|m| {
            format!(
                " En yüksek ciro: {}, {}.",
                format::month_year(m.month),
                eur(m.turnover_eur)
            )
        })
        .unwrap_or_default();
    let summary =
        format!("{title}, aylık sütun grafik.{best} Sayılar grafiğin altındaki tablodadır.");
    let note = format!(
        "{} sütunu soluktur: ay bitmedi. Sayılar {} gününe kadardır.",
        format::month_name(last.month.month()),
        format::date(today)
    );
    let signed = |value: Decimal| {
        let negative = value.is_sign_negative() && !value.is_zero();
        view! { <span class=("text-red-700", negative)>{format::decimal(value, 2)}</span> }
    };
    let percent = |value: Option<Decimal>| {
        value
            .map(|m| format!("%{}", format::decimal(m, 1)))
            .unwrap_or_default()
    };
    let number = "py-1.5 pl-3 text-right tabular-nums";
    let total_turnover: Decimal = months.iter().map(|m| m.turnover_eur).sum();
    let total_profit: Decimal = months.iter().filter_map(|m| m.gross_profit_eur).sum();
    // Tablonun satırları: ayın ciro raporunun adresi, ayın adı, ciro, brüt kâr.
    let rows: Vec<(String, String, Decimal, Option<Decimal>)> = months
        .iter()
        .map(|m| {
            let href = format!(
                "/raporlar/turnover?from={}&to={}",
                m.month,
                month_end(m.month).min(today)
            );
            (
                href,
                format::month_year(m.month),
                m.turnover_eur,
                m.gross_profit_eur.filter(|_| with_profit),
            )
        })
        .collect();
    let table = view! {
        <table class="w-full max-w-xl text-left text-sm">
            <thead class=THEAD>
                <tr>
                    <th scope="col" class="py-1.5 pr-3 font-semibold">"Ay"</th>
                    <th scope="col" class="py-1.5 pl-3 text-right font-semibold">"Ciro (EUR)"</th>
                    {with_profit.then(|| view! {
                        <th scope="col" class="py-1.5 pl-3 text-right font-semibold">"Brüt kâr (EUR)"</th>
                        <th scope="col" class="py-1.5 pl-3 text-right font-semibold">"Marj"</th>
                    })}
                </tr>
            </thead>
            <tbody class="divide-y divide-slate-100">
                {rows
                    .into_iter()
                    .map(|(href, name, turnover, profit)| {
                        view! {
                            <tr>
                                <th scope="row" class="py-1.5 pr-3 font-normal">
                                    <A href=href attr:class=ROW_LINK>{name}</A>
                                </th>
                                <td class=number>{signed(turnover)}</td>
                                {profit.map(|profit| view! {
                                    <td class=number>{signed(profit)}</td>
                                    <td class=number>{percent(margin(profit, turnover))}</td>
                                })}
                            </tr>
                        }
                    })
                    .collect_view()}
            </tbody>
            <tfoot class="border-t-2 border-slate-300 font-semibold">
                <tr>
                    <th scope="row" class="py-1.5 pr-3">"Toplam"</th>
                    <td class=number>{signed(total_turnover)}</td>
                    {with_profit.then(|| view! {
                        <td class=number>{signed(total_profit)}</td>
                        <td class=number>{percent(margin(total_profit, total_turnover))}</td>
                    })}
                </tr>
            </tfoot>
        </table>
    };
    view! {
        <section class=format!("mt-4 max-w-5xl {CARD}")>
            {header}
            {charts::legend(&series)}
            {charts::column_chart(&series, groups, "EUR", summary)}
            <p class="mt-2 text-xs text-slate-600">{note}</p>
            {charts::table_details("Sayıları göster", table)}
        </section>
    }
    .into_any()
}

/// Eldeki miktarı kritik stok seviyesinin altına inen ürünler.
#[component]
fn LowStockCard() -> impl IntoView {
    let products = LocalResource::new(|| api::products(String::new(), false));
    let lots = LocalResource::new(|| api::stock(String::new(), false));
    view! {
        <section class=CARD>
            <div class="flex items-baseline justify-between">
                <h2 class="font-semibold">"Kritik stok"</h2>
                <A href="/stok" attr:class=LINK>"Stok"</A>
            </div>
            {move || {
                let (products, lots) = match (products.get()?, lots.get()?) {
                    (Ok(products), Ok(lots)) => (products, lots),
                    (Err(error), _) | (_, Err(error)) => return Some(card_error(&error)),
                };
                let mut on_hand: BTreeMap<Uuid, u32> = BTreeMap::new();
                for lot in lots.iter().filter(|l| l.days_left.is_none_or(|d| d >= 0)) {
                    *on_hand.entry(lot.product_id).or_default() += lot.quantity;
                }
                let low: Vec<(String, u32, u32)> = products
                    .into_iter()
                    .filter_map(|p| {
                        let level = p.fields.reorder_level?;
                        let have = on_hand.get(&p.id).copied().unwrap_or(0);
                        (have < level).then(|| (format!("{} · {}", p.fields.name, p.fields.code), have, level))
                    })
                    .collect();
                Some(if low.is_empty() {
                    view! { <p class="mt-2 text-sm text-slate-500">"Kritik seviyenin altında ürün yok."</p> }.into_any()
                } else {
                    view! {
                        <ul class="mt-2 divide-y divide-slate-100 text-sm">
                            {low
                                .into_iter()
                                .take(8)
                                .map(|(label, have, level)| {
                                    view! {
                                        <li class="flex justify-between gap-3 py-1.5">
                                            <span>{label}</span>
                                            <span class="whitespace-nowrap tabular-nums">{format!("{have} / {level} adet")}</span>
                                        </li>
                                    }
                                })
                                .collect_view()}
                        </ul>
                    }
                        .into_any()
                })
            }}
        </section>
    }
}

/// "Bekleyen işler" satırının sayısı; istek başarısızsa sayı yerine kırmızı "yüklenemedi".
fn count_text(count: Option<Result<usize, api::ApiError>>) -> AnyView {
    match count {
        None => ().into_any(),
        Some(Ok(count)) => count.to_string().into_any(),
        Some(Err(_)) => {
            view! { <span role="alert" class="text-red-700">"yüklenemedi"</span> }.into_any()
        }
    }
}

/// Bekleyen işler: stoğu bekleyen satışlar ve taslak faturalar.
#[component]
fn WaitingCard() -> impl IntoView {
    let pending = LocalResource::new(|| get::<Vec<PendingSale>>("/api/v1/pending-sales"));
    let drafts = LocalResource::new(|| {
        get::<Vec<SalesInvoiceSummary>>("/api/v1/sales-invoices?status=draft")
    });
    view! {
        <section class=CARD>
            <h2 class="font-semibold">"Bekleyen işler"</h2>
            <ul class="mt-2 space-y-2 text-sm">
                <li class="flex justify-between gap-3">
                    <span>"Stoğu bekleyen satış satırı"</span>
                    <A href="/bekleyen" attr:class=LINK>
                        {move || count_text(pending.get().map(|result| result.map(|list| list.len())))}
                    </A>
                </li>
                <li class="flex justify-between gap-3">
                    <span>"Taslak fatura"</span>
                    <A href="/satis?durum=taslak" attr:class=LINK>
                        {move || count_text(drafts.get().map(|result| result.map(|list| list.len())))}
                    </A>
                </li>
            </ul>
        </section>
    }
}

// ---------------------------------------------------------------------------
// Kuruluş adımları
// ---------------------------------------------------------------------------

/// Yöneticinin kartı gizlediği bu tarayıcıda saklanır.
const SETUP_HIDDEN_KEY: &str = "dirhem.kurulus.gizli";

fn storage() -> Option<web_sys::Storage> {
    window().local_storage().ok().flatten()
}

fn setup_hidden() -> bool {
    storage()
        .and_then(|s| s.get_item(SETUP_HIDDEN_KEY).ok().flatten())
        .is_some()
}

/// Kuruluşun bir adımı.
struct SetupStep {
    title: &'static str,
    done: bool,
    /// Adımın durumu ya da ne yapılacağı.
    detail: String,
    href: String,
    /// Bağlantının metni.
    action: &'static str,
}

/// Kuruluş adımları: "Firma ayarları" izni olana, Dirhem'i kullanmaya başlamadan önce
/// yapılacaklar. Biten adımın yanında ✓, bitmeyenin yanında sıra numarası; her adımda
/// yapılacağı sayfanın bağlantısı. Bütün adımlar bitince kart görünmez; yönetici "Kartı gizle"
/// ile de kaldırabilir (bu tarayıcıda saklanır). Adımlar var olan kayıtlardan okunur: firma
/// ayarları, kasa ve banka hesapları, açılış durumu, kullanıcılar, matbu numaralar.
#[component]
fn SetupCard() -> impl IntoView {
    let admin = can(Permission::SettingsEdit);
    let users_allowed = can(Permission::UserManage);
    let hidden = RwSignal::new(setup_hidden());
    view! {
        <Show when=move || admin.get() && !hidden.get()>
            <SetupSteps users_allowed hidden />
        </Show>
    }
}

#[component]
fn SetupSteps(users_allowed: Signal<bool>, hidden: RwSignal<bool>) -> impl IntoView {
    let settings = LocalResource::new(api::settings);
    let accounts = LocalResource::new(|| api::money_accounts(false));
    let opening = LocalResource::new(api_month::opening_status);
    let forms = LocalResource::new(api_month::form_numbers);
    let users = LocalResource::new(move || {
        let allowed = users_allowed.get();
        async move {
            if allowed {
                api::users().await.map(Some)
            } else {
                Ok(None)
            }
        }
    });
    let hide = move |_| {
        if let Some(storage) = storage() {
            let _ = storage.set_item(SETUP_HIDDEN_KEY, "1");
        }
        hidden.set(true);
    };
    move || {
        // Bir kayıt okunamazsa kart çıkmaz: kart yalnızca yol gösterir, eksik bilgiyle
        // "yapılmadı" demesin.
        let settings = settings.get()?.ok()?;
        let accounts = accounts.get()?.ok()?;
        let opening = opening.get()?.ok()?;
        let forms = forms.get()?.ok()?;
        let users = users.get()?.ok()?;
        let steps = setup_steps(&settings, &accounts, &opening, users.as_deref(), &forms);
        if steps.iter().all(|step| step.done) {
            return None;
        }
        let left = steps.iter().filter(|step| !step.done).count();
        Some(view! {
            <section class=format!("mt-4 max-w-5xl {CARD}") aria-label="Kuruluş adımları">
                <div class="flex flex-wrap items-baseline justify-between gap-2">
                    <h2 class="font-semibold">"Kuruluş adımları"</h2>
                    <button type="button" class=LINK on:click=hide>"Kartı gizle"</button>
                </div>
                <p class="mt-1 text-sm text-slate-600">
                    {format!(
                        "Dirhem'i kullanmaya başlamadan önce bu adımları sırayla yapın. {left} adım \
                         kaldı; hepsi bitince bu kart kalkar."
                    )}
                </p>
                <ol class="mt-2 divide-y divide-slate-100 text-sm">
                    {steps
                        .into_iter()
                        .enumerate()
                        .map(|(index, step)| {
                            let mark = if step.done { "✓".to_owned() } else { (index + 1).to_string() };
                            let state = if step.done { ": yapıldı" } else { ": yapılmadı" };
                            view! {
                                <li class="flex flex-wrap items-start gap-x-3 gap-y-1 py-2">
                                    <span
                                        aria-hidden="true"
                                        class="mt-0.5 inline-flex h-6 w-6 shrink-0 items-center justify-center rounded-full text-xs font-semibold"
                                        class=("bg-emerald-100", step.done)
                                        class=("text-emerald-800", step.done)
                                        class=("bg-amber-100", !step.done)
                                        class=("text-amber-900", !step.done)
                                    >
                                        {mark}
                                    </span>
                                    <div class="min-w-0 flex-1 basis-48">
                                        <p class="font-medium">
                                            {step.title}
                                            <span class="sr-only">{state}</span>
                                        </p>
                                        <p class="text-xs text-slate-600">{step.detail}</p>
                                    </div>
                                    <A href=step.href attr:class=format!("{LINK} ml-9 sm:ml-0")>{step.action}</A>
                                </li>
                            }
                        })
                        .collect_view()}
                </ol>
            </section>
        })
    }
}

/// Kuruluşun adımları, kayıtlardan okunmuş durumlarıyla. `users` kullanıcı yönetme izni yoksa
/// `None` (o adım listelenmez).
fn setup_steps(
    settings: &Settings,
    accounts: &[MoneyAccount],
    opening: &OpeningStatus,
    users: Option<&[UserSummary]>,
    forms: &FormNumberReport,
) -> Vec<SetupStep> {
    let mut steps = Vec::new();
    steps.push(SetupStep {
        title: "Firma bilgileri",
        done: settings.configured,
        detail: if settings.configured {
            settings.fields.legal_name.clone()
        } else {
            "Kurulum sihirbazı firma bilgilerini, logoyu, kuralları ve fatura numarasını adım adım \
             sorar."
                .to_owned()
        },
        href: if settings.configured {
            "/ayarlar".to_owned()
        } else {
            "/kurulum".to_owned()
        },
        action: if settings.configured {
            "Ayarları açın"
        } else {
            "Kurulumu başlatın"
        },
    });
    let active: Vec<&MoneyAccount> = accounts.iter().filter(|a| a.fields.is_active).collect();
    let has_lira = active.iter().any(|a| a.fields.currency == Currency::Try);
    let (detail, href, action) = match (active.len(), has_lira) {
        (0, _) => (
            "Kasa ve banka hesaplarını açın: tahsilat, ödeme ve masraf bunlardan yapılır. Maaş TL \
             hesaptan ödenir."
                .to_owned(),
            "/kasa-banka/yeni".to_owned(),
            "Hesap açın",
        ),
        (count, false) => (
            format!(
                "{count} hesap açıldı. Maaş TL hesaptan ödenir: bir TL kasa ya da banka hesabı da \
                 açın."
            ),
            "/kasa-banka/yeni?para=TRY&tur=kasa".to_owned(),
            "TL kasa açın",
        ),
        (count, true) => (
            format!("{count} hesap açıldı."),
            "/kasa-banka".to_owned(),
            "Hesaplara bakın",
        ),
    };
    steps.push(SetupStep {
        title: "Kasa ve banka hesapları",
        done: !active.is_empty() && has_lira,
        detail,
        href,
        action,
    });
    let written = |kind: OpeningKind| opening.entries.iter().any(|entry| entry.kind == kind);
    let parts = [
        ("bakiyeler", written(OpeningKind::Money)),
        ("açık kalemler", written(OpeningKind::Items)),
        ("stok", written(OpeningKind::Stock)),
    ];
    let mut detail = parts
        .iter()
        .map(|(name, done)| format!("{name} {}", if *done { "✓" } else { "yapılmadı" }))
        .collect::<Vec<_>>()
        .join(" · ");
    detail.push_str(if opening.series_set_on.is_some() {
        " · fatura no ✓"
    } else {
        " · fatura no gerekirse"
    });
    steps.push(SetupStep {
        title: "Açılış (geçiş günü)",
        done: parts.iter().all(|(_, done)| *done),
        detail,
        href: "/acilis".to_owned(),
        action: "Açılış sayfası",
    });
    if let Some(users) = users {
        let count = users.iter().filter(|u| u.is_active).count();
        steps.push(SetupStep {
            title: "Kullanıcılar",
            done: count > 1,
            detail: if count > 1 {
                format!("{count} aktif kullanıcı.")
            } else {
                "Ofiste Dirhem'i kullanacak herkese kendi kullanıcısını açın.".to_owned()
            },
            href: "/kullanicilar".to_owned(),
            action: if count > 1 {
                "Kullanıcılara bakın"
            } else {
                "Kullanıcı açın"
            },
        });
    }
    // Matbu no bilinir: kullanılmış bir numara (fatura, boşa giden form, eski arşiv) ya da
    // yöneticinin yazdığı ilk numara var.
    let known = forms.start_no.is_some() || forms.to_no >= forms.from_no;
    steps.push(SetupStep {
        title: "Matbu fatura numarası",
        done: known,
        detail: if known {
            format!("Sıradaki matbu no {}.", forms.next_form_no)
        } else {
            format!(
                "Sıradaki matbu no {}. Elinizdeki ilk boş formun numarası farklıysa yazın.",
                forms.next_form_no
            )
        },
        href: "/matbu".to_owned(),
        action: if known {
            "Matbu formlara bakın"
        } else {
            "Matbu no yazın"
        },
    });
    steps
}

/// Menüde olmayan bir adrese gidildiğinde.
#[component]
pub fn NotFound() -> impl IntoView {
    view! {
        <h1 class="text-xl font-semibold">"Sayfa bulunamadı"</h1>
        <p class="mt-2 text-slate-600">"Bu adreste bir sayfa yok. Soldaki menüden devam edin."</p>
    }
}
