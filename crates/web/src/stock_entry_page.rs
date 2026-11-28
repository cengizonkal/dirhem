//! Stok girişi (`/stok/giris`): stoğa mal eklemenin yolları tek sayfada. "Stok durumu"ndaki
//! "Stok ekle" buraya getirir.
//!
//! Stok elle değiştirilmez, her giriş bir kayda dayanır: tedarikçiden gelen mal alış
//! faturasıyla, üretilen mal üretim girişiyle girer. Faturası olmayan mal (sayımda bulunan,
//! devirden kalan) buradaki kısa formla eklenir. Form arkada tek satırlık bir sayım açıp
//! kesinleştirir: mal "sayımda bulunan yeni parti" olarak, tahmini maliyetle stoğa girer ve
//! kayıt "Sayım" sayfasında görünür. Ayrı bir sunucu ucu yoktur.

use dirhem_api_types::{Product, ProductKind, StockCountInput, StockCountLineInput};
use dirhem_domain::{Currency, format};
use leptos::html;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use leptos_router::hooks::use_navigate;
use rust_decimal::{Decimal, RoundingStrategy};
use uuid::Uuid;

use crate::api;
use crate::api_buying;
use crate::buying_ui::{
    SMALL_BUTTON, failure_text, fix_summary, iso, mark_invalid, parse_iso, today,
};
use crate::sales_invoice::ProductPicker;
use crate::ui::{
    AccountantNote, ClientErrors, Confirm, ErrorAlert, Field, FormErrors, INPUT, LEAD,
    PRIMARY_BUTTON, SECONDARY_BUTTON, Toasts,
};

const CARD: &str = "flex flex-col items-start gap-2 rounded-xl bg-white p-4 shadow-sm";

/// Birim maliyetin TL ve EUR karşılığı: biri yazılır, öteki günün EUR kuruyla bulunur.
fn unit_costs(
    text: &str,
    currency: Currency,
    eur_rate: Option<Decimal>,
) -> Option<(Decimal, Decimal)> {
    let value = format::parse_decimal(text.trim()).ok()?;
    let rate = eur_rate.filter(|rate| !rate.is_zero())?;
    let round =
        |amount: Decimal| amount.round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero);
    Some(if currency == Currency::Try {
        (round(value), round(value / rate))
    } else {
        (round(value * rate), round(value))
    })
}

fn product_label(product: &Product) -> String {
    match &product.fields.brand {
        Some(brand) => format!(
            "{} · {} · {}",
            product.fields.name, brand, product.fields.code
        ),
        None => format!("{} · {}", product.fields.name, product.fields.code),
    }
}

