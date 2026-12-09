//! Ay sonu: KDV dökümü ve dönem kilidi (`/kdv`); matbu formlar: sıradaki matbu no ve ilk
//! matbu no, numara boşlukları ve boşa giden formlar (`/matbu`).
//!
//! KDV dökümü geçen ayla açılır; Dirhem geçen aydan sonra başladıysa (ilk ay) bu ayla. Dönem
//! Dirhem'deki ilk kayıttan önceyse döküm sıfır göstermez: o dönemin KDV'si önceki
//! programdadır.

use dirhem_api_types::{FormStartInput, PeriodLock, Permission, VoidFormInput};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use rust_decimal::Decimal;
use time::{Date, Month};

use crate::api;
use crate::api_month;
use crate::ui::{
    Confirm, ConfirmButton, EmptyState, ErrorAlert, FilterField, INPUT, LEAD, LoadError, NOTE_BOX,
    PRIMARY_BUTTON, TABLE_BOX, TD, TH, THEAD, Toasts, can, message_row, sized_input,
};

/// Tarayıcının yerel saatine göre bugün.
fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8)
        .unwrap_or(Date::MIN)
}

fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

fn parse_iso(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Ayın ilk ve son günü.
fn month_range(date: Date) -> (Date, Date) {
    let first = date.replace_day(1).unwrap_or(date);
    let last = first
        .replace_day(first.month().length(first.year()))
        .unwrap_or(first);
    (first, last)
}

/// TL tutarı (para birimi kodu, öteki sayfalardaki tutarlar gibi).
fn money(value: Decimal) -> String {
    format!("{} TRY", format::decimal(value, 2))
}

/// İndirilecek KDV'nin kaynağı, okunur adıyla.
fn source_label(source: &str) -> &str {
    match source {
        "purchase_invoice" => "Alış faturaları",
        "import_cost" => "İthalat masrafları",
        "expense" => "Masraflar",
        "payment" => "Ödemeler",
        other => other,
    }
}

// ---------------------------------------------------------------------------
// KDV dökümü ve dönem kilidi
// ---------------------------------------------------------------------------

#[component]
pub fn VatPage() -> impl IntoView {
    // Varsayılan: geçen ay (ay sonu işi bir sonraki ayın başında yapılır).
    let previous = month_range(today()).0.previous_day().unwrap_or(today());
    let (first, last) = month_range(previous);
    let from = RwSignal::new(iso(first));
    let to = RwSignal::new(iso(last));
    // Kullanıcı tarihleri değiştirdiyse varsayılan bir daha değişmez.
    let chosen = RwSignal::new(false);
    let settings = LocalResource::new(api::settings);
    // Dirhem'deki ilk kaydın günü; ayarlar yüklenmediyse dış `None`.
    let books_start = move || {
        settings
            .get()
            .and_then(Result::ok)
            .map(|settings| settings.books_start)
    };
    // İlk ay: geçen ay Dirhem'den önce (ya da hiç kayıt yok); döküm bu ayla açılır.
    Effect::new(move |_| {
        let Some(start) = books_start() else {
            return;
        };
        if !chosen.get_untracked() && start.is_none_or(|start| start > last) {
            let (first, last) = month_range(today());
            from.set(iso(first));
            to.set(iso(last));
        }
    });
    let report = LocalResource::new(move || {
        let (from, to) = (from.get(), to.get());
        async move { api_month::vat_report(&from, &to).await }
    });

    view! {
        <h1 class="text-xl font-semibold">"KDV ve dönem kilidi"</h1>
        <p class=LEAD>
            "Hesaplanan KDV kesilmiş satış faturalarından oran bazında, indirilecek KDV alış, ithalat ve \
             masraf kayıtlarından gelir. İptal edilen faturalar düşülmüştür. Tutarlar TL'dir."
        </p>
        <div
            class="mt-4 flex flex-wrap items-end gap-x-4 gap-y-2"
            on:input=move |_| chosen.set(true)
            on:change=move |_| chosen.set(true)
        >
            <FilterField label="Başlangıç">
                <input type="date" bind:value=from class=sized_input("w-40") />
            </FilterField>
            <FilterField label="Bitiş">
                <input type="date" bind:value=to class=sized_input("w-40") />
            </FilterField>
        </div>

        {move || {
            // Dönem Dirhem'den önceyse döküm sıfır göstermez (gerçek sonuç sanılmasın).
            let period_end = parse_iso(&to.get());
            match books_start() {
                Some(None) => Some(view! {
                    <p class=NOTE_BOX>
                        "Dirhem'de henüz kayıt yok. KDV dökümü ilk fatura, alış ya da masraf fişi \
                         girilince dolar."
                    </p>
                }.into_any()),
                Some(Some(start)) if period_end.is_some_and(|end| end < start) => Some(view! {
                    <p class=NOTE_BOX>
                        {format!(
                            "Bu dönem Dirhem'e geçişten önce: Dirhem'deki ilk kayıt {}. Bu dönemin \
                             KDV'si önceki programdadır.",
                            format::date(start)
                        )}
                    </p>
                }.into_any()),
                Some(Some(start)) if parse_iso(&from.get()).is_some_and(|begin| begin < start) => Some(view! {
                    <p class="mt-4 max-w-4xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                        {format!(
                            "Dirhem'deki ilk kayıt {}: dönemin bu günden önceki kısmı önceki \
                             programdadır. Döküm yalnız Dirhem'deki kayıtları sayar.",
                            format::date(start)
                        )}
                    </p>
                }.into_any()),
                _ => None,
            }
        }}
        {move || match report.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(error)) => {
                view! { <LoadError message=format!("KDV dökümü yüklenemedi: {}", error.message()) /> }.into_any()
            }
            // Dönem tümüyle Dirhem'den önce: yukarıdaki not yeter.
            Some(Ok(_))
                if books_start().is_some_and(|start| {
                    start.is_none_or(|start| parse_iso(&to.get()).is_some_and(|end| end < start))
                }) =>
            {
                ().into_any()
            }
            Some(Ok(report)) => {
                view! {
                    <div class="mt-4 grid max-w-4xl gap-4 md:grid-cols-2">
                        <div class=TABLE_BOX>
                            <table class="w-full text-left text-sm">
                                <thead class=THEAD>
                                    <tr>
                                        <th scope="col" class=TH>"Hesaplanan"</th>
                                        <th scope="col" class=format!("{TH} text-right")>"Matrah"</th>
                                        <th scope="col" class=format!("{TH} text-right")>"KDV"</th>
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-slate-100">
                                    {if report.output.is_empty() {
                                        message_row("Bu dönemde satış yok.".to_owned(), 3)
                                    } else {
                                        report
                                            .output
                                            .iter()
                                            .map(|row| {
                                                view! {
                                                    <tr>
                                                        <td class=TD>{format!("%{}", format::percent(row.percent))}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{money(row.base_try)}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{money(row.vat_try)}</td>
                                                    </tr>
                                                }
                                            })
                                            .collect_view()
                                            .into_any()
                                    }}
                                    <tr class="font-semibold">
                                        <td class=TD colspan="2">"Toplam"</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{money(report.output_total_try)}</td>
                                    </tr>
                                </tbody>
                            </table>
                        </div>
                        <div class=TABLE_BOX>
                            <table class="w-full text-left text-sm">
                                <thead class=THEAD>
                                    <tr>
                                        <th scope="col" class=TH>"İndirilecek"</th>
                                        <th scope="col" class=format!("{TH} text-right")>"KDV"</th>
                                    </tr>
                                </thead>
                                <tbody class="divide-y divide-slate-100">
                                    {if report.input.is_empty() {
                                        message_row("Bu dönemde indirilecek KDV yok.".to_owned(), 2)
                                    } else {
                                        report
                                            .input
                                            .iter()
                                            .map(|row| {
                                                view! {
                                                    <tr>
                                                        <td class=TD>{source_label(&row.source).to_owned()}</td>
                                                        <td class=format!("{TD} text-right tabular-nums")>{money(row.vat_try)}</td>
                                                    </tr>
                                                }
                                            })
                                            .collect_view()
                                            .into_any()
                                    }}
                                    <tr class="font-semibold">
                                        <td class=TD>"Toplam"</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{money(report.input_total_try)}</td>
                                    </tr>
                                </tbody>
                            </table>
                        </div>
                    </div>
                    <p class="mt-4 max-w-4xl rounded-xl bg-white px-5 py-3 text-sm shadow-sm">
                        {if report.payable_try >= Decimal::ZERO {
                            format!("Ödenecek KDV: {}", money(report.payable_try))
                        } else {
                            format!("Devreden KDV: {}", money(-report.payable_try))
                        }}
                    </p>
                }
                    .into_any()
            }
        }}

        <PeriodLockBox />
    }
}

