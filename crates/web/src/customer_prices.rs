//! Müşterinin anlaşmalı fiyat listesi (Faz 2 3.2): cari sayfasında, son fatura fiyatıyla
//! birlikte. Yeni anlaşmalı fiyat fatura satırındaki "Anlaşmalı yap" ile eklenir; burada
//! değiştirilir ya da kaldırılır. Kaldırma onay ister; kaydetme ve kaldırma hatası
//! kutunun içinde, ilgili fiyatın altında görünür.

use dirhem_api_types::{CustomerPrice, CustomerPriceInput, Permission};
use dirhem_domain::format;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use uuid::Uuid;

use crate::api;
use crate::ui::{ConfirmButton, Toasts, can, sized_input};

/// Kutudaki küçük işlem düğmesi.
const SMALL_BUTTON: &str =
    "rounded px-2 py-1 text-xs font-medium text-sky-800 hover:bg-sky-50 disabled:opacity-60";
/// Kaldıran küçük düğme.
const SMALL_DANGER_BUTTON: &str =
    "rounded px-2 py-1 text-xs font-medium text-red-700 hover:bg-red-50 disabled:opacity-60";

#[component]
pub fn CustomerPrices(customer_id: Uuid) -> impl IntoView {
    let open = RwSignal::new(false);
    let prices = LocalResource::new(move || {
        let open = open.get();
        async move {
            if open {
                Some(api::customer_prices(customer_id).await)
            } else {
                None
            }
        }
    });
    let refresh = Callback::new(move |()| prices.refetch());

    view! {
        <section aria-label="Anlaşmalı fiyatlar" class="rounded-lg border border-slate-200">
            <button
                type="button"
                class="flex w-full items-center justify-between gap-3 px-3 py-2 text-left text-sm font-medium text-slate-700 hover:bg-slate-50"
                aria-expanded=move || if open.get() { "true" } else { "false" }
                on:click=move |_| open.update(|o| *o = !*o)
            >
                "Anlaşmalı fiyatlar"
                <span class="text-xs text-slate-500">
                    {move || if open.get() { "gizle" } else { "bu müşteriye özel fiyatlar" }}
                </span>
            </button>
            <Show when=move || open.get()>
                <div class="border-t border-slate-200 px-3 py-2">
                    {move || match prices.get().flatten() {
                        None => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                        Some(Err(error)) => {
                            view! {
                                <p role="alert" class="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                                    {error.message()}
                                </p>
                            }
                                .into_any()
                        }
                        Some(Ok(list)) if list.is_empty() => {
                            view! {
                                <p class="text-sm text-slate-500">
                                    "Henüz anlaşmalı fiyat yok. Fatura satırındaki \"Anlaşmalı yap\" ile eklenir."
                                </p>
                            }
                                .into_any()
                        }
                        Some(Ok(list)) => {
                            view! {
                                <ul class="divide-y divide-slate-100">
                                    {list
                                        .into_iter()
                                        .map(|price| view! { <PriceRow customer_id price on_changed=refresh /> })
                                        .collect_view()}
                                </ul>
                            }
                                .into_any()
                        }
                    }}
                </div>
            </Show>
        </section>
    }
}

/// Hatanın ayrıntısı: alan hatası varsa o ("Fiyat en çok 4 ondalık basamak taşıyabilir."),
/// yoksa genel cümle.
fn error_detail(error: &api::ApiError) -> String {
    error
        .field_errors()
        .first()
        .map_or_else(|| error.message(), |field| field.message.clone())
}

