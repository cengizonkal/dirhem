//! Günlük kur tablosu: KKTC Merkez Bankası'ndan gelen kurlar, çekme durumu, elle giriş ve
//! düzeltme.
//! Giriş bölümü pencere değildir: başlığın altında açılır. Kur girme izni olan için tablodaki
//! kur, basılabildiği belli olan bir düğmedir; elle girilen kurun yanında "elle" yazar.

use std::collections::BTreeMap;

use dirhem_api_types::{ExchangeRateRow, ManualRate, Permission, RateKind, RateSource};
use dirhem_domain::{Currency, format};
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::hooks::use_query_map;
use time::Date;

use crate::api;
use crate::buying_ui::today;
use crate::money_ui::parse_iso;
use crate::ui::{
    ClientErrors, EmptyState, ErrorAlert, Field, FormActions, FormErrors, INPUT, LoadError,
    NOTE_BOX, PageHeader, Panel, TABLE_BOX, TH, THEAD, TextField, Toasts, can, show_save_error,
};

/// Tablodaki dört sütun.
const COLUMNS: [(Currency, RateKind, &str); 4] = [
    (Currency::Eur, RateKind::Buying, "EUR alış"),
    (Currency::Eur, RateKind::Selling, "EUR satış"),
    (Currency::Usd, RateKind::Buying, "USD alış"),
    (Currency::Usd, RateKind::Selling, "USD satış"),
];

/// Düzeltilebilir kur: çerçeveli, üstüne gelince renklenen düğme (yanında kalem).
const RATE_BUTTON: &str = "inline-flex items-center gap-1.5 rounded-md border border-slate-300 bg-white px-2 py-1 tabular-nums hover:border-sky-600 hover:bg-sky-50";

/// Açık giriş bölümünün başlangıç değerleri.
#[derive(Clone)]
struct Entry {
    date: Option<Date>,
    currency: Currency,
    kind: RateKind,
    rate: Option<String>,
    /// Düzeltilen kuru elle giren kişi; bankadan geldiyse `None`.
    entered_by: Option<String>,
    /// Düzeltilen kur elle mi girilmişti.
    manual: bool,
    /// Düzeltilen kurun kaynağı.
    source: Option<RateSource>,
}

/// Kurun geldiği yerin adı.
fn source_name(source: RateSource) -> &'static str {
    match source {
        RateSource::Kktcmb => "KKTC Merkez Bankası",
        RateSource::Tcmb => "TCMB",
        RateSource::Manual => "Elle girildi",
    }
}

