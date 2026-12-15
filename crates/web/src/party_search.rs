//! Aramalı cari kutusu. Satış, alış ve para sayfalarının cari seçicileri bunu kullanır
//! (`sales_invoice::CustomerPicker`, `buying_ui::PartyPicker`, `money_ui::PartyPicker`).

use std::time::Duration;

use dirhem_api_types::{Party, Permission};
use leptos::ev;
use leptos::prelude::*;

use crate::api::{self, PartyRole};
use crate::ui::{INPUT, can};

/// Cari arama ve seçme. Aranan cari yoksa "Yeni müşteri aç" cari formunu yeni sekmede açar:
/// yarım belge kaybolmaz. Aranan unvan ve tür formda hazır gelir (`new_party_href`).
#[component]
pub fn PartySearch(
    label: &'static str,
    role: PartyRole,
    /// Seçili carinin adı: kutuda arama yokken görünür.
    #[prop(into)]
    chosen: Signal<Option<String>>,
    on_pick: Callback<Party>,
    #[prop(optional, into)] disabled: Signal<bool>,
    #[prop(optional, into)] error: Signal<Option<String>>,
    /// Kutu bir süzgeçtir (rapor, ekstre): yeni carinin kaydı olmaz, kısa yol çıkmaz.
    #[prop(optional)]
    filter: bool,
) -> impl IntoView {
    let can_cards = can(Permission::CardWrite);
    let query = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    // Sonuçlar hangi arama metnine ait, onunla birlikte tutulur: Enter yeni sonuç gelmeden
    // basılırsa eski listeden seçim yapılmasın. Yüklenemeyen arama "bulunamadı" gibi
    // görünmesin diye hata da tutulur. Kutu kapalıyken aranmaz (`None`).
    let results = LocalResource::new(move || {
        let text = query.get();
        async move {
            if !open.get_untracked() {
                return None;
            }
            let list = api::parties(text.clone(), role, false)
                .await
                .map_err(|e| e.message());
            Some((text, list))
        }
    });
    let enter_pending = RwSignal::new(false);
    let pick = move |party: Party| {
        open.set(false);
        query.set(String::new());
        on_pick.run(party);
    };
    Effect::new(move |_| {
        if !enter_pending.get() {
            return;
        }
        if let Some((text, list)) = results.get().flatten()
            && text == query.get_untracked()
        {
            enter_pending.set(false);
            if let Some(first) = list.ok().and_then(|list| list.into_iter().next()) {
                pick(first);
            }
        }
    });
    // Odak kutudan çıkınca liste kapanır. Klavyeyle "Yeni müşteri aç" bağlantısına geçilince
    // açık kalır.
    let close_soon = move |_: ev::FocusEvent| {
        set_timeout(
            move || {
                let on_link = document()
                    .active_element()
                    .is_some_and(|element| element.has_attribute("data-yeni-cari"));
                if !on_link {
                    open.set(false);
                }
            },
            Duration::from_millis(150),
        )
    };
    let missing = move |text: &str| {
        let text = text.trim().to_owned();
        let message = if text.is_empty() {
            format!("{} bulunamadı.", role_name(role))
        } else {
            format!("\"{text}\" bulunamadı.")
        };
        let href = new_party_href(&text, role);
        view! {
            <li role="status" class="px-3 py-2">
                <p class="text-slate-700">{message}</p>
                <Show when=move || !filter && can_cards.get()>
                    // Bağlantıya basmak kutunun odağını almasın: liste kapanmadan açılsın.
                    <a
                        href=href.clone()
                        target="_blank"
                        rel="noopener"
                        data-yeni-cari=""
                        class="mt-1 inline-block font-medium text-sky-800 hover:underline"
                        on:mousedown=|event| event.prevent_default()
                        on:blur=close_soon
                    >
                        {format!("Yeni {} aç", role_name(role).to_lowercase())}
                    </a>
                    <p class="mt-1 text-xs text-slate-500">
                        "Cari formu yeni sekmede açılır; bu sayfa olduğu gibi kalır. Cariyi kaydedin, sonra burada yeniden arayın."
                    </p>
                </Show>
            </li>
        }
    };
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
                    chosen.get().unwrap_or_else(|| "Unvan ya da vergi no ile arayın".to_owned())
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
                on:blur=close_soon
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
                        if chosen.with(Option::is_some) {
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
                        let searching = || {
                            view! { <li class="px-3 py-2 text-slate-500">"Aranıyor…"</li> }.into_any()
                        };
                        let Some((text, list)) = results.get().flatten() else {
                            return searching();
                        };
                        let list = match list {
                            Ok(list) => list,
                            Err(message) => {
                                return view! {
                                    <li role="alert" class="px-3 py-2 text-red-700">
                                        {format!("Cariler yüklenemedi: {message}")}
                                    </li>
                                }
                                    .into_any();
                            }
                        };
                        if list.is_empty() {
                            // Önceki aramanın boş sonucu yeni metin için "bulunamadı" demesin.
                            return if query.with(|q| *q == text) {
                                missing(&text).into_any()
                            } else {
                                searching()
                            };
                        }
                        list.into_iter()
                            .map(|party| {
                                let name = party.fields.name.clone();
                                let detail = party
                                    .fields
                                    .default_currency
                                    .map(|c| c.to_string())
                                    .unwrap_or_default();
                                view! {
                                    <li
                                        role="option"
                                        class="cursor-pointer px-3 py-2 hover:bg-sky-50"
                                        on:mousedown=move |event| {
                                            event.prevent_default();
                                            pick(party.clone());
                                        }
                                    >
                                        <span class="font-medium">{name}</span>
                                        <span class="ml-2 text-xs text-slate-500">{detail}</span>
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

fn role_name(role: PartyRole) -> &'static str {
    match role {
        PartyRole::All => "Cari",
        PartyRole::Customer => "Müşteri",
        PartyRole::Supplier => "Tedarikçi",
    }
}

/// Yeni cari formunun adresi: aranan metin unvana yazılır, tür işaretli gelir
/// (`parties::PartyForm`). Metinde harf yoksa vergi numarası ya da telefon aranmıştır; unvan
/// boş kalır.
fn new_party_href(text: &str, role: PartyRole) -> String {
    let mut query = Vec::new();
    if text.chars().any(char::is_alphabetic) {
        query.push(format!("unvan={}", js_sys::encode_uri_component(text)));
    }
    match role {
        PartyRole::All => {}
        PartyRole::Customer => query.push("tur=musteri".to_owned()),
        PartyRole::Supplier => query.push("tur=tedarikci".to_owned()),
    }
    if query.is_empty() {
        "/cariler/yeni".to_owned()
    } else {
        format!("/cariler/yeni?{}", query.join("&"))
    }
}
