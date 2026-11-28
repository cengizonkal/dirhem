//! Baskı: matbu formun düzen ayarları ve baskı denemesinin örnek faturaları. Gerçek faturanın
//! çıktısı satış modülündedir (`sales.rs`) ve aynı düzeni kullanır.

use axum::extract::{Path, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{CurrentUser, InvoiceFormLayout, Permission, PrintSample};
use dirhem_print::{FormLayout, samples};
use serde::Deserialize;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input, settings};

/// `print_layouts.code`: matbu satış faturası formu.
const INVOICE_FORM: &str = "sales_invoice_form";

/// Kayıtlı düzen; yoksa varsayılan. Kalem sınırı firma ayarından.
pub async fn invoice_layout(db: &sqlx::PgPool) -> Result<FormLayout, ApiError> {
    let saved: Option<serde_json::Value> =
        sqlx::query_scalar("SELECT settings FROM print_layouts WHERE code = $1")
            .bind(INVOICE_FORM)
            .fetch_optional(db)
            .await?;
    let mut layout = match saved {
        Some(value) => serde_json::from_value::<FormLayout>(value).unwrap_or_default(),
        None => FormLayout::default(),
    };
    layout.max_lines = settings::load(db).await?.fields.invoice_max_lines as usize;
    layout.ruler = false;
    Ok(layout)
}

fn to_api(layout: &FormLayout) -> InvoiceFormLayout {
    InvoiceFormLayout {
        first_top: layout.first_top,
        second_top: layout.second_top,
        left: layout.left,
        row_height: layout.row_height,
        first_row_height: layout.first_row_height,
        columns: layout.columns,
        font_size: layout.font_size,
        zebra: layout.zebra,
    }
}

async fn get_layout(State(state): State<AppState>) -> Result<Json<InvoiceFormLayout>, ApiError> {
    Ok(Json(to_api(&invoice_layout(&state.db).await?)))
}

/// Ölçüleri kaydeder (`settings.edit`). Gövde yoksa (`DELETE`) varsayılana döner.
async fn save_layout(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<InvoiceFormLayout>,
) -> Result<Json<InvoiceFormLayout>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut errors = input::Errors::default();
    let mm = |value: f64, max: f64| value.is_finite() && (0.0..=max).contains(&value);
    if !mm(input.first_top, 150.0) {
        errors.add(
            "first_top",
            "Üst yarının başlangıcı 0–150 mm arasında olmalı.",
        );
    }
    if !mm(input.second_top, 290.0) || input.second_top <= input.first_top {
        errors.add(
            "second_top",
            "Alt yarı üst yarıdan sonra ve sayfa içinde başlamalı.",
        );
    }
    if !mm(input.left, 50.0) {
        errors.add("left", "Sol boşluk 0–50 mm arasında olmalı.");
    }
    if !mm(input.row_height, 20.0) || input.row_height < 2.0 {
        errors.add("row_height", "Satır yüksekliği 2–20 mm arasında olmalı.");
    }
    if !mm(input.first_row_height, 30.0) {
        errors.add(
            "first_row_height",
            "İlk satır yüksekliği 0–30 mm arasında olmalı.",
        );
    }
    // Genişlik toplamı ondalık sayıyla: programda kayan nokta aritmetiği yapılmaz.
    let decimal =
        |value: f64| rust_decimal::Decimal::try_from(value).unwrap_or(rust_decimal::Decimal::MAX);
    let width = input
        .columns
        .iter()
        .map(|c| decimal(*c))
        .try_fold(decimal(input.left), |sum, c| sum.checked_add(c))
        .unwrap_or(rust_decimal::Decimal::MAX);
    if input.columns.iter().any(|c| !mm(*c, 200.0)) || width > rust_decimal::Decimal::from(210) {
        errors.add(
            "columns",
            "Sütunlar sayfanın genişliğini (210 mm) aşmamalı.",
        );
    }
    if !mm(input.font_size, 16.0) || input.font_size < 5.0 {
        errors.add("font_size", "Yazı boyutu 5–16 punto arasında olmalı.");
    }
    errors.finish()?;
    let old = invoice_layout(&state.db).await?;
    let layout = FormLayout {
        first_top: input.first_top,
        second_top: input.second_top,
        left: input.left,
        row_height: input.row_height,
        first_row_height: input.first_row_height,
        columns: input.columns,
        font_size: input.font_size,
        zebra: input.zebra,
        ..old.clone()
    };
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "INSERT INTO print_layouts (code, settings, updated_by) VALUES ($1, $2, $3)
         ON CONFLICT (code) DO UPDATE SET settings = $2, updated_at = now(), updated_by = $3",
    )
    .bind(INVOICE_FORM)
    .bind(serde_json::to_value(&layout).map_err(ApiError::internal)?)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "print_layout",
            entity_id: None,
            noun: "Baskı düzeni",
            label: "matbu fatura formu",
        },
        Some(&to_api(&old)),
        &input,
    )
    .await?;
    tx.commit().await?;
    Ok(Json(to_api(&layout)))
}

async fn reset_layout(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<StatusCode, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    sqlx::query("DELETE FROM print_layouts WHERE code = $1")
        .bind(INVOICE_FORM)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: "print_layout",
            entity_id: None,
            summary: "Baskı düzeni varsayılana döndü: matbu fatura formu".to_owned(),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/print/samples", get(list_samples))
        .route("/api/v1/print/samples/{name}", get(sample_pdf))
        .route(
            "/api/v1/print-layouts/invoice-form",
            get(get_layout).put(save_layout).delete(reset_layout),
        )
}

async fn list_samples() -> Json<Vec<PrintSample>> {
    Json(
        samples::all()
            .into_iter()
            .map(|sample| PrintSample {
                name: sample.name.to_owned(),
                title: sample.title.to_owned(),
            })
            .collect(),
    )
}

#[derive(Deserialize)]
struct SampleOptions {
    /// Ayar cetvelleriyle birlikte bas.
    #[serde(default)]
    ruler: bool,
}

async fn sample_pdf(
    State(state): State<AppState>,
    Path(name): Path<String>,
    Query(options): Query<SampleOptions>,
) -> Result<Response, ApiError> {
    let sample = samples::all()
        .into_iter()
        .find(|sample| sample.name == name)
        .ok_or(ApiError::NotFound)?;
    // Örnekler kayıtlı düzenle basılır: ayar değiştirilip hemen denenebilir.
    let layout = FormLayout {
        ruler: options.ruler,
        ..invoice_layout(&state.db).await?
    };

    // PDF üretimi işlemciyi meşgul eder; diğer istekleri bekletmemesi için ayrı iş parçacığında.
    let rendered = tokio::task::spawn_blocking(move || sample.form.render(&layout))
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;

    Ok((
        [
            (header::CONTENT_TYPE, "application/pdf".to_owned()),
            (
                header::CONTENT_DISPOSITION,
                format!("inline; filename=\"{name}.pdf\""),
            ),
            (header::CACHE_CONTROL, "no-store".to_owned()),
        ],
        rendered.pdf,
    )
        .into_response())
}
