//! Haftalık özet (PLAN.md 6.10; Faz 3 3.4): son özet, geçmiş haftalar ve "Şimdi üret".
//! Özet her pazartesi sabahı sunucuda hazırlanır; kâr bilgisi yalnızca maliyeti görebilene
//! gelir. Ana sayfadaki bant ([`WeeklyBanner`]) bu haftanın özeti hazırsa yöneticiye görünür.

use dirhem_api_types::{
    BackupState, Permission, Totals, WeeklyLot, WeeklyReceivable, WeeklyReport, WeeklyReportSummary,
};
use dirhem_domain::{Currency, format};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use rust_decimal::Decimal;
use time::Date;

use crate::api_ops;
use crate::buying_ui::{parse_iso, query_param};
use crate::money_ui::money;
use crate::ui::{ErrorAlert, LEAD, PRIMARY_BUTTON, Toasts, can};

const CARD: &str = "rounded-xl bg-white p-4 shadow-sm";
const LINK: &str = "text-sky-800 hover:underline";

/// "23.11.2026 – 29.11.2026"
fn period(start: Date, end: Date) -> String {
    format!("{} – {}", format::date(start), format::date(end))
}

fn eur(value: Decimal) -> String {
    money(value, Currency::Eur)
}

/// "250,00 EUR (2 fatura) + 1.000,00 TRY (1 fatura)"
fn totals_text(totals: &Totals, noun: &str) -> String {
    if totals.by_currency.is_empty() {
        return "yok".to_owned();
    }
    totals
        .by_currency
        .iter()
        .map(|t| format!("{} ({} {noun})", money(t.amount, t.currency), t.count))
        .collect::<Vec<_>>()
        .join(" + ")
}

#[component]
pub fn WeeklyPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_generate = can(Permission::SettingsEdit);
    let weeks = LocalResource::new(api_ops::weekly_reports);
    // Seçili hafta; yoksa en yenisi.
    let chosen = RwSignal::new(query_param("hafta").and_then(|text| parse_iso(&text)));
    let report = RwSignal::new(None::<Result<WeeklyReport, String>>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    Effect::new(move |_| {
        let week = chosen.get().or_else(|| {
            weeks
                .get()
                .and_then(Result::ok)
                .and_then(|list| list.first().map(|w| w.week_start))
        });
        let Some(week) = week else {
            return;
        };
        spawn_local(async move {
            report.set(Some(
                api_ops::weekly_report(week).await.map_err(|e| e.message()),
            ));
        });
    });
    let generate = move |_| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_ops::generate_weekly_report().await {
                Ok(fresh) => {
                    toasts.show("Bu haftanın özeti hazırlandı.");
                    chosen.set(Some(fresh.week_start));
                    report.set(Some(Ok(fresh)));
                    weeks.refetch();
                }
                Err(failure) => {
                    error.set(Some(format!("Özet hazırlanamadı: {}", failure.message())))
                }
            }
            busy.set(false);
        });
    };
    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Haftalık özet"</h1>
            <Show when=move || can_generate.get()>
                <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=generate>
                    {move || if busy.get() { "Hazırlanıyor…" } else { "Şimdi üret" }}
                </button>
            </Show>
        </div>
        <p class=LEAD>
            "Her pazartesi sabahı geçen haftanın özeti hazırlanır: ciro ve tahsilatlar, vadesi geçen ve bu hafta dolacak alacaklar, SKT uyarıları, kritik stok, iptaller, bekleyen satışlar ve son yedek."
        </p>
        <div class="mt-2 max-w-3xl"><ErrorAlert message=error /></div>
        <div class="mt-4 grid max-w-6xl gap-4 lg:grid-cols-[14rem_1fr]">
            <nav aria-label="Geçmiş haftalar" class=format!("{CARD} self-start")>
                <h2 class="text-sm font-semibold">"Geçmiş haftalar"</h2>
                <ul class="mt-2 space-y-1 text-sm">
                    {move || {
                        let list = match weeks.get() {
                            None => return view! { <li class="text-slate-500">"Yükleniyor…"</li> }.into_any(),
                            Some(Err(e)) => {
                                return view! {
                                    <li><span role="alert" class="text-red-700">{format!("Haftalar yüklenemedi: {}", e.message())}</span></li>
                                }
                                    .into_any();
                            }
                            Some(Ok(list)) => list,
                        };
                        if list.is_empty() {
                            return view! { <li class="text-slate-500">"Henüz özet yok."</li> }.into_any();
                        }
                        list.into_iter().map(|week: WeeklyReportSummary| {
                            let start = week.week_start;
                            let selected = move || {
                                report.with(|r| matches!(r, Some(Ok(r)) if r.week_start == start))
                            };
                            view! {
                                <li>
                                    <button
                                        type="button"
                                        class="w-full rounded px-2 py-1 text-left hover:bg-slate-50"
                                        class=("bg-sky-50", selected)
                                        class=("font-medium", selected)
                                        on:click=move |_| chosen.set(Some(start))
                                    >
                                        {period(week.period_start, week.period_end)}
                                        <span class="block text-xs text-slate-500">{format!("ciro {}", eur(week.sales_eur))}</span>
                                    </button>
                                </li>
                            }
                        }).collect_view().into_any()
                    }}
                </ul>
            </nav>
            <div>
                {move || match report.get() {
                    Some(Ok(report)) => view! { <ReportView report /> }.into_any(),
                    Some(Err(message)) => {
                        view! {
                            <p role="alert" class="rounded-xl bg-red-50 px-4 py-3 text-sm text-red-800">
                                {format!("Özet yüklenemedi: {message}")}
                            </p>
                        }
                            .into_any()
                    }
                    // Özet seçilmedi: liste boşsa henüz özet yoktur, değilse yükleniyordur.
                    None => match weeks.get() {
                        Some(Ok(list)) if list.is_empty() && chosen.get().is_none() => {
                            // "Şimdi üret" yalnızca firma ayarları izni olana görünür; düğmeyi
                            // göremeyene düğme tarif edilmez.
                            let hint = if can_generate.get() {
                                "İlk özet pazartesi sabahı kendiliğinden hazırlanır. Beklemeden görmek için \"Şimdi üret\"e basın."
                            } else {
                                "İlk özet pazartesi sabahı kendiliğinden hazırlanır; hazır olunca burada görünür."
                            };
                            view! {
                                <div class=format!("{CARD} text-center text-slate-500")>
                                    <p>"Gösterilecek özet yok."</p>
                                    <p class="mt-1 text-sm">{hint}</p>
                                </div>
                            }
                                .into_any()
                        }
                        // Liste yüklenemediyse hata soldaki kutuda yazar.
                        Some(Err(_)) => ().into_any(),
                        _ => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                    },
                }}
            </div>
        </div>
    }
}

