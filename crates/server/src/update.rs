//! Güncelleme durumu ve istekleri ("Güncelleme" sayfası).
//!
//! Güncellemeyi sunucu yapmaz; yetkisi yoktur. Pi'de root olarak çalışan güncelleyici yapar
//! (`deploy/pi/dirhem-guncelle`): her gece güncelleme deposuna bakar, yeni sürümü önce test
//! ortamına sonra canlıya kurar, bozulursa geri alır. Sunucunun işi iki dizinle sınırlıdır:
//!
//! - durum dizini (`DIRHEM_UPDATE_DIR`): güncelleyici yazar, sunucu okur. `durum` son
//!   çalışmanın sonucu, `son-denetim` depoya en son ulaşılan an, `gunluk` son çalışmanın
//!   çıktısı. Dosyalar `anahtar=değer` satırlarıdır.
//! - istek dizini (`DIRHEM_UPDATE_REQUEST_DIR`): sunucu yazar, güncelleyici okur. `istek`
//!   dosyası (`denetle` ya da `dosya`) belirince systemd güncelleyiciyi başlatır; `dosya`
//!   isteğinin yanında yüklenen paket (`paket.tar`) durur.
//!
//! Yüklenen paketin içeriğine sunucu bakmaz: imzasını güncelleyici doğrular, imzasız ya da
//! kurulu olandan eski paket kurulmaz.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use axum::body::Body;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, Permission, UpdateRun, UpdateSource, UpdateState, UpdateStatus,
};
use http_body_util::BodyExt;
use tokio::io::AsyncWriteExt;

use crate::error::ApiError;
use crate::{AppState, audit, authz};

/// Güncelleyiciyle paylaşılan dizinler (Pi'de `deploy/pi/setup.sh` kurar).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Paths {
    /// Güncelleyicinin yazdığı durum dosyaları.
    pub status_dir: PathBuf,
    /// Sunucunun istek bıraktığı dizin.
    pub request_dir: PathBuf,
}

/// Yüklenen paketin en büyük boyutu (güncelleyicideki sınırla aynı).
const MAX_PACKAGE_BYTES: u64 = 400 * 1024 * 1024;
/// Bundan küçük dosya paket olamaz (boş ya da yanlış dosya seçilmiş).
const MIN_PACKAGE_BYTES: u64 = 1024;
/// Güncelleyici en çok bu kadar çalışır (systemd'deki süre sınırı); daha eski bir "sürüyor"
/// durumu yarıda kesilmiş demektir.
const RUNNING_STALE_SECS: u64 = 45 * 60;
/// Depoya bu kadar gündür ulaşılamıyorsa uyarılır; tek gecelik internet kesintisi uyarı olmaz.
const CHECK_STALE_DAYS: u64 = 7;
/// Günlüğün arayüze gönderilen son kısmı.
const LOG_TAIL_BYTES: usize = 32 * 1024;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/update", get(status))
        .route("/api/v1/system/update/check", post(check))
        .route(
            "/api/v1/system/update/package",
            // Gövde diske akıtılır; boyutu orada sayılır.
            put(upload).layer(DefaultBodyLimit::disable()),
        )
}

/// Çalışan sürüm: ikilinin durduğu sürüm dizininin adı (`/opt/dirhem/releases/<sürüm>/`).
/// Geliştirme makinesinde (dizin adı sürüm biçiminde değilken) yoktur.
pub fn running_release() -> Option<String> {
    release_of(&std::env::current_exe().ok()?)
}

fn release_of(executable: &Path) -> Option<String> {
    let name = executable.parent()?.file_name()?.to_str()?;
    is_release(name).then(|| name.to_owned())
}

/// Sürüm adı semver (`1.4.2`) ya da, önceki sürümlerde, paketlendiği andır (`YYYYAAGG-SSDDss`).
/// Güncelleyicideki `surum_gecerli` ile aynı kural (deploy/pi/ortak.sh).
fn is_release(name: &str) -> bool {
    is_semver(name) || is_timestamp(name)
}

fn is_semver(name: &str) -> bool {
    let parts: Vec<&str> = name.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            (1..=9).contains(&part.len())
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (*part == "0" || !part.starts_with('0'))
        })
}

fn is_timestamp(name: &str) -> bool {
    name.len() == 15
        && name.bytes().enumerate().all(|(index, byte)| {
            if index == 8 {
                byte == b'-'
            } else {
                byte.is_ascii_digit()
            }
        })
}

fn now_epoch() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs())
        .unwrap_or_default()
}

/// `anahtar=değer` satırları.
fn fields(text: &str) -> HashMap<&str, &str> {
    text.lines()
        .filter_map(|line| line.split_once('='))
        .collect()
}