/// Bir ürünün anlaşmalı fiyatı: solda ürün ve son fatura fiyatı, sağda fiyat; altında
/// "Değiştir" ve "Kaldır".
#[component]
fn PriceRow(customer_id: Uuid, price: CustomerPrice, on_changed: Callback<()>) -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let can_edit = can(Permission::CardWrite);
    let editing = RwSignal::new(false);
    let saved_text = format::unit_price(price.unit_price);
    let text = RwSignal::new(saved_text.clone());
    let problem = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let product_id = price.product_id;
    let currency = price.currency;

    let save = move || {
        if busy.get_untracked() {
            return;
        }
        let amount = match format::parse_decimal(&text.get_untracked()) {
            Ok(amount) => amount,
            Err(error) => return problem.set(Some(format!("Fiyat: {error}"))),
        };
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            let input = CustomerPriceInput {
                currency,
                unit_price: amount,
            };
            match api::save_customer_price(customer_id, product_id, &input).await {
                Ok(()) => {
                    editing.set(false);
                    toasts.show("Anlaşmalı fiyat kaydedildi.");
                    on_changed.run(());
                }
                Err(error) => problem.set(Some(format!(
                    "Anlaşmalı fiyat kaydedilemedi: {}",
                    error_detail(&error)
                ))),
            }
            busy.set(false);
        });
    };
    let remove = Callback::new(move |()| {
        if busy.get_untracked() {
            return;
        }
        busy.set(true);
        problem.set(None);
        spawn_local(async move {
            match api::delete_customer_price(customer_id, product_id).await {
                Ok(()) => {
                    toasts.show("Anlaşmalı fiyat kaldırıldı.");
                    on_changed.run(());
                }
                Err(error) => problem.set(Some(format!(
                    "Anlaşmalı fiyat kaldırılamadı: {}",
                    error_detail(&error)
                ))),
            }
            busy.set(false);
        });
    });
    let price_text = format!("{saved_text} {currency}");
    // İç içe `Show`'ların içinde kullanılanlar kopyalanabilir olsun diye saklanır.
    let saved_text = StoredValue::new(saved_text);
    let cancel_edit = move |_| {
        text.set(saved_text.get_value());
        problem.set(None);
        editing.set(false);
    };
    let detail = [
        price
            .last_invoice_price
            .map(|p| format!("son fatura fiyatı {} {currency}", format::unit_price(p))),
        Some(format!("son değiştiren {}", price.updated_by)),
    ]
    .into_iter()
    .flatten()
    .collect::<Vec<_>>()
    .join(" · ");
    let remove_question = StoredValue::new(format!(
        "{} için anlaşmalı fiyat ({price_text}) kaldırılacak. Sonraki faturada son fatura fiyatı, o da yoksa liste fiyatı önerilir. Geri getirmek için fatura satırında yeniden \"Anlaşmalı yap\"a basılır.",
        price.product
    ));

    view! {
        <li class="py-2 text-sm">
            <div class="flex flex-wrap items-center gap-x-4 gap-y-1">
                <div class="min-w-0 flex-1 basis-56 break-words">
                    <p class="font-medium">{price.product.clone()}</p>
                    <p class="text-xs text-slate-500">{detail}</p>
                </div>
                <div class="ml-auto whitespace-nowrap text-right font-semibold tabular-nums">
                    <Show when=move || editing.get() fallback=move || price_text.clone()>
                        <input
                            type="text"
                            inputmode="decimal"
                            aria-label="Anlaşmalı fiyat"
                            bind:value=text
                            // Enter fiyatı kaydeder.
                            on:keydown=move |event: ev::KeyboardEvent| {
                                if event.key() == "Enter" {
                                    event.prevent_default();
                                    save();
                                }
                            }
                            class=sized_input("w-28 text-right tabular-nums")
                        />
                        <span class="ml-1 font-normal text-slate-500">{currency.code()}</span>
                    </Show>
                </div>
            </div>
            <Show when=move || can_edit.get()>
                <div class="mt-1 flex flex-wrap items-center justify-end gap-2">
                    <Show
                        when=move || editing.get()
                        fallback=move || view! {
                            <button
                                type="button"
                                class=SMALL_BUTTON
                                on:click=move |_| {
                                    problem.set(None);
                                    editing.set(true);
                                }
                            >
                                "Değiştir"
                            </button>
                            // Kaldırma onay ister.
                            <ConfirmButton
                                label="Kaldır"
                                question=remove_question.get_value()
                                class=SMALL_DANGER_BUTTON
                                danger=true
                                disabled=busy
                                on_confirm=remove
                            />
                        }
                    >
                        <button type="button" class=SMALL_BUTTON on:click=cancel_edit>
                            "Vazgeç"
                        </button>
                        <button
                            type="button"
                            class=SMALL_BUTTON
                            disabled=move || busy.get()
                            on:click=move |_| save()
                        >
                            "Kaydet"
                        </button>
                    </Show>
                </div>
            </Show>
            // Kaydetme ya da kaldırma hatası: fiyatın hemen altında.
            {move || {
                problem
                    .get()
                    .map(|message| {
                        view! {
                            <p role="alert" class="mt-1 rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                                {message}
                            </p>
                        }
                    })
            }}
        </li>
    }
}
