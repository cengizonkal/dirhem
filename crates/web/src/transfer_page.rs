//! Aktarım (`/aktarim`, `settings.edit`): eski programdan tek bir Excel dosyasıyla geçiş
//! (`server/src/transfer`, docs/aktarim-dosyasi.md).
//!
//! Sayfa boş şablonu ve örnek dosyayı indirir. Seçilen dosyayı sunucu denetler; hata yoksa
//! aktarımı dener ve geri alır (ön izleme), böylece "Yazılacaklar" yazılacak olanın tam
//! kendisidir. "Aktar…" onaydan sonra aynı dosyayı yazar. Hatalar sayfa, satır ve sütunla
//! listelenir; ofis hatayı dosyada düzeltir ve dosyayı yeniden seçer.

use dirhem_api_types::{TransferProblem, TransferProblemLevel, TransferReport};
use gloo_net::http::Request;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;
use wasm_bindgen::JsCast;

use crate::api::Fetch as _;
use crate::api::{self, ApiError};
use crate::ui::{Confirm, ErrorAlert, PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON, TD, TH, THEAD};

const CARD: &str = "mt-4 max-w-4xl space-y-3 rounded-xl bg-white p-4 shadow-sm sm:p-5";
const TEMPLATE: &str = "/api/v1/transfer/template";
const SAMPLE: &str = "/api/v1/transfer/sample";
const CHECK: &str = "/api/v1/transfer/check";
const IMPORT: &str = "/api/v1/transfer/import";
const MARKED: &str = "/api/v1/transfer/marked";
const EXPORT: &str = "/api/v1/transfer/export";

async fn send(url: &str, file: web_sys::File) -> Result<TransferReport, ApiError> {
    let request = Request::post(url)
        .header("Content-Type", "application/octet-stream")
        .body(file)?;
    api::read(request.fetch().await?).await
}

/// Hataları işaretli dosyayı ister ve tarayıcıya kaydettirir.
async fn download_marked(file: web_sys::File, name: String) -> Result<(), String> {
    let request = Request::post(MARKED)
        .header("Content-Type", "application/octet-stream")
        .body(file)
        .map_err(|error| error.to_string())?;
    let response = request.fetch().await.map_err(|error| error.message())?;
    if !response.ok() {
        return Err("İşaretli dosya hazırlanamadı.".to_owned());
    }
    let bytes = response.binary().await.map_err(|error| error.to_string())?;
    let array = js_sys::Uint8Array::from(bytes.as_slice());
    let parts = js_sys::Array::of1(&array);
    let options = web_sys::BlobPropertyBag::new();
    options.set_type("application/vnd.openxmlformats-officedocument.spreadsheetml.sheet");
    let blob = web_sys::Blob::new_with_u8_array_sequence_and_options(&parts, &options)
        .map_err(|_| "Dosya hazırlanamadı.".to_owned())?;
    let url = web_sys::Url::create_object_url_with_blob(&blob)
        .map_err(|_| "Dosya hazırlanamadı.".to_owned())?;
    let link: web_sys::HtmlAnchorElement = document()
        .create_element("a")
        .map_err(|_| "Dosya hazırlanamadı.".to_owned())?
        .unchecked_into();
    link.set_href(&url);
    link.set_download(&name);
    link.click();
    let _ = web_sys::Url::revoke_object_url(&url);
    Ok(())
}

