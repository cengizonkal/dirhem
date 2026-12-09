//! Firma ayarlarının ve kurulum sihirbazının ortak parçaları: logo alanı ve fatura öneki
//! önerisi.

use dirhem_api_types::{RateDateRule, RateKind};
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos::wasm_bindgen::JsCast;

use crate::api;
use crate::app::Session;
use crate::ui::{ConfirmButton, ErrorAlert, Field, FormErrors, INPUT, Toasts};

/// Logo seçilince hemen yüklenir. Sunucu resmi küçültür; menü ve giriş ekranı yeni logoyu
/// gösterir. "Logoyu kaldır" onay ister.
#[component]
pub fn LogoField(has_logo: RwSignal<bool>, #[prop(into)] editable: Signal<bool>) -> impl IntoView {
    let session = expect_context::<Session>();
    let toasts = expect_context::<Toasts>();
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let input_ref = NodeRef::<leptos::html::Input>::new();
    let clear_input = move || {
        if let Some(input) = input_ref.get_untracked() {
            input.set_value("");
        }
    };
    let finish = move |result: Result<dirhem_api_types::Settings, api::ApiError>, done: &str| {
        match result {
            Ok(saved) => {
                has_logo.set(saved.has_logo);
                session.refresh_branding();
                toasts.show(done.to_owned());
            }
            Err(failure) => {
                let reasons = failure
                    .field_errors()
                    .iter()
                    .map(|e| e.message.as_str())
                    .collect::<Vec<_>>()
                    .join(" ");
                error.set(Some(if reasons.is_empty() {
                    failure.message()
                } else {
                    reasons
                }));
            }
        }
        busy.set(false);
    };
    let upload = move |_| {
        let Some(file) = input_ref
            .get_untracked()
            .and_then(|input| input.files())
            .and_then(|files| files.get(0))
        else {
            return;
        };
        let file: web_sys::File = file.unchecked_into();
        if !matches!(
            file.type_().as_str(),
            "image/png" | "image/jpeg" | "image/webp"
        ) {
            error.set(Some("Logo PNG, JPEG ya da WebP resmi olmalı.".to_owned()));
            clear_input();
            return;
        }
        error.set(None);
        busy.set(true);
        spawn_local(async move {
            let result = api::upload_logo(&file).await;
            clear_input();
            finish(result, "Logo kaydedildi.");
        });
    };
    let remove = Callback::new(move |()| {
        error.set(None);
        busy.set(true);
        spawn_local(async move { finish(api::delete_logo().await, "Logo kaldırıldı.") });
    });

    view! {
        <div class="space-y-2">
            <span class="block text-sm font-medium text-slate-700">"Logo"</span>
            <div class="flex flex-wrap items-center gap-3">
                <div class="flex h-20 w-44 items-center justify-center rounded-lg border border-dashed border-slate-300 bg-white p-2">
                    {move || match session.branding.get().logo_url {
                        Some(src) if has_logo.get() => view! {
                            <img src=src alt="Firma logosu" class="max-h-full max-w-full object-contain" />
                        }
                        .into_any(),
                        _ => view! { <span class="text-sm text-slate-500">"Logo yok"</span> }.into_any(),
                    }}
                </div>
                <Show when=move || editable.get()>
                    <div class="flex flex-wrap items-center gap-2">
                        // Dosya kutusu gizli; görünen, onun düğmesidir.
                        <label
                            class="inline-flex min-h-10 cursor-pointer items-center rounded-lg border border-slate-300 bg-white px-3 py-2 text-sm font-medium text-slate-700 hover:bg-slate-50 focus-within:ring-2 focus-within:ring-sky-600"
                            class=("opacity-60", move || busy.get())
                        >
                            {move || if has_logo.get() { "Başka logo seç" } else { "Logo seç" }}
                            <input
                                type="file"
                                aria-label="Logo seç"
                                node_ref=input_ref
                                accept="image/png,image/jpeg,image/webp"
                                disabled=move || busy.get()
                                on:change=upload
                                class="sr-only"
                            />
                        </label>
                        <Show when=move || has_logo.get()>
                            <ConfirmButton
                                label="Logoyu kaldır"
                                question="Logo kaldırılsın mı? Çıktılarda yeniden Dirhem'in logosu görünür.".to_owned()
                                disabled=busy
                                on_confirm=remove
                            />
                        </Show>
                    </div>
                </Show>
            </div>
            <Show
                when=move || busy.get()
                fallback=|| view! {
                    <span class="block text-xs text-slate-500">
                        "PNG, JPEG ya da WebP; en çok 5 MB. Saydam zeminli PNG en iyisidir. Logo teklifin, \
                         ekstrenin ve fatura suretinin başında, menüde ve giriş ekranında görünür."
                    </span>
                }
            >
                <p class="text-sm text-slate-500">"Yükleniyor…"</p>
            </Show>
            <ErrorAlert message=error />
        </div>
    }
}

