//! Üst çubuktaki genel arama: fatura (numara, matbu numara), teklif, tahsilat ve ödeme
//! (numara), çek (çek numarası; tahsilatını açar), eski fatura, ürün ve cari.
//!
//! Klavye: `/` kutuya gider, ↑ ↓ sonuçlarda gezer, Enter açar, Esc kapatır.
//!
//! Kutu boşken "Son açılanlar" görünür (`recent.rs`): kullanıcının en son açtığı kayıtlar. Aynı
//! tuşlarla gezilir; kullanıcı yazmaya başlayınca yerini arama sonuçlarına bırakır.

use dirhem_api_types::SearchHit;
use leptos::ev;
use leptos::html;
use leptos::prelude::*;
use leptos_router::hooks::use_navigate;

use crate::api;
use crate::app::Session;
use crate::recent;

/// Sonuç listesindeki bir satır: gösterilecek metin ve gidilecek adres.
#[derive(Clone, PartialEq)]
struct Hit {
    label: String,
    detail: String,
    href: String,
}

fn hits(list: Vec<SearchHit>, base: &str) -> impl Iterator<Item = Hit> + '_ {
    list.into_iter().map(move |hit| Hit {
        href: format!("{base}/{}", hit.id),
        label: hit.label,
        detail: hit.detail,
    })
}