/// Kilidin neyi engellediği (onay metinlerinde).
const LOCK_BLOCKS: &str = "yeni kayıt girilemez (fatura kesilemez; tahsilat, ödeme ve masraf \
                           yazılamaz), o dönemin belgeleri iptal edilemez";

/// Dönem kilidi: müşavire veri verildikten sonra o tarihe kadar kayıt atılmaz.
#[component]
fn PeriodLockBox() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let allowed = can(Permission::PeriodLock);
    let settings = LocalResource::new(api::settings);
    // Genellikle biten ayın son günü kilitlenir: kutu onunla dolu gelir.
    let previous_month_end = month_range(today()).0.previous_day().unwrap_or(today());
    let date = RwSignal::new(iso(previous_month_end));
    // Firma ayarları kaydedilmeden kilit konamaz (sunucu da reddeder).
    let unconfigured = move || {
        settings
            .get()
            .and_then(Result::ok)
            .is_some_and(|settings| !settings.configured)
    };
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Onay isteyen kilit (bugünden sonraki tarih ya da kilidin geri alınması) ve sorusu.
    let asking = RwSignal::new(None::<(Date, String)>);
    // Şu anki kilit; ayarlar yüklenmediyse `None`.
    let current = move || {
        settings
            .get()
            .and_then(Result::ok)
            .and_then(|s| s.period_lock_date)
    };

    let apply = move |lock_date: Option<Date>| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_month::set_period_lock(&PeriodLock { lock_date }).await {
                Ok(()) => {
                    asking.set(None);
                    settings.refetch();
                    toasts.show(match lock_date {
                        Some(date) => {
                            format!("Dönem kilitlendi: {} ve öncesi.", format::date(date))
                        }
                        None => "Dönem kilidi kaldırıldı.".to_owned(),
                    });
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    };
    // "Kilitle": olağan kilit (bugün ya da öncesi, kilidi ileri alan) hemen uygulanır; bugünden
    // sonraki tarih ve kilidi geri almak önce sorulur.
    let lock = move |_| {
        error.set(None);
        let Some(target) = parse_iso(&date.get_untracked()) else {
            return;
        };
        let existing = settings
            .get_untracked()
            .and_then(Result::ok)
            .and_then(|s| s.period_lock_date);
        if existing == Some(target) {
            error.set(Some(format!(
                "Dönem zaten {} ve öncesi için kilitli.",
                format::date(target)
            )));
            return;
        }
        let question = match existing {
            Some(old) if target < old => Some(format!(
                "Kilit {} tarihinden {} tarihine geri alınacak: aradaki günler yeniden kayda ve \
                 iptale açılır. Müşavire verilmiş bir dönemi açıyorsanız önce müşavirinize sorun. \
                 Kilit sonradan yeniden ileri alınabilir; değişiklik geçmişe yazılır.",
                format::date(old),
                format::date(target)
            )),
            _ if target > today() => Some(format!(
                "Kilit tarihi ({}) bugünden sonra: kilitlenirse bugün dahil o güne kadar \
                 {LOCK_BLOCKS}. Kilit sonradan kaldırılabilir.",
                format::date(target)
            )),
            _ => None,
        };
        match question {
            Some(question) => asking.set(Some((target, question))),
            None => apply(Some(target)),
        }
    };

    view! {
        <section class="mt-6 max-w-4xl space-y-3 rounded-xl bg-white p-5 shadow-sm" aria-label="Dönem kilidi">
            <h2 class="font-semibold">"Dönem kilidi"</h2>
            {move || match settings.get() {
                None => view! { <p class="text-sm text-slate-500">"Kilit durumu yükleniyor…"</p> }.into_any(),
                Some(Err(failure)) => {
                    view! { <LoadError message=format!("Kilit durumu yüklenemedi: {}", failure.message()) /> }
                        .into_any()
                }
                Some(Ok(settings)) => {
                    view! {
                        <p class="text-sm font-medium text-slate-800">
                            {match settings.period_lock_date {
                                Some(lock) => {
                                    format!("Şu an {} ve öncesine kayıt atılamaz.", format::date(lock))
                                }
                                None => "Şu an dönem kilidi yok.".to_owned(),
                            }}
                        </p>
                    }
                        .into_any()
                }
            }}
            <p class="text-sm text-slate-600">
                "Kilit, müşavire veri verildikten sonra o döneme yeni kayıt girilmesini ve kesilmiş \
                 belgelerin iptalini engeller. Genellikle biten ayın son günü yazılır."
            </p>
            <Show
                when=move || allowed.get()
                fallback=|| view! { <p class="text-sm text-slate-500">"Kilidi yalnızca \"Dönem kilidi\" izni olan değiştirir."</p> }
            >
                <div class="flex flex-wrap items-end gap-3">
                    <label class="block space-y-1" on:input=move |_| asking.set(None)>
                        <span class="text-sm font-medium text-slate-700">"Kilit tarihi"</span>
                        <input type="date" bind:value=date class=INPUT />
                    </label>
                    <button
                        type="button"
                        class=PRIMARY_BUTTON
                        disabled=move || busy.get() || parse_iso(&date.get()).is_none() || unconfigured()
                        on:click=lock
                    >
                        "Kilitle"
                    </button>
                    <Show when=move || asking.with(Option::is_some)>
                        <Confirm
                            question=Signal::derive(move || {
                                asking.get().map(|(_, question)| question).unwrap_or_default()
                            })
                            confirm="Kilitle"
                            busy=busy
                            on_confirm=Callback::new(move |()| {
                                if let Some((target, _)) = asking.get_untracked() {
                                    asking.set(None);
                                    apply(Some(target));
                                }
                            })
                            on_cancel=Callback::new(move |()| asking.set(None))
                        />
                    </Show>
                    // Kilit yokken kaldıracak bir şey de yoktur: düğme görünmez.
                    <Show when=move || current().is_some()>
                        <ConfirmButton
                            label="Kilidi kaldır"
                            question=Signal::derive(move || {
                                match current() {
                                    Some(lock) => format!(
                                        "Dönem kilidi kaldırılacak: {} ve öncesine yeniden kayıt girilebilir, \
                                         o dönemin belgeleri iptal edilebilir; müşavire verilmiş dönemler de \
                                         açılır. Kilit sonradan yeniden konabilir; kaldırmak geçmişe yazılır.",
                                        format::date(lock)
                                    ),
                                    None => String::new(),
                                }
                            })
                            disabled=busy
                            on_confirm=Callback::new(move |()| apply(None))
                        />
                    </Show>
                </div>
                // Düğme kapalıysa nedeni yazar.
                {move || {
                    if unconfigured() {
                        Some(view! {
                            <p class="text-sm text-amber-900">
                                "Kilit, firma ayarları kaydedilince konur. "
                                <A href="/ayarlar" attr:class="font-medium underline">"Firma ayarları"</A>
                            </p>
                        }.into_any())
                    } else if parse_iso(&date.get()).is_none() {
                        Some(view! { <p class="text-sm text-slate-600">"Kilit tarihini seçin; \"Kilitle\" ondan sonra açılır."</p> }.into_any())
                    } else {
                        None
                    }
                }}
                <ErrorAlert message=error />
            </Show>
        </section>
    }
}