#[component]
pub fn RatesPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_edit = can(Permission::RateEdit);
    let rows = LocalResource::new(api::rates);
    let status = LocalResource::new(api::rates_status);
    let editing = RwSignal::new(None::<Entry>);

    // Hata kutusundaki "Kuru gir" düğmesi sayfayı eksik kurun günü, para birimi ve kur türüyle
    // açar (`?tarih=&para=&tur=`): giriş bölümü dolu gelir, kullanıcı yalnız kuru yazar.
    let query = use_query_map();
    Effect::new(move |_| {
        let (date, currency, kind) = query.with(|q| (q.get("tarih"), q.get("para"), q.get("tur")));
        let Some(date) = date.as_deref().and_then(parse_iso) else {
            return;
        };
        if !can_edit.get() {
            return;
        }
        editing.set(Some(Entry {
            date: Some(date),
            currency: currency
                .and_then(|code| code.parse().ok())
                .filter(|currency| *currency != Currency::Try)
                .unwrap_or(Currency::Eur),
            kind: kind
                .as_deref()
                .and_then(RateKind::from_db)
                .unwrap_or(RateKind::Buying),
            rate: None,
            entered_by: None,
            manual: false,
            source: None,
        }));
    });

    let close = Callback::new(move |()| editing.set(None));
    let saved = Callback::new(move |row: ExchangeRateRow| {
        editing.set(None);
        rows.refetch();
        status.refetch();
        toasts.show(format!(
            "Kur kaydedildi: {} {} {}",
            format::date(row.date),
            row.currency,
            format::decimal(row.rate, 6)
        ));
    });

    view! {
        <PageHeader
            title="Kurlar"
            lead="Kurlar her gün KKTC Merkez Bankası'ndan kendiliğinden alınır. Elle girilen kur bankanın kurunun yerine geçer ve sonraki çekmede ezilmez. Kesinleşmiş belgeler kendi kurunu taşır; buradaki düzeltme onları değiştirmez."
            action="Kur gir"
            show_action=can_edit
            on_action=Callback::new(move |()| {
                editing.set(Some(Entry {
                    date: None,
                    currency: Currency::Eur,
                    kind: RateKind::Buying,
                    rate: None,
                    entered_by: None,
                    manual: false,
                    source: None,
                }))
            })
        />
        // Kur girişi ve düzeltme başlığın altında açılır.
        {move || {
            editing
                .get()
                .map(|entry| view! { <RateForm entry on_close=close on_saved=saved /> })
        }}

        {move || {
            status
                .get()
                .and_then(Result::ok)
                .map(|status| {
                    let warning = status.warning.clone();
                    let last = match (status.last_run_at, status.last_run_ok) {
                        (Some(at), Some(true)) => format!("Son çekme: {at}, başarılı."),
                        (Some(at), Some(false)) => format!("Son çekme: {at}, başarısız."),
                        _ => "Kurlar henüz hiç çekilmedi.".to_owned(),
                    };
                    view! {
                        {warning
                            .map(|text| {
                                view! {
                                    <p
                                        role="alert"
                                        class="mt-3 max-w-3xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900"
                                    >
                                        {text}
                                    </p>
                                }
                            })}
                        <p class="mt-2 text-xs text-slate-600">{last}</p>
                    }
                })
        }}
        <Show when=move || can_edit.get()>
            <p class="mt-1 text-xs text-slate-600">
                "Çerçeveli kura basınca o günün kuru düzeltilir; \"elle\" yazan kur elle girilmiştir."
            </p>
        </Show>

        {move || {
            let list = match rows.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                let hint = if can_edit.get() {
                    "Kurlar iş günlerinde kendiliğinden alınır; beklemeden girmek için \"Kur gir\"e basın."
                } else {
                    "Kurlar iş günlerinde kendiliğinden alınır. Elle girmek için rolünüzde \"Kur girme ve düzeltme\" izni gerekir."
                };
                return view! { <EmptyState text="Son 30 günde kur yok." hint=hint /> }.into_any();
            }
            // Gün gün: yeni gün üstte.
            let mut days: BTreeMap<Date, Vec<ExchangeRateRow>> = BTreeMap::new();
            for row in list {
                days.entry(row.date).or_default().push(row);
            }
            // Telefonda her gün bir blok: tarih üstte, dört kur ikişer ikişer altında, her birinin
            // yanında adı. Tablo kutusunda yana kaydırmak gerekmez. Geniş ekranda düz tablo.
            view! {
                <div class=TABLE_BOX>
                    <table class="block w-full text-left text-sm sm:table">
                        <thead class=format!("hidden {THEAD} sm:table-header-group")>
                            <tr>
                                <th scope="col" class=TH>"Tarih"</th>
                                {COLUMNS
                                    .iter()
                                    .map(|(_, _, label)| view! { <th scope="col" class=format!("{TH} text-right")>{*label}</th> })
                                    .collect_view()}
                            </tr>
                        </thead>
                        <tbody class="block divide-y divide-slate-100 sm:table-row-group">
                            {days
                                .into_iter()
                                .rev()
                                .map(|(date, rates)| {
                                    view! {
                                        <tr class="grid grid-cols-2 gap-x-4 gap-y-2 px-4 py-3 hover:bg-slate-50 sm:table-row sm:p-0">
                                            <td class="col-span-2 whitespace-nowrap font-medium sm:table-cell sm:px-4 sm:py-2.5 sm:font-normal">
                                                {format::date(date)}
                                            </td>
                                            {COLUMNS
                                                .iter()
                                                .map(|&(currency, kind, label)| {
                                                    let found = rates
                                                        .iter()
                                                        .find(|r| r.currency == currency && r.kind == kind)
                                                        .cloned();
                                                    view! { <RateCell date currency kind label found can_edit editing /> }
                                                })
                                                .collect_view()}
                                        </tr>
                                    }
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            }
                .into_any()
        }}
    }
}

#[component]
fn RateCell(
    date: Date,
    currency: Currency,
    kind: RateKind,
    /// Sütunun adı: "EUR alış".
    label: &'static str,
    found: Option<ExchangeRateRow>,
    can_edit: Signal<bool>,
    editing: RwSignal<Option<Entry>>,
) -> impl IntoView {
    let manual = found
        .as_ref()
        .is_some_and(|r| r.source == RateSource::Manual);
    let entered_by = found.as_ref().and_then(|r| r.entered_by.clone());
    let source = found.as_ref().map(|r| r.source);
    let title = entered_by
        .clone()
        .map(|name| format!("Elle girdi: {name}"))
        .unwrap_or_else(|| source.map(source_name).unwrap_or_default().to_owned());
    let text = found
        .as_ref()
        .map(|r| format::decimal(r.rate, 4))
        .unwrap_or_else(|| "—".to_owned());
    let rate = found.as_ref().map(|r| format::decimal(r.rate, 6));
    // Ekran okuyucu için düğmenin adı: hangi günün hangi kuru.
    let action = if found.is_some() {
        format!("{} {label} kurunu düzelt: {text}", format::date(date))
    } else {
        format!("{} {label} kurunu gir", format::date(date))
    };
    view! {
        <td
            class="flex items-center justify-between gap-2 tabular-nums sm:table-cell sm:whitespace-nowrap sm:px-4 sm:py-2.5 sm:text-right"
            title=title
        >
            // Telefonda sütun başlığı yok: kurun adı yanında yazar.
            <span class="text-xs text-slate-500 sm:hidden" aria-hidden="true">{label}</span>
            <span class="whitespace-nowrap">
            {move || {
                let text = text.clone();
                let rate = rate.clone();
                let entered_by = entered_by.clone();
                if can_edit.get() {
                    view! {
                        <button
                            type="button"
                            class=RATE_BUTTON
                            class=("text-sky-800", manual)
                            aria-label=action.clone()
                            on:click=move |_| {
                                editing.set(Some(Entry {
                                    date: Some(date),
                                    currency,
                                    kind,
                                    rate: rate.clone(),
                                    entered_by: entered_by.clone(),
                                    manual,
                                    source,
                                }))
                            }
                        >
                            {text}
                            <svg
                                viewBox="0 0 20 20"
                                class="h-3.5 w-3.5 shrink-0 text-slate-400"
                                fill="none"
                                stroke="currentColor"
                                stroke-width="1.5"
                                stroke-linecap="round"
                                stroke-linejoin="round"
                                aria-hidden="true"
                            >
                                <path d="M13.5 3.5l3 3L7 16H4v-3z" />
                                <path d="M11.5 5.5l3 3" />
                            </svg>
                        </button>
                    }
                        .into_any()
                } else {
                    view! { <span class=("text-sky-800", manual)>{text}</span> }.into_any()
                }
            }}
            <Show when=move || manual>
                <span class="ml-1 text-xs text-sky-800">"elle"</span>
            </Show>
            </span>
        </td>
    }
}

/// Kur girişi ve düzeltme: başlığın altında açılan bölüm.
#[component]
fn RateForm(
    entry: Entry,
    on_close: Callback<()>,
    on_saved: Callback<ExchangeRateRow>,
) -> impl IntoView {
    // Yeni kurda bülten tarihi bugünle gelir.
    let date = RwSignal::new(iso_date(entry.date.unwrap_or_else(today)));
    let currency = RwSignal::new(entry.currency);
    let kind = RwSignal::new(entry.kind);
    let rate = RwSignal::new(entry.rate.clone().unwrap_or_default());
    let fixed = entry.date.is_some();
    let has_rate = fixed && entry.rate.is_some();
    // Düzeltmede kurun nereden geldiği yazıyla görünür (yalnızca fareyle üstüne gelince değil).
    let origin = fixed.then(|| match (&entry.rate, entry.manual, &entry.entered_by) {
        (None, _, _) => "Bu gün için kur yok; girdiğiniz kur elle girilmiş sayılır.".to_owned(),
        (Some(_), true, Some(name)) => format!("Bu kuru {name} elle girdi; düzeltme onun yerine geçer."),
        (Some(_), true, None) => "Bu kur elle girilmiş; düzeltme onun yerine geçer.".to_owned(),
        (Some(_), false, _) => format!(
            "Bu kur {} alındı. Düzeltirseniz elle girilen kur onun yerine geçer ve sonraki çekmede ezilmez.",
            match entry.source {
                Some(RateSource::Tcmb) => "TCMB'den",
                _ => "KKTC Merkez Bankası'ndan",
            }
        ),
    });
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        let mut client = ClientErrors::default();
        let date_text = date.get_untracked();
        if date_text.is_empty() {
            client.add("date", "Tarih seçin.");
        }
        let value = client.decimal("rate", &rate.get_untracked());
        if value.is_none() && !client.0.iter().any(|e| e.field == "rate") {
            client.add("rate", "Kuru yazın.");
        }
        let Some(value) = value.filter(|_| client.is_empty()) else {
            return errors.set(client.0);
        };
        errors.clear();
        busy.set(true);
        let (currency, kind) = (currency.get_untracked(), kind.get_untracked());
        spawn_local(async move {
            match api::save_rate(&date_text, currency, kind, &ManualRate { rate: value }).await {
                Ok(row) => on_saved.run(row),
                Err(error) => {
                    show_save_error(&error, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };

    view! {
        // Kuru olmayan günde başlık "Kur gir"dir: düzeltilecek bir kur yoktur.
        <Panel title=if has_rate { "Kuru düzelt" } else { "Kur gir" }.to_owned() on_close>
            <form on:submit=submit novalidate class="space-y-4 px-5 py-4">
                {origin.map(|text| view! { <p class="text-sm text-slate-600">{text}</p> })}
                <div class="grid gap-4 sm:grid-cols-3">
                    <TextField
                        label="Bülten tarihi"
                        value=date
                        errors
                        field="date"
                        input_type="date"
                        disabled=fixed
                    />
                    <Field label="Döviz" error=errors.get("currency")>
                        <select
                            class=INPUT
                            disabled=fixed
                            on:change=move |event| {
                                currency.set(if event_target_value(&event) == "USD" {
                                    Currency::Usd
                                } else {
                                    Currency::Eur
                                })
                            }
                        >
                            <option value="EUR" selected=move || currency.get() == Currency::Eur>"EUR"</option>
                            <option value="USD" selected=move || currency.get() == Currency::Usd>"USD"</option>
                        </select>
                    </Field>
                    <Field label="Tür" error=errors.get("kind")>
                        <select
                            class=INPUT
                            disabled=fixed
                            on:change=move |event| {
                                kind.set(if event_target_value(&event) == "selling" {
                                    RateKind::Selling
                                } else {
                                    RateKind::Buying
                                })
                            }
                        >
                            <option value="buying" selected=move || kind.get() == RateKind::Buying>
                                "Döviz alış"
                            </option>
                            <option value="selling" selected=move || kind.get() == RateKind::Selling>
                                "Döviz satış"
                            </option>
                        </select>
                    </Field>
                </div>
                <TextField
                    label="1 birim döviz kaç TL"
                    value=rate
                    errors
                    field="rate"
                    input_mode="decimal"
                    numeric=true
                    hint="En çok altı ondalık. Örnek: 55,318500"
                />
                <ErrorAlert message=general />
                <FormActions busy on_cancel=on_close />
            </form>
        </Panel>
    }
}

/// `<input type="date">` değeri: `2026-11-24`.
fn iso_date(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}
