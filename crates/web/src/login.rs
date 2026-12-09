//! Giriş ekranı ve yeni kurulumda ilk yöneticinin formu (`setup.rs`). İkisinin başında
//! firmanın logosu ve adı durur; firma bilgisi girilmediyse Dirhem'in logosu.

use dirhem_api_types::FirstAdminInput;
use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::app::Session;
use crate::ui::{ErrorAlert, FormErrors, PRIMARY_BUTTON, TextField};

#[component]
pub fn Login() -> impl IntoView {
    let session = expect_context::<Session>();
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let error = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get() {
            return;
        }
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match api::login(username.get_untracked(), password.get_untracked()).await {
                Ok(user) => session.user.set(Some(user)),
                Err(failure) => {
                    password.set(String::new());
                    error.set(Some(failure.message()));
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <main class="flex flex-1 items-center justify-center p-6">
            <form on:submit=submit class="w-full max-w-sm space-y-5 rounded-xl bg-white p-8 shadow">
                <Brand />

                <label class="block space-y-1">
                    <span class="text-sm font-medium text-slate-700">"Kullanıcı adı"</span>
                    <input
                        type="text"
                        name="username"
                        autocomplete="username"
                        autocapitalize="none"
                        spellcheck="false"
                        required
                        autofocus
                        bind:value=username
                        class="block w-full rounded-lg border border-slate-300 px-3 py-2 text-base outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-600"
                    />
                </label>

                <label class="block space-y-1">
                    <span class="text-sm font-medium text-slate-700">"Parola"</span>
                    <input
                        type="password"
                        name="password"
                        autocomplete="current-password"
                        required
                        bind:value=password
                        class="block w-full rounded-lg border border-slate-300 px-3 py-2 text-base outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-600"
                    />
                </label>

                <Show when=move || error.get().is_some()>
                    <p role="alert" class="rounded-lg bg-red-50 px-3 py-2 text-sm text-red-800">
                        {move || error.get()}
                    </p>
                </Show>

                <button
                    type="submit"
                    disabled=move || busy.get()
                    class="w-full rounded-lg bg-sky-700 px-4 py-2.5 font-medium text-white hover:bg-sky-800 disabled:opacity-60"
                >
                    {move || if busy.get() { "Giriş yapılıyor…" } else { "Giriş yap" }}
                </button>
            </form>
        </main>
    }
}

/// Ekranın başı: firmanın logosu ve adı, altında küçük "Dirhem". Firma bilgisi yoksa Dirhem'in
/// logosu ve adı.
#[component]
fn Brand() -> impl IntoView {
    let session = expect_context::<Session>();
    move || {
        let branding = session.branding.get();
        match (branding.logo_url, branding.name) {
            (None, None) => view! {
                <h1 class="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                    <img src="/logo.svg" alt="" class="h-9 w-9" />
                    "Dirhem"
                </h1>
            }
            .into_any(),
            (logo, name) => view! {
                <div class="space-y-2">
                    {logo.map(|src| view! { <img src=src alt="" class="max-h-16 max-w-[14rem] object-contain" /> })}
                    <h1 class="text-xl font-semibold tracking-tight">{name}</h1>
                    <p class="flex items-center gap-1.5 text-xs text-slate-500">
                        <img src="/logo.svg" alt="" class="h-4 w-4" />
                        "Dirhem"
                    </p>
                </div>
            }
            .into_any(),
        }
    }
}

/// Yeni kurulum: hiç kullanıcı yokken giriş ekranının yerinde durur. İlk yönetici açılınca
/// oturumu başlar ve kurulum sihirbazı açılır.
#[component]
pub fn FirstAdmin(done: RwSignal<bool>) -> impl IntoView {
    let session = expect_context::<Session>();
    let display_name = RwSignal::new(String::new());
    let username = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let again = RwSignal::new(String::new());
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);

    // Görünen addan kullanıcı adı önerilir; kullanıcı adını kendisi yazınca öneri durur.
    let suggested = RwSignal::new(true);
    Effect::new(move |_| {
        let name = display_name.get();
        if suggested.get_untracked() {
            username.set(suggest_username(&name));
        }
    });

    let submit = move |event: SubmitEvent| {
        event.prevent_default();
        if busy.get_untracked() {
            return;
        }
        general.set(None);
        if password.get_untracked() != again.get_untracked() {
            errors.set(vec![dirhem_api_types::FieldError {
                field: "again".to_owned(),
                message: "Parolalar aynı değil.".to_owned(),
            }]);
            return;
        }
        let input = FirstAdminInput {
            display_name: display_name.get_untracked(),
            username: username.get_untracked(),
            password: password.get_untracked(),
        };
        errors.clear();
        busy.set(true);
        spawn_local(async move {
            match api::create_first_admin(&input).await {
                Ok(user) => {
                    // Oturum açılınca sayfa kurulum sihirbazıyla başlar.
                    if let Some(history) = web_sys::window().and_then(|w| w.history().ok()) {
                        let _ = history.replace_state_with_url(
                            &leptos::wasm_bindgen::JsValue::NULL,
                            "",
                            Some("/kurulum"),
                        );
                    }
                    done.set(false);
                    session.user.set(Some(user));
                }
                Err(error) => {
                    errors.set(error.field_errors().to_vec());
                    general.set(Some(error.message()));
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <main class="flex flex-1 items-center justify-center p-4 sm:p-6">
            <form on:submit=submit novalidate class="w-full max-w-md space-y-5 rounded-xl bg-white p-6 shadow sm:p-8">
                <Brand />
                <div>
                    <h2 class="text-lg font-semibold">"Hoş geldiniz"</h2>
                    <p class="mt-1 text-sm text-slate-600">
                        "Dirhem yeni kuruldu. Önce kendi kullanıcınızı açın. Bu kullanıcı yöneticidir:                          ayarları yapar ve öteki kullanıcıları açar."
                    </p>
                </div>
                <TextField
                    label="Adınız"
                    value=display_name
                    errors
                    field="display_name"
                    autocomplete="name"
                    hint="Ekranda ve değişiklik geçmişinde görünür. Örnek: Ayşe Kaya"
                />
                <div on:input=move |_| suggested.set(false)>
                    <TextField
                        label="Kullanıcı adı"
                        value=username
                        errors
                        field="username"
                        autocomplete="username"
                        hint="Girişte yazılır: küçük harf, rakam, nokta ya da tire. Örnek: ayse"
                    />
                </div>
                <TextField
                    label="Parola"
                    value=password
                    errors
                    field="password"
                    input_type="password"
                    autocomplete="new-password"
                    hint="En az 10 karakter."
                />
                <TextField
                    label="Parola (tekrar)"
                    value=again
                    errors
                    field="again"
                    input_type="password"
                    autocomplete="new-password"
                />
                <ErrorAlert message=general />
                <button type="submit" disabled=move || busy.get() class=format!("w-full {PRIMARY_BUTTON} py-2.5")>
                    {move || if busy.get() { "Açılıyor…" } else { "Yöneticiyi aç ve devam et" }}
                </button>
            </form>
        </main>
    }
}

/// Görünen addan kullanıcı adı önerisi: ilk kelime, Türkçe harfler ASCII'ye çevrilir.
/// "Ayşe Kaya" → "ayse".
fn suggest_username(name: &str) -> String {
    let first = name.split_whitespace().next().unwrap_or_default();
    first
        .chars()
        .filter_map(|c| {
            let c = match c {
                'ç' | 'Ç' => 'c',
                'ğ' | 'Ğ' => 'g',
                'ı' | 'I' | 'İ' | 'i' => 'i',
                'ö' | 'Ö' => 'o',
                'ş' | 'Ş' => 's',
                'ü' | 'Ü' => 'u',
                other => other.to_ascii_lowercase(),
            };
            (c.is_ascii_lowercase() || c.is_ascii_digit()).then_some(c)
        })
        .take(32)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn usernames_are_suggested_from_the_first_name() {
        assert_eq!(suggest_username("Ayşe Kaya"), "ayse");
        assert_eq!(suggest_username("  İsmail Çağlar"), "ismail");
        assert_eq!(suggest_username("ÖZGÜR"), "ozgur");
        assert_eq!(suggest_username(""), "");
    }
}
