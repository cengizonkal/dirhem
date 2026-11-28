use dirhem_api_types::{InvoiceFormLayout, Permission};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::ui::{ConfirmButton, ErrorAlert, INPUT, LEAD, PRIMARY_BUTTON, Toasts, can};
use crate::{api, api_month};

/// Matbu forma baskı denemesi: örnek faturaların PDF'leri.
#[component]
pub fn PrintTrial() -> impl IntoView {
    let samples = LocalResource::new(api::print_samples);

    view! {
        <h1 class="text-xl font-semibold">"Baskı denemesi"</h1>
        <p class=LEAD>
            "Örnek faturaları düz A4 kâğıda basıp boş matbu formun üstüne tutun. \
             Yazdırırken ölçek %100 (gerçek boyut) olmalı; \"sayfaya sığdır\" kapalı. \
             Cetvelli çıktı, kaymayı milimetreyle okumak içindir."
        </p>

        <ul class="mt-4 max-w-2xl divide-y divide-slate-200 rounded-xl bg-white px-5 shadow-sm">
            {move || match samples.get() {
                None => view! { <li class="py-3 text-sm text-slate-500">"Yükleniyor…"</li> }.into_any(),
                Some(Err(error)) => {
                    view! {
                        <li class="py-3 text-sm">
                            <span role="alert" class="text-red-700">
                                {format!("Örnekler yüklenemedi: {}", error.message())}
                            </span>
                        </li>
                    }
                        .into_any()
                }
                Some(Ok(list)) if list.is_empty() => {
                    view! { <li class="py-3 text-sm text-slate-500">"Örnek fatura yok."</li> }.into_any()
                }
                Some(Ok(list)) => {
                    list.into_iter()
                        .map(|sample| {
                            let pdf = format!("/api/v1/print/samples/{}", sample.name);
                            let ruled = format!("{pdf}?ruler=true");
                            view! {
                                <li class="flex flex-wrap items-center justify-between gap-x-4 gap-y-1 py-3">
                                    <span>{sample.title}</span>
                                    <span class="flex gap-4 text-sm font-medium">
                                        <a href=pdf target="_blank" rel="noopener" class="text-sky-700 hover:underline">
                                            "PDF"
                                        </a>
                                        <a
                                            href=ruled
                                            target="_blank"
                                            rel="noopener"
                                            class="text-sky-700 hover:underline"
                                        >
                                            "Cetvelli PDF"
                                        </a>
                                    </span>
                                </li>
                            }
                        })
                        .collect_view()
                        .into_any()
                }
            }}
        </ul>
        <LayoutBox />
    }
}

/// Milimetre değeri Türkçe yazımla: `27,5`.
fn mm(value: f64) -> String {
    value.to_string().replace('.', ",")
}

fn parse_mm(text: &str) -> Option<f64> {
    text.trim()
        .replace(',', ".")
        .parse::<f64>()
        .ok()
        .filter(|v| v.is_finite())
}

/// Matbu formun ölçüleri: form kayıyorsa cetvelli örnekle ölçüp buradan düzeltin.
#[component]
pub fn LayoutBox() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let editable = can(Permission::SettingsEdit);
    let layout = LocalResource::new(api_month::invoice_layout);
    view! {
        <section class="mt-6 max-w-2xl space-y-3 rounded-xl bg-white p-5 shadow-sm">
            <h2 class="font-semibold">"Form düzeni"</h2>
            <p class="text-sm text-slate-600">
                "Ölçüler milimetredir. Cetvelli çıktıyı formun üstüne koyup kaymayı ölçün, buradan \
                 düzeltin; kaydedince örnek PDF'ler ve kesilen faturalar yeni düzenle basılır."
            </p>
            {move || match layout.get() {
                None => view! { <p class="text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(error)) => {
                    view! {
                        <p role="alert" class="text-sm text-red-700">
                            {format!("Form düzeni yüklenemedi: {}", error.message())}
                        </p>
                    }
                        .into_any()
                }
                Some(Ok(current)) => {
                    view! { <LayoutForm current editable toasts on_saved=Callback::new(move |()| layout.refetch()) /> }
                        .into_any()
                }
            }}
        </section>
    }
}