/// Güncelleyicinin `durum` dosyası. Tanınmayan ya da eksik dosyada `None`.
fn parse_run(text: &str, now: u64) -> Option<UpdateRun> {
    let fields = fields(text);
    let mut state = match *fields.get("durum")? {
        "calisiyor" => UpdateState::Running,
        "guncel" => UpdateState::UpToDate,
        "kuruldu" => UpdateState::Installed,
        "kurulamadi" => UpdateState::InstallFailed,
        "denetlenemedi" => UpdateState::CheckFailed,
        _ => return None,
    };
    let source = match fields.get("kaynak").copied() {
        Some("github") => UpdateSource::Github,
        Some("dosya") => UpdateSource::File,
        _ => UpdateSource::Manual,
    };
    let mut message = fields.get("mesaj").copied().unwrap_or_default().to_owned();
    // Güncelleyici sonucunu yazamadan durduysa (elektrik kesintisi) durum "sürüyor"da kalır.
    let started = fields
        .get("epoch")
        .and_then(|epoch| epoch.parse::<u64>().ok());
    if state == UpdateState::Running
        && started.is_none_or(|started| now.saturating_sub(started) > RUNNING_STALE_SECS)
    {
        state = UpdateState::InstallFailed;
        message = "Güncelleme tamamlanmadı (yarıda kesilmiş olabilir). \"Şimdi denetle\" ile \
                   yeniden deneyin."
            .to_owned();
    }
    Some(UpdateRun {
        state,
        at: fields.get("zaman").copied().unwrap_or_default().to_owned(),
        source,
        version: fields
            .get("surum")
            .filter(|version| !version.is_empty())
            .map(|version| (*version).to_owned()),
        message,
    })
}

/// Yöneticinin görmesi gereken durum: sürüm kurulamadı ya da güncellemeler günlerdir
/// denetlenemiyor. Ana sayfada ve "Güncelleme" sayfasında gösterilir.
fn warning(last_run: Option<&UpdateRun>, last_check: Option<u64>, now: u64) -> Option<String> {
    let run = last_run?;
    let days_since_check = last_check.map(|at| now.saturating_sub(at) / 86_400);
    match run.state {
        UpdateState::InstallFailed => Some(format!(
            "Son güncelleme kurulamadı ({}): {}",
            run.at, run.message
        )),
        UpdateState::CheckFailed => match days_since_check {
            Some(days) if days < CHECK_STALE_DAYS => None,
            Some(days) => Some(format!(
                "Güncellemeler {days} gündür denetlenemiyor: {}",
                run.message
            )),
            None => Some(format!("Güncellemeler denetlenemiyor: {}", run.message)),
        },
        // Gece denetimi hiç çalışmıyorsa (durum eski bir başarıda kalmışsa) da fark edilsin.
        _ => days_since_check
            .filter(|days| *days >= CHECK_STALE_DAYS)
            .map(|days| format!("Güncellemeler {days} gündür denetlenmedi.")),
    }
}

/// Dosyanın sonu (bozuk UTF-8 yer tutucuyla).
async fn read_tail(path: &Path) -> Option<String> {
    let bytes = tokio::fs::read(path).await.ok()?;
    let tail = &bytes[bytes.len().saturating_sub(LOG_TAIL_BYTES)..];
    let text = String::from_utf8_lossy(tail);
    // Kesilen ilk satır atılır.
    let text = if bytes.len() > LOG_TAIL_BYTES {
        text.split_once('\n').map_or("", |(_, rest)| rest)
    } else {
        &text
    };
    (!text.trim().is_empty()).then(|| text.trim_end().to_owned())
}

/// Güncelleme durumu; düzenek yoksa (`DIRHEM_UPDATE_DIR` tanımlı değilse) yalnızca sürüm.
pub async fn load(state: &AppState) -> UpdateStatus {
    let version = state.release.clone();
    let Some(paths) = &state.update else {
        return UpdateStatus {
            available: false,
            version,
            last_run: None,
            last_check_at: None,
            busy: false,
            warning: None,
            log: None,
        };
    };
    let now = now_epoch();
    let run_text = tokio::fs::read_to_string(paths.status_dir.join("durum"))
        .await
        .unwrap_or_default();
    let last_run = parse_run(&run_text, now);
    let check_text = tokio::fs::read_to_string(paths.status_dir.join("son-denetim"))
        .await
        .unwrap_or_default();
    let check = fields(&check_text);
    let last_check = check.get("epoch").and_then(|epoch| epoch.parse().ok());
    let pending = tokio::fs::try_exists(paths.request_dir.join("istek"))
        .await
        .unwrap_or(false);
    UpdateStatus {
        available: true,
        version,
        busy: pending
            || last_run
                .as_ref()
                .is_some_and(|run| run.state == UpdateState::Running),
        warning: warning(last_run.as_ref(), last_check, now),
        last_run,
        last_check_at: check.get("zaman").map(|at| (*at).to_owned()),
        log: read_tail(&paths.status_dir.join("gunluk")).await,
    }
}

