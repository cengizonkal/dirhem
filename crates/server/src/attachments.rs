//! Belge ekleri: alış faturasının fotoğrafı, masraf fişi, ithalat evrakı (Faz 2 3.5).
//!
//! Dosya diskte içeriğinin SHA-256 özetiyle adlanır (`ab/abcd…`): aynı dosya iki kez
//! yazılmaz, adı değişmez. Kayıt silinmez; belge gibi iz olarak kalır. Dizin gece yedeğine
//! girer (`deploy/pi/dirhem-backup`).
//!
//! Fotoğraflar saklanmadan önce küçültülür (`shrink`): telefonla çekilen fatura fotoğrafı
//! 3–5 MB tutar, yazısı okunur kalan 2000 piksellik JPEG'i birkaç yüz KB. Ekler, gece arşivi
//! ve yıl sonu kopyalarıyla aynı kartta üç kez yer kaplar; küçültülmezse kart birkaç yılda dolar.

use std::io::Cursor;
use std::path::PathBuf;

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, Path, Query, State};
use axum::http::{HeaderMap, StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{Attachment, CurrentUser};
use image::codecs::jpeg::JpegEncoder;
use image::imageops::FilterType;
use image::metadata::Orientation;
use image::{DynamicImage, ImageDecoder, ImageFormat, ImageReader, Limits, RgbImage};
use serde::Deserialize;
use sha2::{Digest, Sha256};
use uuid::Uuid;

use crate::error::ApiError;
use crate::{AppState, audit};

/// En büyük dosya: 15 MB (telefonla çekilmiş fatura fotoğrafı rahatça sığar).
const MAX_BYTES: usize = 15 * 1024 * 1024;

/// Küçültülen fotoğrafın uzun kenarı (piksel). A4 bir fatura bu boyda yaklaşık 170 dpi olur.
const PHOTO_LONG_SIDE: u32 = 2000;
/// Küçültülen fotoğrafın JPEG kalitesi.
const PHOTO_QUALITY: u8 = 80;
/// Uzun kenarı sınırı aşmayan ve bundan hafif fotoğrafa dokunulmaz.
const PHOTO_KEEP_BYTES: usize = 500 * 1024;

/// Eklenebilen kayıt türleri.
const ENTITY_TYPES: [&str; 9] = [
    "purchase_invoice",
    "sales_invoice",
    "expense",
    "import_file",
    "import_cost",
    "payment",
    "party",
    "fixed_asset",
    "loan",
];

/// Kabul edilen dosya türleri.
const CONTENT_TYPES: [&str; 5] = [
    "application/pdf",
    "image/jpeg",
    "image/png",
    "image/webp",
    "image/heic",
];

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/attachments", get(list))
        .route(
            "/api/v1/attachments/{id}",
            axum::routing::put(upload).layer(DefaultBodyLimit::max(MAX_BYTES + 1024)),
        )
        .route("/api/v1/attachments/{id}/file", get(download))
}

#[derive(Deserialize)]
struct Target {
    entity_type: String,
    entity_id: Uuid,
}

#[derive(Deserialize)]
struct UploadQuery {
    entity_type: String,
    entity_id: Uuid,
    file_name: String,
}

fn path_of(dir: &std::path::Path, sha256: &str) -> PathBuf {
    dir.join(&sha256[..2]).join(sha256)
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    entity_type: String,
    entity_id: Uuid,
    file_name: String,
    content_type: String,
    size_bytes: i64,
    uploaded_at: String,
    uploaded_by: String,
}

impl From<Row> for Attachment {
    fn from(row: Row) -> Self {
        Attachment {
            id: row.id,
            entity_type: row.entity_type,
            entity_id: row.entity_id,
            file_name: row.file_name,
            content_type: row.content_type,
            size_bytes: u64::try_from(row.size_bytes).unwrap_or_default(),
            uploaded_at: row.uploaded_at,
            uploaded_by: row.uploaded_by,
        }
    }
}

