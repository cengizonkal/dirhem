//! Alış ve stok ekranlarının ortak parçaları: tarih yardımcıları, cari seçici, durum rozeti,
//! belge ekleri, parti seçimi, SKT uyarısı.

use dirhem_api_types::{Attachment, DocumentStatus, LotStock, Party, Permission};
use dirhem_domain::format;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use time::{Date, Month};
use uuid::Uuid;

use crate::api::{self, ApiError, PartyRole};
use crate::api_buying;
use crate::ui::{Badge, INPUT, SECONDARY_BUTTON, Toasts, Tone, can};

/// İptal başlatan düğme ("İptal et"): kırmızı çerçeveli; asıl onay açılan bölümdedir.
pub const CANCEL_BUTTON: &str = "rounded-lg border border-red-300 bg-white px-4 py-2 text-sm font-medium text-red-700 hover:bg-red-50 disabled:opacity-60";

/// Kartın içindeki küçük işlem düğmesi ("Eşle", "Kesinleştir").
pub const SMALL_BUTTON: &str = "rounded-lg border border-slate-300 bg-white px-3 py-1.5 text-sm font-medium hover:bg-slate-50 disabled:opacity-60";

/// Beyaz kutu (sayfanın bir bölümü).
pub const SECTION: &str = "mt-4 rounded-xl bg-white p-4 shadow-sm";

/// Hata cevabının cümlesi: alan hataları varsa onlar, yoksa genel ileti.
pub fn failure_text(error: &ApiError) -> String {
    let detail = error
        .field_errors()
        .iter()
        .map(|e| e.message.clone())
        .collect::<Vec<_>>()
        .join(" ");
    if detail.is_empty() {
        error.message()
    } else {
        detail
    }
}

/// Formun altındaki hata kutusunun özeti: "3 yerde düzeltme gerekiyor." Her hata kendi alanının
/// altında yazar; kutu yalnız kaç yer olduğunu söyler.
pub fn fix_summary(count: usize) -> String {
    format!("{count} yerde düzeltme gerekiyor. Kırmızı yazıları okuyun.")
}

/// Hatası olan alanı `aria-invalid` ile işaretler: kutuya doğrudan yazılamayan seçicilerde
/// (ürün seçicinin arama kutusu). Hata kutusu (`ui::ErrorAlert`) ekranı bu alana kaydırır.
pub fn mark_invalid(input: NodeRef<html::Input>, error: Signal<Option<String>>) {
    Effect::new(move || {
        let invalid = if error.with(Option::is_some) {
            "true"
        } else {
            "false"
        };
        if let Some(element) = input.get() {
            let _ = element.set_attribute("aria-invalid", invalid);
        }
    });
}

/// Tarayıcının yerel saatine göre bugün.
pub fn today() -> Date {
    let now = js_sys::Date::new_0();
    let month = Month::try_from(now.get_month() as u8 + 1).unwrap_or(Month::January);
    Date::from_calendar_date(now.get_full_year() as i32, month, now.get_date() as u8)
        .unwrap_or(Date::MIN)
}

/// `<input type="date">` değeri: `2026-11-24`.
pub fn iso(date: Date) -> String {
    format!(
        "{:04}-{:02}-{:02}",
        date.year(),
        u8::from(date.month()),
        date.day()
    )
}

pub fn parse_iso(text: &str) -> Option<Date> {
    let mut parts = text.trim().splitn(3, '-');
    let (year, month, day) = (parts.next()?, parts.next()?, parts.next()?);
    let month = Month::try_from(month.parse::<u8>().ok()?).ok()?;
    Date::from_calendar_date(year.parse().ok()?, month, day.parse().ok()?).ok()
}

/// Adresin sorgu dizisindeki bir değer: `?dosya=…`. Kodlanmış değer çözülür (`?ara=K%C3%96` →
/// "KÖ").
pub fn query_param(name: &str) -> Option<String> {
    let search = web_sys::window()?.location().search().ok()?;
    search
        .trim_start_matches('?')
        .split('&')
        .filter_map(|pair| pair.split_once('='))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| {
            let value = value.replace('+', " ");
            js_sys::decode_uri_component(&value)
                .ok()
                .and_then(|decoded| decoded.as_string())
                .unwrap_or(value)
        })
}