/// Kur türü ve hangi günün kuru: iki açılır kutu.
#[component]
pub fn RateFields(
    rate_kind: RwSignal<RateKind>,
    rate_date_rule: RwSignal<RateDateRule>,
    errors: FormErrors,
) -> impl IntoView {
    view! {
        <div class="grid gap-4 sm:grid-cols-2">
            <Field
                label="Kur türü"
                error=errors.get("rate_kind")
                hint="Dövizli belgeler TL'ye KKTC Merkez Bankası'nın bu kuruyla çevrilir."
            >
                <select
                    class=INPUT
                    on:change=move |event| {
                        rate_kind.set(if event_target_value(&event) == "selling" {
                            RateKind::Selling
                        } else {
                            RateKind::Buying
                        })
                    }
                >
                    <option value="buying" selected=move || rate_kind.get() == RateKind::Buying>
                        "Döviz alış"
                    </option>
                    <option value="selling" selected=move || rate_kind.get() == RateKind::Selling>
                        "Döviz satış"
                    </option>
                </select>
            </Field>
            <Field
                label="Hangi günün kuru"
                error=errors.get("rate_date_rule")
                hint="Belgenin tarihine göre hangi günün kurunun alınacağı."
            >
                <select
                    class=INPUT
                    on:change=move |event| {
                        rate_date_rule.set(if event_target_value(&event) == "previous_business_day" {
                            RateDateRule::PreviousBusinessDay
                        } else {
                            RateDateRule::SameDay
                        })
                    }
                >
                    <option
                        value="same_day"
                        selected=move || rate_date_rule.get() == RateDateRule::SameDay
                    >
                        "Belge gününde geçerli kur"
                    </option>
                    <option
                        value="previous_business_day"
                        selected=move || rate_date_rule.get() == RateDateRule::PreviousBusinessDay
                    >
                        "Belge gününden önceki günün kuru"
                    </option>
                </select>
            </Field>
        </div>
    }
}

/// Fatura öneki önerisi: unvanın ilk iki kelimesinin baş harfleri, Türkçe harfler ASCII'ye
/// çevrilir. "Örnek Medikal Ltd." → "OM". Unvan boşsa "FT".
pub fn suggest_prefix(legal_name: &str) -> String {
    let initials: String = legal_name
        .split_whitespace()
        .filter_map(|word| word.chars().next())
        .filter_map(|c| {
            let c = match c {
                'ç' | 'Ç' => 'C',
                'ğ' | 'Ğ' => 'G',
                'ı' | 'İ' | 'i' => 'I',
                'ö' | 'Ö' => 'O',
                'ş' | 'Ş' => 'S',
                'ü' | 'Ü' => 'U',
                other => other.to_ascii_uppercase(),
            };
            c.is_ascii_alphanumeric().then_some(c)
        })
        .take(2)
        .collect();
    if initials.is_empty() {
        "FT".to_owned()
    } else {
        initials
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn prefixes_are_suggested_from_the_legal_name() {
        assert_eq!(suggest_prefix("Örnek Medikal Ticaret Ltd."), "OM");
        assert_eq!(suggest_prefix("şimşek"), "S");
        assert_eq!(suggest_prefix("İnci Çiçek"), "IC");
        assert_eq!(suggest_prefix("  "), "FT");
        assert_eq!(suggest_prefix("(Deneme) Firma"), "F");
    }
}
