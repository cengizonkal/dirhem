//! Müşavir paketi (`/musavir-paketi`, Faz 4 3.8): ay seçilir, paket tek Excel dosyası olarak
//! iner (`GET /api/v1/accountant-package?month=2026-11`). İçindekiler rapor kataloğundan; her
//! sayfa o ayın raporuna bağlıdır, indirmeden önce ekranda bakılabilir. Paket indirildikten
//! sonra dönem kilidi önerilir (KDV dökümü sayfasındaki kilitle aynı işlem).
//!
//! Dosya sayfanın kendi isteğiyle indirilir (düz bağlantıyla değil): sunucu paketi veremezse
//! (izin yok, hata) nedeni sayfada yazar ve kilit önerisi çıkmaz; öneri yalnızca dosya
//! gerçekten indiyse görünür.

use std::time::Duration;

use dirhem_api_types::{ACCOUNTANT_PACKAGE_REPORTS, PeriodLock, Permission, ReportInfo};
use dirhem_domain::format;
use js_sys::{Array, Function, Reflect, Uint8Array};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use time::{Date, Month};
use wasm_bindgen::{JsCast, JsValue};
use web_sys::{File, FilePropertyBag};

use crate::api::Fetch as _;
use crate::api::{self, ApiError, get};
use crate::api_month;
use crate::sales_invoice::{iso, today};
use crate::ui::{
    AccountantNote, Confirm, ErrorAlert, FilterField, LEAD, LoadError, PRIMARY_BUTTON, Toasts, can,
    sized_input,
};

const LINK: &str = "font-medium text-sky-800 hover:underline";

/// `2026-11`.
fn month_value(date: Date) -> String {
    format!("{:04}-{:02}", date.year(), u8::from(date.month()))
}

/// `2026-11` → ayın ilk ve son günü.
fn month_range(value: &str) -> Option<(Date, Date)> {
    let (year, month) = value.trim().split_once('-')?;
    if year.len() != 4 || month.len() != 2 {
        return None;
    }
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    let first = Date::from_calendar_date(year.parse().ok()?, month, 1).ok()?;
    let last = first
        .replace_day(month.length(first.year()))
        .unwrap_or(first);
    Some((first, last))
}

const XLSX: &str = "application/vnd.openxmlformats-officedocument.spreadsheetml.sheet";

/// Baytları dosya olarak tarayıcıya indirtir (adı `name`).
fn save_file(bytes: &[u8], name: &str, mime: &str) -> Result<(), JsValue> {
    let parts = Array::of1(&Uint8Array::from(bytes));
    let options = FilePropertyBag::new();
    options.set_type(mime);
    let file = File::new_with_u8_array_sequence_and_options(&parts, name, &options)?;
    // `URL.createObjectURL`: dosyaya sayfa içi geçici bir adres verir.
    let url_class = Reflect::get(&window(), &JsValue::from_str("URL"))?;
    let method = |name: &str| -> Result<Function, JsValue> {
        Reflect::get(&url_class, &JsValue::from_str(name))?.dyn_into()
    };
    let href = method("createObjectURL")?.call1(&url_class, &file)?;
    let link = document().create_element("a")?;
    link.set_attribute("href", &href.as_string().unwrap_or_default())?;
    link.set_attribute("download", name)?;
    link.dyn_ref::<web_sys::HtmlElement>()
        .ok_or_else(|| JsValue::from_str("a"))?
        .click();
    // İndirme başladıktan sonra geçici adres bırakılır.
    let revoke = method("revokeObjectURL")?;
    set_timeout(
        move || {
            let _ = revoke.call1(&url_class, &href);
        },
        Duration::from_secs(60),
    );
    Ok(())
}

/// Ayın paketini indirir; sunucu vermezse nedenini döndürür.
async fn download_package(month: &str) -> Result<(), String> {
    let url = format!("/api/v1/accountant-package?month={month}");
    let response = gloo_net::http::Request::get(&url)
        .fetch()
        .await
        .map_err(|error| error.message())?;
    if !response.ok() {
        return Err(match api::empty(response).await {
            Err(error) => error.message(),
            Ok(()) => "Paket indirilemedi.".to_owned(),
        });
    }
    let bytes = response
        .binary()
        .await
        .map_err(|error| ApiError::from(error).message())?;
    save_file(&bytes, &format!("musavir-paketi-{month}.xlsx"), XLSX)
        .map_err(|_| "Dosya kaydedilemedi; tarayıcının indirme iznini kontrol edin.".to_owned())
}