/// Alış belgesinin durum rozeti.
pub fn document_badge(status: DocumentStatus) -> impl IntoView {
    let (text, tone) = match status {
        DocumentStatus::Draft => ("taslak", Tone::Warning),
        DocumentStatus::Posted => ("kesinleşti", Tone::Info),
        DocumentStatus::Cancelled => ("iptal", Tone::Neutral),
    };
    view! { <Badge text tone /> }
}

/// Seçili cari: kimlik ve ad.
#[derive(Clone, PartialEq)]
pub struct PartyChoice {
    pub id: Uuid,
    pub name: String,
    pub term_days: Option<u32>,
    pub currency: Option<dirhem_domain::Currency>,
}

impl PartyChoice {
    pub fn from_party(party: &Party) -> Self {
        Self {
            id: party.id,
            name: party.fields.name.clone(),
            term_days: party.fields.payment_term_days,
            currency: party.fields.default_currency,
        }
    }
}

/// Aramalı cari seçici (tedarikçi ya da müşteri). Aranan cari yoksa "Yeni cari aç" cari
/// formunu yeni sekmede açar: yarım belge kaybolmaz.
#[component]
pub fn PartyPicker(
    label: &'static str,
    role: PartyRole,
    selected: RwSignal<Option<PartyChoice>>,
    #[prop(optional)] on_pick: Option<Callback<Party>>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
) -> impl IntoView {
    let can_cards = can(Permission::CardWrite);
    let query = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    // Sonuçlar hangi arama metnine ait, onunla birlikte tutulur: Enter yeni sonuç gelmeden
    // basılırsa eski listeden seçim yapılmasın. Yüklenemeyen arama "bulunamadı" gibi
    // görünmesin diye hata da tutulur.
    let results = LocalResource::new(move || {
        let text = query.get();
        async move {
            if !open.get_untracked() {
                return (text, Ok(Vec::new()));
            }
            let list = api::parties(text.clone(), role, false)
                .await
                .map_err(|e| e.message());
            (text, list)
        }
    });
    let enter_pending = RwSignal::new(false);
    let pick = move |party: Party| {
        open.set(false);
        query.set(String::new());
        selected.set(Some(PartyChoice::from_party(&party)));
        if let Some(callback) = on_pick {
            callback.run(party);
        }
    };
    Effect::new(move |_| {
        if !enter_pending.get() {
            return;
        }
        if let Some((text, list)) = results.get()
            && text == query.get_untracked()
        {
            enter_pending.set(false);
            if let Some(first) = list.ok().and_then(|list| list.into_iter().next()) {
                pick(first);
            }
        }
    });
    view! {
        <div class="relative">
            <span class="text-sm font-medium text-slate-700">{label}</span>
            <input
                type="search"
                aria-label=label
                autocomplete="off"
                spellcheck="false"
                disabled=move || disabled.get()
                placeholder=move || {
                    selected.get().map_or_else(|| "Unvan ile arayın".to_owned(), |c| c.name)
                }
                prop:value=move || query.get()
                on:input=move |event| {
                    enter_pending.set(false);
                    open.set(true);
                    query.set(event_target_value(&event));
                }
                on:focus=move |_| {
                    open.set(true);
                    results.refetch();
                }
                on:blur=move |_| {
                    set_timeout(move || open.set(false), std::time::Duration::from_millis(150))
                }
                on:keydown=move |event: ev::KeyboardEvent| {
                    if event.key() == "Enter" {
                        event.prevent_default();
                        enter_pending.set(true);
                    }
                }
                aria-invalid=move || if error.with(Option::is_some) { "true" } else { "false" }
                class=move || {
                    format!(
                        "{INPUT} mt-1 {}",
                        if selected.with(Option::is_some) {
                            "placeholder:text-slate-900 placeholder:font-medium"
                        } else {
                            ""
                        },
                    )
                }
            />
            {move || error.get().map(|message| view! { <span class="block text-sm text-red-700">{message}</span> })}
            <Show when=move || open.get()>
                <ul class="absolute left-0 right-0 z-40 mt-1 max-h-64 overflow-y-auto rounded-lg border border-slate-200 bg-white py-1 text-sm shadow-lg">
                    {move || {
                        let list = match results.get().map(|(_, list)| list) {
                            None => Vec::new(),
                            Some(Err(message)) => {
                                return view! {
                                    <li role="alert" class="px-3 py-2 text-red-700">
                                        {format!("Cariler yüklenemedi: {message}")}
                                    </li>
                                }
                                    .into_any();
                            }
                            Some(Ok(list)) => list,
                        };
                        if list.is_empty() {
                            let text = query.get().trim().to_owned();
                            let missing = if text.is_empty() {
                                "Cari bulunamadı.".to_owned()
                            } else {
                                format!("\"{text}\" bulunamadı.")
                            };
                            // Bağlantıya basmak kutunun odağını almasın: liste kapanmadan açılsın.
                            return view! {
                                <li role="status" class="px-3 py-2">
                                    <p class="text-slate-700">{missing}</p>
                                    <Show when=move || can_cards.get()>
                                        <a
                                            href="/cariler/yeni"
                                            target="_blank"
                                            rel="noopener"
                                            class="mt-1 inline-block font-medium text-sky-800 hover:underline"
                                            on:mousedown=|event| event.prevent_default()
                                        >
                                            "Yeni cari aç"
                                        </a>
                                        <p class="mt-1 text-xs text-slate-500">
                                            "Cari formu yeni sekmede açılır; bu sayfa olduğu gibi kalır. Cariyi kaydedin, sonra burada yeniden arayın."
                                        </p>
                                    </Show>
                                </li>
                            }
                                .into_any();
                        }
                        list.into_iter()
                            .map(|party| {
                                let name = party.fields.name.clone();
                                view! {
                                    <li
                                        role="option"
                                        class="cursor-pointer px-3 py-2 hover:bg-sky-50"
                                        on:mousedown=move |event| {
                                            event.prevent_default();
                                            pick(party.clone());
                                        }
                                    >
                                        {name}
                                    </li>
                                }
                            })
                            .collect_view()
                            .into_any()
                    }}
                </ul>
            </Show>
        </div>
    }
}

