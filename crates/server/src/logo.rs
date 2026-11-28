//! Firma logosu ve giriş ekranının firma bilgisi.
//!
//! Logo veritabanında tek satırdır (`company_logo`): gece yedeğine kendiliğinden girer. Yüklenen
//! resim (PNG, JPEG, WebP) çözülür, uzun kenarı `LONG_SIDE`'a küçültülür ve PNG olarak yazılır;
//! saydamlık korunur, EXIF atılır. SVG kabul edilmez: tarayıcıda betik taşıyabilir.
//!
//! Giriş ekranı firmanın adını ve logosunu oturum açılmadan gösterir: `GET /api/v1/branding` ve
//! logonun kendisi oturum istemez. İkisi de faturada zaten yazan bilgidir.

use std::io::Cursor;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::http::{HeaderMap, HeaderValue, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{Branding, CurrentUser, Permission, Settings};
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits};
use sha2::{Digest, Sha256};

use crate::error::ApiError;
use crate::{AppState, audit, authz, settings};

/// En büyük yükleme: 5 MB.
const MAX_BYTES: usize = 5 * 1024 * 1024;
/// Saklanan logonun uzun kenarı, piksel. Baskıda 15 mm yükseklikte keskin kalır.
const LONG_SIDE: u32 = 800;

pub fn public_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/branding", get(branding))
        .route("/api/v1/branding/logo", get(download))
}

pub fn protected_routes() -> Router<AppState> {
    Router::new().route(
        "/api/v1/settings/logo",
        put(upload)
            .delete(remove)
            .layer(DefaultBodyLimit::max(MAX_BYTES + 1024)),
    )
}

/// Baskı başlıkları için logo (PNG); yoksa `None`.
pub async fn load(db: &sqlx::PgPool) -> Result<Option<Vec<u8>>, ApiError> {
    Ok(sqlx::query_scalar("SELECT content FROM company_logo")
        .fetch_optional(db)
        .await?)
}

async fn branding(State(state): State<AppState>) -> Result<Json<Branding>, ApiError> {
    let names: Option<(String, Option<String>)> =
        sqlx::query_as("SELECT legal_name, short_name FROM company_settings")
            .fetch_optional(&state.db)
            .await?;
    let sha256: Option<String> = sqlx::query_scalar("SELECT sha256 FROM company_logo")
        .fetch_optional(&state.db)
        .await?;
    Ok(Json(Branding {
        name: names.map(|(legal, short)| short.unwrap_or(legal)),
        // Logo değişince adres de değişir: tarayıcı eskisini göstermez.
        logo_url: sha256.map(|sha| format!("/api/v1/branding/logo?v={}", &sha[..12])),
    }))
}

async fn download(State(state): State<AppState>, headers: HeaderMap) -> Result<Response, ApiError> {
    let found: Option<(Vec<u8>, String)> =
        sqlx::query_as("SELECT content, sha256 FROM company_logo")
            .fetch_optional(&state.db)
            .await?;
    let (content, sha256) = found.ok_or(ApiError::NotFound)?;
    let etag = format!("\"{sha256}\"");
    let cache = [
        (header::ETAG, etag.clone()),
        (header::CACHE_CONTROL, "no-cache".to_owned()),
    ];
    let unchanged = headers
        .get(header::IF_NONE_MATCH)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|value| value.split(',').any(|tag| tag.trim() == etag));
    if unchanged {
        return Ok((StatusCode::NOT_MODIFIED, cache).into_response());
    }
    let mut response = (cache, content).into_response();
    response
        .headers_mut()
        .insert(header::CONTENT_TYPE, HeaderValue::from_static("image/png"));
    Ok(response)
}

async fn upload(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<Settings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    if body.is_empty() || body.len() > MAX_BYTES {
        return Err(ApiError::field(
            "logo",
            "Logo dosyası boş ya da 5 MB'tan büyük.",
        ));
    }
    // Çözmek ve yeniden yazmak Pi'de bir saniye kadar sürebilir.
    let png = tokio::task::spawn_blocking(move || normalize(&body))
        .await
        .map_err(ApiError::internal)?
        .map_err(|message| ApiError::field("logo", message))?;
    let sha256: String = Sha256::digest(&png)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect();

    let mut tx = state.db.begin().await?;
    let had: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM company_logo)")
        .fetch_one(&mut *tx)
        .await?;
    sqlx::query(
        "INSERT INTO company_logo (id, content, sha256) VALUES (true, $1, $2)
         ON CONFLICT (id) DO UPDATE SET content = $1, sha256 = $2, updated_at = now()",
    )
    .bind(&png)
    .bind(&sha256)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: if had { "update" } else { "create" },
            entity_type: "settings",
            entity_id: None,
            summary: if had {
                "Firma logosu değiştirildi".to_owned()
            } else {
                "Firma logosu eklendi".to_owned()
            },
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    settings::load(&state.db).await.map(Json)
}