#[component]
pub fn AccountantPackagePage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    // Varsayılan: geçen ay (paket bir sonraki ayın başında hazırlanır). Dirhem geçen aydan
    // sonra başladıysa (ilk ay ya da hiç kayıt yok) bu ay: geçen ay önceki programdadır.
    let now = today();
    let previous = now
        .replace_day(1)
        .ok()
        .and_then(|d| d.previous_day())
        .unwrap_or(now);
    let month = RwSignal::new(month_value(previous));
    let chosen = RwSignal::new(false);
    let settings = LocalResource::new(api::settings);
    let books_start = move || {
        settings
            .get()
            .and_then(Result::ok)
            .map(|settings| settings.books_start)
    };
    Effect::new(move |_| {
        if let Some(start) = books_start()
            && !chosen.get_untracked()
            && start.is_none_or(|start| start > previous)
        {
            month.set(month_value(now));
        }
    });
    // İndirilen paketin ayı: dönem kilidi önerisi bunun için. Yalnızca dosya gerçekten
    // indiyse dolar.
    let downloaded = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let reports = LocalResource::new(|| get::<Vec<ReportInfo>>("/api/v1/reports"));
    let range = Memo::new(move |_| month_range(&month.get()));
    let download = move |_| {
        if busy.get_untracked() || range.get_untracked().is_none() {
            return;
        }
        let value = month.get_untracked();
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match download_package(&value).await {
                Ok(()) => {
                    toasts.show(format!("Paket indirildi: musavir-paketi-{value}.xlsx"));
                    downloaded.set(Some(value));
                }
                Err(message) => error.set(Some(format!("Paket indirilemedi: {message}"))),
            }
            busy.set(false);
        });
    };

    view! {
        <h1 class="text-xl font-semibold">"Müşavir paketi"</h1>
        <p class=LEAD>
            "Ayın dökümleri tek Excel dosyasında, TL ile: her döküm ayrı sayfadadır. Tutarlar \
             defterdeki TL tutarlardır. Paket müşavire verildikten sonra dönemi kilitleyin."
        </p>
        <AccountantNote text="Tutarlar yevmiye kayıtlarının (defterin) TL tutarlarıdır." />
        <div class="mt-4 flex max-w-3xl flex-wrap items-end gap-3 rounded-xl bg-white p-4 shadow-sm">
            <FilterField label="Ay">
                <input
                    type="month"
                    aria-label="Ay"
                    placeholder="2026-11"
                    bind:value=month
                    on:input=move |_| {
                        chosen.set(true);
                        error.set(None);
                    }
                    class=sized_input("w-44")
                />
            </FilterField>
            <button
                type="button"
                class=PRIMARY_BUTTON
                disabled=move || busy.get() || range.get().is_none()
                on:click=download
            >
                {move || if busy.get() { "Hazırlanıyor…" } else { "Paketi indir (Excel)" }}
            </button>
            <span class="pb-2 text-sm text-slate-600">
                {move || match range.get() {
                    Some((first, last)) => format!("{} – {}", format::date(first), format::date(last)),
                    None => "Ayı YYYY-AA biçiminde seçin; düğme ay seçilince açılır.".to_owned(),
                }}
            </span>
            // Ay Dirhem'den önceyse paket boş gelir: o ayın dökümleri önceki programdadır.
            {move || {
                let (_, last) = range.get()?;
                let start = books_start()?;
                let text = match start {
                    None => "Dirhem'de henüz kayıt yok: paket boş gelir.".to_owned(),
                    Some(start) if last < start => format!(
                        "Bu ay Dirhem'e geçişten önce (Dirhem'deki ilk kayıt {}): paket boş gelir, o ayın dökümleri önceki programdadır.",
                        format::date(start)
                    ),
                    Some(_) => return None,
                };
                Some(view! { <p class="w-full text-sm text-amber-900">{text}</p> })
            }}
        </div>
        <div class="mt-2 max-w-3xl"><ErrorAlert message=error /></div>

        {move || {
            let month_text = month.get();
            downloaded
                .get()
                .filter(|m| *m == month_text)
                .and_then(|m| month_range(&m))
                .map(|(_, last)| view! { <LockSuggestion last /> })
        }}

        <section class="mt-6 max-w-3xl rounded-xl bg-white p-5 shadow-sm">
            <h2 class="font-semibold">"İçindekiler"</h2>
            {move || match reports.get() {
                None => view! { <p class="mt-2 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => {
                    view! { <LoadError message=format!("İçindekiler yüklenemedi: {}", error.message()) /> }
                        .into_any()
                }
                Some(Ok(catalog)) => {
                    let query = range
                        .get()
                        .map(|(first, last)| format!("?from={}&to={}", iso(first), iso(last)))
                        .unwrap_or_default();
                    let items: Vec<AnyView> = ACCOUNTANT_PACKAGE_REPORTS
                        .iter()
                        .map(|key| match catalog.iter().find(|r| r.key == *key) {
                            Some(info) => {
                                let (title, description) = (info.title.clone(), info.description.clone());
                                view! {
                                    <li>
                                        <A href=format!("/raporlar/{key}{query}") attr:class=LINK>{title}</A>
                                        <p class="text-slate-600">{description}</p>
                                    </li>
                                }
                                    .into_any()
                            }
                            // Kataloğda yoksa (izin) yalnızca anahtar; paket zaten izin ister.
                            None => view! { <li class="text-slate-500">{key.to_string()}</li> }.into_any(),
                        })
                        .collect();
                    view! {
                        <ol class="mt-2 list-decimal space-y-2 pl-5 text-sm">
                            <li>
                                <span class="font-medium">"Müşavir paketi"</span>
                                <p class="text-slate-600">"Firma, dönem ve sayfaların listesi."</p>
                            </li>
                            {items}
                        </ol>
                    }
                        .into_any()
                }
            }}
        </section>
    }
}