async fn status(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<UpdateStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    Ok(Json(load(&state).await))
}

/// İstek kabul edilebilir mi: düzenek var mı, başka bir güncelleme sürüyor mu.
async fn ready(state: &AppState) -> Result<&Paths, ApiError> {
    let paths = state
        .update
        .as_ref()
        .ok_or_else(|| ApiError::Conflict("Bu kurulumda güncelleme düzeneği yok.".to_owned()))?;
    if load(state).await.busy {
        return Err(ApiError::Conflict(
            "Bir güncelleme sürüyor; bitmesini bekleyin.".to_owned(),
        ));
    }
    Ok(paths)
}

/// İsteği bırakır. Dosya tek adımda belirir: güncelleyici yarım yazılmış istek görmez.
async fn request(paths: &Paths, kind: &str) -> Result<(), ApiError> {
    let partial = paths.request_dir.join("istek.partial");
    tokio::fs::write(&partial, kind)
        .await
        .map_err(ApiError::internal)?;
    tokio::fs::rename(&partial, paths.request_dir.join("istek"))
        .await
        .map_err(ApiError::internal)
}

async fn record(state: &AppState, user: &CurrentUser, summary: String) -> Result<(), ApiError> {
    let mut connection = state.db.acquire().await?;
    audit::record(
        &mut connection,
        user,
        audit::Entry {
            action: "create",
            entity_type: "system_update",
            entity_id: None,
            summary,
            changes: None,
        },
    )
    .await?;
    Ok(())
}

/// "Şimdi denetle": güncelleyici depodaki son sürüme bakar, yenisi varsa kurar.
async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<(StatusCode, Json<UpdateStatus>), ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let paths = ready(&state).await?;
    request(paths, "denetle").await?;
    record(&state, &user, "Güncelleme denetimi istendi".to_owned()).await?;
    Ok((StatusCode::ACCEPTED, Json(load(&state).await)))
}

/// "Dosyadan güncelle": paket ham gövde olarak yüklenir ve kurulması istenir.
async fn upload(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    mut body: Body,
) -> Result<(StatusCode, Json<UpdateStatus>), ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let paths = ready(&state).await?;
    let partial = paths.request_dir.join("paket.tar.partial");
    let size = match receive(&mut body, &partial).await {
        Ok(size) => size,
        Err(error) => {
            tokio::fs::remove_file(&partial).await.ok();
            return Err(error);
        }
    };
    tokio::fs::rename(&partial, paths.request_dir.join("paket.tar"))
        .await
        .map_err(ApiError::internal)?;
    request(paths, "dosya").await?;
    record(
        &state,
        &user,
        format!(
            "Güncelleme paketi yüklendi ({} MB)",
            size.div_ceil(1024 * 1024)
        ),
    )
    .await?;
    Ok((StatusCode::ACCEPTED, Json(load(&state).await)))
}

