//! Güncelleme sayfası: kurulu sürüm, son denetimin sonucu, "Şimdi denetle" ve dosyadan
//! güncelleme. Güncellemeyi sunucu değil, cihazdaki güncelleyici yapar
//! (`deploy/pi/dirhem-guncelle`); sayfa onun yazdığı durumu gösterir ve ona istek bırakır
//! (`server/src/update.rs`).
//!
//! Güncelleme sürerken sunucu kısa süre kapanır. Sayfa durumu sormayı sürdürür; yeni sürüm
//! açılınca kendini yeniler ki tarayıcıda eski arayüz kalmasın.

use std::time::Duration;

use dirhem_api_types::{Permission, UpdateRun, UpdateSource, UpdateState, UpdateStatus};
use gloo_net::http::Request;
use leptos::ev;
use leptos::prelude::*;
use leptos::task::spawn_local;
use leptos_router::components::A;

use crate::api::Fetch as _;
use crate::api::{self, ApiError};
use crate::ui::{LoadError, PRIMARY_BUTTON, PageHeader, SECONDARY_BUTTON, Toasts, can};

const CARD: &str = "mt-4 max-w-3xl rounded-xl bg-white p-4 shadow-sm";
const URL: &str = "/api/v1/system/update";

async fn status() -> Result<UpdateStatus, ApiError> {
    api::get(URL).await
}

/// "Şimdi denetle": güncelleyici son sürüme bakar, yenisi varsa kurar.
async fn check() -> Result<UpdateStatus, ApiError> {
    api::read(Request::post(&format!("{URL}/check")).fetch().await?).await
}

/// Paket dosyasını olduğu gibi (ham gövde) yükler; kurulumu güncelleyici yapar.
async fn upload(file: web_sys::File) -> Result<UpdateStatus, ApiError> {
    let request = Request::put(&format!("{URL}/package"))
        .header("Content-Type", "application/x-tar")
        .body(file)?;
    api::read(request.fetch().await?).await
}

/// Sürüm adı paketlendiği andır: "20261125-121500" → "25.11.2026 12:15".
pub fn version_label(version: &str) -> String {
    let digits = |range: std::ops::Range<usize>| {
        version
            .get(range)
            .filter(|part| part.bytes().all(|byte| byte.is_ascii_digit()))
    };
    match (
        version.len() == 15 && version.as_bytes()[8] == b'-',
        digits(0..4),
        digits(4..6),
        digits(6..8),
        digits(9..11),
        digits(11..13),
    ) {
        (true, Some(year), Some(month), Some(day), Some(hour), Some(minute)) => {
            format!("{day}.{month}.{year} {hour}:{minute}")
        }
        _ => version.to_owned(),
    }
}

fn state_label(state: UpdateState) -> &'static str {
    match state {
        UpdateState::Running => "Sürüyor",
        UpdateState::UpToDate => "Güncel",
        UpdateState::Installed => "Kuruldu",
        UpdateState::InstallFailed => "Kurulamadı",
        UpdateState::CheckFailed => "Denetlenemedi",
    }
}

fn source_label(source: UpdateSource) -> &'static str {
    match source {
        UpdateSource::Github => "internetten",
        UpdateSource::File => "yüklenen dosyadan",
        UpdateSource::Manual => "elle",
    }
}

/// Dosya boyutu, yukarı yuvarlanmış: "22 MB". (Kayan nokta hesabı projede yasak.)
fn megabytes(bytes: u64) -> String {
    format!("{} MB", bytes.div_ceil(1024 * 1024))
}