macro_rules! select {
    () => {
        "SELECT a.id, a.entity_type, a.entity_id, a.file_name, a.content_type, a.size_bytes,
                to_char(a.uploaded_at AT TIME ZONE
                        coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI') AS uploaded_at,
                u.display_name AS uploaded_by
           FROM attachments a JOIN users u ON u.id = a.uploaded_by"
    };
}

async fn list(
    State(state): State<AppState>,
    Query(target): Query<Target>,
) -> Result<Json<Vec<Attachment>>, ApiError> {
    let rows: Vec<Row> = sqlx::query_as(concat!(
        select!(),
        " WHERE a.entity_type = $1 AND a.entity_id = $2 ORDER BY a.uploaded_at"
    ))
    .bind(&target.entity_type)
    .bind(target.entity_id)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(rows.into_iter().map(Attachment::from).collect()))
}

async fn upload(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    Query(query): Query<UploadQuery>,
    headers: HeaderMap,
    body: Bytes,
) -> Result<(StatusCode, Json<Attachment>), ApiError> {
    let file_name: String = query
        .file_name
        .trim()
        .chars()
        .filter(|c| !c.is_control() && !matches!(c, '/' | '\\'))
        .take(200)
        .collect();
    let content_type = headers
        .get(header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .map(|v| {
            v.split(';')
                .next()
                .unwrap_or("")
                .trim()
                .to_ascii_lowercase()
        })
        .unwrap_or_default();
    let mut errors = crate::input::Errors::default();
    if !ENTITY_TYPES.contains(&query.entity_type.as_str()) {
        errors.add("entity_type", "Bu kayda ek eklenemez.");
    }
    if file_name.is_empty() {
        errors.add("file_name", "Dosya adı boş.");
    }
    if !CONTENT_TYPES.contains(&content_type.as_str()) {
        errors.add(
            "content_type",
            "Yalnızca PDF ya da fotoğraf (JPEG, PNG, WebP, HEIC) eklenir.",
        );
    }
    if body.is_empty() || body.len() > MAX_BYTES {
        errors.add("file", "Dosya boş ya da 15 MB'tan büyük.");
    }
    errors.finish()?;

    let mut connection = state.db.acquire().await?;
    let existing: Option<Row> = sqlx::query_as(concat!(select!(), " WHERE a.id = $1"))
        .bind(id)
        .fetch_optional(&mut *connection)
        .await?;
    if let Some(row) = existing {
        // Aynı yüklemenin tekrarı.
        return Ok((StatusCode::OK, Json(row.into())));
    }

    // Fotoğraf küçültülür; çözmek ve yeniden yazmak Pi'de bir saniye kadar sürer.
    let shrunk = tokio::task::spawn_blocking({
        let body = body.clone();
        let content_type = content_type.clone();
        move || shrink(&content_type, &body)
    })
    .await
    .map_err(ApiError::internal)?;
    let original_bytes = body.len();
    let (body, content_type, file_name) = match shrunk {
        Some(small) => (
            Bytes::from(small),
            "image/jpeg".to_owned(),
            jpeg_name(&file_name),
        ),
        None => (body, content_type, file_name),
    };
    let summary = if body.len() < original_bytes {
        format!(
            "Belge eklendi: {file_name} (fotoğraf {} KB'tan {} KB'a küçültüldü)",
            original_bytes / 1024,
            body.len() / 1024
        )
    } else {
        format!("Belge eklendi: {file_name}")
    };

    let sha256 = hex(&Sha256::digest(&body));
    let path = path_of(&state.files_dir, &sha256);
    if !path.exists() {
        let parent = path
            .parent()
            .ok_or_else(|| ApiError::internal("ek dizini"))?;
        tokio::fs::create_dir_all(parent)
            .await
            .map_err(ApiError::internal)?;
        // Yarım dosya kalmasın: önce geçici ada yazılır, sonra taşınır.
        let partial = parent.join(format!("{sha256}.{id}.partial"));
        tokio::fs::write(&partial, &body)
            .await
            .map_err(ApiError::internal)?;
        tokio::fs::rename(&partial, &path)
            .await
            .map_err(ApiError::internal)?;
    }

    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO attachments (id, entity_type, entity_id, file_name, content_type, size_bytes,
                                  sha256, uploaded_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(id)
    .bind(&query.entity_type)
    .bind(query.entity_id)
    .bind(&file_name)
    .bind(&content_type)
    .bind(body.len() as i64)
    .bind(&sha256)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "attach",
            // Tür yukarıda izinli türler listesinde denetlendi; geçmiş kaydı aynı türle yazılır.
            entity_type: ENTITY_TYPES
                .iter()
                .copied()
                .find(|t| *t == query.entity_type)
                .unwrap_or("party"),
            entity_id: Some(query.entity_id),
            summary,
            changes: None,
        },
    )
    .await?;
    let saved: Row = sqlx::query_as(concat!(select!(), " WHERE a.id = $1"))
        .bind(id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(saved.into())))
}