#[component]
pub fn GlobalSearch() -> impl IntoView {
    let query = RwSignal::new(String::new());
    let open = RwSignal::new(false);
    let selected = RwSignal::new(0_usize);
    let input = NodeRef::<html::Input>::new();
    // "Son açılanlar": kutu odak alınca okunur (liste başka sekmede de değişmiş olabilir).
    let session = expect_context::<Session>();
    let recents = RwSignal::new(Vec::<Hit>::new());
    let load_recents = move || {
        let username = session
            .user
            .with_untracked(|user| user.as_ref().map(|u| u.username.clone()));
        let here = window().location().pathname().unwrap_or_default();
        recents.set(
            username
                .map(|username| recent::list(&username))
                .unwrap_or_default()
                .into_iter()
                // Açık sayfanın kendisi listede yer tutmaz.
                .filter(|entry| entry.href != here)
                .map(|entry| Hit {
                    label: entry.title,
                    detail: entry.kind,
                    href: entry.href,
                })
                .collect(),
        );
    };
    let blank = move || query.with(|q| q.trim().is_empty());
    // Sonuç, ait olduğu aramayla birlikte tutulur: hızlı yazılıp Enter'a basılınca önceki
    // aramanın sonucu açılmasın. Başarısız arama hata olarak tutulur: "sonuç yok" sanılmasın.
    let results = LocalResource::new(move || {
        let text = query.get();
        async move {
            if text.trim().chars().count() < 2 {
                return (text, Ok(Vec::new()));
            }
            let found = match api::search(text.clone()).await {
                Ok(found) => Ok(hits(found.invoices, "/satis")
                    .chain(hits(found.quotes, "/teklifler"))
                    .chain(hits(found.payments, "/odeme"))
                    .chain(hits(found.cheques, "/odeme"))
                    .chain(hits(found.legacy_invoices, "/eski-faturalar"))
                    .chain(hits(found.products, "/urunler"))
                    .chain(hits(found.parties, "/cariler"))
                    .collect::<Vec<Hit>>()),
                Err(error) => Err(error.message()),
            };
            (text, found)
        }
    });
    // Gösterilen liste (yeni sonuç gelene kadar bir önceki kalabilir). Kutu boşken son açılanlar.
    let list = move || {
        if blank() {
            return recents.get();
        }
        results
            .get()
            .and_then(|(_, found)| found.ok())
            .unwrap_or_default()
    };
    // Son aramanın hatası; arama yapılabildiyse `None`.
    let failure = move || results.get().and_then(|(_, found)| found.err());
    // Yalnızca kutudaki metne ait sonuç (başarısız aramada boş). Kutu boşken son açılanlar.
    let fresh = move || {
        if blank() {
            return Some(recents.get());
        }
        results
            .get()
            .filter(|(text, _)| query.with(|q| q == text))
            .map(|(_, found)| found.unwrap_or_default())
    };
    // Sonuç gelmeden Enter'a basıldıysa, sonuç gelince ilk satır açılır.
    let enter_pending = RwSignal::new(false);

    // "/" her yerden arama kutusuna götürür (yazı yazılan bir alanda değilken).
    let handle = window_event_listener(ev::keydown, move |event| {
        if event.key() != "/" || event.ctrl_key() || event.meta_key() || event.alt_key() {
            return;
        }
        let typing = document()
            .active_element()
            .map(|el| matches!(el.tag_name().as_str(), "INPUT" | "TEXTAREA" | "SELECT"))
            .unwrap_or(false);
        if !typing && let Some(input) = input.get() {
            event.prevent_default();
            let _ = input.focus();
        }
    });
    on_cleanup(move || handle.remove());

    let navigate = use_navigate();
    let go = move |hit: Hit| {
        open.set(false);
        query.set(String::new());
        if let Some(input) = input.get() {
            let _ = input.blur();
        }
        navigate(&hit.href, Default::default());
    };
    let go_later = go.clone();
    Effect::new(move || {
        if enter_pending.get()
            && let Some(items) = fresh()
        {
            enter_pending.set(false);
            if let Some(hit) = items.into_iter().next() {
                go_later(hit);
            }
        }
    });
    let go_key = go.clone();
    let on_key = move |event: ev::KeyboardEvent| {
        let count = list().len();
        match event.key().as_str() {
            "ArrowDown" if count > 0 => {
                event.prevent_default();
                open.set(true);
                selected.update(|i| *i = (*i + 1) % count);
            }
            "ArrowUp" if count > 0 => {
                event.prevent_default();
                selected.update(|i| *i = (*i + count - 1) % count);
            }
            "Enter" => {
                event.prevent_default();
                match fresh() {
                    Some(items) => {
                        if let Some(hit) = items.get(selected.get_untracked()).cloned() {
                            go_key(hit);
                        }
                    }
                    None => enter_pending.set(true),
                }
            }
            "Escape" => {
                open.set(false);
                if let Some(input) = input.get() {
                    let _ = input.blur();
                }
            }
            _ => {}
        }
    };

    view! {
        <div class="relative w-full max-w-xs">
            <input
                type="search"
                node_ref=input
                placeholder="Ara ( / )"
                aria-label="Genel arama"
                autocomplete="off"
                spellcheck="false"
                role="combobox"
                aria-expanded=move || if open.get() && !list().is_empty() { "true" } else { "false" }
                prop:value=move || query.get()
                on:input=move |event| {
                    enter_pending.set(false);
                    query.set(event_target_value(&event));
                    selected.set(0);
                    open.set(true);
                }
                on:focus=move |_| {
                    load_recents();
                    selected.set(0);
                    open.set(true);
                }
                // Tıklama sonuca ulaşsın diye kapanma biraz bekler.
                on:blur=move |_| {
                    set_timeout(move || open.set(false), std::time::Duration::from_millis(150))
                }
                on:keydown=on_key
                class="block w-full rounded-lg border border-slate-300 bg-slate-50 px-3 py-1.5 text-sm outline-none focus:border-sky-600 focus:bg-white focus:ring-2 focus:ring-sky-600"
            />
            <Show when=move || {
                open.get()
                    && (query.with(|q| q.trim().chars().count() >= 2)
                        || (blank() && recents.with(|list| !list.is_empty())))
            }>
                <ul
                    role="listbox"
                    aria-label=move || if blank() { "Son açılanlar" } else { "Arama sonuçları" }
                    class="absolute left-0 right-0 z-50 mt-1 max-h-80 overflow-y-auto rounded-lg border border-slate-200 bg-white py-1 text-sm shadow-lg"
                >
                    <Show when=blank>
                        <li role="presentation" class="px-3 pb-1 pt-1.5 text-xs font-medium text-slate-600">
                            "Son açılanlar"
                        </li>
                    </Show>
                    {
                        let go = go.clone();
                        move || {
                            let items = list();
                            if items.is_empty() {
                                if results.get().is_none() {
                                    return view! { <li class="px-3 py-2 text-slate-500">"Aranıyor…"</li> }
                                        .into_any();
                                }
                                if let Some(message) = failure() {
                                    return view! {
                                        <li role="alert" class="px-3 py-2 text-red-700">
                                            {format!("Arama yapılamadı: {message}")}
                                        </li>
                                    }
                                        .into_any();
                                }
                                return view! {
                                    <li class="px-3 py-2 text-slate-500">
                                        "Sonuç yok. Numarayı, adı ya da kodu başka biçimde yazmayı deneyin."
                                    </li>
                                }
                                    .into_any();
                            }
                            items
                                .into_iter()
                                .enumerate()
                                .map(|(index, hit)| {
                                    let go = go.clone();
                                    let target = hit.clone();
                                    view! {
                                        <li
                                            role="option"
                                            aria-selected=move || {
                                                if selected.get() == index { "true" } else { "false" }
                                            }
                                            class="cursor-pointer px-3 py-2 aria-selected:bg-sky-50"
                                            on:mousedown=move |event| {
                                                event.prevent_default();
                                                go(target.clone());
                                            }
                                            on:mouseenter=move |_| selected.set(index)
                                        >
                                            <span class="block font-medium">{hit.label}</span>
                                            <span class="block text-xs text-slate-500">{hit.detail}</span>
                                        </li>
                                    }
                                })
                                .collect_view()
                                .into_any()
                        }
                    }
                </ul>
            </Show>
        </div>
    }
}
