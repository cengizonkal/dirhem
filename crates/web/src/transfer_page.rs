//! Aktarım (`/aktarim`, `settings.edit`): eski programdan tek bir Excel dosyasıyla geçiş
//! (`server/src/transfer`, docs/aktarim-dosyasi.md).
//!
//! Sayfa boş şablonu ve örnek dosyayı indirir. Seçilen dosyayı sunucu denetler ve hiçbir şey
//! yazmaz; hatalar sayfa, satır ve sütunla listelenir. Ofis hatayı dosyada düzeltir ve dosyayı
//! yeniden seçer.

use dirhem_api_types::{TransferCheck, TransferProblem, TransferProblemLevel};
use gloo_net::http::Request;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api::{self, ApiError};
use crate::ui::{ErrorAlert, PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON};

const CARD: &str = "mt-4 max-w-4xl space-y-3 rounded-xl bg-white p-4 shadow-sm sm:p-5";
const TEMPLATE: &str = "/api/v1/transfer/template";
const SAMPLE: &str = "/api/v1/transfer/sample";
const CHECK: &str = "/api/v1/transfer/check";

async fn send(url: &str, file: web_sys::File) -> Result<TransferCheck, ApiError> {
    let request = Request::post(url)
        .header("Content-Type", "application/octet-stream")
        .body(file)?;
    api::read(request.send().await?).await
}

fn error_text(error: &ApiError) -> String {
    match error.field_errors().first() {
        Some(field) => field.message.clone(),
        None => error.message(),
    }
}

/// Sorunun yeri: "Stok · satır 14 · SKT".
fn place(problem: &TransferProblem) -> String {
    let mut parts = Vec::new();
    if let Some(sheet) = &problem.sheet {
        parts.push(sheet.clone());
    }
    if let Some(row) = problem.row {
        parts.push(format!("satır {row}"));
    }
    if let Some(column) = &problem.column {
        parts.push(column.clone());
    }
    if parts.is_empty() {
        "Dosya".to_owned()
    } else {
        parts.join(" · ")
    }
}

/// Özet cümlesi: hata ve uyarı sayısı.
fn summary(check: &TransferCheck) -> (String, bool) {
    let (errors, warnings) = (check.errors(), check.warnings());
    if check.sheets.is_empty() && errors == 0 {
        return (
            "Dosyada veri yok. Şablonu doldurun ve dosyayı yeniden seçin.".to_owned(),
            true,
        );
    }
    match (errors, warnings) {
        (0, 0) => ("Dosyada hata yok.".to_owned(), false),
        (0, w) => (
            format!("Dosyada hata yok. {w} uyarıyı kontrol edin."),
            false,
        ),
        (e, 0) => (
            format!("Dosyada {e} hata var. Hataları dosyada düzeltin ve dosyayı yeniden seçin."),
            true,
        ),
        (e, w) => (
            format!(
                "Dosyada {e} hata ve {w} uyarı var. Hataları dosyada düzeltin ve dosyayı yeniden seçin."
            ),
            true,
        ),
    }
}

#[component]
pub fn TransferPage() -> impl IntoView {
    let chosen = RwSignal::new_local(None::<web_sys::File>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<TransferCheck>);

    let on_choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let file = input.files().and_then(|files| files.get(0));
        // Aynı dosya düzeltilip yeniden seçilebilsin.
        input.set_value("");
        let Some(file) = file else {
            return;
        };
        chosen.set(Some(file.clone()));
        report.set(None);
        error.set(None);
        busy.set(true);
        spawn_local(async move {
            match send(CHECK, file).await {
                Ok(result) => report.set(Some(result)),
                Err(failure) => error.set(Some(error_text(&failure))),
            }
            busy.set(false);
        });
    };

    view! {
        <PageHeader
            title="Aktarım"
            lead="Eski programdaki veriyi tek bir Excel dosyasıyla Dirhem'e taşıyın: kartlar, açılış bakiyeleri, açık kalemler, stok ve geçmiş belgeler. Önce şablonu indirin ve doldurun. Sonra dosyayı seçin. Dirhem dosyayı denetler ve hataları satırıyla gösterir."
        />
        <section class=CARD aria-labelledby="sablon-baslik">
            <h2 id="sablon-baslik" class="font-semibold">"1. Şablon"</h2>
            <p class="text-sm text-slate-600">
                "Şablonun her sayfası bir kayıt türüdür. Başlığı * ile biten sütun zorunludur. \"Açıklama\" sayfası her sütunu anlatır. Örnek dosya sahte bir firmanın verisiyle doludur."
            </p>
            <div class="flex flex-wrap gap-3">
                // `download` ve `rel="external"`: yönlendirici bağlantıyı sayfa sanmaz, tarayıcı
                // dosyayı kaydeder.
                <a class=PRIMARY_BUTTON href=TEMPLATE download="" rel="external">"Boş şablonu indir"</a>
                <a class=SECONDARY_BUTTON href=SAMPLE download="" rel="external">"Örnek dosyayı indir"</a>
            </div>
        </section>
        <section class=CARD aria-labelledby="dosya-baslik">
            <h2 id="dosya-baslik" class="font-semibold">"2. Dosyayı denetle"</h2>
            <p class="text-sm text-slate-600">
                "Doldurduğunuz dosyayı seçin. Dirhem dosyayı okur ve denetler. Bu adım hiçbir şey yazmaz."
            </p>
            <div class="flex flex-wrap items-center gap-3">
                <label class=format!("{PRIMARY_BUTTON} cursor-pointer")>
                    {move || if busy.get() { "Okunuyor…" } else { "Dosya seç" }}
                    <input
                        type="file"
                        aria-label="Aktarım dosyası"
                        accept=".xlsx,application/vnd.openxmlformats-officedocument.spreadsheetml.sheet"
                        class="sr-only"
                        disabled=move || busy.get()
                        on:change=on_choose
                    />
                </label>
                <span class="min-w-0 break-all text-sm text-slate-700">
                    {move || match chosen.get() {
                        Some(file) => file.name(),
                        None => "Dosya seçilmedi.".to_owned(),
                    }}
                </span>
            </div>
            <ErrorAlert message=error />
        </section>
        {move || report.get().map(|check| view! { <Report check /> })}
    }
}

