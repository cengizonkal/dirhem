//! Yedek sayfası: gece yedeğinin durumu ve veritabanının şimdiki yedeğinin indirilmesi
//! (`server/src/backup.rs`). İndirme düz bir bağlantıdır: tarayıcı dosyayı kaydeder.

use dirhem_api_types::{BackupState, BackupStatus, DiskSpace};
use leptos::prelude::*;
use leptos::task::spawn_local;

use crate::api;
use crate::ui::{PRIMARY_BUTTON, PageHeader};

const CARD: &str = "mt-4 max-w-3xl rounded-xl bg-white p-4 shadow-sm";
const DOWNLOAD: &str = "/api/v1/system/backup/download";

/// Gece yedeğinin durumu ve kötüyse `true`.
fn night_text(status: &BackupStatus) -> (String, bool) {
    let at = status.last_backup_at.clone().unwrap_or_default();
    let hours = status.age_hours.unwrap_or_default();
    match status.state {
        BackupState::Ok => (format!("Son gece yedeği: {at} · {hours} saat önce"), false),
        BackupState::Stale => (
            format!(
                "Son gece yedeği: {at} · {hours} saat önce. Gece yedeği alınamıyor: geliştiriciye \
                 haber verin."
            ),
            true,
        ),
        BackupState::Missing => (
            "Gece yedeği yok. Geliştiriciye haber verin.".to_owned(),
            true,
        ),
        BackupState::Unknown => (
            "Bu kurulumda gece yedeği yok. Gece yedeği yalnız ofisteki cihazda alınır.".to_owned(),
            false,
        ),
    }
}

#[component]
pub fn BackupPage() -> impl IntoView {
    let status = RwSignal::new(None::<Result<BackupStatus, String>>);
    spawn_local(async move {
        let fresh = api::get::<BackupStatus>("/api/v1/system/backup")
            .await
            .map_err(|error| error.message());
        status.set(Some(fresh));
    });
    let pressed = RwSignal::new(false);

    view! {
        <PageHeader
            title="Yedek"
            lead="Kayıtların yedeği her gece bu cihazda alınır. Cihaz bozulursa yedek de gider. Bu yüzden yedeği sık sık indirin ve cihazın dışında saklayın."
        />
        <section class=CARD aria-labelledby="indir-baslik">
            <h2 id="indir-baslik" class="font-semibold">"Şimdiki yedeği indir"</h2>
            <p class="mt-1 text-sm text-slate-600">
                "Dosya bütün kayıtları içerir: faturalar, cariler, stok, kasa, maaşlar ve kullanıcılar. Dosyayı USB belleğe ya da başka bir bilgisayara kopyalayın. Dosyayı kimseyle paylaşmayın."
            </p>
            <div class="mt-3 flex flex-wrap items-center gap-3">
                // `download` ve `rel="external"`: yönlendirici bağlantıyı sayfa sanmaz, tarayıcı
                // dosyayı kaydeder.
                <a class=PRIMARY_BUTTON href=DOWNLOAD download="" rel="external" on:click=move |_| pressed.set(true)>
                    "Yedeği indir"
                </a>
                <span class="text-sm text-slate-600">
                    {move || if pressed.get() {
                        "Yedek hazırlanıyor. Tarayıcı birkaç saniye içinde dosyayı kaydeder."
                    } else {
                        "Dosyanın adı \"dirhem-\" ile başlar ve \".dump\" ile biter."
                    }}
                </span>
            </div>
        </section>
        <section class=CARD aria-labelledby="gece-baslik">
            <h2 id="gece-baslik" class="font-semibold">"Gece yedeği"</h2>
            {move || match status.get() {
                None => view! { <p class="mt-1 text-sm text-slate-500">"Yükleniyor…"</p> }.into_any(),
                Some(Err(message)) => view! { <p class="mt-1 text-sm text-red-700">{message}</p> }.into_any(),
                Some(Ok(status)) => {
                    let (text, bad) = night_text(&status);
                    let disk = status.disk.map(|disk: DiskSpace| {
                        let low = disk.is_low();
                        view! {
                            <p class="mt-1 text-sm" class=("text-red-800", low) class=("text-slate-600", !low)>
                                {format!("Disk: {}", disk.describe())}
                            </p>
                        }
                    });
                    view! {
                        <p class="mt-1 text-sm" class=("text-red-800", bad) class=("text-slate-700", !bad)>
                            {text}
                        </p>
                        {disk}
                        <p class="mt-1 text-xs text-slate-500">
                            "Gece yedeği her gece 02:30'da alınır ve 30 gün saklanır. Belge ekleri de gece yedeğindedir."
                        </p>
                    }.into_any()
                }
            }}
        </section>
    }
}