/// Bir kaydın belge ekleri (fatura fotoğrafı, PDF): liste, açma ve yükleme.
#[component]
pub fn Attachments(entity_type: &'static str, entity_id: Uuid) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let list = RwSignal::new(Vec::<Attachment>::new());
    // Yüklenemeyen ek listesi "Ek yok." gibi görünmesin.
    let load_error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let reload = move || {
        spawn_local(async move {
            match api_buying::attachments(entity_type, entity_id).await {
                Ok(found) => {
                    load_error.set(None);
                    list.set(found);
                }
                Err(error) => load_error.set(Some(error.message())),
            }
        });
    };
    reload();
    let on_change = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let Some(files) = input.files() else { return };
        let mut chosen = Vec::new();
        for index in 0..files.length() {
            if let Some(file) = files.get(index) {
                chosen.push(file);
            }
        }
        input.set_value("");
        if chosen.is_empty() {
            return;
        }
        busy.set(true);
        spawn_local(async move {
            for file in chosen {
                let name = file.name();
                match api_buying::upload_attachment(Uuid::now_v7(), entity_type, entity_id, file)
                    .await
                {
                    Ok(_) => toasts.show(format!("Belge eklendi: {name}")),
                    Err(error) => toasts.show(format!("{name}: {}", error.message())),
                }
            }
            busy.set(false);
            reload();
        });
    };
    view! {
        <section class="rounded-xl bg-white p-4 shadow-sm">
            <div class="flex flex-wrap items-center justify-between gap-2">
                <div>
                    <h2 class="font-semibold">"Belge ekleri"</h2>
                    <p class="text-xs text-slate-500">"Fotoğraf ya da PDF, en çok 15 MB."</p>
                </div>
                <label class=format!("{SECONDARY_BUTTON} cursor-pointer")>
                    {move || if busy.get() { "Yükleniyor…" } else { "Belge ekle" }}
                    <input
                        type="file"
                        aria-label="Belge ekle"
                        accept="application/pdf,image/jpeg,image/png,image/webp,image/heic"
                        multiple
                        class="sr-only"
                        disabled=move || busy.get()
                        on:change=on_change
                    />
                </label>
            </div>
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {move || {
                    if let Some(message) = load_error.get() {
                        return view! {
                            <li role="alert" class="py-2 text-red-700">
                                {format!("Ekler yüklenemedi: {message}")}
                            </li>
                        }
                            .into_any();
                    }
                    let items = list.get();
                    if items.is_empty() {
                        return view! { <li class="py-2 text-slate-500">"Ek yok."</li> }.into_any();
                    }
                    items
                        .into_iter()
                        .map(|attachment| {
                            let size = format!("{} KB", attachment.size_bytes.div_ceil(1024));
                            view! {
                                <li class="flex flex-wrap items-center justify-between gap-2 py-2">
                                    <a
                                        href=api_buying::attachment_url(attachment.id)
                                        target="_blank"
                                        rel="noopener"
                                        class="font-medium text-sky-800 hover:underline"
                                    >
                                        {attachment.file_name}
                                    </a>
                                    <span class="text-xs text-slate-500">
                                        {format!("{size} · {} · {}", attachment.uploaded_at, attachment.uploaded_by)}
                                    </span>
                                </li>
                            }
                        })
                        .collect_view()
                        .into_any()
                }}
            </ul>
        </section>
    }
}