async fn download(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Response, ApiError> {
    let found: Option<(String, String, String)> =
        sqlx::query_as("SELECT file_name, content_type, sha256 FROM attachments WHERE id = $1")
            .bind(id)
            .fetch_optional(&state.db)
            .await?;
    let (file_name, content_type, sha256) = found.ok_or(ApiError::NotFound)?;
    let bytes = tokio::fs::read(path_of(&state.files_dir, &sha256))
        .await
        .map_err(|_| ApiError::internal(format!("ek dosyası diskte yok: {sha256}")))?;
    // Dosya adı başlıkta güvenli olsun diye ASCII dışı karakterler RFC 5987 ile kodlanır.
    let encoded: String = file_name
        .bytes()
        .map(|b| {
            if b.is_ascii_alphanumeric() || b".-_".contains(&b) {
                (b as char).to_string()
            } else {
                format!("%{b:02X}")
            }
        })
        .collect();
    Ok((
        [
            (header::CONTENT_TYPE, content_type),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename*=UTF-8''{encoded}"),
            ),
        ],
        bytes,
    )
        .into_response())
}

/// Fotoğrafı küçültür: uzun kenarı `PHOTO_LONG_SIDE`'a iner, JPEG olarak yazılır. Fotoğrafın
/// yönü (EXIF) uygulanır; EXIF'in kendisi, çekildiği yerin konumu da, atılır. Saydam kısımlar
/// beyaz olur. PDF, HEIC, çözülemeyen dosya, zaten küçük fotoğraf ya da küçülmeyen sonuç için
/// `None`: dosya olduğu gibi saklanır.
fn shrink(content_type: &str, body: &[u8]) -> Option<Vec<u8>> {
    let format = match content_type {
        "image/jpeg" => ImageFormat::Jpeg,
        "image/png" => ImageFormat::Png,
        "image/webp" => ImageFormat::WebP,
        _ => return None,
    };
    let mut reader = ImageReader::with_format(Cursor::new(body), format);
    // 15 MB'lık bir dosya, sıkıştırılmış hâlinden çok büyük bir resme açılabilir: Pi'nin
    // belleği korunur.
    let mut limits = Limits::default();
    limits.max_image_width = Some(12_000);
    limits.max_image_height = Some(12_000);
    limits.max_alloc = Some(512 * 1024 * 1024);
    reader.limits(limits);
    let mut decoder = reader.into_decoder().ok()?;
    let orientation = decoder.orientation().unwrap_or(Orientation::NoTransforms);
    let mut image = DynamicImage::from_decoder(decoder).ok()?;
    let oversized = image.width().max(image.height()) > PHOTO_LONG_SIDE;
    if !oversized && body.len() <= PHOTO_KEEP_BYTES {
        return None;
    }
    image.apply_orientation(orientation);
    if oversized {
        // En-boy oranı korunur: sonuç 2000×2000 kutusuna sığar.
        image = image.resize(PHOTO_LONG_SIDE, PHOTO_LONG_SIDE, FilterType::CatmullRom);
    }
    let mut out = Vec::new();
    JpegEncoder::new_with_quality(&mut out, PHOTO_QUALITY)
        .encode_image(&on_white(&image))
        .ok()?;
    (out.len() < body.len()).then_some(out)
}

/// Saydam kısımları beyaz zemine oturtur (JPEG'de saydamlık yoktur).
fn on_white(image: &DynamicImage) -> RgbImage {
    if !image.color().has_alpha() {
        return image.to_rgb8();
    }
    let rgba = image.to_rgba8();
    RgbImage::from_fn(rgba.width(), rgba.height(), |x, y| {
        let [r, g, b, a] = rgba.get_pixel(x, y).0;
        let alpha = u16::from(a);
        let mix =
            |c: u8| u8::try_from((u16::from(c) * alpha + 255 * (255 - alpha)) / 255).unwrap_or(255);
        image::Rgb([mix(r), mix(g), mix(b)])
    })
}

