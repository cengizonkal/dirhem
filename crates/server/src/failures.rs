//! Hata kayıtları ("Ayarlar → Hata kayıtları", `settings.edit`): beklenmeyen sunucu hatalarının
//! izi.
//!
//! Beklenmeyen hata kullanıcıya ayrıntısız gösterilir ("Sunucuda beklenmeyen bir hata oluştu.")
//! ve bir kod taşır (`Problem::reference`). Ayrıntı günlüğe ve bu tabloya yazılır. Destek isteyen
//! kullanıcı kodu yollar; firma ayarlarını değiştirebilen kaydı sayfada bulur ve kopyalar. Böylece
//! cihazın günlüğüne ulaşmak gerekmez.
//!
//! Kayıt, hatayı üreten işlemden bağımsız yazılır (o işlem geri alınmıştır). Tabloda en yeni
//! [`KEEP`] kayıt kalır.

use axum::extract::{Request, State};
use axum::middleware::Next;
use axum::response::Response;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, Permission, ServerErrorRow};
use uuid::Uuid;

use crate::error::{ApiError, Failure};
use crate::{AppState, authz};

/// Tabloda kalan kayıt sayısı.
const KEEP: i64 = 200;
/// Ayrıntının en uzun hali (harf): uzun bir SQL metni tabloyu doldurmasın.
const DETAIL_LIMIT: usize = 4000;

pub fn protected_routes() -> Router<AppState> {
    Router::new().route("/api/v1/system/errors", get(list))
}

/// Hata kaydının yazılması için beklenen en uzun süre.
const SAVE_WAIT: std::time::Duration = std::time::Duration::from_secs(2);

/// Bütün uçları saran katman: cevap beklenmeyen bir hatanın izini taşıyorsa (`Failure`) kaydeder.
/// İsteğin yalnız yolu yazılır; sorgu (arama metni) yazılmaz.
pub async fn record(State(state): State<AppState>, request: Request, next: Next) -> Response {
    let asked = format!("{} {}", request.method(), request.uri().path());
    let response = next.run(request).await;
    if let Some(failure) = response.extensions().get::<Failure>() {
        // Hata çoğu zaman veritabanının kendisindendir (bağlantı yok, havuz dolu). Kayıt cevabı
        // bekletmesin: kısa sürede yazılamazsa bırakılır; iz günlükte kalır (`error.rs`).
        let outcome = tokio::time::timeout(SAVE_WAIT, save(&state, failure, &asked)).await;
        let problem = match outcome {
            Ok(Ok(())) => None,
            Ok(Err(error)) => Some(error.to_string()),
            Err(_) => Some("veritabanı zamanında cevap vermedi".to_owned()),
        };
        if let Some(problem) = problem {
            tracing::error!(kod = %failure.reference, error = %problem, "hata kaydı yazılamadı");
        }
    }
    response
}

async fn save(state: &AppState, failure: &Failure, asked: &str) -> Result<(), sqlx::Error> {
    let detail: String = failure.detail.chars().take(DETAIL_LIMIT).collect();
    let version = state
        .release
        .clone()
        .unwrap_or_else(|| env!("CARGO_PKG_VERSION").to_owned());
    sqlx::query(
        "INSERT INTO server_errors (id, reference, request, detail, version)
         VALUES ($1, $2, $3, $4, $5)",
    )
    .bind(Uuid::now_v7())
    .bind(&failure.reference)
    .bind(asked)
    .bind(detail)
    .bind(version)
    .execute(&state.db)
    .await?;
    sqlx::query(
        "DELETE FROM server_errors
          WHERE id IN (SELECT id FROM server_errors ORDER BY occurred_at DESC, id DESC OFFSET $1)",
    )
    .bind(KEEP)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Hata kayıtları, en yenisi başta.
async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<ServerErrorRow>>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let rows: Vec<(String, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT reference,
                to_char(
                    occurred_at AT TIME ZONE
                        coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                    'DD.MM.YYYY HH24:MI'),
                request, detail, version
           FROM server_errors
          ORDER BY occurred_at DESC, id DESC",
    )
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(reference, at, request, detail, version)| ServerErrorRow {
                reference,
                at,
                request,
                detail,
                version,
            })
            .collect(),
    ))
}