/// Üreticinin numarası her yerde aynı yazılır: "lot 123" (sözlük: `help_text.rs`).
pub fn lot_no_text(lot_no: &str) -> String {
    format!("lot {lot_no}")
}

/// Parti satırının adı (stok listesi, ürün sayfası): lot numarası varsa "lot 123", yoksa
/// "Parti".
pub fn lot_title(lot_no: Option<&str>) -> String {
    lot_no.map_or_else(|| "Parti".to_owned(), lot_no_text)
}

/// SKT uyarısı: rozet metni, rengi ve tarihin kırmızı yazılıp yazılmayacağı.
#[derive(Clone, Copy)]
pub struct ExpiryWarning {
    pub text: &'static str,
    pub tone: Tone,
    /// SKT geçmiş ya da en küçük eşiğin içinde: tarih kırmızı yazılır.
    pub urgent: bool,
}

/// Partinin SKT uyarısı. `thresholds` firma ayarındaki eşiklerdir, büyükten küçüğe (ör. 180,
/// 90): en küçüğün içi "SKT yakın", en büyüğün içi "SKT yaklaşıyor". Stok listesi ve ürün
/// sayfası aynı eşikleri ve aynı sözleri kullanır.
pub fn expiry_warning(days_left: Option<i32>, thresholds: &[u32]) -> Option<ExpiryWarning> {
    let days = days_left?;
    let within = |limit: Option<&u32>, default: u32| {
        days <= i32::try_from(limit.copied().unwrap_or(default)).unwrap_or(i32::MAX)
    };
    let (text, tone, urgent) = if days < 0 {
        ("SKT geçti", Tone::Warning, true)
    } else if within(thresholds.last(), 90) {
        ("SKT yakın", Tone::Warning, true)
    } else if within(thresholds.first(), 180) {
        ("SKT yaklaşıyor", Tone::Info, false)
    } else {
        return None;
    };
    Some(ExpiryWarning { text, tone, urgent })
}

/// SKT uyarı eşikleri firma ayarından (büyükten küçüğe); ayar gelene kadar 180 ve 90 gün.
pub fn expiry_thresholds() -> Signal<Vec<u32>> {
    let settings = LocalResource::new(api::settings);
    Signal::derive(move || {
        settings
            .get()
            .and_then(Result::ok)
            .map(|s| s.fields.expiry_warn_days)
            .filter(|days| !days.is_empty())
            .unwrap_or_else(|| vec![180, 90])
    })
}

/// Partinin seçimdeki kısa adı: "SKT 03.01.2027 · lot 123 · 6 adet".
pub fn lot_text(lot: &LotStock) -> String {
    let expiry = lot.expiry_date.map_or_else(
        || "SKT yok".to_owned(),
        |d| format!("SKT {}", format::date(d)),
    );
    let lot_no = lot
        .lot_no
        .as_deref()
        .map(|n| format!(" · {}", lot_no_text(n)))
        .unwrap_or_default();
    let expired = if lot.days_left.is_some_and(|d| d < 0) {
        " · SKT geçti"
    } else {
        ""
    };
    format!("{expiry}{lot_no} · {} adet{expired}", lot.quantity)
}

/// Ürün etiketi: "ad · marka · kod".
pub fn product_label(lot: &LotStock) -> String {
    match &lot.product_brand {
        Some(brand) => format!("{} · {} · {}", lot.product_name, brand, lot.product_code),
        None => format!("{} · {}", lot.product_name, lot.product_code),
    }
}
