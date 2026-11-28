//! Üretim girişi (PLAN.md 6.7; Faz 3 3.5): ürün, miktar, SKT ve maliyet; yeni parti açılır.
//! Kullanılan malzeme seçilirse o partiler stoktan düşer ve maliyet onlardan hesaplanır;
//! seçilmezse birim maliyet elle girilir.
//!
//! `/uretim` kartlarla liste, `/uretim/yeni` giriş formu, `/uretim/{id}` girişin sayfası
//! (ayrıntı, iptal, geçmiş). Pencere (modal) yok.

use std::collections::HashMap;

use dirhem_api_types::{
    DocumentStatus, LotStock, ManualCost, Permission, Product, ProductionEntry, ProductionInput,
    ProductionMaterial,
};
use dirhem_domain::{Currency, format};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::{use_location, use_navigate};
use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use crate::api;
use crate::api_ops;
use crate::buying_ui::{
    CANCEL_BUTTON, SECTION, SMALL_BUTTON, document_badge, failure_text, fix_summary, iso, lot_text,
    mark_invalid, parse_iso, product_label, today,
};
use crate::history::CardHistory;
use crate::money_ui::{CurrencySelect, ReasonPanel};
use crate::sales_invoice::ProductPicker;
use crate::ui::{
    ACTION_BAR, CARD_LINK, CARD_LIST, ClientErrors, ConfirmButton, EmptyState, ErrorAlert, Field,
    FormErrors, INPUT, LEAD, LIST_CARD, LoadError, NOTE_BOX, PRIMARY_BUTTON, PageHeader,
    SECONDARY_BUTTON, Toasts, Unsaved, UnsavedGuard, can, sized_input,
};

/// Listenin adresi.
const LIST: &str = "/uretim";

/// Tam sayı (boşsa yok).
fn whole(text: &str) -> Option<u32> {
    let value = format::parse_decimal(text).ok()?;
    value
        .fract()
        .is_zero()
        .then(|| u32::try_from(value).ok())
        .flatten()
}

fn product_name(product: &Product) -> String {
    let f = &product.fields;
    match &f.brand {
        Some(brand) => format!("{} · {} · {}", f.name, brand, f.code),
        None => format!("{} · {}", f.name, f.code),
    }
}

/// "SKT 03.01.2027" ya da "SKT yok".
fn expiry_text(date: Option<time::Date>) -> String {
    date.map_or_else(
        || "SKT yok".to_owned(),
        |d| format!("SKT {}", format::date(d)),
    )
}

// ---------------------------------------------------------------------------
// Liste
// ---------------------------------------------------------------------------