#[component]
pub fn UpdatePage() -> impl IntoView {
    let toasts = expect_context::<Toasts>();
    let allowed = can(Permission::SettingsEdit);
    let current = RwSignal::new(None::<Result<UpdateStatus, String>>);
    // Bir istek bırakıldı ya da güncelleme sürüyor: durum birkaç saniyede bir sorulur.
    let waiting = RwSignal::new(false);
    // Güncelleme sürerken sunucu cevap vermiyor (yeniden başlıyor).
    let restarting = RwSignal::new(false);
    // Düğmeye basıldı, cevap bekleniyor.
    let sending = RwSignal::new(false);
    // Sayfa açıldığında çalışan sürüm: değişirse arayüz de değişmiştir, sayfa yenilenir.
    let loaded_version = StoredValue::new(None::<Option<String>>);
    let chosen = RwSignal::new_local(None::<web_sys::File>);

    let refresh = move || {
        spawn_local(async move {
            match status().await {
                Ok(fresh) => {
                    restarting.set(false);
                    if loaded_version.get_value().is_none() {
                        loaded_version.set_value(Some(fresh.version.clone()));
                    }
                    let finished = waiting.get_untracked() && !fresh.busy;
                    let new_version = loaded_version.get_value() != Some(fresh.version.clone());
                    waiting.set(fresh.busy);
                    if finished && let Some(run) = &fresh.last_run {
                        toasts.show(run.message.clone());
                    }
                    current.set(Some(Ok(fresh)));
                    if finished && new_version {
                        // Kısa bir an sonuç görünsün, sonra yeni arayüz yüklensin.
                        set_timeout(
                            || {
                                let _ = window().location().reload();
                            },
                            Duration::from_secs(2),
                        );
                    }
                }
                // Güncelleme sürerken sunucunun susması beklenir; sormaya devam edilir.
                Err(_) if waiting.get_untracked() => restarting.set(true),
                Err(error) => current.set(Some(Err(error.message()))),
            }
        });
    };
    refresh();
    if let Ok(handle) = set_interval_with_handle(
        move || {
            if waiting.get_untracked() {
                refresh();
            }
        },
        Duration::from_secs(3),
    ) {
        on_cleanup(move || handle.clear());
    }

    // İstek kabul edilince sunucunun döndürdüğü durum gösterilir ve beklemeye geçilir.
    let accepted = move |result: Result<UpdateStatus, ApiError>| {
        match result {
            Ok(fresh) => {
                waiting.set(fresh.busy);
                current.set(Some(Ok(fresh)));
            }
            Err(error) => toasts.show(error.message()),
        }
        sending.set(false);
    };
    let check_now = move |_| {
        sending.set(true);
        spawn_local(async move { accepted(check().await) });
    };
    let on_choose = move |event: ev::Event| {
        let input: web_sys::HtmlInputElement = event_target(&event);
        chosen.set(input.files().and_then(|files| files.get(0)));
    };
    let install_file = move |_| {
        let Some(file) = chosen.get_untracked() else {
            return;
        };
        sending.set(true);
        spawn_local(async move {
            accepted(upload(file).await);
            chosen.set(None);
        });
    };
    let idle = move || !waiting.get() && !sending.get();

    view! {
        <PageHeader
            title="Güncelleme"
            lead="Programın yeni sürümü her gece kendiliğinden kurulur. Burada kurulu sürümü ve son denetimin sonucunu görür, beklemeden denetletir ya da size gönderilen güncelleme dosyasını yüklersiniz."
        />
        {move || match current.get() {
            None => view! { <p class="mt-4 text-slate-500">"Yükleniyor…"</p> }.into_any(),
            Some(Err(message)) => view! { <LoadError message /> }.into_any(),
            Some(Ok(status)) => {
                let UpdateStatus { available, version, last_run, last_check_at, warning, log, .. } = status;
                view! {
                    {warning.map(|warning| view! {
                        <p role="alert" class="mt-4 max-w-3xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                            {warning}
                        </p>
                    })}
                    <Show when=move || waiting.get()>
                        <p role="status" class="mt-4 max-w-3xl rounded-lg bg-sky-50 px-3 py-2 text-sm text-sky-900">
                            {move || if restarting.get() {
                                "Program yeniden başlıyor… Bu sayfayı kapatmayın; birazdan kendiliğinden yenilenir."
                            } else {
                                "Güncelleme sürüyor… Program yarım dakika kadar açılmayabilir; bu sayfa kendiliğinden yenilenir."
                            }}
                        </p>
                    </Show>
                    <section class=CARD aria-labelledby="surum-baslik">
                        <h2 id="surum-baslik" class="font-semibold">"Kurulu sürüm"</h2>
                        <p class="mt-1 text-lg">
                            {match &version {
                                Some(version) => version_label(version),
                                None => "Bilinmiyor (geliştirme kurulumu)".to_owned(),
                            }}
                        </p>
                        {version.map(|version| view! {
                            <p class="text-xs text-slate-500">{format!("sürüm adı {version}")}</p>
                        })}
                        {if available {
                            view! {
                                <LastRun run=last_run last_check_at />
                                <Show when=move || allowed.get()>
                                    <div class="mt-3 flex flex-wrap items-center gap-3">
                                        <button type="button" class=PRIMARY_BUTTON disabled=move || !idle() on:click=check_now>
                                            {move || if waiting.get() { "Güncelleme sürüyor…" } else { "Şimdi denetle" }}
                                        </button>
                                        <span class="text-sm text-slate-600">"Yeni sürüm varsa hemen kurulur."</span>
                                    </div>
                                </Show>
                            }.into_any()
                        } else {
                            view! {
                                <p class="mt-3 text-sm text-slate-600">
                                    "Bu kurulumda güncelleme düzeneği yok; güncelleme yalnızca ofisteki cihazda çalışır."
                                </p>
                            }.into_any()
                        }}
                    </section>
                    <Show when=move || available && allowed.get()>
                        <section class=CARD aria-labelledby="dosya-baslik">
                            <h2 id="dosya-baslik" class="font-semibold">"Dosyadan güncelle"</h2>
                            <p class="mt-1 text-sm text-slate-600">
                                "İnternet yokken ya da size bir güncelleme dosyası gönderildiğinde: dosyayı seçin, sonra \"Yükle ve kur\"a basın. Dosyanın adı "
                                <span class="whitespace-nowrap font-medium">"dirhem-….tar"</span>
                                " biçimindedir."
                            </p>
                            <div class="mt-3 flex flex-wrap items-center gap-3">
                                <label class=format!("{SECONDARY_BUTTON} cursor-pointer")>
                                    "Dosya seç"
                                    <input
                                        type="file"
                                        aria-label="Güncelleme dosyası"
                                        accept=".tar,application/x-tar"
                                        class="sr-only"
                                        disabled=move || !idle()
                                        on:change=on_choose
                                    />
                                </label>
                                <span class="min-w-0 break-all text-sm text-slate-700">
                                    {move || match chosen.get() {
                                        Some(file) => format!("{} ({})", file.name(), megabytes(file.size() as u64)),
                                        None => "Dosya seçilmedi.".to_owned(),
                                    }}
                                </span>
                            </div>
                            <button
                                type="button"
                                class=format!("{PRIMARY_BUTTON} mt-3")
                                disabled=move || !idle() || chosen.with(Option::is_none)
                                on:click=install_file
                            >
                                {move || if sending.get() { "Yükleniyor…" } else { "Yükle ve kur" }}
                            </button>
                        </section>
                    </Show>
                    {log.map(|log| view! {
                        <details class=CARD>
                            <summary class="cursor-pointer font-semibold">"Son güncellemenin günlüğü"</summary>
                            <p class="mt-2 text-sm text-slate-600">
                                "Bir sorun olduğunda destek için: bu metni kopyalayıp gönderebilirsiniz."
                            </p>
                            <pre class="mt-2 max-h-96 overflow-auto rounded-lg bg-slate-50 p-3 text-xs leading-relaxed text-slate-800">{log}</pre>
                        </details>
                    })}
                }.into_any()
            }
        }}
    }
}