/// Paket indirildikten sonra: ayın son günü ve öncesini kilitleme önerisi.
#[component]
fn LockSuggestion(last: Date) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let allowed = can(Permission::PeriodLock);
    let settings = LocalResource::new(api::settings);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    // Ay bitmeden kilitlemek bugünün kayıtlarını da engeller: önce sorulur.
    let asking = RwSignal::new(false);
    let future = last > today();
    let lock = move || {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_month::set_period_lock(&PeriodLock {
                lock_date: Some(last),
            })
            .await
            {
                Ok(()) => {
                    asking.set(false);
                    settings.refetch();
                    toasts.show(format!(
                        "Dönem kilitlendi: {} ve öncesi.",
                        format::date(last)
                    ));
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    };
    view! {
        <section
            aria-label="Dönem kilidi önerisi"
            class="mt-6 max-w-3xl space-y-3 rounded-xl border border-amber-200 bg-amber-50 p-5"
        >
            <h2 class="font-semibold">"Dönem kilidi önerisi"</h2>
            <p class="text-sm text-slate-700">
                {format!(
                    "Paket müşavire verildiyse {} ve öncesini kilitleyin: o döneme yeni kayıt girilmez, \
                     kesilmiş belgeler iptal edilemez. Kilit sonradan kaldırılabilir; kaldırmak da kayda geçer.",
                    format::date(last)
                )}
            </p>
            {move || {
                let current = settings.get().and_then(Result::ok).map(|s| s.period_lock_date)?;
                Some(match current {
                    Some(lock) if lock >= last => view! {
                        <p class="text-sm font-medium text-emerald-800">
                            {format!("Dönem {} ve öncesi için kilitli.", format::date(lock))}
                        </p>
                    }
                        .into_any(),
                    _ if allowed.get() => view! {
                        <div class="flex flex-wrap items-center gap-3">
                            <button
                                type="button"
                                class=PRIMARY_BUTTON
                                disabled=move || busy.get()
                                on:click=move |_| if future { asking.set(true) } else { lock() }
                            >
                                {format!("{} ve öncesini kilitle", format::date(last))}
                            </button>
                            <Show when=move || asking.get()>
                                <Confirm
                                    question=format!(
                                        "Ay henüz bitmedi: kilit tarihi ({}) bugünden sonra. Kilitlenirse bugün dahil o güne kadar yeni kayıt girilemez (fatura kesilemez; tahsilat, ödeme ve masraf yazılamaz), belgeler iptal edilemez. Kilit \"KDV ve dönem kilidi\" sayfasından kaldırılabilir.",
                                        format::date(last)
                                    )
                                    confirm="Kilitle"
                                    busy=busy
                                    on_confirm=Callback::new(move |()| {
                                        asking.set(false);
                                        lock();
                                    })
                                    on_cancel=Callback::new(move |()| asking.set(false))
                                />
                            </Show>
                            <span class="text-sm text-slate-600">
                                {match current {
                                    Some(lock) => format!("Şu anki kilit: {}.", format::date(lock)),
                                    None => "Şu an dönem kilidi yok.".to_owned(),
                                }}
                            </span>
                        </div>
                    }
                        .into_any(),
                    _ => view! {
                        <p class="text-sm text-slate-600">"Kilidi yalnızca \"Dönem kilidi\" izni olan değiştirir."</p>
                    }
                        .into_any(),
                })
            }}
            <ErrorAlert message=error />
            <A href="/kdv" attr:class=format!("text-sm {LINK}")>"KDV ve dönem kilidi →"</A>
        </section>
    }
}