#[component]
fn LayoutForm(
    current: InvoiceFormLayout,
    editable: Signal<bool>,
    toasts: Toasts,
    on_saved: Callback<()>,
) -> impl IntoView {
    let field = |value: f64| RwSignal::new(mm(value));
    let first_top = field(current.first_top);
    let second_top = field(current.second_top);
    let left = field(current.left);
    let row_height = field(current.row_height);
    let first_row_height = field(current.first_row_height);
    let font_size = field(current.font_size);
    // Dizi: sinyaller kopyalanabilir, düğmenin closure'ı birden çok kez çağrılabilir.
    let columns: [RwSignal<String>; 7] = current.columns.map(field);
    let zebra = RwSignal::new(current.zebra);
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let save = move |_| {
        let read = |signal: RwSignal<String>| parse_mm(&signal.get_untracked());
        let mut cols = [0.0_f64; 7];
        for (slot, signal) in cols.iter_mut().zip(columns) {
            match read(signal) {
                Some(value) => *slot = value,
                None => {
                    return error.set(Some("Sütun genişliklerini sayı olarak yazın.".to_owned()));
                }
            }
        }
        let (
            Some(first_top),
            Some(second_top),
            Some(left),
            Some(row_height),
            Some(first_row_height),
            Some(font_size),
        ) = (
            read(first_top),
            read(second_top),
            read(left),
            read(row_height),
            read(first_row_height),
            read(font_size),
        )
        else {
            return error.set(Some(
                "Bütün ölçüleri sayı olarak yazın (ör. 27,5).".to_owned(),
            ));
        };
        let input = InvoiceFormLayout {
            first_top,
            second_top,
            left,
            row_height,
            first_row_height,
            columns: cols,
            font_size,
            zebra: zebra.get_untracked(),
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_month::save_invoice_layout(&input).await {
                Ok(_) => {
                    toasts.show("Form düzeni kaydedildi.");
                    on_saved.run(());
                }
                Err(failure) => error.set(Some(match failure.field_errors().first() {
                    Some(field) => field.message.clone(),
                    None => failure.message(),
                })),
            }
            busy.set(false);
        });
    };
    let reset = move |()| {
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api_month::reset_invoice_layout().await {
                Ok(()) => {
                    toasts.show("Form düzeni varsayılana döndü.");
                    on_saved.run(());
                }
                Err(failure) => error.set(Some(failure.message())),
            }
            busy.set(false);
        });
    };

    let input = move |label: &'static str, value: RwSignal<String>| {
        view! {
            <label class="block space-y-1">
                <span class="text-sm font-medium text-slate-700">{label}</span>
                <input type="text" inputmode="decimal" bind:value=value disabled=move || !editable.get()
                    class=format!("{INPUT} text-right tabular-nums") />
            </label>
        }
    };
    let column_labels = [
        "Kod",
        "Açıklama",
        "Miktar",
        "Birim fiyat",
        "İskonto",
        "KDV",
        "Tutar",
    ];
    view! {
        <div class="grid gap-3 sm:grid-cols-3">
            {input("Üst yarı başlangıcı", first_top)}
            {input("Alt yarı başlangıcı", second_top)}
            {input("Sol boşluk", left)}
            {input("Satır yüksekliği", row_height)}
            {input("İlk satır yüksekliği", first_row_height)}
            {input("Yazı boyutu (punto)", font_size)}
        </div>
        <p class="text-sm font-medium text-slate-700">"Sütun genişlikleri"</p>
        <div class="grid grid-cols-3 gap-3 sm:grid-cols-7">
            {column_labels
                .into_iter()
                .zip(columns)
                .map(|(label, value)| input(label, value))
                .collect_view()}
        </div>
        <label class="flex items-center gap-2 text-sm">
            <input type="checkbox" class="h-4 w-4 rounded border-slate-300" disabled=move || !editable.get()
                prop:checked=move || zebra.get() on:change=move |e| zebra.set(event_target_checked(&e)) />
            "Kalem satırları birer atlayarak açık zeminli"
        </label>
        <ErrorAlert message=error />
        <Show when=move || editable.get() fallback=|| view! { <p class="text-sm text-slate-500">"Düzeni yalnızca \"Firma ayarları\" izni olan değiştirir."</p> }>
            <div class="flex flex-wrap items-center gap-3">
                <button type="button" class=PRIMARY_BUTTON disabled=move || busy.get() on:click=save>"Kaydet"</button>
                <ConfirmButton
                    label="Varsayılana dön"
                    question="Kaydettiğiniz bütün ölçüler silinir ve form düzeni programın ilk ölçülerine döner; bundan sonra basılan faturalar o düzenle basılır. Geri alınamaz: eski ölçüleri yeniden yazmanız gerekir."
                    disabled=busy
                    on_confirm=Callback::new(reset)
                />
            </div>
        </Show>
    }
}