/// "ornek.xlsx" → "ornek-hatalar.xlsx".
fn marked_name(name: &str) -> String {
    let stem = name.strip_suffix(".xlsx").unwrap_or(name);
    format!("{stem}-hatalar.xlsx")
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

/// Özet cümlesi ve kötü mü.
fn summary(report: &TransferReport) -> (String, bool) {
    let (errors, warnings) = (report.errors(), report.warnings());
    if report.applied {
        return (
            "Aktarıldı. Aynı dosyayı yeniden seçerseniz hiçbir şey değişmez.".to_owned(),
            false,
        );
    }
    if report.sheets.is_empty() && errors == 0 {
        return (
            "Dosyada veri yok. Şablonu doldurun ve dosyayı yeniden seçin.".to_owned(),
            true,
        );
    }
    match (errors, warnings) {
        (0, 0) => (
            "Dosyada hata yok. Yazılacakları okuyun ve \"Aktar…\"a basın.".to_owned(),
            false,
        ),
        (0, w) => (
            format!("Dosyada hata yok. {w} uyarıyı kontrol edin ve \"Aktar…\"a basın."),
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

/// Onay sorusu: ne eklenecek, ne değişecek.
fn question(report: &TransferReport) -> String {
    let added: u32 = report.sections.iter().map(|s| s.added).sum();
    let updated: u32 = report.sections.iter().map(|s| s.updated).sum();
    format!(
        "Dirhem {added} kayıt ekler ve {updated} kaydı değiştirir. Aynı dosyayı yeniden \
         seçerseniz kayıtlar ikinci kez eklenmez. Aktarılsın mı?"
    )
}

#[component]
pub fn TransferPage() -> impl IntoView {
    let chosen = RwSignal::new_local(None::<web_sys::File>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let report = RwSignal::new(None::<TransferReport>);
    let asking = RwSignal::new(false);

    let run = move |url: &'static str| {
        let Some(file) = chosen.get_untracked() else {
            return;
        };
        busy.set(true);
        error.set(None);
        spawn_local(async move {
            match send(url, file).await {
                Ok(result) => report.set(Some(result)),
                Err(failure) => {
                    if url == CHECK {
                        report.set(None);
                    }
                    error.set(Some(error_text(&failure)));
                }
            }
            busy.set(false);
        });
    };
    let on_choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        let file = input.files().and_then(|files| files.get(0));
        // Aynı dosya düzeltilip yeniden seçilebilsin.
        input.set_value("");
        let Some(file) = file else {
            return;
        };
        chosen.set(Some(file));
        report.set(None);
        // Denetim hiçbir şey yazmaz: dosya seçilince kendiliğinden çalışır.
        run(CHECK);
    };
    let import = Callback::new(move |()| {
        asking.set(false);
        run(IMPORT);
    });
    let marking = RwSignal::new(false);
    let mark = move |_| {
        let Some(file) = chosen.get_untracked() else {
            return;
        };
        marking.set(true);
        let name = marked_name(&file.name());
        spawn_local(async move {
            if let Err(message) = download_marked(file, name).await {
                error.set(Some(message));
            }
            marking.set(false);
        });
    };
    let has_problems = move || report.with(|r| r.as_ref().is_some_and(|r| !r.problems.is_empty()));
    let applied = move || report.with(|r| r.as_ref().is_some_and(|r| r.applied));
    let can_import = move || {
        report.with(|r| {
            r.as_ref()
                .is_some_and(|r| !r.applied && r.errors() == 0 && !r.sections.is_empty())
        })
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
                "Doldurduğunuz dosyayı seçin. Dirhem dosyayı okur, denetler ve ne yazılacağını gösterir. Bu adım hiçbir şey yazmaz."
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
        {move || report.get().map(|report| view! { <Report report /> })}
        <Show when=has_problems>
            <section class=CARD aria-labelledby="isaret-baslik">
                <h2 id="isaret-baslik" class="font-semibold">"Hataları dosyada görün"</h2>
                <p class="text-sm text-slate-600">
                    "Dirhem dosyanızı geri verir: hatalı hücre kırmızı, uyarı sarıdır. Hücrenin notu ne yapılacağını söyler. İlk sayfa bütün sorunların listesidir."
                </p>
                <button
                    type="button"
                    class=SECONDARY_BUTTON
                    disabled=move || marking.get()
                    on:click=mark
                >
                    {move || if marking.get() { "Hazırlanıyor…" } else { "Hataları dosyada işaretle" }}
                </button>
            </section>
        </Show>
        <Show when=applied>
            <section class=CARD aria-labelledby="sonra-baslik">
                <h2 id="sonra-baslik" class="font-semibold">"Sonraki işler"</h2>
                <ul class="list-disc space-y-1 pl-5 text-sm text-slate-700">
                    <li>
                        "Açılış kayıtlarını kontrol edin: "
                        <A href="/acilis" attr:class="font-medium underline">"Açılış (geçiş günü)"</A>
                    </li>
                    <li>
                        "Matbu forma bir deneme baskısı alın: "
                        <A href="/baski-denemesi" attr:class="font-medium underline">"Baskı denemesi"</A>
                    </li>
                    <li>
                        "İlk faturayı Dirhem'den kesin: "
                        <A href="/satis/yeni" attr:class="font-medium underline">"Yeni fatura"</A>
                    </li>
                </ul>
            </section>
        </Show>
        <Show when=can_import>
            <section class=CARD aria-labelledby="aktar-baslik">
                <h2 id="aktar-baslik" class="font-semibold">"3. Aktar"</h2>
                <p class="text-sm text-slate-600">
                    "Dirhem yazılacakların hepsini bir defada yazar. Bir kayıt yazılamazsa hiçbiri yazılmaz."
                </p>
                <button
                    type="button"
                    class=PRIMARY_BUTTON
                    disabled=move || busy.get()
                    on:click=move |_| asking.set(true)
                >
                    "Aktar…"
                </button>
            </section>
        </Show>
        <section class=CARD aria-labelledby="disa-baslik">
            <h2 id="disa-baslik" class="font-semibold">"Dışa aktarım"</h2>
            <p class="text-sm text-slate-600">
                "Dirhem'deki bütün veriyi aynı biçimde indirin: kartlar, bugünkü bakiyeler, açık kalemler, stok, çekler, krediler ve arşiv. Dosya yeni bir Dirhem kurulumuna yüklenir. Gelir ve gider hesapları dosyada yoktur."
            </p>
            <a class=SECONDARY_BUTTON href=EXPORT download="" rel="external">"Tüm verimi indir"</a>
        </section>
        <Show when=move || asking.get()>
            <Confirm
                question=Signal::derive(move || report.with(|r| r.as_ref().map(question).unwrap_or_default()))
                confirm="Aktar"
                busy=Signal::derive(move || busy.get())
                on_confirm=import
                on_cancel=Callback::new(move |()| asking.set(false))
            />
        </Show>
    }
}

#[component]
fn Report(report: TransferReport) -> impl IntoView {
    let (text, bad) = summary(&report);
    let TransferReport {
        applied,
        transition_day,
        source,
        sheets,
        problems,
        sections,
        changes,
        next_invoice_no,
        next_form_no,
        controls,
    } = report;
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
                {next_invoice_no.map(|no| view! {
                    <dt class="text-slate-500">"Sıradaki fatura numarası"</dt>
                    <dd>{no}</dd>
                })}
                {next_form_no.map(|no| view! {
                    <dt class="text-slate-500">"Sıradaki matbu no"</dt>
                    <dd>{no}</dd>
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
        {(!sections.is_empty()).then(|| view! {
            <section class=CARD aria-labelledby="yazilacak-baslik">
                <h2 id="yazilacak-baslik" class="font-semibold">
                    {if applied { "Yazılanlar" } else { "Yazılacaklar" }}
                </h2>
                <div class="overflow-x-auto">
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=TH>"Kayıt"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Yeni"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Değişen"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Aynı"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Yazılmayan"</th>
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {sections
                                .into_iter()
                                .map(|s| view! {
                                    <tr>
                                        <td class=TD>{s.title}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{s.added}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{s.updated}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{s.unchanged}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{s.skipped}</td>
                                    </tr>
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            </section>
        })}
        {(!controls.is_empty()).then(|| view! {
            <section class=CARD aria-labelledby="kontrol-baslik">
                <h2 id="kontrol-baslik" class="font-semibold">"Kontrol"</h2>
                <p class="text-sm text-slate-600">
                    "Kontrol sayfasındaki toplamlar eski programın raporlarındandır. Dirhem'in yazdığı toplam onlarla aynı olmalı."
                </p>
                <div class="overflow-x-auto">
                    <table class="w-full text-left text-sm">
                        <thead class=THEAD>
                            <tr>
                                <th scope="col" class=TH>"Toplam"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Eski program"</th>
                                <th scope="col" class=format!("{TH} text-right")>"Dirhem"</th>
                                <th scope="col" class=TH><span class="sr-only">"Durum"</span></th>
                            </tr>
                        </thead>
                        <tbody class="divide-y divide-slate-100">
                            {controls
                                .into_iter()
                                .map(|c| view! {
                                    <tr class=("bg-amber-50", !c.ok)>
                                        <td class=TD>{format!("{} ({})", c.item, c.currency)}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{c.expected}</td>
                                        <td class=format!("{TD} text-right tabular-nums")>{c.found}</td>
                                        <td class=TD>{if c.ok { "✓ tutuyor" } else { "tutmuyor" }}</td>
                                    </tr>
                                })
                                .collect_view()}
                        </tbody>
                    </table>
                </div>
            </section>
        })}
        {(!changes.is_empty()).then(|| {
            let count = changes.len();
            view! {
                <details class=CARD open=count <= 10>
                    <summary class="cursor-pointer font-semibold">
                        {format!("Değişen alanlar ({count})")}
                    </summary>
                    <p class="mt-2 text-sm text-slate-600">
                        "Bu kayıtlar Dirhem'de var. Dosyadaki değer Dirhem'deki değerin yerine yazılır. Boş hücre bir şey silmez."
                    </p>
                    <ul class="mt-2 list-disc space-y-1 pl-5 text-sm text-slate-700">
                        {changes.into_iter().map(|change| view! { <li class="break-words">{change}</li> }).collect_view()}
                    </ul>
                </details>
            }
        })}
        <Problems title="Uyarılar" items=warnings error=false />
    }
}

#[component]
fn Problems(title: &'static str, items: Vec<TransferProblem>, error: bool) -> impl IntoView {
    (!items.is_empty()).then(|| {
        let count = items.len();
        let lead = if error {
            "Dosyada hata varken hiçbir şey yazılmaz. Her hatayı dosyada düzeltin."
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