/// `/uretim`: girişler kart olarak dizilir; kartın tamamı girişin sayfasını açar.
#[component]
pub fn ProductionPage() -> impl IntoView {
    let show_cost = can(Permission::CostView);
    let entries = LocalResource::new(api_ops::production_entries);
    let navigate = use_navigate();
    let open_new = Callback::new(move |()| navigate("/uretim/yeni", Default::default()));
    let reload = Callback::new(move |()| entries.refetch());
    view! {
        <PageHeader
            title="Üretim"
            lead="Üretilen mal yeni bir parti olarak stoğa girer. Kullanılan malzemeyi seçerseniz o partiler stoktan düşer ve maliyet onlardan hesaplanır; seçmezseniz birim maliyeti elle girersiniz."
            action="Yeni üretim"
            show_action=true
            on_action=open_new
        />
        {move || {
            let list = match entries.get() {
                None => return view! { <p class=NOTE_BOX>"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => return view! { <LoadError message=error.message() /> }.into_any(),
                Some(Ok(list)) => list,
            };
            if list.is_empty() {
                return view! {
                    <EmptyState
                        text="Henüz üretim girişi yok."
                        hint="\"Yeni üretim\" ile üretilen malı stoğa alın."
                    />
                }
                    .into_any();
            }
            view! {
                <ul class=CARD_LIST aria-label="Üretim girişleri">
                    {list
                        .into_iter()
                        .map(|entry| view! { <EntryCard entry show_cost on_changed=reload /> })
                        .collect_view()}
                </ul>
            }
                .into_any()
        }}
    }
}

/// Kullanılan malzemenin kısa yazımı: "2 × ürün; 1 × ürün" ya da elle maliyet.
fn materials_text(entry: &ProductionEntry) -> String {
    if entry.manual {
        "Malzeme düşülmedi; maliyet elle girildi".to_owned()
    } else {
        let list = entry
            .materials
            .iter()
            .map(|m| format!("{} × {}", m.material.quantity, m.product))
            .collect::<Vec<_>>()
            .join("; ");
        format!("Malzeme: {list}")
    }
}

/// Listedeki giriş: solda ürün, durum, tarih ve malzeme; sağda miktar ve maliyet. Taslakta
/// (kaydedilmiş ama kesinleşmemiş giriş) altta "Kesinleştir" ve "Sil".
#[component]
fn EntryCard(
    entry: ProductionEntry,
    show_cost: Signal<bool>,
    on_changed: Callback<()>,
) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let id = entry.id;
    let draft = entry.status == DocumentStatus::Draft;
    let cancelled = entry.status == DocumentStatus::Cancelled;
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let post_draft = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_ops::post_production(id).await {
                Ok(_) => {
                    toasts.show("Üretim kesinleşti; yeni parti stokta.");
                    on_changed.run(());
                }
                Err(failure) => error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    };
    let delete_draft = Callback::new(move |()| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_ops::delete_production(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    on_changed.run(());
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    let details = format!(
        "{} · {}",
        format::date(entry.produced_on),
        expiry_text(entry.expiry_date)
    );
    // Partinin TL ve EUR maliyeti kesinleşirken (o günün kuruyla, malzemelerden) hesaplanır;
    // taslakta gösterilmez.
    let cost = entry
        .cost
        .as_ref()
        .filter(|_| !draft)
        .map(|c| format!("birim maliyet {} EUR", format::decimal(c.unit_cost_eur, 2)));
    let materials = materials_text(&entry);
    view! {
        <li class=LIST_CARD class=("opacity-60", cancelled)>
            <div class="min-w-0 flex-1 basis-64 break-words">
                <A href=format!("/uretim/{id}") attr:class=CARD_LINK>{entry.product}</A>
                {document_badge(entry.status)}
                <p class="mt-0.5 text-sm text-slate-700">{details}</p>
                <p class="mt-0.5 text-xs text-slate-500">{materials}</p>
            </div>
            <div class="ml-auto text-right">
                <p class="whitespace-nowrap font-semibold tabular-nums">
                    {format!("{} adet", entry.quantity)}
                </p>
                <Show when=move || show_cost.get()>
                    <p class="whitespace-nowrap text-xs text-slate-500 tabular-nums">{cost.clone()}</p>
                </Show>
            </div>
            {draft
                .then(|| {
                    view! {
                        <div class="relative z-10 w-full basis-full">
                            <p class="text-sm text-amber-900">
                                "Kaydedildi ama kesinleşmedi: parti henüz stoğa girmedi. \"Kesinleştir\" ile stoğa alın ya da taslağı silin."
                            </p>
                            {move || error.get().map(|message| view! {
                                <p role="alert" class="mt-1 text-sm text-red-700">{message}</p>
                            })}
                            <div class="mt-2 flex flex-wrap items-center justify-end gap-2">
                                <ConfirmButton
                                    label="Sil"
                                    question="Bu üretim taslağı silinecek. Kesinleşmediği için stoğa etkisi yok."
                                    class=SMALL_BUTTON
                                    danger=true
                                    disabled=busy
                                    on_confirm=delete_draft
                                />
                                <button
                                    type="button"
                                    class=SMALL_BUTTON
                                    disabled=move || busy.get()
                                    on:click=post_draft
                                >
                                    "Kesinleştir"
                                </button>
                            </div>
                        </div>
                    }
                })}
        </li>
    }
}

// ---------------------------------------------------------------------------
// Sayfa: yeni giriş ya da var olan giriş
// ---------------------------------------------------------------------------

/// `/uretim/yeni` ya da `/uretim/{id}`. Adres yalnızca `/uretim/` ile başlıyorsa okunur.
#[component]
pub fn ProductionEntryPage() -> impl IntoView {
    let location = use_location();
    let key = Memo::new(move |_| {
        location.pathname.with(|path| {
            path.strip_prefix("/uretim/")
                .map(|rest| rest.trim_end_matches('/').to_owned())
        })
    });
    move || match key.get() {
        None => ().into_any(),
        Some(key) if key == "yeni" => view! { <ProductionForm /> }.into_any(),
        Some(key) => match key.parse::<Uuid>() {
            Ok(id) => view! { <EntryLoader id /> }.into_any(),
            Err(_) => {
                view! { <p class="text-slate-600">"Üretim girişi bulunamadı."</p> }.into_any()
            }
        },
    }
}

/// `/uretim/yeni`: üretim formu. Kaydedince giriş hemen kesinleşir ve listeye dönülür.
#[component]
fn ProductionForm() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let unsaved = expect_context::<Unsaved>();
    let show_cost = can(Permission::CostView);
    let produced_on = RwSignal::new(iso(today()));
    let product = RwSignal::new(None::<Product>);
    let quantity = RwSignal::new(String::new());
    let expiry = RwSignal::new(String::new());
    let with_materials = RwSignal::new(true);
    let lots = RwSignal::new(Vec::<LotStock>::new());
    let used = RwSignal::new(HashMap::<Uuid, String>::new());
    let currency = RwSignal::new(Currency::Eur);
    let unit_cost = RwSignal::new(String::new());
    let notes = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    // Malzeme partisinin adet kutusunun hatası (partiye göre).
    let material_errors = RwSignal::new(HashMap::<Uuid, String>::new());
    let busy = RwSignal::new(false);
    let product_ref = NodeRef::<html::Input>::new();
    let material_ref = NodeRef::<html::Input>::new();
    mark_invalid(product_ref, errors.get("product_id"));
    mark_invalid(material_ref, errors.get("materials"));
    // Kimlik form açılırken bir kez üretilir: yeniden denemede aynı kayıt güncellenir.
    let id = Uuid::now_v7();
    let pick_product = Callback::new(move |chosen: Vec<Product>| {
        if let Some(first) = chosen.into_iter().next() {
            product.set(Some(first));
            unsaved.dirty.set(true);
        }
    });
    let add_materials = Callback::new(move |chosen: Vec<Product>| {
        for item in chosen {
            let name = product_name(&item);
            spawn_local(async move {
                match api::product_lots(item.id).await {
                    Ok(found) if found.is_empty() => {
                        error.set(Some(format!("{name}: stokta partisi yok.")));
                    }
                    Ok(found) => {
                        error.set(None);
                        lots.update(|list| {
                            for lot in found {
                                if !list.iter().any(|l| l.lot_id == lot.lot_id) {
                                    list.push(lot);
                                }
                            }
                        });
                    }
                    Err(failure) => {
                        error.set(Some(format!(
                            "{name}: partiler yüklenemedi. {}",
                            failure.message()
                        )));
                    }
                }
            });
        }
    });
    // Seçilen malzemelerden maliyet önizlemesi (yalnızca maliyeti görene): toplam ÷ miktar.
    let preview = move || {
        let produced = whole(&quantity.get()).filter(|q| *q > 0)?;
        let used = used.get();
        let mut total = Decimal::ZERO;
        let mut any = false;
        for lot in lots.get() {
            let Some(qty) = used
                .get(&lot.lot_id)
                .and_then(|t| whole(t))
                .filter(|q| *q > 0)
            else {
                continue;
            };
            total += lot.cost.as_ref()?.unit_cost_eur * Decimal::from(qty);
            any = true;
        }
        any.then(|| {
            let unit = (total / Decimal::from(produced))
                .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
            format!(
                "Malzeme maliyeti {} EUR · birim maliyet yaklaşık {} EUR",
                format::decimal(total, 2),
                format::unit_price(unit)
            )
        })
    };
    // Formu okur: her sorun kendi alanının altında, hepsi birden; alttaki kutu kaç yerde
    // düzeltme gerektiğini söyler.
    let submit = move |_| {
        if busy.get_untracked() {
            return;
        }
        error.set(None);
        let mut client = ClientErrors::default();
        let mut lot_problems = HashMap::new();
        let date = parse_iso(&produced_on.get_untracked());
        if date.is_none() {
            client.add("produced_on", "Üretim tarihini yazın.");
        }
        let chosen = product.get_untracked();
        if chosen.is_none() {
            client.add("product_id", "Üretilen ürünü seçin.");
        }
        let quantity_text = quantity.get_untracked();
        let qty = whole(&quantity_text).filter(|q| *q > 0);
        if quantity_text.trim().is_empty() {
            client.add("quantity", "Üretilen miktarı yazın. Örnek: 30");
        } else if qty.is_none() {
            client.add("quantity", "Artı bir tam sayı yazın. Örnek: 30");
        }
        let expiry_date = parse_iso(&expiry.get_untracked());
        if chosen.as_ref().is_some_and(|p| p.fields.expiry_tracked) && expiry_date.is_none() {
            client.add("expiry_date", "Bu ürünün SKT'si izleniyor: SKT'yi yazın.");
        }
        let (materials, manual_cost) = if with_materials.get_untracked() {
            let mut materials = Vec::new();
            let stock = lots.get_untracked();
            for (lot_id, text) in used.get_untracked() {
                if text.trim().is_empty() {
                    continue;
                }
                let on_hand = stock
                    .iter()
                    .find(|l| l.lot_id == lot_id)
                    .map(|l| l.quantity);
                match whole(&text).filter(|q| *q > 0) {
                    Some(quantity) if on_hand.is_some_and(|n| quantity > n) => {
                        lot_problems.insert(
                            lot_id,
                            format!("Partide {} adet var.", on_hand.unwrap_or_default()),
                        );
                    }
                    Some(quantity) => materials.push(ProductionMaterial { lot_id, quantity }),
                    None => {
                        lot_problems.insert(lot_id, "Artı bir tam sayı yazın.".to_owned());
                    }
                }
            }
            if materials.is_empty() && lot_problems.is_empty() {
                client.add(
                    "materials",
                    "Kullanılan malzemenin partisinden adet yazın ya da \"Maliyeti elle gir\"i seçin.",
                );
            }
            (materials, None)
        } else {
            let text = unit_cost.get_untracked();
            if text.trim().is_empty() {
                client.add("manual_cost", "Birim maliyeti yazın. Örnek: 12,50");
            }
            let cost = client.decimal("manual_cost", &text);
            (
                Vec::new(),
                cost.map(|cost| ManualCost {
                    currency: currency.get_untracked(),
                    unit_cost: cost,
                }),
            )
        };
        let problems = client.0.len() + lot_problems.len();
        errors.set(client.0);
        material_errors.set(lot_problems);
        let (Some(date), Some(chosen), Some(qty), 0) = (date, chosen, qty, problems) else {
            error.set(Some(fix_summary(problems.max(1))));
            return;
        };
        let text = notes.get_untracked();
        let input = ProductionInput {
            produced_on: date,
            product_id: chosen.id,
            quantity: qty,
            expiry_date,
            materials,
            manual_cost,
            notes: (!text.trim().is_empty()).then(|| text.trim().to_owned()),
        };
        // Sunucunun malzeme hatası gönderilen sıradaki partiye aittir ("materials[2]").
        let sent: Vec<Uuid> = input.materials.iter().map(|m| m.lot_id).collect();
        let show_failure = move |failure: &api::ApiError| {
            let mut fields = Vec::new();
            let mut lot_problems = HashMap::new();
            for item in failure.field_errors() {
                let lot = item
                    .field
                    .strip_prefix("materials[")
                    .and_then(|rest| rest.strip_suffix(']'))
                    .and_then(|n| n.parse::<usize>().ok())
                    .and_then(|index| sent.get(index).copied());
                match lot {
                    Some(lot_id) => {
                        lot_problems.insert(lot_id, item.message.clone());
                    }
                    None => fields.push(item.clone()),
                }
            }
            let placed = fields.len() + lot_problems.len();
            errors.set(fields);
            material_errors.set(lot_problems);
            if placed > 0 {
                fix_summary(placed)
            } else {
                failure_text(failure)
            }
        };
        busy.set(true);
        let navigate = navigate.clone();
        spawn_local(async move {
            if let Err(failure) = api_ops::save_production(id, &input).await {
                error.set(Some(show_failure(&failure)));
                busy.set(false);
                return;
            }
            match api_ops::post_production(id).await {
                Ok(_) => {
                    unsaved.dirty.set(false);
                    toasts.show("Üretim kaydedildi; yeni parti stokta.");
                    navigate(LIST, Default::default());
                }
                // Kayıt alındı ama kesinleşmedi: ne olduğu söylenir, aynı form yeniden denenir.
                Err(failure) => error.set(Some(format!(
                    "Üretim taslak olarak kaydedildi ama stoğa alınamadı: {} Düzeltip yeniden \"Kaydet ve stoğa al\"a basın; taslak, listede de durur.",
                    show_failure(&failure)
                ))),
            }
            busy.set(false);
        });
    };
    view! {
        <UnsavedGuard>
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Yeni üretim"</h1>
            <A href=LIST attr:class="text-sm text-sky-800 hover:underline">"← Üretim"</A>
        </div>
        <p class=LEAD>
            "Üretilen mal yeni bir parti olarak stoğa girer. Reçete tutulmaz: kullanılan malzemeyi her üretimde siz seçersiniz."
        </p>
        <section class=format!("{SECTION} grid gap-4 text-sm sm:grid-cols-2")>
            <Field label="Üretim tarihi" error=errors.get("produced_on")>
                <input
                    type="date"
                    bind:value=produced_on
                    aria-invalid=errors.invalid("produced_on")
                    class=INPUT
                />
            </Field>
            <div>
                <span class="text-sm font-medium text-slate-700">"Üretilen ürün"</span>
                {move || match product.get() {
                    Some(chosen) => view! {
                        <div class="mt-1 flex items-center justify-between gap-2 rounded-lg border border-slate-200 px-3 py-2">
                            <span class="min-w-0 break-words font-medium">{product_name(&chosen)}</span>
                            <button
                                type="button"
                                class="text-xs text-sky-800 hover:underline"
                                on:click=move |_| {
                                    product.set(None);
                                    unsaved.dirty.set(true);
                                }
                            >
                                "Değiştir"
                            </button>
                        </div>
                    }.into_any(),
                    None => view! { <ProductPicker input_ref=product_ref disabled=false single=true hide_price=true on_add=pick_product /> }.into_any(),
                }}
                {move || errors.get("product_id").get().map(|message| view! {
                    <span class="block text-sm text-red-700">{message}</span>
                })}
            </div>
            <Field label="Üretilen miktar (adet)" error=errors.get("quantity")>
                <input
                    type="text"
                    inputmode="numeric"
                    aria-label="Üretilen miktar"
                    bind:value=quantity
                    aria-invalid=errors.invalid("quantity")
                    class=format!("{INPUT} text-right tabular-nums")
                />
            </Field>
            <Field label="SKT" error=errors.get("expiry_date") hint="SKT takibi olan üründe zorunlu">
                <input
                    type="date"
                    aria-label="SKT"
                    bind:value=expiry
                    aria-invalid=errors.invalid("expiry_date")
                    class=INPUT
                />
            </Field>
        </section>
        <section class=format!("{SECTION} text-sm") aria-label="Maliyet">
            <fieldset class="space-y-3">
                <legend class="text-base font-semibold">"Maliyet"</legend>
                <div class="flex flex-wrap gap-x-6 gap-y-2">
                    <label class="flex items-center gap-2">
                        <input type="radio" name="cost" prop:checked=move || with_materials.get() on:change=move |_| with_materials.set(true) />
                        "Malzeme stoktan düşülsün"
                    </label>
                    <label class="flex items-center gap-2">
                        <input type="radio" name="cost" prop:checked=move || !with_materials.get() on:change=move |_| with_materials.set(false) />
                        "Maliyeti elle gir"
                    </label>
                </div>
                <Show
                    when=move || with_materials.get()
                    fallback=move || view! {
                        <div class="grid gap-3 sm:grid-cols-2">
                            <CurrencySelect label="Para birimi" selected=currency />
                            <Field label="Birim maliyet" error=errors.get("manual_cost")>
                                <input
                                    type="text"
                                    inputmode="decimal"
                                    aria-label="Birim maliyet"
                                    bind:value=unit_cost
                                    aria-invalid=errors.invalid("manual_cost")
                                    class=format!("{INPUT} text-right tabular-nums")
                                    placeholder="0,00"
                                />
                            </Field>
                        </div>
                    }
                >
                    <p class="text-xs text-slate-500">"Kullanılan malzemenin ürününü arayın; partilerinden kaç adet kullanıldığını yazın."</p>
                    <ProductPicker input_ref=material_ref disabled=false hide_price=true on_add=add_materials />
                    {move || errors.get("materials").get().map(|message| view! {
                        <span class="block text-sm text-red-700">{message}</span>
                    })}
                    <ul class="divide-y divide-slate-100">
                        {move || lots.get().into_iter().map(|lot| {
                            let lot_id = lot.lot_id;
                            let lot_error = move || material_errors.with(|e| e.get(&lot_id).cloned());
                            view! {
                                <li class="flex flex-wrap items-center justify-between gap-2 py-2">
                                    <span class="min-w-0 break-words">
                                        <span class="font-medium">{product_label(&lot)}</span>
                                        <span class="block text-xs text-slate-500">{lot_text(&lot)}</span>
                                    </span>
                                    <span class="ml-auto text-right">
                                        <input
                                            type="text"
                                            inputmode="numeric"
                                            aria-label=format!("Kullanılan: {} · {}", product_label(&lot), lot_text(&lot))
                                            placeholder="adet"
                                            prop:value=move || used.with(|u| u.get(&lot_id).cloned().unwrap_or_default())
                                            on:input=move |event| {
                                                let value = event_target_value(&event);
                                                used.update(|u| { u.insert(lot_id, value); });
                                            }
                                            aria-invalid=move || if lot_error().is_some() { "true" } else { "false" }
                                            class=sized_input("w-24 text-right tabular-nums")
                                        />
                                        {move || lot_error().map(|message| view! {
                                            <span class="block text-sm text-red-700">{message}</span>
                                        })}
                                    </span>
                                </li>
                            }
                        }).collect_view()}
                    </ul>
                    <Show when=move || show_cost.get()>
                        <p class="text-sm text-slate-700">{preview}</p>
                    </Show>
                </Show>
            </fieldset>
        </section>
        <section class=format!("{SECTION} text-sm")>
            <Field label="Not" error=errors.get("notes")>
                <input type="text" bind:value=notes aria-invalid=errors.invalid("notes") class=INPUT />
            </Field>
        </section>
        <div class="mt-4 empty:hidden"><ErrorAlert message=error /></div>
        <div class=ACTION_BAR>
            <A href=LIST attr:class=SECONDARY_BUTTON>"Vazgeç"</A>
            <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=submit>
                {move || if busy.get() { "Kaydediliyor…" } else { "Kaydet ve stoğa al" }}
            </button>
        </div>
        </UnsavedGuard>
    }
}

#[component]
fn EntryLoader(id: Uuid) -> impl IntoView {
    let state = RwSignal::new(None::<Result<ProductionEntry, String>>);
    spawn_local(async move {
        state.set(Some(
            api_ops::production_entry(id).await.map_err(|e| e.message()),
        ));
    });
    let replace = Callback::new(move |entry: ProductionEntry| state.set(Some(Ok(entry))));
    move || match state.get() {
        None => view! { <p class="text-slate-500">"Yükleniyor…"</p> }.into_any(),
        Some(Err(message)) => view! {
            <LoadError message />
            <A href=LIST attr:class="mt-2 inline-block text-sm text-sky-800 hover:underline">
                "← Üretim"
            </A>
        }
        .into_any(),
        Some(Ok(entry)) => view! { <EntryView entry on_changed=replace /> }.into_any(),
    }
}

/// `/uretim/{id}`: girişin sayfası. Kesinleşmiş giriş buradan iptal edilir; taslak
/// kesinleştirilir ya da silinir.
#[component]
fn EntryView(entry: ProductionEntry, on_changed: Callback<ProductionEntry>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let can_cancel = can(Permission::InvoiceCancel);
    let id = entry.id;
    let posted = entry.status == DocumentStatus::Posted;
    let draft = entry.status == DocumentStatus::Draft;
    let cancelling = RwSignal::new(false);
    let busy = RwSignal::new(false);
    let cancel_error = RwSignal::new(None::<String>);
    let problem = RwSignal::new(None::<String>);
    let cancel = Callback::new(move |reason: String| {
        busy.set(true);
        spawn_local(async move {
            match api_ops::cancel_production(id, reason).await {
                Ok(cancelled) => {
                    cancelling.set(false);
                    toasts.show("Üretim iptal edildi; malzemeler stoğa döndü.");
                    on_changed.run(cancelled);
                }
                Err(failure) => cancel_error.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    });
    let post_draft = move |_| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match api_ops::post_production(id).await {
                Ok(saved) => {
                    toasts.show("Üretim kesinleşti; yeni parti stokta.");
                    on_changed.run(saved);
                }
                Err(failure) => problem.set(Some(failure_text(&failure))),
            }
            busy.set(false);
        });
    };
    let delete_draft = Callback::new(move |()| {
        busy.set(true);
        problem.set(None);
        let navigate = navigate.clone();
        spawn_local(async move {
            match api_ops::delete_production(id).await {
                Ok(()) => {
                    toasts.show("Taslak silindi.");
                    navigate(LIST, Default::default());
                }
                Err(failure) => problem.set(Some(failure.message())),
            }
            busy.set(false);
        });
    });
    let label = "text-slate-500";
    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="min-w-0 break-words text-xl font-semibold">
                {entry.product.clone()}
                {document_badge(entry.status)}
            </h1>
            <div class="flex flex-wrap items-center gap-3">
                <A href=LIST attr:class="text-sm text-sky-800 hover:underline">"← Üretim"</A>
                <Show when=move || posted && can_cancel.get()>
                    <button
                        type="button"
                        class=CANCEL_BUTTON
                        on:click=move |_| {
                            cancel_error.set(None);
                            cancelling.set(true);
                        }
                    >
                        "İptal et"
                    </button>
                </Show>
                <Show when=move || draft>
                    <ConfirmButton
                        label="Taslağı sil"
                        question="Bu üretim taslağı silinecek. Kesinleşmediği için stoğa etkisi yok."
                        confirm="Sil"
                        danger=true
                        disabled=busy
                        on_confirm=delete_draft
                    />
                    <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=post_draft>
                        "Kesinleştir"
                    </button>
                </Show>
            </div>
        </div>
        // İptal bölümü sayfanın içinde, düğmenin altında açılır.
        <Show when=move || cancelling.get()>
            <ReasonPanel
                title="Üretim iptal edilsin mi?"
                explanation="İptal geri alınamaz: giriş iptal olarak kalır, üretilen parti stoktan çıkar, kullanılan malzemeler partilerine geri döner ve kaydı ters kayıtla geri alınır. Üretilen partiden mal çıktıysa (satış, eşleme, hediye, imha ya da sayım farkı) iptal edilemez; önce o işlemleri geri alın."
                action="Üretimi iptal et"
                busy
                error=cancel_error
                on_confirm=cancel
                on_close=Callback::new(move |()| cancelling.set(false))
            />
        </Show>
        {draft.then(|| view! {
            <p class="mt-3 rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-950">
                "Bu giriş kaydedildi ama kesinleşmedi: parti henüz stoğa girmedi. \"Kesinleştir\" ile stoğa alın ya da taslağı silin."
            </p>
        })}
        <div class="mt-3 empty:hidden"><ErrorAlert message=problem /></div>

        <section class=format!("{SECTION} grid gap-x-6 gap-y-2 text-sm sm:grid-cols-2 lg:grid-cols-3")>
            <p><span class=label>"Üretim tarihi: "</span>{format::date(entry.produced_on)}</p>
            <p><span class=label>"Miktar: "</span>{format!("{} adet", entry.quantity)}</p>
            <p><span class=label>"SKT: "</span>{entry.expiry_date.map(format::date).unwrap_or_else(|| "—".to_owned())}</p>
            {entry.lot_quantity.map(|q| view! {
                <p><span class=label>"Partide kalan: "</span>{format!("{q} adet")}</p>
            })}
            <p><span class=label>"Kaydeden: "</span>{entry.created_by.clone()}</p>
            // Maliyet yalnızca maliyeti görme izni olana gelir (sunucu boş gönderir). Taslakta
            // partinin maliyeti henüz hesaplanmamıştır: yalnızca elle girilen tutar yazılır.
            {entry.cost.clone().map(|c| {
                let manual = c
                    .manual
                    .map(|m| format!("{} {}", format::unit_price(m.unit_cost), m.currency));
                let text = if draft {
                    manual.map_or_else(
                        || "kesinleşince malzemelerden hesaplanır".to_owned(),
                        |m| format!("{m} (elle girildi)"),
                    )
                } else {
                    format!(
                        "{} EUR · {} TL{}",
                        format::unit_price(c.unit_cost_eur),
                        format::unit_price(c.unit_cost_try),
                        manual
                            .map(|m| format!(" (elle girildi: {m})"))
                            .unwrap_or_default(),
                    )
                };
                view! {
                    <p class="sm:col-span-2 lg:col-span-3">
                        <span class=label>"Birim maliyet: "</span>
                        {text}
                    </p>
                }
            })}
            {entry.notes.clone().map(|n| view! {
                <p class="sm:col-span-2 lg:col-span-3"><span class=label>"Not: "</span>{n}</p>
            })}
            {entry.cancel_reason.clone().map(|r| view! {
                <p class="text-red-800 sm:col-span-2 lg:col-span-3">
                    <span class="font-medium">"İptal nedeni: "</span>{r}
                </p>
            })}
        </section>

        <section class=format!("{SECTION} text-sm") aria-label="Kullanılan malzeme">
            <h2 class="text-base font-semibold">"Kullanılan malzeme"</h2>
            {if entry.materials.is_empty() {
                view! { <p class="mt-1 text-slate-500">"Malzeme düşülmedi; maliyet elle girildi."</p> }.into_any()
            } else {
                view! {
                    <ul class="mt-1 divide-y divide-slate-100">
                        {entry.materials.iter().map(|m| view! {
                            <li class="flex flex-wrap justify-between gap-x-3 gap-y-0.5 py-1.5">
                                <span class="min-w-0 break-words">{m.product.clone()}</span>
                                <span class="ml-auto whitespace-nowrap tabular-nums">
                                    {format!("{} adet · {}", m.material.quantity, expiry_text(m.expiry_date))}
                                </span>
                            </li>
                        }).collect_view()}
                    </ul>
                }.into_any()
            }}
        </section>

        <div class="mt-4"><CardHistory entity_type="production" entity_id=id /></div>
    }
}
