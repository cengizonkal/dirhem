//! Verileri sil (`/verileri-sil`, `settings.edit` ve `user.manage`; `server/src/erase.rs`).
//!
//! Sayfa silinecek kayıtları sayar ve kalanları söyler. Silme için kutuya "sil" yazılır ve
//! parola girilir; düğme ancak o zaman açılır. Sunucu silmeden önce yedek alır. Silmeden sonra
//! bağlantılar sayfayı baştan yükler: arayüzde eski kayıt kalmaz.

use dirhem_api_types::{EraseInput, EraseResult, EraseSummary, is_erase_confirmation};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::ui::{
    DANGER_BUTTON, ErrorAlert, FormErrors, LoadError, PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON,
    TextField, show_save_error,
};

const CARD: &str = "mt-4 max-w-3xl rounded-xl bg-white p-4 shadow-sm";
const URL: &str = "/api/v1/system/erase";
const BACKUP_DOWNLOAD: &str = "/api/v1/system/backup/download";

#[component]
pub fn ErasePage() -> impl IntoView {
    let summary = RwSignal::new(None::<Result<EraseSummary, String>>);
    spawn_local(async move {
        let fresh = api::get::<EraseSummary>(URL)
            .await
            .map_err(|error| error.message());
        summary.set(Some(fresh));
    });
    let done = RwSignal::new(None::<EraseResult>);

    view! {
        <PageHeader
            title="Verileri sil"
            lead="Bu sayfa Dirhem'deki bütün kayıtları siler. Kullanıcılar ve firma ayarları kalır. Dirhem silmeden önce yedek alır."
        />
        {move || match (done.get(), summary.get()) {
            (Some(result), _) => view! { <Done result /> }.into_any(),
            (None, None) => view! { <p class="mt-4 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
            (None, Some(Err(message))) => view! { <LoadError message /> }.into_any(),
            (None, Some(Ok(summary))) => view! { <Form summary done /> }.into_any(),
        }}
    }
}

#[component]
fn Form(summary: EraseSummary, done: RwSignal<Option<EraseResult>>) -> impl IntoView {
    let can_back_up = summary.can_back_up;
    let counts = if summary.counts.is_empty() {
        view! { <p class="mt-1 text-sm text-slate-600">"Dirhem'de silinecek kayıt yok."</p> }
            .into_any()
    } else {
        view! {
            <ul class="mt-2 divide-y divide-slate-100 text-sm">
                {summary.counts.into_iter().map(|row| view! {
                    <li class="flex justify-between gap-4 py-1.5">
                        <span>{row.label}</span>
                        <span class="tabular-nums">{row.count.to_string()}</span>
                    </li>
                }).collect_view()}
            </ul>
        }
        .into_any()
    };

    let confirm = RwSignal::new(String::new());
    let password = RwSignal::new(String::new());
    let errors = FormErrors::new();
    let general = RwSignal::new(None::<String>);
    let busy = RwSignal::new(false);
    let ready = move || {
        can_back_up
            && !busy.get()
            && confirm.with(|text| is_erase_confirmation(text))
            && password.with(|text| !text.is_empty())
    };
    let submit = move |event: leptos::ev::SubmitEvent| {
        event.prevent_default();
        if !ready() {
            return;
        }
        busy.set(true);
        errors.clear();
        general.set(None);
        let input = EraseInput {
            confirm: confirm.get_untracked(),
            password: password.get_untracked(),
        };
        spawn_local(async move {
            match api::post::<_, EraseResult>(URL, &input).await {
                Ok(result) => done.set(Some(result)),
                Err(error) => {
                    show_save_error(&error, errors, general, None);
                    busy.set(false);
                }
            }
        });
    };

    view! {
        <section class=CARD aria-labelledby="silinecek-baslik">
            <h2 id="silinecek-baslik" class="font-semibold">"Silinecek kayıtlar"</h2>
            {counts}
            <p class="mt-2 text-sm text-slate-600">
                "Açılış, aktarılan geçmiş, stok, defter, belge ekleri ve değişiklik geçmişi de silinir. Fatura numaraları baştan başlar."
            </p>
        </section>
        <section class=CARD aria-labelledby="kalan-baslik">
            <h2 id="kalan-baslik" class="font-semibold">"Kalanlar"</h2>
            <p class="mt-1 text-sm text-slate-600">
                "Kullanıcılar ve roller, firma ayarları ve logo, baskı hizası, gider kategorileri ve kurlar kalır."
            </p>
        </section>
        <section class="mt-4 max-w-3xl rounded-xl border border-red-200 bg-white p-4 shadow-sm" aria-labelledby="sil-baslik">
            <h2 id="sil-baslik" class="font-semibold text-red-800">"Bütün verileri sil"</h2>
            <p class="mt-1 text-sm text-slate-600">
                "Silinen kayıtlar geri gelmez. Dirhem silmeden hemen önce yedek alır ve cihazda saklar. Kendi kopyanız için önce yedeği indirin."
            </p>
            <div class="mt-3">
                // `download` ve `rel="external"`: yönlendirici bağlantıyı sayfa sanmaz.
                <a class=format!("inline-block {SECONDARY_BUTTON}") href=BACKUP_DOWNLOAD download="" rel="external">
                    "Yedeği indir"
                </a>
            </div>
            <Show when=move || !can_back_up>
                <p role="alert" class="mt-3 rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                    "Bu kurulumda yedek alınamıyor. Dirhem yedeksiz silmez."
                </p>
            </Show>
            <form class="mt-4 space-y-3" on:submit=submit>
                <TextField
                    label="Onay için \"sil\" yazın"
                    value=confirm
                    errors
                    field="confirm"
                    class="max-w-xs"
                />
                <TextField
                    label="Parolanız"
                    value=password
                    errors
                    field="password"
                    input_type="password"
                    autocomplete="current-password"
                    class="max-w-xs"
                />
                <ErrorAlert message=general />
                <button type="submit" class=DANGER_BUTTON disabled=move || !ready()>
                    {move || if busy.get() { "Siliniyor…" } else { "Bütün verileri sil" }}
                </button>
            </form>
        </section>
    }
}

/// Silmeden sonra: yedeğin adı ve sonraki adım. Bağlantılar sayfayı baştan yükler.
#[component]
fn Done(result: EraseResult) -> impl IntoView {
    view! {
        <section class=CARD role="status" aria-labelledby="silindi-baslik">
            <h2 id="silindi-baslik" class="font-semibold">"Bütün veriler silindi"</h2>
            <p class="mt-1 text-sm text-slate-600">
                {format!(
                    "Silmeden önceki yedek cihazda saklanır: {}. Yedeğe geri dönmek için destek veren kişiye haber verin.",
                    result.backup_file
                )}
            </p>
            <div class="mt-3 flex flex-wrap gap-3">
                <a class=PRIMARY_BUTTON href="/aktarim" rel="external">"Aktarıma git"</a>
                <a class=SECONDARY_BUTTON href="/" rel="external">"Ana sayfa"</a>
            </div>
        </section>
    }
}