// ---------------------------------------------------------------------------
// Matbu formlar
// ---------------------------------------------------------------------------

type FormReport = LocalResource<Result<dirhem_api_types::FormNumberReport, api::ApiError>>;

/// Sıradaki matbu no ve ilk matbu no. Fatura keserken önerilen numara, kullanılan en büyük
/// numaranın bir fazlasıdır; yeni ofiste formlar 1'den başlamıyorsa yönetici ("Firma
/// ayarları" izni) ilk boş formun numarasını yazar.
#[component]
fn NextFormBox(report: FormReport) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let editable = can(Permission::SettingsEdit);
    let start = RwSignal::new(String::new());
    let field_error = RwSignal::new(None::<String>);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let save = move |_| {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        let Some(start_no) = start
            .get_untracked()
            .trim()
            .parse::<u32>()
            .ok()
            .filter(|n| *n > 0)
        else {
            field_error.set(Some(
                "İlk boş formun numarasını yazın. Örnek: 5001".to_owned(),
            ));
            error.set(Some("1 yerde düzeltme gerekiyor.".to_owned()));
            return;
        };
        field_error.set(None);
        busy.set(true);
        spawn_local(async move {
            match api_month::set_form_start(&FormStartInput { start_no }).await {
                Ok(saved) => {
                    toasts.show(format!(
                        "İlk matbu no kaydedildi: sıradaki matbu no {}.",
                        saved.next_form_no
                    ));
                    start.set(String::new());
                    report.refetch();
                }
                Err(failure) => match failure.field_errors().first() {
                    Some(field) => {
                        field_error.set(Some(field.message.clone()));
                        error.set(Some("1 yerde düzeltme gerekiyor.".to_owned()));
                    }
                    None => error.set(Some(failure.message())),
                },
            }
            busy.set(false);
        });
    };
    view! {
        <section class="mt-4 max-w-3xl space-y-3 rounded-xl bg-white p-5 shadow-sm" aria-label="Sıradaki matbu no">
            <h2 class="font-semibold">"Sıradaki matbu no"</h2>
            {move || {
                report.get().and_then(Result::ok).map(|report| {
                    view! {
                        <p class="text-sm">
                            "Faturayı keserken önerilen matbu no: "
                            <span class="font-semibold tabular-nums">{report.next_form_no}</span>
                            "."
                            {report.start_no.map(|n| format!(" İlk matbu no {n} olarak yazıldı."))}
                        </p>
                    }
                })
            }}
            <p class="text-sm text-slate-600">
                "Önerilen numara, kullanılan en büyük matbu numaranın bir fazlasıdır. Yeni ofiste \
                 elinizdeki formlar 1'den başlamıyorsa ilk boş formun numarasını yazın."
            </p>
            <Show
                when=move || editable.get()
                fallback=|| view! { <p class="text-sm text-slate-500">"İlk matbu numarayı yalnızca \"Firma ayarları\" izni olan yazar."</p> }
            >
                <div class="flex flex-wrap items-end gap-3">
                    <label class="block w-40 space-y-1">
                        <span class="text-sm font-medium text-slate-700">"İlk matbu no"</span>
                        <input
                            type="text"
                            inputmode="numeric"
                            bind:value=start
                            on:input=move |_| field_error.set(None)
                            aria-invalid=move || if field_error.with(Option::is_some) { "true" } else { "false" }
                            class=format!("{INPUT} text-right tabular-nums")
                        />
                    </label>
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=save>
                        "Kaydet"
                    </button>
                </div>
                {move || field_error.get().map(|message| view! { <p class="text-sm text-red-700">{message}</p> })}
                <ErrorAlert message=error />
            </Show>
        </section>
    }
}

