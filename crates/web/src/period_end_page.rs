//! Dönem sonu (`/donem-sonu`, Faz 5 3.3 ve 3.5): kur değerlemesi ve yıl sonu kapanışı. İkisi
//! de önizlemelidir; kesinleşen değiştirilemez. Yalnızca dönem kilidi izni olan görür.
//!
//! Onaylar sayfanın içinde, düğmenin hemen altında açılır (`ui::Panel`); değerlemenin iptali
//! onay penceresiyle sorulur (`ui::ConfirmButton`). Bölüm açıklamaları sade dildedir; hesap
//! kodları `ui::AccountantNote` satırlarındadır.

use dirhem_api_types::{
    CarriedBalance, PeriodEndSettings, Permission, Revaluation, RevaluationInput, RevaluationLine,
    RevaluationPreview, YearEndInput, YearEndPreview,
};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos::task::spawn_local;
use rust_decimal::Decimal;
use time::{Date, Month};

use crate::api::{get, post, put};
use crate::money_ui::{iso, today};
use crate::ui::{
    AccountantNote, Checkbox, ConfirmButton, DANGER_BUTTON, ErrorAlert, FilterField, INPUT, LEAD,
    LoadError, PRIMARY_BUTTON, Panel, SECONDARY_BUTTON, TABLE_BOX, TD, TH, THEAD, Toasts, can,
    message_row, sized_input,
};

const RIGHT: &str = "text-right tabular-nums";

fn amount(value: Decimal) -> String {
    format::decimal(value, 2)
}

fn lira(value: Decimal) -> String {
    format!("{} TL", format::decimal(value, 2))
}

/// `2026-11`.
fn month_value(date: Date) -> String {
    format!("{:04}-{:02}", date.year(), u8::from(date.month()))
}

/// `2026-11` → ayın son günü.
fn month_end(value: &str) -> Option<Date> {
    let (year, month) = value.trim().split_once('-')?;
    if year.len() != 4 || month.len() != 2 {
        return None;
    }
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    let year: i32 = year.parse().ok()?;
    Date::from_calendar_date(year, month, month.length(year)).ok()
}

/// Sorunlar (kırmızı, işlemi engeller), uyarılar (sarı) ve bilgi (gri: yapılacak bir şey yok;
/// hata değildir).
fn notices(problems: Vec<String>, warnings: Vec<String>, info: Option<String>) -> impl IntoView {
    view! {
        {(!problems.is_empty())
            .then(|| {
                view! {
                    <div role="alert" class="mt-3 rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                        <ul class="space-y-1">
                            {problems.into_iter().map(|p| view! { <li>{p}</li> }).collect_view()}
                        </ul>
                    </div>
                }
            })}
        {(!warnings.is_empty())
            .then(|| {
                view! {
                    <ul class="mt-3 space-y-1 rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                        {warnings.into_iter().map(|w| view! { <li>{w}</li> }).collect_view()}
                    </ul>
                }
            })}
        {info
            .map(|text| {
                view! {
                    <p class="mt-3 rounded-lg bg-slate-50 px-3 py-2 text-sm text-slate-700">{text}</p>
                }
            })}
    }
}

#[component]
pub fn PeriodEndPage() -> impl IntoView {
    let allowed = can(Permission::PeriodLock);
    // Kesinleştirme, iptal ve kapanıştan sonra iki bölüm de yeniden okunur.
    let version = RwSignal::new(0u32);
    view! {
        <h1 class="text-xl font-semibold">"Dönem sonu"</h1>
        <p class=LEAD>
            "Dövizli bakiyelerin dönem sonu kuruyla değerlenmesi ve yıl sonu kapanışı. İkisi de \
             önce önizlenir; kesinleşen kayıt değiştirilemez ve değişiklik geçmişine düşer. Bu \
             işlemleri mali müşavirinizle konuşarak yapın."
        </p>
        <Show
            when=move || allowed.get()
            fallback=|| view! {
                <p class="mt-4 text-sm text-slate-500">
                    "Bu sayfayı yalnızca \"Dönem kilidi\" izni olan kullanıcı görür."
                </p>
            }
        >
            <RevaluationSection version />
            <YearEndSection version />
        </Show>
    }
}

// ---------------------------------------------------------------------------
// Kur değerlemesi
// ---------------------------------------------------------------------------