/// Gövdeyi dosyaya akıtır (paket onlarca MB'tır; bellekte tutulmaz). Yazılan bayt sayısı döner.
async fn receive(body: &mut Body, path: &Path) -> Result<u64, ApiError> {
    let mut file = tokio::fs::File::create(path)
        .await
        .map_err(ApiError::internal)?;
    let mut size: u64 = 0;
    while let Some(frame) = body.frame().await {
        let frame = frame.map_err(|_| ApiError::BadRequest("yükleme yarıda kesildi".to_owned()))?;
        let Ok(data) = frame.into_data() else {
            continue;
        };
        size += data.len() as u64;
        if size > MAX_PACKAGE_BYTES {
            return Err(ApiError::Conflict(
                "Dosya bir güncelleme paketi olamayacak kadar büyük.".to_owned(),
            ));
        }
        file.write_all(&data).await.map_err(ApiError::internal)?;
    }
    file.sync_all().await.map_err(ApiError::internal)?;
    if size < MIN_PACKAGE_BYTES {
        return Err(ApiError::Conflict(
            "Dosya boş ya da bir güncelleme paketi değil.".to_owned(),
        ));
    }
    Ok(size)
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOW: u64 = 1_795_600_000;

    fn run(state: UpdateState) -> UpdateRun {
        UpdateRun {
            state,
            at: "25.11.2026 03:15".to_owned(),
            source: UpdateSource::Github,
            version: None,
            message: "GitHub'a ulaşılamadı.".to_owned(),
        }
    }

    #[test]
    fn release_is_the_name_of_the_release_directory() {
        let release = |path: &str| release_of(Path::new(path));
        assert_eq!(
            release("/opt/dirhem/releases/20261125-121500/dirhem-server"),
            Some("20261125-121500".to_owned())
        );
        assert_eq!(
            release("/opt/dirhem/releases/1.10.0/dirhem-server"),
            Some("1.10.0".to_owned())
        );
        assert_eq!(
            release("/opt/dirhem/releases/0.0.0/dirhem-server"),
            Some("0.0.0".to_owned())
        );
        assert_eq!(release("/home/x/dirhem/target/debug/dirhem-server"), None);
        assert_eq!(
            release("/opt/dirhem/releases/2026112-5121500/dirhem-server"),
            None
        );
        for wrong in [
            "1.0",
            "1.0.0.0",
            "01.0.0",
            "1..0",
            "1.0.0-rc.1",
            "v1.0.0",
            "1.0.a",
            "1234567890.0.0",
        ] {
            assert_eq!(
                release(&format!("/opt/dirhem/releases/{wrong}/dirhem-server")),
                None,
                "{wrong}"
            );
        }
        assert_eq!(release("dirhem-server"), None);
    }

    #[test]
    fn reads_the_updater_status_file() {
        let text = "durum=kuruldu\nzaman=25.11.2026 03:21\nepoch=1795599000\nkaynak=github\n\
                    surum=20261125-121500\nmesaj=Yeni sürüm kuruldu (test, canlı).\n";
        assert_eq!(
            parse_run(text, NOW),
            Some(UpdateRun {
                state: UpdateState::Installed,
                at: "25.11.2026 03:21".to_owned(),
                source: UpdateSource::Github,
                version: Some("20261125-121500".to_owned()),
                message: "Yeni sürüm kuruldu (test, canlı).".to_owned(),
            })
        );
        // Mesajdaki eşittir işareti değerin parçasıdır; boş sürüm yok sayılır.
        let run = parse_run(
            "durum=denetlenemedi\nkaynak=dosya\nsurum=\nmesaj=a=b\n",
            NOW,
        )
        .unwrap();
        assert_eq!(run.state, UpdateState::CheckFailed);
        assert_eq!(run.source, UpdateSource::File);
        assert_eq!(run.version, None);
        assert_eq!(run.message, "a=b");
        assert_eq!(parse_run("", NOW), None);
        assert_eq!(parse_run("durum=bilinmeyen\n", NOW), None);
    }

    #[test]
    fn a_run_that_never_finished_is_reported_as_failed() {
        let started =
            |epoch: u64| format!("durum=calisiyor\nepoch={epoch}\nmesaj=Güncelleme sürüyor.\n");
        let fresh = parse_run(&started(NOW - 60), NOW).unwrap();
        assert_eq!(fresh.state, UpdateState::Running);
        let stale = parse_run(&started(NOW - RUNNING_STALE_SECS - 1), NOW).unwrap();
        assert_eq!(stale.state, UpdateState::InstallFailed);
        assert!(stale.message.contains("tamamlanmadı"));
        // Zamanı okunamayan "sürüyor" da sürüyor sayılmaz.
        let unknown = parse_run("durum=calisiyor\n", NOW).unwrap();
        assert_eq!(unknown.state, UpdateState::InstallFailed);
    }

    #[test]
    fn warns_about_failed_installs_and_long_outages_only() {
        let day = 86_400;
        assert_eq!(warning(None, None, NOW), None);
        assert_eq!(
            warning(Some(&run(UpdateState::UpToDate)), Some(NOW - day), NOW),
            None
        );
        assert_eq!(warning(Some(&run(UpdateState::Installed)), None, NOW), None);
        assert!(
            warning(Some(&run(UpdateState::InstallFailed)), Some(NOW), NOW)
                .unwrap()
                .starts_with("Son güncelleme kurulamadı (25.11.2026 03:15)")
        );
        // Tek gecelik kesinti uyarı değildir; bir hafta sürerse uyarılır.
        assert_eq!(
            warning(Some(&run(UpdateState::CheckFailed)), Some(NOW - day), NOW),
            None
        );
        assert_eq!(
            warning(
                Some(&run(UpdateState::CheckFailed)),
                Some(NOW - 8 * day),
                NOW
            )
            .unwrap(),
            "Güncellemeler 8 gündür denetlenemiyor: GitHub'a ulaşılamadı."
        );
        // Depoya hiç ulaşılamadıysa (ör. internet yok) hemen uyarılır.
        assert_eq!(
            warning(Some(&run(UpdateState::CheckFailed)), None, NOW).unwrap(),
            "Güncellemeler denetlenemiyor: GitHub'a ulaşılamadı."
        );
        // Gece denetimi durmuşsa eski bir başarı da uyarıya döner.
        assert_eq!(
            warning(Some(&run(UpdateState::UpToDate)), Some(NOW - 9 * day), NOW).unwrap(),
            "Güncellemeler 9 gündür denetlenmedi."
        );
    }
}