/// Güncelleyicinin son çalışması: ne zaman, hangi yoldan, sonuç.
#[component]
fn LastRun(run: Option<UpdateRun>, last_check_at: Option<String>) -> impl IntoView {
    let Some(run) = run else {
        return view! {
            <p class="mt-3 text-sm text-slate-600">
                "Henüz güncelleme denetimi yapılmadı. İlki bu gece kendiliğinden yapılır."
            </p>
        }
        .into_any();
    };
    let tone = match run.state {
        UpdateState::InstallFailed | UpdateState::CheckFailed => "bg-amber-100 text-amber-900",
        UpdateState::Installed => "bg-emerald-100 text-emerald-900",
        UpdateState::Running | UpdateState::UpToDate => "bg-slate-100 text-slate-700",
    };
    view! {
        <dl class="mt-3 grid gap-x-4 gap-y-1 text-sm sm:grid-cols-[auto_1fr]">
            <dt class="text-slate-500">"Son denetim"</dt>
            <dd>
                {format!("{} ({})", run.at, source_label(run.source))}
                <span class=format!("ml-2 inline-block rounded px-1.5 py-0.5 text-xs {tone}")>
                    {state_label(run.state)}
                </span>
            </dd>
            <dt class="text-slate-500">"Sonuç"</dt>
            <dd>
                {run.message}
                {run.version
                    .filter(|_| matches!(run.state, UpdateState::Installed | UpdateState::InstallFailed))
                    .map(|version| format!(" (sürüm {})", version_label(&version)))}
            </dd>
            {last_check_at.map(|at| view! {
                <dt class="text-slate-500">"İnternetten son denetim"</dt>
                <dd>{at}</dd>
            })}
        </dl>
    }
    .into_any()
}

/// Ana sayfadaki uyarı: sürüm kurulamadı ya da güncellemeler günlerdir denetlenemiyor.
/// Yalnızca güncelleme yapabilene (firma ayarları izni) görünür.
#[component]
pub fn UpdateBanner() -> impl IntoView {
    let allowed = can(Permission::SettingsEdit);
    let current = RwSignal::new(None::<UpdateStatus>);
    Effect::new(move |_| {
        if allowed.get() {
            spawn_local(async move { current.set(status().await.ok()) });
        }
    });
    move || {
        let warning = current.get().and_then(|status| status.warning)?;
        Some(view! {
            <p role="alert" class="mt-3 max-w-5xl rounded-lg bg-amber-50 px-3 py-2 text-sm text-amber-900">
                {warning}
                " "
                <A href="/guncelleme" attr:class="font-medium underline">"Güncelleme"</A>
            </p>
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn version_names_read_as_the_moment_they_were_packaged() {
        assert_eq!(version_label("20261125-121500"), "25.11.2026 12:15");
        // Tanınmayan ad olduğu gibi gösterilir.
        assert_eq!(version_label("0.1.0"), "0.1.0");
        assert_eq!(version_label("2026112512150000"), "2026112512150000");
        assert_eq!(version_label("2026ab25-121500"), "2026ab25-121500");
        assert_eq!(version_label("sürüm-ğüşiöç12"), "sürüm-ğüşiöç12");
    }

    #[test]
    fn sizes_round_up_to_whole_megabytes() {
        assert_eq!(megabytes(1), "1 MB");
        assert_eq!(megabytes(22 * 1024 * 1024), "22 MB");
        assert_eq!(megabytes(22 * 1024 * 1024 + 1), "23 MB");
    }
}