#[component]
fn RevaluationLines(lines: Vec<RevaluationLine>) -> impl IntoView {
    view! {
        <div class=TABLE_BOX>
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th scope="col" class=TH>"Hesap"</th>
                        <th scope="col" class=TH>"Cari"</th>
                        <th scope="col" class=TH>"Para birimi"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Döviz bakiyesi"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Kur"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Olması gereken TL"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Defterdeki TL"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Fark"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {lines
                        .into_iter()
                        .map(|line| {
                            let tone = if line.difference_try > Decimal::ZERO {
                                "text-emerald-800"
                            } else if line.difference_try < Decimal::ZERO {
                                "text-red-800"
                            } else {
                                "text-slate-500"
                            };
                            view! {
                                <tr>
                                    <td class=TD>{format!("{} {}", line.account_code, line.account_name)}</td>
                                    <td class=TD>{line.party_name.clone().unwrap_or_default()}</td>
                                    <td class=TD>{line.currency.code()}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(line.balance)}</td>
                                    <td class=format!("{TD} {RIGHT}")>{format::decimal(line.rate, 4)}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(line.target_try)}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(line.book_try)}</td>
                                    <td class=format!("{TD} {RIGHT} font-medium {tone}")>{amount(line.difference_try)}</td>
                                </tr>
                            }
                        })
                        .collect_view()}
                </tbody>
            </table>
        </div>
    }
}

