//! Ürün kartları ve form seçenekleri.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrencyInfo, CurrentUser, Lookups, Permission, Product, ProductInput, ProductKind,
    ProductStock, TaxRate,
};
use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::Deserialize;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/lookups", get(lookups))
        .route("/api/v1/products", get(list))
        .route("/api/v1/products/stock", get(stock))
        .route("/api/v1/products/{id}", get(one).put(save))
}

// Sorgular sabit metindir (sqlx bunu şart koşar); ortak sütun listesi makroyla eklenir.
macro_rules! columns {
    () => {
        "id, code, name, brand, kind, category, tax_rate_id, default_currency, \
         list_price, expiry_tracked, units_per_box, reorder_level, is_active"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    code: String,
    name: String,
    brand: Option<String>,
    kind: String,
    category: Option<String>,
    tax_rate_id: Uuid,
    default_currency: String,
    list_price: Option<Decimal>,
    expiry_tracked: bool,
    units_per_box: Option<i32>,
    reorder_level: Option<i32>,
    is_active: bool,
}

impl TryFrom<Row> for Product {
    type Error = ApiError;

    fn try_from(row: Row) -> Result<Self, Self::Error> {
        let corrupt = |what: &str| ApiError::internal(format!("ürün {}: geçersiz {what}", row.id));
        Ok(Product {
            id: row.id,
            fields: ProductInput {
                kind: match row.kind.as_str() {
                    "goods" => ProductKind::Goods,
                    "service" => ProductKind::Service,
                    _ => return Err(corrupt("tür")),
                },
                default_currency: row
                    .default_currency
                    .parse()
                    .map_err(|_| corrupt("para birimi"))?,
                units_per_box: row
                    .units_per_box
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| corrupt("kutu içi adet"))?,
                reorder_level: row
                    .reorder_level
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| corrupt("kritik stok"))?,
                code: row.code,
                name: row.name,
                brand: row.brand,
                category: row.category,
                tax_rate_id: row.tax_rate_id,
                // numeric(18,4) `42.5000` döndürür; istekteki `42.50` ile aynı biçime indirilir,
                // yoksa denetim izi değişmeyen fiyatı değişmiş sayar.
                list_price: row.list_price.map(|price| price.normalize()),
                expiry_tracked: row.expiry_tracked,
                is_active: row.is_active,
            },
        })
    }
}

#[derive(Deserialize)]
struct ListQuery {
    /// Ad, marka ya da kodda aranacak metin. Büyük/küçük harf ve Türkçe harf ayrımı yapılmaz.
    #[serde(default)]
    q: String,
    #[serde(default)]
    include_inactive: bool,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Product>>, ApiError> {
    let needle = input::like_needle(&query.q);
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM products
          WHERE ($1 OR is_active)
            AND search_fold(name || ' ' || coalesce(brand, '') || ' ' || code)
                LIKE '%' || search_fold($2) || '%'
          ORDER BY name COLLATE \"tr-x-icu\", code
          LIMIT 500"
    ))
    .bind(query.include_inactive)
    .bind(needle)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(Product::try_from)
        .collect::<Result<_, _>>()
        .map(Json)
}

#[derive(Deserialize)]
struct StockQuery {
    /// Virgülle ayrılmış ürün kimlikleri.
    #[serde(default)]
    ids: String,
}

/// Bir istekte en çok bu kadar ürünün stoğu sorulur (seçicinin bir aramadaki sonucu).
const STOCK_LIMIT: usize = 500;

/// Ürünlerin satılabilir stoğu: ürün seçicide ve fatura satırında gösterilir. Bugün firmanın
/// saat dilimine göredir; SKT'si bugünden önce olan parti satılamaz (kesme ön izlemesindeki
/// eksik hesabıyla aynı kural). Hizmet sonuçta yer almaz.
async fn stock(
    State(state): State<AppState>,
    Query(query): Query<StockQuery>,
) -> Result<Json<Vec<ProductStock>>, ApiError> {
    let mut ids = Vec::new();
    for part in query
        .ids
        .split(',')
        .map(str::trim)
        .filter(|p| !p.is_empty())
    {
        let id = part
            .parse::<Uuid>()
            .map_err(|_| ApiError::field("ids", "Ürün kimliği okunamadı."))?;
        ids.push(id);
    }
    if ids.len() > STOCK_LIMIT {
        return Err(ApiError::field(
            "ids",
            &format!("Bir seferde en çok {STOCK_LIMIT} ürün sorulabilir."),
        ));
    }
    let rows: Vec<(Uuid, i64, i64)> = sqlx::query_as(
        "WITH today AS (
             SELECT (now() AT TIME ZONE
                     coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'))::date AS d)
         SELECT p.id,
                coalesce(sum(b.quantity) FILTER (WHERE l.expiry_date IS NULL
                                                    OR l.expiry_date >= today.d), 0)::bigint,
                coalesce(sum(b.quantity) FILTER (WHERE l.expiry_date < today.d), 0)::bigint
           FROM products p
           CROSS JOIN today
           LEFT JOIN lots l ON l.product_id = p.id
           LEFT JOIN lot_balances b ON b.lot_id = l.id AND b.quantity > 0
          WHERE p.id = ANY($1) AND p.kind = 'goods'
          GROUP BY p.id",
    )
    .bind(&ids)
    .fetch_all(&state.db)
    .await?;
    Ok(Json(
        rows.into_iter()
            .map(|(product_id, available, expired)| ProductStock {
                product_id,
                available: u32::try_from(available).unwrap_or_default(),
                expired: u32::try_from(expired).unwrap_or_default(),
            })
            .collect(),
    ))
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Product>, ApiError> {
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM products WHERE id = $1"
    ))
    .bind(id)
    .fetch_optional(&state.db)
    .await?;
    row.ok_or_else(crate::error::missing::product)?
        .try_into()
        .map(Json)
}

