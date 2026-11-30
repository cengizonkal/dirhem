//! Yedek ("Ayarlar → Yedek", `settings.edit`): gece yedeğinin durumu ve veritabanının o anki
//! yedeğinin indirilmesi.
//!
//! İndirilen dosya gece yedeğiyle aynı biçimdedir (`pg_dump --format=custom`, `.dump`):
//! `pg_restore` ile geri yüklenir. Sunucu `pg_dump`'ı kendi veritabanı bağlantısıyla çalıştırır
//! (Pi'de parolasız soket; veritabanının sahibi sunucunun kullanıcısıdır). Dosya önce bellekte
//! tamamlanır ve `pg_restore`'un okuduğu imzayla denetlenir; yarım dosya indirilmez.
//!
//! Belge ekleri (fatura fotoğrafları, PDF'ler) bu dosyada yoktur; gece yedeğinde ayrıca durur.
//! Dosyada bütün kayıtlar, maaşlar ve parola özetleri vardır: her indirme değişiklik geçmişine
//! yazılır.

use std::process::Stdio;
use std::time::Duration;

use axum::extract::State;
use axum::http::header;
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{BackupStatus, CurrentUser, Permission};
use tokio::process::Command;

use crate::error::ApiError;
use crate::{AppState, audit, authz, weekly};

/// `pg_dump`'ın en uzun süresi; Pi'de veritabanı birkaç saniyede yedeklenir.
const TIMEOUT: Duration = Duration::from_secs(300);
/// `pg_dump --format=custom` dosyasının ilk baytları.
const MAGIC: &[u8] = b"PGDMP";
const TZ: &str = "coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia')";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/system/backup", get(status))
        .route("/api/v1/system/backup/download", get(download))
}

/// Gece yedeğinin durumu (son yedeğin zamanı, disk).
async fn status(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<BackupStatus>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut connection = state.db.acquire().await?;
    Ok(Json(
        weekly::backup_status(&mut connection, state.backup_dir.as_deref()).await?,
    ))
}

/// Veritabanının şimdiki yedeği, dosya olarak.
async fn download(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Response, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let Some(url) = state.database_url.as_deref() else {
        return Err(ApiError::Conflict(
            "Bu kurulumda veritabanı adresi bilinmiyor; yedek alınamaz.".to_owned(),
        ));
    };
    let stamp: String = sqlx::query_scalar(sqlx::AssertSqlSafe(format!(
        "SELECT to_char(now() AT TIME ZONE {TZ}, 'YYYYMMDD-HH24MISS')"
    )))
    .fetch_one(&state.db)
    .await?;
    let bytes = dump(url).await?;
    let file_name = format!("dirhem-{stamp}.dump");
    let mut connection = state.db.acquire().await?;
    audit::record(
        &mut connection,
        &user,
        audit::Entry {
            action: "download",
            entity_type: "backup",
            entity_id: None,
            summary: format!(
                "Veritabanı yedeği indirildi: {file_name} ({} KB)",
                bytes.len().div_ceil(1024)
            ),
            changes: None,
        },
    )
    .await?;
    Ok((
        [
            (header::CONTENT_TYPE, "application/octet-stream".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("attachment; filename=\"{file_name}\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        bytes,
    )
        .into_response())
}

/// `pg_dump --format=custom` çıktısı. Bağlantı adresi `--dbname` ile verilir (libpq adresi
/// okur); parola sorulmaz.
pub(crate) async fn dump(url: &str) -> Result<Vec<u8>, ApiError> {
    let run = Command::new("pg_dump")
        .arg("--format=custom")
        .arg("--no-password")
        .arg(format!("--dbname={url}"))
        .stdin(Stdio::null())
        .kill_on_drop(true)
        .output();
    let output = tokio::time::timeout(TIMEOUT, run)
        .await
        .map_err(|_| ApiError::internal("pg_dump süresinde bitmedi"))?
        .map_err(|error| ApiError::internal(format!("pg_dump çalıştırılamadı: {error}")))?;
    if !output.status.success() {
        return Err(ApiError::internal(format!(
            "pg_dump başarısız ({}): {}",
            output.status,
            String::from_utf8_lossy(&output.stderr).trim()
        )));
    }
    if !output.stdout.starts_with(MAGIC) {
        return Err(ApiError::internal("pg_dump çıktısı yedek dosyası değil"));
    }
    Ok(output.stdout)
}