#[component]
pub fn FormsPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let report = LocalResource::new(api_month::form_numbers);
    let form_no = RwSignal::new(String::new());
    let reason = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Yazılan form numarası; okunamıyorsa `None`.
    let number = move || {
        form_no
            .with(|text| text.trim().parse::<u32>().ok())
            .filter(|n| *n > 0)
    };

    let void = move || {
        let Some(number) = number() else {
            error.set(Some("Form numarasını yazın.".to_owned()));
            return;
        };
        busy.set(true);
        error.set(None);
        let input = VoidFormInput {
            form_no: number,
            reason: reason.get_untracked(),
        };
        spawn_local(async move {
            match api_month::void_form(&input).await {
                Ok(()) => {
                    toasts.show(format!("{number} numaralı form boşa çıkarıldı."));
                    form_no.set(String::new());
                    reason.set(String::new());
                    report.refetch();
                }
                // Alan hatası ("Bu numara zaten boşa çıkarılmış.") genel başlığın yerine yazılır.
                Err(failure) => error.set(Some(match failure.field_errors().first() {
                    Some(field) => field.message.clone(),
                    None => failure.message(),
                })),
            }
            busy.set(false);
        });
    };

    view! {
        <h1 class="text-xl font-semibold">"Matbu formlar"</h1>
        <p class=LEAD>
            "Kesilen, iptal edilen ve eski programdan devralınan faturaların matbu numaraları ile boşa \
             giden formlar dışında kalan numaralar \"açıklanmayan boşluk\"tur. Yazıcıda bozulan ya da \
             atılan formu nedeniyle buradan kaydedin."
        </p>
        <NextFormBox report />

        <section class="mt-4 max-w-3xl space-y-3 rounded-xl bg-white p-5 shadow-sm" aria-label="Boşa giden form">
            <h2 class="font-semibold">"Boşa giden form"</h2>
            <div class="grid gap-3 sm:grid-cols-[8rem_1fr] sm:items-end">
                <label class="block space-y-1">
                    <span class="text-sm font-medium text-slate-700">"Form no"</span>
                    <input type="text" inputmode="numeric" bind:value=form_no class=format!("{INPUT} text-right tabular-nums") />
                </label>
                <label class="block space-y-1">
                    <span class="text-sm font-medium text-slate-700">"Neden"</span>
                    <input type="text" bind:value=reason placeholder="yazıcı sıkıştı, yanlış basıldı…" class=INPUT />
                </label>
            </div>
            <div class="flex flex-wrap items-center justify-end gap-3">
                <Show when=move || number().is_none() || reason.with(|text| text.trim().is_empty())>
                    <span class="text-xs text-slate-500">"Form numarasını ve nedenini yazın."</span>
                </Show>
                <ConfirmButton
                    label="Boşa çıkar…"
                    confirm="Boşa çıkar"
                    class=PRIMARY_BUTTON
                    danger=true
                    question=Signal::derive(move || {
                        format!(
                            "{} numaralı form boşa giden form olarak kaydedilecek. Geri alınamaz: bu \
                             numarayla bir daha fatura kesilemez, kayıt silinemez.",
                            number().map(|n| n.to_string()).unwrap_or_default()
                        )
                    })
                    disabled=Signal::derive(move || {
                        busy.get() || number().is_none() || reason.with(|text| text.trim().is_empty())
                    })
                    on_confirm=Callback::new(move |()| void())
                />
            </div>
            <ErrorAlert message=error />
        </section>

        {move || match report.get() {
            None => view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
            Some(Err(failure)) => {
                view! { <LoadError message=format!("Matbu numaralar yüklenemedi: {}", failure.message()) /> }
                    .into_any()
            }
            Some(Ok(report)) if report.to_no < report.from_no => {
                view! {
                    <EmptyState
                        text="Henüz matbu numara yok."
                        hint="İlk fatura kesilince ya da boşa giden bir form kaydedilince numaralar burada izlenir."
                    />
                }
                    .into_any()
            }
            Some(Ok(report)) => {
                let gaps = report.gaps.clone();
                view! {
                    <p class="mt-4 text-sm text-slate-600">
                        {format!("İncelenen aralık: {} – {}", report.from_no, report.to_no)}
                    </p>
                    <div class="mt-2 grid max-w-3xl gap-4 md:grid-cols-2">
                        <section class="rounded-xl bg-white p-5 shadow-sm">
                            <h2 class="font-semibold">
                                {format!("Açıklanmayan boşluklar ({})", gaps.len())}
                            </h2>
                            {if gaps.is_empty() {
                                view! {
                                    <p class="mt-2 text-sm text-slate-500">
                                        "Boşluk yok: aralıktaki her numara bir faturada ya da boşa giden formlarda."
                                    </p>
                                }
                                    .into_any()
                            } else {
                                view! {
                                    <ul class="mt-2 flex flex-wrap gap-2 text-sm">
                                        {gaps
                                            .into_iter()
                                            .map(|n| {
                                                view! {
                                                    <li>
                                                        <button
                                                            type="button"
                                                            title="Boşa giden form olarak kaydetmek için seç"
                                                            class="rounded bg-amber-100 px-2 py-0.5 tabular-nums text-amber-900 hover:bg-amber-200"
                                                            on:click=move |_| form_no.set(n.to_string())
                                                        >
                                                            {n}
                                                        </button>
                                                    </li>
                                                }
                                            })
                                            .collect_view()}
                                    </ul>
                                }
                                    .into_any()
                            }}
                            {(!report.duplicates.is_empty())
                                .then(|| {
                                    view! {
                                        <p class="mt-3 text-sm text-amber-900">
                                            {format!(
                                                "Tekrar eden numaralar (eski arşivde): {}",
                                                report
                                                    .duplicates
                                                    .iter()
                                                    .map(u32::to_string)
                                                    .collect::<Vec<_>>()
                                                    .join(", ")
                                            )}
                                        </p>
                                    }
                                })}
                        </section>
                        <section class="rounded-xl bg-white p-5 shadow-sm">
                            <h2 class="font-semibold">{format!("Boşa giden formlar ({})", report.voided.len())}</h2>
                            {report
                                .voided
                                .is_empty()
                                .then(|| {
                                    view! {
                                        <p class="mt-2 text-sm text-slate-500">
                                            "Boşa giden form kaydedilmedi. Bozulan ya da atılan formu yukarıdan kaydedin."
                                        </p>
                                    }
                                })}
                            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                                {report
                                    .voided
                                    .into_iter()
                                    .map(|v| {
                                        view! {
                                            <li class="py-1.5">
                                                <span class="font-medium tabular-nums">{v.form_no}</span>
                                                " · "
                                                {v.reason}
                                                <span class="text-slate-500">{format!(" · {}", v.voided_by)}</span>
                                            </li>
                                        }
                                    })
                                    .collect_view()}
                            </ul>
                        </section>
                    </div>
                }
                    .into_any()
            }
        }}
    }
}