/// Ürünü ekler ya da günceller. Kimliği istemci üretir: aynı istek iki kez gelirse
/// ikinci kayıt açılmaz.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<ProductInput>,
) -> Result<(StatusCode, Json<Product>), ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let input = normalize(input);
    validate(&input)?;

    let mut tx = state.db.begin().await?;
    let existing: Option<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM products WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let old = existing.map(Product::try_from).transpose()?;
    let created = old.is_none();

    let sql = if created {
        "INSERT INTO products (id, code, name, brand, kind, category, tax_rate_id, default_currency,
                               list_price, expiry_tracked, units_per_box, reorder_level, is_active, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14)"
    } else {
        "UPDATE products
            SET code = $2, name = $3, brand = $4, kind = $5, category = $6, tax_rate_id = $7,
                default_currency = $8, list_price = $9, expiry_tracked = $10, units_per_box = $11,
                reorder_level = $12, is_active = $13
          WHERE id = $1 AND $14::uuid IS NOT NULL"
    };
    let written = sqlx::query(sql)
        .bind(id)
        .bind(&input.code)
        .bind(&input.name)
        .bind(&input.brand)
        .bind(match input.kind {
            ProductKind::Goods => "goods",
            ProductKind::Service => "service",
        })
        .bind(&input.category)
        .bind(input.tax_rate_id)
        .bind(input.default_currency.code())
        .bind(input.list_price)
        .bind(input.expiry_tracked)
        .bind(input.units_per_box.map(i64::from))
        .bind(input.reorder_level.map(i64::from))
        .bind(input.is_active)
        .bind(user.id)
        .execute(&mut *tx)
        .await;
    match written {
        Ok(_) => {}
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => {
            return Err(ApiError::Conflict(format!(
                "\"{}\" stok kodu başka bir üründe kullanılıyor.",
                input.code
            )));
        }
        Err(sqlx::Error::Database(error)) if error.is_foreign_key_violation() => {
            return Err(ApiError::field(
                "tax_rate_id",
                "Geçerli bir KDV oranı seçin.",
            ));
        }
        Err(error) => return Err(error.into()),
    }

    let label = format!("{} · {}", input.name, input.code);
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "product",
            entity_id: Some(id),
            noun: "Ürün",
            label: &label,
        },
        old.as_ref().map(|old| &old.fields),
        &input,
    )
    .await?;
    tx.commit().await?;

    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Product { id, fields: input })))
}

/// Metinleri kırpar; boş bırakılan isteğe bağlı alanları "yok" sayar.
fn normalize(mut input: ProductInput) -> ProductInput {
    input.code = input.code.trim().to_owned();
    input.name = input.name.trim().to_owned();
    input.brand = input::optional(input.brand);
    input.category = input::optional(input.category);
    input.list_price = input.list_price.map(|price| price.normalize());
    input
}

fn validate(input: &ProductInput) -> Result<(), ApiError> {
    let mut errors = input::Errors::default();
    errors.required("code", &input.code, "Stok kodu", 40);
    errors.required("name", &input.name, "Ürün adı", 200);
    errors.max_len_opt("brand", input.brand.as_ref(), "Marka", 100);
    errors.max_len_opt("category", input.category.as_ref(), "Kategori", 100);
    if let Some(price) = input.list_price {
        errors.decimal(
            "list_price",
            price,
            "Liste fiyatı",
            4,
            Decimal::from(100_000_000_000_000_u64),
        );
    }
    if input.kind == ProductKind::Service && input.expiry_tracked {
        errors.add(
            "expiry_tracked",
            "Hizmette son kullanma tarihi takip edilmez.",
        );
    }
    if input.units_per_box == Some(0) {
        errors.add("units_per_box", "Kutu içi adet sıfır olamaz.");
    }
    if input.units_per_box.is_some_and(|n| n > i32::MAX as u32) {
        errors.add("units_per_box", "Kutu içi adet çok büyük.");
    }
    if input.reorder_level.is_some_and(|n| n > i32::MAX as u32) {
        errors.add("reorder_level", "Kritik stok çok büyük.");
    }
    errors.finish()
}

async fn lookups(State(state): State<AppState>) -> Result<Json<Lookups>, ApiError> {
    let tax_rates: Vec<(Uuid, String, Decimal)> =
        sqlx::query_as("SELECT id, name, percent FROM tax_rates WHERE is_active ORDER BY percent")
            .fetch_all(&state.db)
            .await?;
    let currencies: Vec<(String, String, String)> =
        sqlx::query_as("SELECT code, name, symbol FROM currencies ORDER BY code")
            .fetch_all(&state.db)
            .await?;

    Ok(Json(Lookups {
        tax_rates: tax_rates
            .into_iter()
            .map(|(id, name, percent)| TaxRate { id, name, percent })
            .collect(),
        currencies: currencies
            .into_iter()
            .filter_map(|(code, name, symbol)| {
                // Programın tanımadığı bir para birimi tabloya eklendiyse seçeneklerde gösterilmez.
                let code: Currency = code.parse().ok()?;
                Some(CurrencyInfo { code, name, symbol })
            })
            .collect(),
    }))
}
