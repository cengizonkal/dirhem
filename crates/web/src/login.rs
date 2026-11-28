use leptos::ev::SubmitEvent;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::app::Session;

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
                <h1 class="flex items-center gap-3 text-2xl font-semibold tracking-tight">
                    <img src="/logo.svg" alt="" class="h-9 w-9" />
                    "Dirhem"
                </h1>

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
                        class="block w-full rounded-lg border border-slate-300 px-3 py-2 text-base outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-200"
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
                        class="block w-full rounded-lg border border-slate-300 px-3 py-2 text-base outline-none focus:border-sky-600 focus:ring-2 focus:ring-sky-200"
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