#[component]
fn RevaluationSection(version: RwSignal<u32>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Varsayılan: geçen ayın sonu (değerleme ay bitince yapılır).
    let now = today();
    let previous = now
        .replace_day(1)
        .ok()
        .and_then(|d| d.previous_day())
        .unwrap_or(now);
    let month = RwSignal::new(month_value(previous));
    let date = Memo::new(move |_| month_end(&month.get()));
    let preview = LocalResource::new(move || {
        let (date, _) = (date.get(), version.get());
        async move {
            match date {
                Some(date) => get::<RevaluationPreview>(&format!(
                    "/api/v1/period-end/revaluation?date={}",
                    iso(date)
                ))
                .await
                .map(Some),
                None => Ok(None),
            }
        }
    });
    let history = LocalResource::new(move || {
        version.get();
        get::<Vec<Revaluation>>("/api/v1/period-end/revaluations")
    });
    // Kesinleştirme onayı açık mı (önizlemenin altındaki bölüm).
    let confirming = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let commit = Callback::new(move |target: Date| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let input = RevaluationInput { date: target };
            match post::<_, Revaluation>("/api/v1/period-end/revaluations", &input).await {
                Ok(done) => {
                    confirming.set(false);
                    version.update(|v| *v += 1);
                    toasts.show(format!(
                        "Kur değerlemesi kesinleşti: {}.",
                        format::date(done.date)
                    ));
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    let cancel = Callback::new(move |target: Revaluation| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let url = format!("/api/v1/period-end/revaluations/{}/cancel", target.id);
            match post::<_, Revaluation>(&url, &serde_json::json!({})).await {
                Ok(done) => {
                    version.update(|v| *v += 1);
                    toasts.show(format!(
                        "Kur değerlemesi iptal edildi: {}.",
                        format::date(done.date)
                    ));
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });

    view! {
        <section class="mt-6 max-w-6xl rounded-xl bg-white p-5 shadow-sm" aria-label="Kur değerlemesi">
            <h2 class="text-lg font-semibold">"Kur değerlemesi"</h2>
            <p class="mt-1 max-w-3xl text-sm text-slate-600">
                "Dövizli kasa, banka, cari, çek ve kredi bakiyeleri seçilen ayın son günü kuruyla \
                 TL'ye çevrilir; defterdeki TL değeriyle arasındaki fark kur farkı kârı ya da zararı \
                 olarak yazılır. Döviz bakiyeleri ve EUR raporları değişmez. Ertesi günün tarihiyle \
                 ters kaydı da yazılır: sonraki tahsilat ve ödemelerde kur farkı faturanın kendi \
                 değerinden hesaplanmaya devam eder."
            </p>
            <AccountantNote text="Kur farkı kârı 646 Kambiyo Kârları'na, zararı 656 Kambiyo Zararları'na yazılır; banka kredilerinin kur zararı finansman gideridir, 780 Finansman Giderleri'ne yazılır. Ters kayıt ertesi günün tarihini taşır." />
            <div class="mt-4 flex flex-wrap items-end gap-3">
                <FilterField label="Değerleme ayı">
                    <input
                        type="month"
                        aria-label="Değerleme ayı"
                        bind:value=month
                        // Ay değişince açık onay başka bir önizlemeye ait kalmasın.
                        on:input=move |_| {
                            confirming.set(false);
                            error.set(None);
                        }
                        class=sized_input("w-44")
                    />
                </FilterField>
                <span class="pb-2 text-sm text-slate-600">
                    {move || match date.get() {
                        Some(day) => format!(
                            "Değerleme günü {} · ters kaydı {}",
                            format::date(day),
                            day.next_day().map(format::date).unwrap_or_default()
                        ),
                        None => "Ayı YYYY-AA biçiminde seçin.".to_owned(),
                    }}
                </span>
            </div>

            {move || match preview.get() {
                None => view! { <p class="mt-4 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    view! { <LoadError message=format!("Önizleme yüklenemedi: {}", failure.message()) /> }
                        .into_any()
                }
                Some(Ok(None)) => ().into_any(),
                Some(Ok(Some(shown))) => {
                    let rates = shown
                        .rates
                        .iter()
                        .map(|r| format!(
                            "{} {} ({})",
                            r.currency,
                            format::decimal(r.rate, 4),
                            format::date(r.rate_date)
                        ))
                        .collect::<Vec<_>>()
                        .join(" · ");
                    let kind = match shown.rate_kind {
                        dirhem_api_types::RateKind::Buying => "döviz alış",
                        dirhem_api_types::RateKind::Selling => "döviz satış",
                    };
                    match shown.existing.clone() {
                        Some(done) => {
                            let target = done.clone();
                            let locked = shown.locked;
                            let question = format!(
                                "{} değerlemesi ve {} tarihli ters kaydı ters kayıtla geri alınır: \
                                 defterdeki TL değerleri değerlemeden önceki haline döner. İptal geri \
                                 alınamaz; gerekirse o gün yeniden değerlenir.",
                                format::date(done.date),
                                format::date(done.reversal_date)
                            );
                            view! {
                                <p class="mt-4 rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-900">
                                    {format!(
                                        "{} değerlemesi kesinleşti ({}, {}): kâr {}, zarar {}. Ters kaydı {}.",
                                        format::date(done.date),
                                        done.created_by,
                                        done.created_at,
                                        lira(done.gain_try),
                                        lira(done.loss_try),
                                        format::date(done.reversal_date)
                                    )}
                                </p>
                                <RevaluationLines lines=done.lines />
                                <div class="mt-3 flex flex-wrap justify-end">
                                    {if locked {
                                        view! {
                                            <p class="text-sm text-slate-500">
                                                "Gün kilitli ya da yıl kapanmış: değerleme iptal edilemez."
                                            </p>
                                        }
                                            .into_any()
                                    } else {
                                        view! {
                                            <ConfirmButton
                                                label="Değerlemeyi iptal et"
                                                question
                                                danger=true
                                                disabled=busy
                                                on_confirm=Callback::new(move |()| cancel.run(target.clone()))
                                            />
                                        }
                                            .into_any()
                                    }}
                                </div>
                                <div class="mt-2"><ErrorAlert message=error /></div>
                            }
                                .into_any()
                        }
                        None => {
                            let blocked = !shown.problems.is_empty() || shown.nothing_to_do.is_some();
                            let (gain, loss) = (shown.gain_try, shown.loss_try);
                            let groups = shown.account_groups.join(", ");
                            let has_lines = !shown.lines.is_empty();
                            let (day, reversal) = (shown.date, shown.reversal_date);
                            view! {
                                <p class="mt-3 text-sm text-slate-600">
                                    {format!("Kur: KKTC Merkez Bankası {kind}{}{rates}.", if rates.is_empty() { "" } else { " · " })}
                                </p>
                                <AccountantNote text=format!("Değerlenen hesap grupları (hesap kodu önekleri): {groups}.") />
                                {notices(
                                    shown.problems.clone(),
                                    shown.warnings.clone(),
                                    shown.nothing_to_do.clone(),
                                )}
                                // Satır yoksa boş tablo çizilmez: nedenini üstteki bilgi söyler.
                                {has_lines.then(|| view! { <RevaluationLines lines=shown.lines.clone() /> })}
                                <div class="mt-3 flex flex-wrap items-center justify-end gap-4">
                                    {has_lines
                                        .then(|| {
                                            view! {
                                                <span class="text-sm">
                                                    {format!(
                                                        "Kur farkı kârı: {} · Kur farkı zararı: {}",
                                                        lira(gain),
                                                        lira(loss)
                                                    )}
                                                </span>
                                            }
                                        })}
                                    // Onay bölümü açıkken kesinleştirme düğmesi oradadır.
                                    <Show when=move || !confirming.get()>
                                        <button
                                            type="button"
                                            class=PRIMARY_BUTTON
                                            disabled=blocked
                                            on:click=move |_| {
                                                error.set(None);
                                                confirming.set(true);
                                            }
                                        >
                                            "Kesinleştir…"
                                        </button>
                                    </Show>
                                </div>
                                // Onay sayfanın içinde, düğmenin hemen altında açılır.
                                <Show when=move || confirming.get() && !blocked>
                                    <Panel
                                        title="Kur değerlemesini kesinleştir".to_owned()
                                        on_close=Callback::new(move |()| confirming.set(false))
                                    >
                                        <div class="space-y-3 px-5 py-4 text-sm">
                                            <p>
                                                {format!(
                                                    "{} tarihine kur değerlemesi yazılacak: kur farkı kârı {}, zararı {}. {} tarihine ters kaydı yazılır.",
                                                    format::date(day),
                                                    lira(gain),
                                                    lira(loss),
                                                    format::date(reversal)
                                                )}
                                            </p>
                                            <p class="rounded-lg bg-amber-50 px-3 py-2 text-amber-900">
                                                "Kesinleşen değerleme değiştirilemez. Yanlışsa, dönem kilitli \
                                                 değilse \"Değerlemeyi iptal et\" ile ters kayıtla geri alınır."
                                            </p>
                                            <ErrorAlert message=error />
                                            <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                                                <button type="button" class=SECONDARY_BUTTON on:click=move |_| confirming.set(false)>"Vazgeç"</button>
                                                <button
                                                    type="button"
                                                    class=PRIMARY_BUTTON
                                                    disabled=move || busy.get()
                                                    on:click=move |_| commit.run(day)
                                                >
                                                    {move || if busy.get() { "Yazılıyor…" } else { "Değerlemeyi yaz" }}
                                                </button>
                                            </div>
                                        </div>
                                    </Panel>
                                </Show>
                            }
                                .into_any()
                        }
                    }
                }
            }}

            <h3 class="mt-6 font-semibold">"Yapılan değerlemeler"</h3>
            {move || match history.get() {
                None => view! { <p class="mt-2 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    view! { <LoadError message=format!("Değerlemeler yüklenemedi: {}", failure.message()) /> }
                        .into_any()
                }
                Some(Ok(list)) if list.is_empty() => {
                    view! {
                        <p class="mt-2 text-sm text-slate-500">
                            "Henüz değerleme yapılmadı. Ayı seçip önizlemeyi kontrol ettikten sonra \
                             \"Kesinleştir…\" ile yazılır."
                        </p>
                    }
                        .into_any()
                }
                Some(Ok(list)) => view! {
                    <ul class="mt-2 divide-y divide-slate-100 text-sm">
                        {list
                            .into_iter()
                            .map(|r| {
                                let state = match (&r.cancelled_at, &r.cancelled_by) {
                                    (Some(at), by) => format!(
                                        " · iptal: {} {at}",
                                        by.clone().unwrap_or_default()
                                    ),
                                    _ => String::new(),
                                };
                                view! {
                                    <li class="py-1.5">
                                        {format!(
                                            "{} · kâr {} · zarar {} · {} {}{state}",
                                            format::date(r.date),
                                            lira(r.gain_try),
                                            lira(r.loss_try),
                                            r.created_by,
                                            r.created_at
                                        )}
                                    </li>
                                }
                            })
                            .collect_view()}
                    </ul>
                }
                    .into_any(),
            }}

            <GroupsBox on_saved=Callback::new(move |()| version.update(|v| *v += 1)) />
        </section>
    }
}

/// Değerlenen hesap grupları (ayar; müşavir için).
#[component]
fn GroupsBox(on_saved: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let text = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    spawn_local(async move {
        match get::<PeriodEndSettings>("/api/v1/period-end/settings").await {
            Ok(settings) => text.set(settings.account_groups.join(", ")),
            Err(failure) => error.set(Some(format!(
                "Hesap grupları yüklenemedi: {}",
                failure.message()
            ))),
        }
    });
    let save = move |_| {
        busy.set(true);
        error.set(None);
        let groups = text
            .get_untracked()
            .split([',', ' '])
            .map(str::trim)
            .filter(|g| !g.is_empty())
            .map(str::to_owned)
            .collect();
        spawn_local(async move {
            let input = PeriodEndSettings {
                account_groups: groups,
            };
            match put::<_, PeriodEndSettings>("/api/v1/period-end/settings", &input).await {
                Ok(saved) => {
                    text.set(saved.account_groups.join(", "));
                    toasts.show("Değerlenen hesap grupları kaydedildi.".to_owned());
                    on_saved.run(());
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <details class="mt-6 text-sm">
            <summary class="cursor-pointer font-medium text-slate-700">
                "Değerlenen hesap grupları (müşavir için)"
            </summary>
            <p class="mt-2 text-slate-600">
                "Kodu bu öneklerle başlayan hesapların dövizli bakiyeleri değerlenir. Varsayılan \
                 Tekdüzen'in parasal gruplarıdır: 10 hazır değerler (kasa, çek, banka), 12/13 ve \
                 22/23 alacaklar, 30/40 krediler, 32/33 ve 42/43 borçlar. Avanslar (159, 340), \
                 stok ve KDV parasal değildir."
            </p>
            <div class="mt-2 flex flex-wrap items-end gap-3">
                <label class="block min-w-0 grow space-y-1">
                    <span class="text-xs text-slate-600">"Hesap kodu önekleri (virgülle)"</span>
                    <input type="text" aria-label="Hesap kodu önekleri" bind:value=text class=INPUT />
                </label>
                <button type="button" class=SECONDARY_BUTTON disabled=move || busy.get() on:click=save>
                    "Grupları kaydet"
                </button>
            </div>
            <div class="mt-2"><ErrorAlert message=error /></div>
        </details>
    }
}

// ---------------------------------------------------------------------------
// Yıl sonu kapanışı
// ---------------------------------------------------------------------------

#[component]
fn CarriedTable(rows: Vec<CarriedBalance>) -> impl IntoView {
    view! {
        <div class=TABLE_BOX>
            <table class="w-full text-left text-sm">
                <thead class=THEAD>
                    <tr>
                        <th scope="col" class=TH>"Hesap"</th>
                        <th scope="col" class=TH>"Cari"</th>
                        <th scope="col" class=TH>"Para birimi"</th>
                        <th scope="col" class=format!("{TH} text-right")>"Bakiye"</th>
                        <th scope="col" class=format!("{TH} text-right")>"TL"</th>
                        <th scope="col" class=format!("{TH} text-right")>"EUR"</th>
                    </tr>
                </thead>
                <tbody class="divide-y divide-slate-100">
                    {if rows.is_empty() {
                        message_row("Devreden bakiye yok.".to_owned(), 6)
                    } else {
                        rows.into_iter()
                            .map(|row| view! {
                                <tr>
                                    <td class=TD>{format!("{} {}", row.code, row.name)}</td>
                                    <td class=TD>{row.party_name.unwrap_or_default()}</td>
                                    <td class=TD>{row.currency.code()}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(row.balance)}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(row.balance_try)}</td>
                                    <td class=format!("{TD} {RIGHT}")>{amount(row.balance_eur)}</td>
                                </tr>
                            })
                            .collect_view()
                            .into_any()
                    }}
                </tbody>
            </table>
        </div>
    }
}

#[component]
fn YearEndSection(version: RwSignal<u32>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let year = RwSignal::new((today().year() - 1).to_string());
    let preview = LocalResource::new(move || {
        let (year, _) = (year.get(), version.get());
        async move {
            match year.trim().parse::<i32>() {
                Ok(year) if (2000..=2998).contains(&year) => {
                    get::<YearEndPreview>(&format!("/api/v1/period-end/year-end?year={year}"))
                        .await
                        .map(Some)
                }
                _ => Ok(None),
            }
        }
    });
    // Kapanış onayı açık mı (önizlemenin altındaki bölüm).
    let confirming = RwSignal::new(false);
    let understood = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);

    let close = Callback::new(move |target: i32| {
        if busy.get_untracked() || !understood.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            let input = YearEndInput { year: target };
            match post::<_, YearEndPreview>("/api/v1/period-end/year-end", &input).await {
                Ok(_) => {
                    confirming.set(false);
                    version.update(|v| *v += 1);
                    toasts.show(format!("{target} yılı kapatıldı."));
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });

    view! {
        <section class="mt-6 max-w-6xl rounded-xl bg-white p-5 shadow-sm" aria-label="Yıl sonu kapanışı">
            <h2 class="text-lg font-semibold">"Yıl sonu kapanışı"</h2>
            <p class="mt-1 max-w-3xl text-sm text-slate-600">
                "Yılın gelir ve gider hesapları kapatılır; dönemin kârı ya da zararı hesaplanıp \
                 ayrı bir hesaba aktarılır (vergi karşılığını müşavir ayırır). Kasa, banka, cari \
                 ve stok bakiyeleri yeni yıla olduğu gibi devreder: açık faturalar, ekstreler ve \
                 parti maliyetleri değişmez. Kapanınca yılın son günü ve öncesi kilitlenir; \
                 kapanış geri alınamaz."
            </p>
            <AccountantNote text="7 grubundaki giderler (760, 770, 780) yansıtma hesaplarıyla gelir tablosuna (631, 632, 660) aktarılır; gelir ve gider hesapları 690 Dönem Kârı veya Zararı'na, sonuç 692 üzerinden 590 Dönem Net Kârı'na ya da 591 Dönem Net Zararı'na aktarılır. Bilanço bakiyeleri yeni yıla olduğu gibi devreder." />
            <div class="mt-4 flex flex-wrap items-end gap-3">
                <FilterField label="Yıl">
                    <input
                        type="number"
                        aria-label="Kapanış yılı"
                        min="2000"
                        max="2998"
                        bind:value=year
                        // Yıl değişince açık onay başka bir önizlemeye ait kalmasın.
                        on:input=move |_| {
                            confirming.set(false);
                            error.set(None);
                        }
                        class=sized_input("w-32")
                    />
                </FilterField>
            </div>

            {move || match preview.get() {
                None => view! { <p class="mt-4 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    view! { <LoadError message=format!("Önizleme yüklenemedi: {}", failure.message()) /> }
                        .into_any()
                }
                Some(Ok(None)) => {
                    view! { <p class="mt-4 text-sm text-slate-500">"Kapatılacak yılı yazın (ör. 2025)."</p> }
                        .into_any()
                }
                Some(Ok(Some(shown))) => {
                    let closed = shown.closed.clone();
                    let is_closed = closed.is_some();
                    let nothing = shown.nothing_to_do.clone().filter(|_| !is_closed);
                    let blocked = !shown.problems.is_empty() || nothing.is_some();
                    let result = if shown.net_try < Decimal::ZERO { "Dönem zararı" } else { "Dönem kârı" };
                    let (problems, warnings) = if is_closed {
                        (Vec::new(), Vec::new())
                    } else {
                        (shown.problems.clone(), shown.warnings.clone())
                    };
                    // Yılda kayıt yoksa boş tablolar çizilmez: bilgi yeter.
                    let show_tables = nothing.is_none();
                    let target = shown.year;
                    let closing_date = shown.closing_date;
                    // Onay bölümü birden çok kez çizilebilir: metin kopyalanabilir bir kutuda durur.
                    let summary = StoredValue::new(format!(
                        "{} yılı kapatılacak: gelir {}, gider {}; {} {}.",
                        shown.year,
                        lira(shown.income_try),
                        lira(shown.expense_try),
                        if shown.net_try < Decimal::ZERO { "dönem zararı" } else { "dönem kârı" },
                        lira(shown.net_try.abs())
                    ));
                    view! {
                        {closed.map(|c| view! {
                            <p class="mt-4 rounded-lg bg-emerald-50 px-3 py-2 text-sm text-emerald-900">
                                {format!(
                                    "{} yılı kapatıldı ({}, {}). {} ve öncesine kayıt atılamaz.",
                                    c.year,
                                    c.created_by,
                                    c.created_at,
                                    format::date(c.closing_date)
                                )}
                            </p>
                        })}
                        {notices(problems, warnings, nothing)}
                        {show_tables.then(|| view! {
                            <h3 class="mt-5 font-semibold">
                                {format!("Kapatılan gelir ve gider hesapları ({})", format::date(shown.closing_date))}
                            </h3>
                            <div class=TABLE_BOX>
                                <table class="w-full text-left text-sm">
                                    <thead class=THEAD>
                                        <tr>
                                            <th scope="col" class=TH>"Hesap"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Borç bakiye"</th>
                                            <th scope="col" class=format!("{TH} text-right")>"Alacak bakiye"</th>
                                        </tr>
                                    </thead>
                                    <tbody class="divide-y divide-slate-100">
                                        {if shown.accounts.is_empty() {
                                            message_row("Bakiyeli gelir ya da gider hesabı yok.".to_owned(), 3)
                                        } else {
                                            shown.accounts.iter().map(|a| {
                                                let (debit, credit) = if a.balance_try >= Decimal::ZERO {
                                                    (amount(a.balance_try), String::new())
                                                } else {
                                                    (String::new(), amount(-a.balance_try))
                                                };
                                                view! {
                                                    <tr>
                                                        <td class=TD>{format!("{} {}", a.code, a.name)}</td>
                                                        <td class=format!("{TD} {RIGHT}")>{debit}</td>
                                                        <td class=format!("{TD} {RIGHT}")>{credit}</td>
                                                    </tr>
                                                }
                                            }).collect_view().into_any()
                                        }}
                                        <tr class="font-semibold">
                                            <td class=TD>"Gelir · gider"</td>
                                            <td class=format!("{TD} {RIGHT}")>{amount(shown.expense_try)}</td>
                                            <td class=format!("{TD} {RIGHT}")>{amount(shown.income_try)}</td>
                                        </tr>
                                    </tbody>
                                </table>
                            </div>
                            <p class="mt-3 text-sm font-semibold">
                                {format!("{result}: {}", lira(shown.net_try.abs()))}
                            </p>
                            <AccountantNote text={
                                // 590 yalnız dönemin kârıdır: yeni yılın ilk günü geçmiş yıllara devreder.
                                let carry = shown
                                    .carry_forward
                                    .iter()
                                    .map(|line| format!(
                                        " {} tarihinde geçmiş yıllara devir: {line}.",
                                        format::date(shown.opening_date)
                                    ))
                                    .collect::<String>();
                                format!("Dönemin sonucu {} hesabına aktarılır.{carry}", shown.result_account)
                            } />
                            <h3 class="mt-5 font-semibold">
                                {format!("Yeni yıla devreden bakiyeler ({})", format::date(shown.opening_date))}
                            </h3>
                            <CarriedTable rows=shown.carried.clone() />
                        })}
                        {(!is_closed).then(|| view! {
                            // Onay bölümü açıkken kapatma düğmesi oradadır.
                            <Show when=move || !confirming.get()>
                                <div class="mt-3 flex justify-end">
                                    <button
                                        type="button"
                                        class=PRIMARY_BUTTON
                                        disabled=blocked
                                        on:click=move |_| {
                                            error.set(None);
                                            understood.set(false);
                                            confirming.set(true);
                                        }
                                    >
                                        "Yılı kapat…"
                                    </button>
                                </div>
                            </Show>
                        })}
                        // Onay sayfanın içinde, düğmenin hemen altında açılır.
                        <Show when=move || confirming.get() && !blocked && !is_closed>
                            <Panel title="Yılı kapat".to_owned() on_close=Callback::new(move |()| confirming.set(false))>
                                <div class="space-y-3 px-5 py-4 text-sm">
                                    <p>{summary.get_value()}</p>
                                    <p role="alert" class="rounded-lg bg-red-50 px-3 py-2 font-medium text-red-800">
                                        {format!(
                                            "Bu işlem geri alınamaz. {} ve öncesi kilitlenir: {} yılına bir daha kayıt girilemez, fatura iptal edilemez, kilit geri alınamaz. Kur değerlemesi gerekiyorsa önce onu yapın.",
                                            format::date(closing_date),
                                            target
                                        )}
                                    </p>
                                    <Checkbox label="Kapanışın geri alınamayacağını anladım." checked=understood />
                                    <ErrorAlert message=error />
                                    <div class="flex flex-wrap justify-end gap-3 border-t border-slate-200 pt-4">
                                        <button type="button" class=SECONDARY_BUTTON on:click=move |_| confirming.set(false)>"Vazgeç"</button>
                                        <button
                                            type="button"
                                            class=DANGER_BUTTON
                                            disabled=move || busy.get() || !understood.get()
                                            on:click=move |_| close.run(target)
                                        >
                                            {move || if busy.get() { "Kapatılıyor…" } else { "Yılı kapat" }}
                                        </button>
                                    </div>
                                </div>
                            </Panel>
                        </Show>
                    }
                        .into_any()
                }
            }}
        </section>
    }
}