#[component]
pub fn StockEntryPage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let navigate = use_navigate();
    let product = RwSignal::new(None::<Product>);
    let picker = NodeRef::<html::Input>::new();
    let date = RwSignal::new(iso(today()));
    let expiry = RwSignal::new(String::new());
    let quantity = RwSignal::new(String::new());
    let cost = RwSignal::new(String::new());
    let cost_currency = RwSignal::new(Currency::Eur);
    let notes = RwSignal::new(String::new());
    let problem = RwSignal::new(None::<String>);
    let errors = FormErrors::new();
    let busy = RwSignal::new(false);
    // Onay penceresi açık: form denetlendi, yazılan okunabildi.
    let asking = RwSignal::new(false);
    mark_invalid(picker, errors.get("product_id"));

    // Giriş gününün EUR kuru: maliyetin öteki para birimindeki karşılığı için.
    let rate = LocalResource::new(move || {
        let day = date.get();
        async move {
            if parse_iso(&day).is_none() {
                None
            } else {
                Some(api::rate_for(day, Currency::Eur).await)
            }
        }
    });
    let eur_rate = move || {
        rate.get()
            .flatten()
            .and_then(Result::ok)
            .map(|found| found.rate)
    };

    let pick_product = Callback::new(move |picked: Vec<Product>| {
        let Some(first) = picked.into_iter().next() else {
            return;
        };
        if first.fields.kind == ProductKind::Service {
            errors.set(vec![dirhem_api_types::FieldError {
                field: "product_id".to_owned(),
                message: "Hizmet stok tutmaz; stoklu bir ürün seçin.".to_owned(),
            }]);
            return;
        }
        errors.clear();
        problem.set(None);
        product.set(Some(first));
    });

    // Formu okur: her sorun kendi alanının altında, hepsi birden. Okunabilirse ne
    // kaydedileceğini döndürür.
    let read = move || -> Option<(Product, time::Date, Option<time::Date>, u32, Decimal, Decimal)> {
        problem.set(None);
        let mut client = ClientErrors::default();
        let chosen = product.get_untracked();
        if chosen.is_none() {
            client.add("product_id", "Ürünü seçin.");
        }
        let day = parse_iso(&date.get_untracked());
        if day.is_none() {
            client.add("date", "Giriş tarihini yazın.");
        }
        let expiry_text = expiry.get_untracked();
        let expiry_date = parse_iso(&expiry_text);
        if !expiry_text.trim().is_empty() && expiry_date.is_none() {
            client.add("expiry_date", "SKT okunamadı.");
        } else if chosen.as_ref().is_some_and(|p| p.fields.expiry_tracked) && expiry_date.is_none()
        {
            client.add("expiry_date", "Bu üründe SKT takip ediliyor; SKT'yi yazın.");
        } else if let (Some(expiry), Some(day)) = (expiry_date, day)
            && expiry < day
        {
            client.add("expiry_date", "SKT giriş tarihinden önce olamaz.");
        }
        let quantity_text = quantity.get_untracked();
        if quantity_text.trim().is_empty() {
            client.add("quantity", "Adedi yazın. Örnek: 30");
        }
        let count = client.whole("quantity", &quantity_text);
        if count == Some(0) {
            client.add("quantity", "Adet sıfırdan büyük olmalı.");
        }
        let cost_text = cost.get_untracked();
        let eur = rate
            .get_untracked()
            .flatten()
            .and_then(Result::ok)
            .map(|found| found.rate);
        if cost_text.trim().is_empty() {
            client.add("cost", "Birim maliyeti yazın. Örnek: 12,50");
        } else if client.decimal("cost", &cost_text).is_some() && day.is_some() && eur.is_none() {
            client.add(
                "cost",
                "Bu tarih için EUR kuru yok. Kuru \"Kurlar\" sayfasından girin.",
            );
        }
        let costs = unit_costs(&cost_text, cost_currency.get_untracked(), eur);
        let problems = client.0.len();
        errors.set(client.0);
        match (chosen, day, count, costs) {
            (Some(chosen), Some(day), Some(count), Some((cost_try, cost_eur))) if problems == 0 => {
                Some((chosen, day, expiry_date, count, cost_try, cost_eur))
            }
            _ => {
                problem.set(Some(fix_summary(problems.max(1))));
                None
            }
        }
    };
    // "Stoğa ekle": önce form denetlenir, sonra onay sorulur.
    let ask = move |_| {
        if !busy.get_untracked() && read().is_some() {
            asking.set(true);
        }
    };

    let submit = Callback::new(move |()| {
        asking.set(false);
        if busy.get_untracked() {
            return;
        }
        let Some((chosen, day, expiry_date, count, unit_cost_try, unit_cost_eur)) = read() else {
            return;
        };
        let note = notes.get_untracked();
        let note = if note.trim().is_empty() {
            "Stok girişi (faturasız)".to_owned()
        } else {
            format!("Stok girişi (faturasız): {}", note.trim())
        };
        let label = chosen.fields.name.clone();
        let navigate = navigate.clone();
        problem.set(None);
        busy.set(true);
        spawn_local(async move {
            // Tek satırlık sayım: başlat, yalnızca bulunan partiyi yaz, kesinleştir. Eldeki
            // partilerin satırı yazılmaz; böylece araya giren bir satış fark olarak işlenmez.
            let id = Uuid::now_v7();
            let result = async {
                api_buying::start_stock_count(id, day, vec![chosen.id]).await?;
                api_buying::save_stock_count(
                    id,
                    &StockCountInput {
                        counted_on: day,
                        notes: Some(note),
                        lines: vec![StockCountLineInput {
                            id: Uuid::now_v7(),
                            product_id: chosen.id,
                            lot_id: None,
                            expiry_date,
                            counted_quantity: count,
                            unit_cost_try: Some(unit_cost_try),
                            unit_cost_eur: Some(unit_cost_eur),
                        }],
                    },
                )
                .await?;
                api_buying::post_stock_count(id).await
            }
            .await;
            match result {
                Ok(_) => {
                    toasts.show(format!("Stoğa eklendi: {count} adet · {label}"));
                    navigate("/stok", Default::default());
                }
                Err(error) => {
                    // Yarım kalan taslak sayım listede kalmasın.
                    let _ = api_buying::delete_stock_count(id).await;
                    problem.set(Some(failure_text(&error)));
                    busy.set(false);
                }
            }
        });
    });

    // Onay sorusu yazılanı geri okur: yanlış ürün ya da adet kesinleşmeden görülsün.
    let question = Signal::derive(move || {
        let what = match (product.get(), quantity.with(|text| text.trim().to_owned())) {
            (Some(product), count) if !count.is_empty() => {
                format!("{count} adet {} stoğa eklenecek.", product.fields.name)
            }
            _ => "Mal stoğa eklenecek.".to_owned(),
        };
        format!("{what} Kayıt hemen kesinleşir; yanlış girişi düzeltmek için sayım yapılır.")
    });

    view! {
        <div class="flex flex-wrap items-center justify-between gap-3">
            <h1 class="text-xl font-semibold">"Stok girişi"</h1>
            <A href="/stok" attr:class="text-sm text-sky-800 hover:underline">"← Stok durumu"</A>
        </div>
        <p class=LEAD>
            "Stoğa mal, nereden geldiğine göre üç yoldan girer. Stok elle değiştirilmez: her giriş \
             bir kayda dayanır."
        </p>

        <div class="mt-4 grid max-w-4xl gap-3 sm:grid-cols-2">
            <section class=CARD aria-label="Tedarikçiden gelen mal">
                <h2 class="font-semibold">"Tedarikçiden mal geldi"</h2>
                <p class="flex-1 text-sm text-slate-600">
                    "Alış faturasını girin: kesinleşince her kalem bir parti olarak stoğa girer ve \
                     tedarikçiye borç yazılır. Yurt dışından gelen mal için önce ithalat dosyası \
                     açılır."
                </p>
                <div class="flex flex-wrap gap-2">
                    <A href="/alis/yeni" attr:class=SECONDARY_BUTTON>"Alış faturası gir"</A>
                    <A href="/ithalat" attr:class=SECONDARY_BUTTON>"İthalat dosyaları"</A>
                </div>
            </section>
            <section class=CARD aria-label="Üretilen mal">
                <h2 class="font-semibold">"Kendimiz ürettik ya da hazırladık"</h2>
                <p class="flex-1 text-sm text-slate-600">
                    "Üretim girişi yapın: üretilen mal yeni bir parti olur; kullanılan malzeme \
                     stoktan düşer."
                </p>
                <A href="/uretim/yeni" attr:class=SECONDARY_BUTTON>"Üretim girişi"</A>
            </section>
        </div>

        <section aria-label="Faturasız stok girişi" class="mt-3 max-w-4xl rounded-xl bg-white p-4 shadow-sm">
            <h2 class="font-semibold">"Faturası olmayan mal"</h2>
            <p class="mt-1 max-w-3xl text-sm text-slate-600">
                "Sayımda bulunan, devirden kalan ya da faturası gelmeyecek mal buradan eklenir: yeni \
                 bir parti olarak, yazdığınız maliyetle stoğa girer. Faturası olan malı buradan \
                 eklemeyin; tedarikçinin borcu yazılmaz."
            </p>
            <AccountantNote text="Giriş tek satırlık, kesinleşmiş bir sayım olarak kaydedilir: stok artar, karşılığı sayım fazlasıdır (397). Parti \"tahmini maliyet\" olarak işaretlenir. Kayıt \"Sayım\" sayfasında görünür." />

            <div class="mt-4 grid gap-4 sm:grid-cols-2 lg:grid-cols-4">
                <div class="sm:col-span-2 lg:col-span-4">
                    <span class="text-sm font-medium text-slate-700">"Ürün"</span>
                    {move || match product.get() {
                        Some(chosen) => {
                            view! {
                                <div class="mt-1 flex flex-wrap items-center gap-3">
                                    <span class="min-w-0 break-words font-medium">{product_label(&chosen)}</span>
                                    <button
                                        type="button"
                                        class=SMALL_BUTTON
                                        on:click=move |_| product.set(None)
                                    >
                                        "Değiştir"
                                    </button>
                                </div>
                            }
                                .into_any()
                        }
                        None => {
                            view! {
                                <div class="mt-1">
                                    <ProductPicker input_ref=picker disabled=false single=true hide_price=true on_add=pick_product />
                                </div>
                            }
                                .into_any()
                        }
                    }}
                    {move || errors.get("product_id").get().map(|message| view! {
                        <span class="block text-sm text-red-700">{message}</span>
                    })}
                </div>
                <Field label="Giriş tarihi" error=errors.get("date")>
                    <input type="date" bind:value=date aria-invalid=errors.invalid("date") class=INPUT />
                </Field>
                <Field label="SKT" error=errors.get("expiry_date") hint="SKT takibi olan üründe zorunlu">
                    <input
                        type="date"
                        bind:value=expiry
                        aria-invalid=errors.invalid("expiry_date")
                        class=INPUT
                    />
                </Field>
                <Field label="Adet" error=errors.get("quantity")>
                    <input
                        type="text"
                        inputmode="numeric"
                        bind:value=quantity
                        aria-invalid=errors.invalid("quantity")
                        class=format!("{INPUT} text-right tabular-nums")
                    />
                </Field>
                <div>
                    <Field label="Birim maliyet" error=errors.get("cost")>
                        <div class="flex gap-2">
                            <input
                                type="text"
                                inputmode="decimal"
                                placeholder="0,00"
                                bind:value=cost
                                aria-invalid=errors.invalid("cost")
                                class=format!("{INPUT} min-w-0 flex-1 text-right tabular-nums")
                            />
                            <select
                                aria-label="Maliyetin para birimi"
                                class="rounded-lg border border-slate-300 bg-white px-2 py-2 text-base sm:text-sm"
                                on:change=move |event| {
                                    cost_currency
                                        .set(
                                            if event_target_value(&event) == "TRY" {
                                                Currency::Try
                                            } else {
                                                Currency::Eur
                                            },
                                        );
                                }
                            >
                                <option value="EUR" selected=move || cost_currency.get() == Currency::Eur>
                                    "EUR"
                                </option>
                                <option value="TRY" selected=move || cost_currency.get() == Currency::Try>
                                    "TL"
                                </option>
                            </select>
                        </div>
                    </Field>
                    // Öteki para birimindeki karşılığı: ne kaydedileceği yazmadan görülür.
                    <p class="mt-1 text-xs text-slate-500">
                        {move || {
                            let loaded = rate.get().is_some();
                            let found = eur_rate();
                            match (unit_costs(&cost.get(), cost_currency.get(), found), found) {
                                (Some((in_try, in_eur)), Some(rate)) => {
                                    let other = if cost_currency.get() == Currency::Try {
                                        format!("{} EUR", format::decimal(in_eur, 4))
                                    } else {
                                        format!("{} TL", format::decimal(in_try, 2))
                                    };
                                    format!("≈ {other} · 1 EUR = {} TL", format::decimal(rate, 4))
                                }
                                // Tarih geçerli, sorgu bitti ama kur yok.
                                (None, None) if loaded && parse_iso(&date.get()).is_some() => {
                                    "Bu tarih için EUR kuru yok.".to_owned()
                                }
                                _ => String::new(),
                            }
                        }}
                    </p>
                </div>
                <Field label="Not" error=errors.get("notes") class="sm:col-span-2 lg:col-span-4">
                    <input type="text" bind:value=notes maxlength="200" class=INPUT />
                </Field>
            </div>

            <div class="mt-3">
                <ErrorAlert message=problem />
            </div>
            <div class="mt-4 flex justify-end border-t border-slate-200 pt-4">
                <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=ask>
                    "Stoğa ekle"
                </button>
                <Show when=move || asking.get()>
                    <Confirm
                        question
                        confirm="Stoğa ekle"
                        on_confirm=submit
                        on_cancel=Callback::new(move |()| asking.set(false))
                    />
                </Show>
            </div>
        </section>
    }
}