async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Settings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    let removed = sqlx::query("DELETE FROM company_logo")
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if removed > 0 {
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "delete",
                entity_type: "settings",
                entity_id: None,
                summary: "Firma logosu kaldırıldı".to_owned(),
                changes: None,
            },
        )
        .await?;
    }
    tx.commit().await?;
    settings::load(&state.db).await.map(Json)
}

/// Resmi çözer, yönünü uygular, uzun kenarı `LONG_SIDE`'dan büyükse küçültür ve PNG olarak
/// yazar. Hata cümlesi kullanıcıya gösterilir.
fn normalize(body: &[u8]) -> Result<Vec<u8>, &'static str> {
    const NOT_AN_IMAGE: &str = "Logo PNG, JPEG ya da WebP resmi olmalı.";
    let mut reader = ImageReader::new(Cursor::new(body))
        .with_guessed_format()
        .map_err(|_| NOT_AN_IMAGE)?;
    if !matches!(
        reader.format(),
        Some(ImageFormat::Png | ImageFormat::Jpeg | ImageFormat::WebP)
    ) {
        return Err(NOT_AN_IMAGE);
    }
    // Küçük bir dosya çok büyük bir resme açılabilir: Pi'nin belleği korunur.
    let mut limits = Limits::default();
    limits.max_image_width = Some(8_000);
    limits.max_image_height = Some(8_000);
    limits.max_alloc = Some(256 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().map_err(|_| NOT_AN_IMAGE)?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).map_err(|_| NOT_AN_IMAGE)?;
    image.apply_orientation(orientation);
    if image.width() < 16 || image.height() < 16 {
        return Err("Logo çok küçük: en az 16×16 piksel olmalı.");
    }
    if image.width().max(image.height()) > LONG_SIDE {
        // En-boy oranı korunur.
        image = image.resize(LONG_SIDE, LONG_SIDE, FilterType::CatmullRom);
    }
    let mut out = Vec::new();
    image
        .write_to(&mut Cursor::new(&mut out), ImageFormat::Png)
        .map_err(|_| NOT_AN_IMAGE)?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, RgbaImage};

    fn encode(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        DynamicImage::ImageRgba8(image.clone())
            .write_to(&mut Cursor::new(&mut out), format)
            .unwrap();
        out
    }

    fn decode(png: &[u8]) -> DynamicImage {
        image::load_from_memory_with_format(png, ImageFormat::Png).unwrap()
    }

    #[test]
    fn a_large_logo_is_shrunk_and_keeps_its_transparency() {
        let logo = RgbaImage::from_fn(2400, 600, |x, _| {
            if x < 1200 {
                Rgba([200, 30, 30, 255])
            } else {
                Rgba([0, 0, 0, 0])
            }
        });
        let png = normalize(&encode(&logo, ImageFormat::Png)).unwrap();
        let out = decode(&png);
        assert_eq!((out.width(), out.height()), (800, 200));
        assert!(out.color().has_alpha());
        assert_eq!(out.to_rgba8().get_pixel(790, 100).0[3], 0);
    }

    #[test]
    fn a_small_jpeg_becomes_a_png_of_the_same_size() {
        let logo = RgbaImage::from_pixel(300, 120, Rgba([20, 60, 120, 255]));
        let mut jpeg = Vec::new();
        image::codecs::jpeg::JpegEncoder::new(&mut jpeg)
            .write_image(
                DynamicImage::ImageRgba8(logo).to_rgb8().as_raw(),
                300,
                120,
                image::ExtendedColorType::Rgb8,
            )
            .unwrap();
        let out = decode(&normalize(&jpeg).unwrap());
        assert_eq!((out.width(), out.height()), (300, 120));
    }

    #[test]
    fn other_files_are_refused() {
        assert!(normalize(b"<svg xmlns='http://www.w3.org/2000/svg'></svg>").is_err());
        assert!(normalize(b"%PDF-1.7").is_err());
        assert!(normalize(&[]).is_err());
        let tiny = RgbaImage::from_pixel(8, 8, Rgba([0, 0, 0, 255]));
        assert_eq!(
            normalize(&encode(&tiny, ImageFormat::Png)),
            Err("Logo çok küçük: en az 16×16 piksel olmalı.")
        );
    }
}