#[component]
fn Report(check: TransferCheck) -> impl IntoView {
    let (text, bad) = summary(&check);
    let TransferCheck {
        transition_day,
        source,
        sheets,
        problems,
    } = check;
    let (errors, warnings): (Vec<_>, Vec<_>) = problems
        .into_iter()
        .partition(|problem| problem.level == TransferProblemLevel::Error);
    view! {
        <section class=CARD aria-labelledby="denetim-baslik">
            <h2 id="denetim-baslik" class="font-semibold">"Denetim"</h2>
            <p
                role="status"
                class="rounded-lg px-3 py-2 text-sm"
                class=("bg-red-50", bad)
                class=("text-red-900", bad)
                class=("bg-emerald-50", !bad)
                class=("text-emerald-900", !bad)
            >
                {text}
            </p>
            <dl class="grid grid-cols-[auto_1fr] gap-x-4 gap-y-1 text-sm">
                <dt class="text-slate-500">"Geçiş günü"</dt>
                <dd>{transition_day.unwrap_or_else(|| "yok".to_owned())}</dd>
                {source.map(|source| view! {
                    <dt class="text-slate-500">"Kaynak program"</dt>
                    <dd class="break-words">{source}</dd>
                })}
            </dl>
            {(!sheets.is_empty()).then(|| view! {
                <ul class="grid gap-x-6 gap-y-1 text-sm sm:grid-cols-2" aria-label="Okunan sayfalar">
                    {sheets
                        .into_iter()
                        .map(|sheet| view! {
                            <li class="flex justify-between gap-3 border-b border-slate-100 py-1">
                                <span>{sheet.sheet}</span>
                                <span class="tabular-nums text-slate-600">{format!("{} satır", sheet.rows)}</span>
                            </li>
                        })
                        .collect_view()}
                </ul>
            })}
        </section>
        <Problems title="Hatalar" items=errors error=true />
        <Problems title="Uyarılar" items=warnings error=false />
    }
}

#[component]
fn Problems(title: &'static str, items: Vec<TransferProblem>, error: bool) -> impl IntoView {
    (!items.is_empty()).then(|| {
        let count = items.len();
        let lead = if error {
            "Hatalı satır aktarılmaz. Her hatayı dosyada düzeltin."
        } else {
            "Uyarı aktarımı durdurmaz. Kayıtları kontrol edin."
        };
        view! {
            <section class=CARD aria-label=title>
                <h2 class="font-semibold">{format!("{title} ({count})")}</h2>
                <p class="text-sm text-slate-600">{lead}</p>
                <ul class="space-y-2 text-sm">
                    {items
                        .into_iter()
                        .map(|problem| {
                            let at = place(&problem);
                            view! {
                                <li
                                    class="rounded-lg px-3 py-2"
                                    class=("bg-red-50", error)
                                    class=("text-red-950", error)
                                    class=("bg-amber-50", !error)
                                    class=("text-amber-950", !error)
                                >
                                    <span class="block font-medium">{at}</span>
                                    {problem.value.map(|value| view! {
                                        <span class="block break-all text-slate-700">{format!("Değer: {value}")}</span>
                                    })}
                                    <span class="block break-words">{problem.message}</span>
                                </li>
                            }
                        })
                        .collect_view()}
                </ul>
            </section>
        }
    })
}