#[component]
fn ReportView(report: WeeklyReport) -> impl IntoView {
    let r = report;
    let largest = r.expiry_warn_days.first().copied().unwrap_or(180);
    let smaller = r.expiry_warn_days.get(1).copied();
    let lots = |filter: &dyn Fn(&WeeklyLot) -> bool| -> Vec<WeeklyLot> {
        r.expiring_lots
            .iter()
            .filter(|l| filter(l))
            .cloned()
            .collect()
    };
    let expired = lots(&|l| l.days_left < 0);
    let near = smaller.map(|days| lots(&|l| l.days_left >= 0 && l.days_left <= days as i32));
    let far = lots(&|l| l.days_left >= 0 && smaller.is_none_or(|days| l.days_left > days as i32));
    let lot_list = |title: String, items: Vec<WeeklyLot>| {
        view! {
            <div class="mt-2">
                <h3 class="text-sm font-medium">{format!("{title} ({})", items.len())}</h3>
                {if items.is_empty() {
                    view! { <p class="text-sm text-slate-500">"yok"</p> }.into_any()
                } else {
                    view! {
                        <ul class="divide-y divide-slate-100 text-sm">
                            {items.into_iter().map(|lot| view! {
                                <li class="flex justify-between gap-3 py-1">
                                    <span>{lot.product}</span>
                                    <span class="whitespace-nowrap tabular-nums" class=("text-red-700", lot.days_left < 0)>
                                        {format!("{} adet · SKT {} · {}", lot.quantity, format::date(lot.expiry_date),
                                            if lot.days_left < 0 { "geçti".to_owned() } else { format!("{} gün", lot.days_left) })}
                                    </span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
            </div>
        }
    };
    let backup = match r.backup.state {
        BackupState::Ok => format!(
            "Son yedek {} ({}).",
            r.backup.last_backup_at.clone().unwrap_or_default(),
            r.backup.file_name.clone().unwrap_or_default()
        ),
        BackupState::Stale => format!(
            "Son yedek eski: {} ({} saat önce). Gece yedeğini denetleyin.",
            r.backup.last_backup_at.clone().unwrap_or_default(),
            r.backup.age_hours.unwrap_or_default()
        ),
        BackupState::Missing => "Yedek dizininde yedek bulunamadı.".to_owned(),
        BackupState::Unknown => "Bilinmiyor: yedek dizini bu sunucuda tanımlı değil.".to_owned(),
    };
    let backup_bad = matches!(r.backup.state, BackupState::Stale | BackupState::Missing);
    let disk = r.backup.disk.map(|disk| {
        let text = if disk.is_low() {
            format!(
                "Diskte yer azalıyor: {}. Geliştiriciye haber verin.",
                disk.describe()
            )
        } else {
            format!("Disk: {}.", disk.describe())
        };
        (text, disk.is_low())
    });
    view! {
        <section class=CARD>
            <h2 class="text-lg font-semibold">{format!("{} haftası", period(r.period_start, r.period_end))}</h2>
            <p class="text-xs text-slate-500">{format!("Hazırlandı: {} · vade ve SKT {} gününe göre", r.generated_at, format::date(r.as_of))}</p>
            <dl class="mt-3 grid gap-3 sm:grid-cols-3">
                <div class="rounded-lg bg-slate-50 p-3">
                    <dt class="text-xs uppercase tracking-wide text-slate-500">"Ciro (KDV hariç)"</dt>
                    <dd class="text-lg font-semibold tabular-nums">{eur(r.sales.total_eur)}</dd>
                    <dd class="text-xs text-slate-600">{totals_text(&r.sales, "fatura")}</dd>
                </div>
                <div class="rounded-lg bg-slate-50 p-3">
                    <dt class="text-xs uppercase tracking-wide text-slate-500">"Tahsilat"</dt>
                    <dd class="text-lg font-semibold tabular-nums">{eur(r.collections.total_eur)}</dd>
                    <dd class="text-xs text-slate-600">{totals_text(&r.collections, "tahsilat")}</dd>
                </div>
                {r.profit.clone().map(|p| view! {
                    <div class="rounded-lg bg-slate-50 p-3">
                        <dt class="text-xs uppercase tracking-wide text-slate-500">"Brüt kâr"</dt>
                        <dd class="text-lg font-semibold tabular-nums">{eur(p.profit_eur)}</dd>
                        <dd class="text-xs text-slate-600">
                            {format!("satılan malın maliyeti {}", eur(p.cost_eur))}
                            {(p.unmatched_lines > 0).then(|| format!(" · {} satırın maliyeti mal gelince yazılacak", p.unmatched_lines))}
                        </dd>
                    </div>
                })}
            </dl>
        </section>
        <div class="mt-4 grid gap-4 xl:grid-cols-2">
            <section class=CARD>
                <h2 class="font-semibold">"Vadesi geçen alacaklar"</h2>
                <ReceivableList items=r.overdue.clone() totals=r.overdue_totals.clone() overdue=true />
            </section>
            <section class=CARD>
                <h2 class="font-semibold">"Bu hafta vadesi dolacak alacaklar"</h2>
                <ReceivableList items=r.due_this_week.clone() totals=r.due_this_week_totals.clone() overdue=false />
                <h3 class="mt-3 text-sm font-medium">{format!("Vadesi dolan çekler ({})", r.cheques_due.len())}</h3>
                {if r.cheques_due.is_empty() {
                    view! { <p class="text-sm text-slate-500">"yok"</p> }.into_any()
                } else {
                    view! {
                        <ul class="divide-y divide-slate-100 text-sm">
                            {r.cheques_due.iter().map(|c| view! {
                                <li class="flex justify-between gap-3 py-1">
                                    <span>{format!("{} · {} {}", c.party_name, c.bank_name, c.cheque_no)}</span>
                                    <span class="whitespace-nowrap tabular-nums">{format!("{} · {}", money(c.amount, c.currency), format::date(c.due_date))}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
            </section>
            <section class=CARD>
                <h2 class="font-semibold">"SKT uyarıları"</h2>
                {lot_list("SKT'si geçmiş".to_owned(), expired)}
                {near.map(|items| lot_list(format!("{} gün içinde", smaller.unwrap_or_default()), items))}
                {lot_list(format!("{largest} gün içinde"), far)}
            </section>
            <section class=CARD>
                <h2 class="font-semibold">{format!("Kritik stok ({})", r.low_stock.len())}</h2>
                {if r.low_stock.is_empty() {
                    view! { <p class="mt-1 text-sm text-slate-500">"Kritik seviyenin altında ürün yok."</p> }.into_any()
                } else {
                    view! {
                        <ul class="mt-1 divide-y divide-slate-100 text-sm">
                            {r.low_stock.iter().map(|p| view! {
                                <li class="flex justify-between gap-3 py-1">
                                    <span>{p.product.clone()}</span>
                                    <span class="whitespace-nowrap tabular-nums">{format!("{} / {} adet", p.on_hand, p.reorder_level)}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
            </section>
            <section class=CARD>
                <h2 class="font-semibold">{format!("İptal edilen faturalar ({})", r.cancellations.len())}</h2>
                {if r.cancellations.is_empty() {
                    view! { <p class="mt-1 text-sm text-slate-500">"Geçen hafta iptal yok."</p> }.into_any()
                } else {
                    view! {
                        <ul class="mt-1 divide-y divide-slate-100 text-sm">
                            {r.cancellations.iter().map(|c| {
                                let href = if c.is_sale { format!("/satis/{}", c.document_id) } else { format!("/alis/{}", c.document_id) };
                                view! {
                                    <li class="py-1.5">
                                        <div class="flex justify-between gap-3">
                                            <A href=href attr:class=LINK>{format!("{} {} · {}", if c.is_sale { "Satış" } else { "Alış" }, c.document_no, c.party_name)}</A>
                                            <span class="whitespace-nowrap tabular-nums">{money(c.gross_amount, c.currency)}</span>
                                        </div>
                                        <div class="text-xs text-slate-600">{format!("{} · {}: {}", format::date(c.cancelled_on), c.cancelled_by, c.reason)}</div>
                                    </li>
                                }
                            }).collect_view()}
                        </ul>
                    }.into_any()
                }}
            </section>
            <section class=CARD>
                <h2 class="font-semibold">{format!("Stoğu bekleyen satışlar ({})", r.pending_sales.len())}</h2>
                {if r.pending_sales.is_empty() {
                    view! { <p class="mt-1 text-sm text-slate-500">"Bekleyen satış yok."</p> }.into_any()
                } else {
                    view! {
                        <ul class="mt-1 divide-y divide-slate-100 text-sm">
                            {r.pending_sales.iter().map(|p| view! {
                                <li class="flex justify-between gap-3 py-1">
                                    <A href=format!("/satis/{}", p.invoice_id) attr:class=LINK>{format!("{} · {}", p.invoice_no, p.customer_name)}</A>
                                    <span class="text-right">{format!("{} · {} adet", p.product, p.open_quantity)}</span>
                                </li>
                            }).collect_view()}
                        </ul>
                        <A href="/bekleyen" attr:class=format!("mt-1 inline-block text-sm {LINK}")>"Bekleyen satışlar"</A>
                    }.into_any()
                }}
            </section>
            <section class=CARD>
                <h2 class="font-semibold">"Son yedek"</h2>
                <p class="mt-1 text-sm" class=("text-red-700", backup_bad)>{backup}</p>
                {disk.map(|(text, low)| view! {
                    <p class="mt-1 text-sm" class=("text-red-700", low) class=("text-slate-600", !low)>{text}</p>
                })}
            </section>
        </div>
    }
}

#[component]
fn ReceivableList(items: Vec<WeeklyReceivable>, totals: Totals, overdue: bool) -> impl IntoView {
    if items.is_empty() {
        return view! { <p class="mt-1 text-sm text-slate-500">"yok"</p> }.into_any();
    }
    let summary = format!(
        "{} kalem · {} · toplam {}",
        items.len(),
        totals
            .by_currency
            .iter()
            .map(|t| money(t.amount, t.currency))
            .collect::<Vec<_>>()
            .join(" + "),
        eur(totals.total_eur)
    );
    view! {
        <p class="mt-1 text-sm text-slate-600">{summary}</p>
        <ul class="mt-1 divide-y divide-slate-100 text-sm">
            {items.into_iter().map(|item| {
                let label = format!("{} · {}", item.party_name, item.document_no);
                let days = if overdue {
                    format!("{} gün geçti", item.overdue_days)
                } else {
                    format!("vade {}", format::date(item.due_date))
                };
                view! {
                    <li class="flex justify-between gap-3 py-1">
                        {if item.is_invoice {
                            view! { <A href=format!("/satis/{}", item.document_id) attr:class=LINK>{label}</A> }.into_any()
                        } else {
                            view! { <span>{label}</span> }.into_any()
                        }}
                        <span class="whitespace-nowrap tabular-nums" class=("text-red-700", overdue)>
                            {format!("{} · {days}", money(item.open_amount, item.currency))}
                        </span>
                    </li>
                }
            }).collect_view()}
        </ul>
    }
    .into_any()
}

/// Ana sayfadaki bant: bu haftanın özeti hazırsa yöneticiye (firma ayarları izni) görünür.
#[component]
pub fn WeeklyBanner() -> impl IntoView {
    let manager = can(Permission::SettingsEdit);
    let weeks = LocalResource::new(api_ops::weekly_reports);
    move || {
        if !manager.get() {
            return None;
        }
        let current = weeks
            .get()
            .and_then(Result::ok)?
            .into_iter()
            .find(|w| w.is_current)?;
        Some(view! {
            <p role="status" class="mt-3 max-w-5xl rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-900">
                {format!(
                    "Haftalık özet hazır: {} haftası · ciro {} · tahsilat {} · vadesi geçen {} kalem. ",
                    period(current.period_start, current.period_end),
                    eur(current.sales_eur),
                    eur(current.collections_eur),
                    current.overdue_count
                )}
                <A href=format!("/haftalik-ozet?hafta={}", current.week_start) attr:class="font-medium underline">"Özeti aç"</A>
            </p>
        })
    }
}