/// Küçültülen fotoğrafın adı `.jpg` ile biter: "IMG_1.PNG" → "IMG_1.jpg".
fn jpeg_name(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    if lower.ends_with(".jpg") || lower.ends_with(".jpeg") {
        return file_name.to_owned();
    }
    match file_name.rsplit_once('.') {
        Some((stem, _)) if !stem.is_empty() => format!("{stem}.jpg"),
        _ => format!("{file_name}.jpg"),
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use image::{ImageEncoder, Rgba, RgbaImage};

    /// Fatura fotoğrafına benzer, kolay sıkışmayan bir resim: düzensiz desen.
    fn photo(width: u32, height: u32) -> RgbaImage {
        RgbaImage::from_fn(width, height, |x, y| {
            let v = u8::try_from((x.wrapping_mul(7919) ^ y.wrapping_mul(104_729)) % 256).unwrap();
            Rgba([v, v.wrapping_add(40), v.wrapping_add(90), 255])
        })
    }

    fn encode(image: &RgbaImage, format: ImageFormat) -> Vec<u8> {
        let mut out = Vec::new();
        match format {
            ImageFormat::Png => image::codecs::png::PngEncoder::new(&mut out)
                .write_image(
                    image,
                    image.width(),
                    image.height(),
                    image::ExtendedColorType::Rgba8,
                )
                .unwrap(),
            _ => JpegEncoder::new_with_quality(&mut out, 95)
                .encode_image(&DynamicImage::ImageRgba8(image.clone()).to_rgb8())
                .unwrap(),
        }
        out
    }

    fn dimensions(jpeg: &[u8]) -> (u32, u32) {
        let image = image::load_from_memory_with_format(jpeg, ImageFormat::Jpeg).unwrap();
        (image.width(), image.height())
    }

    #[test]
    fn a_large_photo_is_shrunk_to_a_readable_jpeg() {
        let original = encode(&photo(2400, 1800), ImageFormat::Jpeg);
        let small = shrink("image/jpeg", &original).expect("küçültülmeli");
        assert_eq!(dimensions(&small), (2000, 1500));
        assert!(small.len() < original.len());
        // Dikey fotoğrafın uzun kenarı da 2000 olur.
        let portrait = encode(&photo(1500, 2600), ImageFormat::Jpeg);
        assert_eq!(
            dimensions(&shrink("image/jpeg", &portrait).unwrap()),
            (1154, 2000)
        );
    }

    #[test]
    fn a_png_becomes_a_jpeg_on_white() {
        let mut image = photo(2400, 1200);
        for x in 0..120 {
            for y in 0..120 {
                image.put_pixel(x, y, Rgba([0, 0, 0, 0]));
            }
        }
        let small = shrink("image/png", &encode(&image, ImageFormat::Png)).unwrap();
        let decoded = image::load_from_memory_with_format(&small, ImageFormat::Jpeg)
            .unwrap()
            .to_rgb8();
        assert_eq!((decoded.width(), decoded.height()), (2000, 1000));
        // Saydam köşe siyah değil beyaz olur (JPEG kaybı için pay bırakılır).
        assert!(decoded.get_pixel(40, 40).0.iter().all(|c| *c > 200));
    }

    #[test]
    fn small_photos_pdfs_and_unreadable_files_are_kept() {
        // Düz renkli, hafif bir fotoğraf.
        let plain = RgbaImage::from_fn(800, 600, |x, _| {
            let v = u8::try_from(x % 256).unwrap();
            Rgba([v, v, v, 255])
        });
        let small = encode(&plain, ImageFormat::Jpeg);
        assert!(small.len() <= PHOTO_KEEP_BYTES);
        assert_eq!(shrink("image/jpeg", &small), None);
        assert_eq!(shrink("application/pdf", b"%PDF-1.7"), None);
        assert_eq!(shrink("image/heic", &small), None);
        assert_eq!(shrink("image/jpeg", b"jpeg degil"), None);
    }

    #[test]
    fn a_shrunk_photo_is_named_jpg() {
        assert_eq!(jpeg_name("IMG_1.PNG"), "IMG_1.jpg");
        assert_eq!(jpeg_name("fatura.webp"), "fatura.jpg");
        assert_eq!(jpeg_name("foto.JPEG"), "foto.JPEG");
        assert_eq!(jpeg_name("fis"), "fis.jpg");
        assert_eq!(jpeg_name(".png"), ".png.jpg");
    }
}
