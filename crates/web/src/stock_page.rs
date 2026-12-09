//! Parti ve stok listesi (salt okunur). Partiler alış, ithalat, üretim, sayım ve açılışla
//! oluşur (Faz 2); "Stok ekle" bu yolları gösteren sayfaya götürür (`stock_entry_page.rs`).

use dirhem_api_types::{LotStock, Permission};
use dirhem_domain::format;
use leptos::prelude::*;
use leptos_router::components::A;
use uuid::Uuid;

use crate::api;
use crate::buying_ui::{expiry_thresholds, expiry_warning, lot_title, query_param};
use crate::ui::{
    Badge, EmptyState, INPUT, LEAD, LoadError, NOTE_BOX, PRIMARY_BUTTON, SECONDARY_BUTTON,
    TABLE_BOX, TD, TH, THEAD, can,
};

/// `/stok`. Ürünün sayfasından gelince (`/stok?ara=<stok kodu>`) arama dolu açılır.
#[component]
pub fn StockPage() -> impl IntoView {
    let search = RwSignal::new(query_param("ara").unwrap_or_default());
    let include_empty = RwSignal::new(false);
    let lots = LocalResource::new(move || {
        let search = search.get();
        let include_empty = include_empty.get();
        async move { api::stock(search, include_empty).await }
    });
    // SKT uyarı eşikleri ayardan: büyükten küçüğe (ör. 180, 90).
    let thresholds = expiry_thresholds();
    // Maliyet yalnızca maliyeti görme izni olana gelir; izni olmayana sütun da gösterilmez.
    let show_cost = can(Permission::CostView);

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Stok durumu"</h1>
            // Stok elle değişmez; "Stok ekle" girişin yollarını gösterir (`stock_entry_page.rs`).
            <A href="/stok/giris" attr:class=PRIMARY_BUTTON>"Stok ekle"</A>
        </div>
        <p class=LEAD>
            "Partiler SKT'si en yakın olandan başlayarak sıralıdır; satışta da bu sırayla önerilir. \
             Partiler alış, ithalat, üretim, sayım ve açılışla oluşur; mal eklemek için \"Stok ekle\"."
        </p>
        <div class="mt-4 flex flex-wrap items-end gap-x-5 gap-y-2">
            // `FilterField` gibi etiketli; arama kutusu telefonda satırı doldursun diye genişliği
            // burada verilir.
            <label class="w-full max-w-sm text-sm text-slate-600">
                <span class="block text-xs">"Ürün"</span>
                <input
                    type="search"
                    placeholder="Ad, marka ya da stok kodu"
                    aria-label="Stokta ara"
                    autocomplete="off"
                    spellcheck="false"
                    bind:value=search
                    class=INPUT
                />
            </label>
            <label class="flex items-center gap-2 py-2 text-sm text-slate-700">
                <input
                    type="checkbox"
                    class="h-4 w-4 rounded border-slate-300"
                    prop:checked=move || include_empty.get()
                    on:change=move |event| include_empty.set(event_target_checked(&event))
                />
                "Biten partileri de göster"
            </label>
        </div>

        {move || {
            let list = match lots.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return if search.with(|s| s.trim().is_empty()) {
                    view! {
                        <EmptyState
                            text="Stokta parti yok."
                            hint="\"Stok ekle\" ile mal girin: alış faturası, üretim ya da faturasız giriş."
                        />
                    }
                        .into_any()
                } else {
                    view! {
                        <EmptyState text=format!("\"{}\" için parti bulunamadı.", search.get().trim())>
                            <button
                                type="button"
                                class=SECONDARY_BUTTON
                                on:click=move |_| search.set(String::new())
                            >
                                "Süzgeci temizle"
                            </button>
                        </EmptyState>
                    }
                        .into_any()
                };
            }
            let thresholds = thresholds.get();
            let show_cost = show_cost.get();
            view! {
                <div class=TABLE_BOX>
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=TH>"Ürün / parti"</th>
                                <th scope="col" class=TH>"SKT"</th>
                                <th scope="col" class=format!("{TH} hidden md:table-cell")>"Giriş"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Miktar"</th>
                                {show_cost
                                    .then(|| {
                                        view! {
                                            <th scope="col" class=format!("{TH} hidden text-right lg:table-cell")>
                                                "Birim maliyet"
                                            </th>
                                        }
                                    })}
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {group_by_product(list)
                                .into_iter()
                                .map(|(first, group)| {
                                    let total: u32 = group.iter().map(|l| l.quantity).sum();
                                    let label = match &first.product_brand {
                                        Some(brand) => {
                                            format!(
                                                "{} · {} · {}",
                                                first.product_name,
                                                brand,
                                                first.product_code,
                                            )
                                        }
                                        None => format!("{} · {}", first.product_name, first.product_code),
                                    };
                                    let thresholds = thresholds.clone();
                                    view! {
                                        // Ürün satırı parti satırlarıyla aynı sütunlara oturur: "Giriş"
                                        // sütunu dar ekranda gizlendiği için adı iki sütun kaplar.
                                        <tr class="bg-slate-50">
                                            <td colspan="2" class=format!("{TD} font-medium")>
                                                <A
                                                    href=format!("/urunler/{}", first.product_id)
                                                    attr:class="text-slate-900 hover:text-sky-800 hover:underline"
                                                >
                                                    {label}
                                                </A>
                                            </td>
                                            <td class="hidden md:table-cell"></td>
                                            <td class=format!("{TD} text-right font-medium tabular-nums")>
                                                {format::decimal(total.into(), 0)}
                                            </td>
                                            {show_cost.then(|| view! { <td class="hidden lg:table-cell"></td> })}
                                        </tr>
                                        {group
                                            .into_iter()
                                            .map(|lot| {
                                                view! { <LotRow lot thresholds=thresholds.clone() show_cost /> }
                                            })
                                            .collect_view()}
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

/// Sunucu partileri ürüne göre sıralı verir; ardışık aynı ürünler bir grup olur.
fn group_by_product(list: Vec<LotStock>) -> Vec<(LotStock, Vec<LotStock>)> {
    let mut groups: Vec<(LotStock, Vec<LotStock>)> = Vec::new();
    let mut current: Option<Uuid> = None;
    for lot in list {
        if current != Some(lot.product_id) {
            current = Some(lot.product_id);
            groups.push((lot.clone(), Vec::new()));
        }
        if let Some((_, group)) = groups.last_mut() {
            group.push(lot);
        }
    }
    groups
}

#[component]
fn LotRow(lot: LotStock, thresholds: Vec<u32>, show_cost: bool) -> impl IntoView {
    let expiry = lot
        .expiry_date
        .map(format::date)
        .unwrap_or_else(|| "—".to_owned());
    // Ürün sayfasıyla aynı eşikler ve sözler (`buying_ui::expiry_warning`).
    let warning = expiry_warning(lot.days_left, &thresholds);
    let urgent = warning.is_some_and(|w| w.urgent);
    // Listede iki basamak yeter; partinin tam maliyeti kaydındadır.
    let cost = lot.cost.as_ref().map(|cost| {
        format!(
            "{} {}{}",
            format::decimal(cost.unit_cost, 2),
            cost.currency,
            if cost.estimated { " (tahmini)" } else { "" }
        )
    });
    view! {
        <tr class="hover:bg-slate-50">
            <td class=format!("{TD} pl-8 text-slate-500")>{lot_title(lot.lot_no.as_deref())}</td>
            <td class=format!("{TD} whitespace-nowrap") class=("text-red-700", urgent)>
                {expiry}
                {warning.map(|w| view! { <Badge text=w.text tone=w.tone /> })}
            </td>
            <td class=format!("{TD} hidden md:table-cell")>{format::date(lot.received_on)}</td>
            <td class=format!("{TD} text-right tabular-nums")>{format::decimal(lot.quantity.into(), 0)}</td>
            {show_cost
                .then(|| {
                    view! {
                        <td class=format!("{TD} hidden text-right tabular-nums lg:table-cell")>
                            {cost.unwrap_or_else(|| "—".to_owned())}
                        </td>
                    }
                })}
        </tr>
    }
}
