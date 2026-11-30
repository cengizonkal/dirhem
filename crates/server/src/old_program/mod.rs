//! Eski programdan aktarım ("Ayarlar → Eski programdan aktarım", `settings.edit`).
//!
//! Kullanıcı eski programın yedeğini (`pg_dump --format=custom`) yükler. Ön izleme aktarımı
//! bir transaction içinde yapar ve geri alır; böylece rapor, yazılacak olanın tam kendisidir.
//! Aktarım aynı işi yapıp kaydeder.
//!
//! Aktarılanlar:
//! - ürünler, müşteriler, tedarikçiler ve personel kartları: var olan kart eklenmez, yalnızca
//!   boş alanları doldurulur (kod, ad ve marka; carilerde ad ile eşlenir);
//! - eski faturalar (salt okunur arşiv) kalemleri ve fiyatlarıyla; fiyat önerisi bu fiyatları
//!   da kullanır;
//! - banka hesapları (IBAN ya da adla eşlenir) ve demirbaşlar;
//! - geçiş öncesi maaşlar, sigorta ve ihtiyat sandığı primleri ve masraflar: eski tarihleriyle
//!   deftere, karşı hesap açılış hesabı ([`history`]);
//! - program fatura numarasının devri;
//! - açılış önerisi (`proposal`): açılış sayfası formları bununla doldurur.
//!
//! Aktarılmayanlar: tahsilat ve ödeme geçmişi, alış ve ithalat belgeleri. Bunlar geçiş öncesine
//! aittir; açık kalanları açılış önerisine girer.
//!
//! Eski kaydın Dirhem'deki karşılığı `legacy_links` tablosunda tutulur: ikinci yükleme aynı
//! kartları bulur, adları değişmiş olsa bile.

pub mod archive;
mod history;
mod proposal;
pub mod source;

use std::collections::{HashMap, HashSet};

use axum::body::Bytes;
use axum::extract::{DefaultBodyLimit, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, MoneyAccountInput, MoneyAccountKind, OldProgramNote, OldProgramNoteLevel,
    OldProgramOpening, OldProgramReport, OldProgramSection, OpeningDirection, OpeningProposal,
    Permission, ProposedAccount,
};
use dirhem_domain::{Currency, format};
use rust_decimal::prelude::ToPrimitive;
use rust_decimal::{Decimal, RoundingStrategy};
use sqlx::PgConnection;
use time::{Date, PrimitiveDateTime};
use uuid::Uuid;

use crate::error::ApiError;
use crate::{AppState, audit, authz, input, money_accounts, rates};

use proposal::{MappedParty, MappedProduct, Maps};
use source::Source;

/// Yüklenen yedeğin en büyük boyutu.
const MAX_BYTES: usize = 64 * 1024 * 1024;

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route(
            "/api/v1/old-program/preview",
            post(preview).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route(
            "/api/v1/old-program/import",
            post(import).layer(DefaultBodyLimit::max(MAX_BYTES)),
        )
        .route("/api/v1/opening/proposal", get(proposal_of))
}

/// Ad karşılaştırma: veritabanındaki `search_fold` ile aynı kural. Büyük/küçük harf ve Türkçe
/// harf farkını kaldırır, boşlukları teke indirir: "  ISIL  Kağıt " → "isil kagit".
pub fn fold(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for word in text.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        for c in word.chars() {
            let mapped = match c {
                'İ' | 'I' | 'ı' => 'i',
                'Ş' | 'ş' => 's',
                'Ğ' | 'ğ' => 'g',
                'Ü' | 'ü' => 'u',
                'Ö' | 'ö' => 'o',
                'Ç' | 'ç' => 'c',
                other => {
                    out.extend(other.to_lowercase());
                    continue;
                }
            };
            out.push(mapped);
        }
    }
    out
}

fn round2(value: Decimal) -> Decimal {
    value.round_dp_with_strategy(2, RoundingStrategy::MidpointAwayFromZero)
}

fn round4(value: Decimal) -> Decimal {
    value
        .round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
        .normalize()
}

fn file_error(message: impl std::fmt::Display) -> ApiError {
    ApiError::field("file", &message.to_string())
}

async fn preview(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<OldProgramReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    run(&state, &user, &body, false).await.map(Json)
}

async fn import(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    body: Bytes,
) -> Result<Json<OldProgramReport>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    run(&state, &user, &body, true).await.map(Json)
}

/// Son aktarımın açılış önerisi; aktarım yapılmadıysa boş.
async fn proposal_of(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Option<OpeningProposal>>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let stored: Option<sqlx::types::Json<OpeningProposal>> =
        sqlx::query_scalar("SELECT proposal FROM opening_proposals WHERE id = 1")
            .fetch_optional(&state.db)
            .await?;
    Ok(Json(stored.map(|json| json.0)))
}

async fn run(
    state: &AppState,
    user: &CurrentUser,
    bytes: &[u8],
    apply: bool,
) -> Result<OldProgramReport, ApiError> {
    if bytes.is_empty() {
        return Err(file_error("Dosya seçilmedi."));
    }
    let archive = archive::read(bytes).map_err(file_error)?;
    let source = source::read(&archive).map_err(file_error)?;
    let taken_at = archive.created_at;
    let mut tx = state.db.begin().await?;
    // Aynı anda iki aktarım olmasın.
    sqlx::query("LOCK TABLE legacy_links IN EXCLUSIVE MODE")
        .execute(&mut *tx)
        .await?;
    let mut import = Import::new(state, user, &source, taken_at, archive.database.clone());
    import.products(&mut tx).await?;
    import.parties(&mut tx).await?;
    import.invoices(&mut tx).await?;
    import.bank_accounts(&mut tx).await?;
    import.fixed_assets(&mut tx).await?;
    import.history(&mut tx).await?;
    let opening = import.proposal(&mut tx).await?;
    let report = import.finish(&mut tx, opening, apply).await?;
    if apply {
        tx.commit().await?;
    } else {
        tx.rollback().await?;
    }
    Ok(report)
}

fn section(title: &str) -> OldProgramSection {
    OldProgramSection {
        title: title.to_owned(),
        added: 0,
        updated: 0,
        unchanged: 0,
        skipped: 0,
    }
}

struct Import<'a> {
    state: &'a AppState,
    user: &'a CurrentUser,
    source: &'a Source,
    taken_at: Option<PrimitiveDateTime>,
    database: String,
    maps: Maps,
    sections: Vec<OldProgramSection>,
    notes: Vec<OldProgramNote>,
    next_invoice_no: Option<String>,
}

#[derive(sqlx::FromRow)]
struct ExistingProduct {
    id: Uuid,
    code: String,
    name: String,
    brand: Option<String>,
    kind: String,
    default_currency: String,
    expiry_tracked: bool,
    list_price: Option<Decimal>,
    units_per_box: Option<i32>,
    reorder_level: Option<i32>,
}

#[derive(sqlx::FromRow)]
struct ExistingParty {
    id: Uuid,
    name: String,
    is_customer: bool,
    is_supplier: bool,
    is_employee: bool,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    tax_no: Option<String>,
    iban: Option<String>,
    payment_term_days: Option<i32>,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Role {
    Customer,
    Supplier,
    Employee,
}

impl Role {
    fn link_kind(self) -> &'static str {
        match self {
            Role::Customer => "customer",
            Role::Supplier => "supplier",
            Role::Employee => "employee",
        }
    }

    /// Var olan kartı bu rolle işaretler ve boş alanlarını doldurur.
    fn update_sql(self) -> &'static str {
        macro_rules! update {
            ($flag:literal) => {
                concat!(
                    "UPDATE parties SET ",
                    $flag,
                    " = true, phone = $2, email = $3, address = $4, tax_no = $5, iban = $6
                      WHERE id = $1"
                )
            };
        }
        match self {
            Role::Customer => update!("is_customer"),
            Role::Supplier => update!("is_supplier"),
            Role::Employee => update!("is_employee"),
        }
    }

    fn insert_sql(self) -> &'static str {
        macro_rules! insert {
            ($flag:literal) => {
                concat!(
                    "INSERT INTO parties (id, name, ",
                    $flag,
                    ", phone, email, address, tax_no, iban, default_currency, is_active, created_by)
                     VALUES ($1, $2, true, $3, $4, $5, $6, $7, $8, $9, $10)"
                )
            };
        }
        match self {
            Role::Customer => insert!("is_customer"),
            Role::Supplier => insert!("is_supplier"),
            Role::Employee => insert!("is_employee"),
        }
    }
}

impl ExistingParty {
    fn has(&self, role: Role) -> bool {
        match role {
            Role::Customer => self.is_customer,
            Role::Supplier => self.is_supplier,
            Role::Employee => self.is_employee,
        }
    }
}

/// Cari kartına aktarılacak alanlar.
struct PartyFields {
    legacy_id: i64,
    name: String,
    phone: Option<String>,
    email: Option<String>,
    address: Option<String>,
    tax_no: Option<String>,
    iban: Option<String>,
    active: bool,
}

async fn links(connection: &mut PgConnection, kind: &str) -> Result<HashMap<i64, Uuid>, ApiError> {
    let rows: Vec<(i64, Uuid)> =
        sqlx::query_as("SELECT legacy_id, target_id FROM legacy_links WHERE kind = $1")
            .bind(kind)
            .fetch_all(connection)
            .await?;
    Ok(rows.into_iter().collect())
}

async fn link(
    connection: &mut PgConnection,
    kind: &str,
    legacy_id: i64,
    target: Uuid,
) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO legacy_links (kind, legacy_id, target_id) VALUES ($1, $2, $3)
         ON CONFLICT (kind, legacy_id) DO UPDATE SET target_id = EXCLUDED.target_id",
    )
    .bind(kind)
    .bind(legacy_id)
    .bind(target)
    .execute(connection)
    .await?;
    Ok(())
}

fn product_label(name: &str, brand: Option<&str>, code: &str) -> String {
    match brand.filter(|b| !b.trim().is_empty()) {
        Some(brand) => format!("{name} · {brand} · {code}"),
        None => format!("{name} · {code}"),
    }
}

impl<'a> Import<'a> {
    fn new(
        state: &'a AppState,
        user: &'a CurrentUser,
        source: &'a Source,
        taken_at: Option<PrimitiveDateTime>,
        database: String,
    ) -> Self {
        Self {
            state,
            user,
            source,
            taken_at,
            database,
            maps: Maps::default(),
            sections: Vec::new(),
            notes: Vec::new(),
            next_invoice_no: None,
        }
    }

    fn info(&mut self, text: impl Into<String>) {
        self.notes.push(OldProgramNote {
            level: OldProgramNoteLevel::Info,
            text: text.into(),
            href: None,
        });
    }

    /// Kontrol edilecek durum ve düzeltileceği sayfa.
    fn warn(&mut self, href: &str, text: impl Into<String>) {
        self.notes.push(OldProgramNote {
            level: OldProgramNoteLevel::Warning,
            text: text.into(),
            href: Some(href.to_owned()),
        });
    }

    async fn audit(
        &self,
        connection: &mut PgConnection,
        entity_type: &'static str,
        entity_id: Option<Uuid>,
        summary: String,
    ) -> Result<(), ApiError> {
        audit::record(
            connection,
            self.user,
            audit::Entry {
                action: "import",
                entity_type,
                entity_id,
                summary,
                changes: None,
            },
        )
        .await?;
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Ürünler
    // -------------------------------------------------------------------------

    async fn products(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut existing: Vec<ExistingProduct> = sqlx::query_as(
            "SELECT id, code, name, brand, kind, default_currency, expiry_tracked, list_price,
                    units_per_box, reorder_level
               FROM products ORDER BY code",
        )
        .fetch_all(&mut *tx)
        .await?;
        let linked = links(tx, "product").await?;
        let tax_rates: Vec<(Uuid, Decimal)> =
            sqlx::query_as("SELECT id, percent FROM tax_rates WHERE is_active")
                .fetch_all(&mut *tx)
                .await?;
        let currencies: HashSet<String> = sqlx::query_scalar("SELECT code FROM currencies")
            .fetch_all(&mut *tx)
            .await?
            .into_iter()
            .collect();
        let mut used_codes: HashSet<String> = existing.iter().map(|p| fold(&p.code)).collect();
        let mut matched: HashSet<Uuid> = HashSet::new();
        let mut section = section("Ürünler");
        let mut generated = Vec::new();
        let mut filled_labels = Vec::new();

        for product in &self.source.products {
            if fold(&product.name).contains("toplu stok") {
                section.skipped += 1;
                self.info(format!(
                    "\"{}\" gerçek bir ürün değil; aktarılmadı.",
                    product.name
                ));
                continue;
            }
            let name_key = (
                fold(&product.name),
                fold(product.brand.as_deref().unwrap_or("")),
            );
            let by_link = linked
                .get(&product.id)
                .and_then(|id| existing.iter().position(|p| p.id == *id));
            let by_code = || {
                let code = fold(product.code.as_deref()?);
                existing
                    .iter()
                    .position(|p| fold(&p.code) == code && !matched.contains(&p.id))
            };
            // Kodsuz ürün (ya da kodu bulunamayan) ad ve markayla; dolu kodlu bir karta,
            // kodları farklıysa eşlenmez (aynı adlı farklı ürünler var).
            let by_name = || {
                existing.iter().position(|p| {
                    !matched.contains(&p.id)
                        && (fold(&p.name), fold(p.brand.as_deref().unwrap_or(""))) == name_key
                        && (product.code.is_none() || p.code.starts_with("ESK-"))
                })
            };
            if let Some(index) = by_link.or_else(by_code).or_else(by_name) {
                let found = &mut existing[index];
                matched.insert(found.id);
                let mut changed = Vec::new();
                let sale_price = product
                    .sale_price
                    .filter(|price| *price > Decimal::ZERO)
                    .filter(|_| product.currency.as_deref() == Some(&found.default_currency))
                    .map(round4);
                if found.list_price.is_none()
                    && let Some(price) = sale_price
                {
                    found.list_price = Some(price);
                    changed.push("liste fiyatı");
                }
                let box_size = product
                    .units_per_box
                    .filter(|n| *n > Decimal::ONE && n.fract().is_zero())
                    .and_then(|n| n.to_i32());
                if found.units_per_box.is_none()
                    && let Some(size) = box_size
                {
                    found.units_per_box = Some(size);
                    changed.push("kutu içeriği");
                }
                let reorder = product
                    .min_stock
                    .filter(|n| *n > Decimal::ZERO)
                    .and_then(|n| n.round().to_i32());
                if found.reorder_level.is_none()
                    && let Some(level) = reorder
                {
                    found.reorder_level = Some(level);
                    changed.push("kritik seviye");
                }
                if changed.is_empty() {
                    section.unchanged += 1;
                } else {
                    sqlx::query(
                        "UPDATE products SET list_price = $2, units_per_box = $3, reorder_level = $4
                          WHERE id = $1",
                    )
                    .bind(found.id)
                    .bind(found.list_price)
                    .bind(found.units_per_box)
                    .bind(found.reorder_level)
                    .execute(&mut *tx)
                    .await?;
                    let label = product_label(&found.name, found.brand.as_deref(), &found.code);
                    self.audit(
                        tx,
                        "product",
                        Some(found.id),
                        format!(
                            "Ürünün boş alanları eski programdan dolduruldu ({}): {label}",
                            changed.join(", ")
                        ),
                    )
                    .await?;
                    filled_labels.push(label);
                    section.updated += 1;
                }
                link(tx, "product", product.id, found.id).await?;
                self.maps.products.insert(
                    product.id,
                    MappedProduct {
                        id: found.id,
                        label: product_label(&found.name, found.brand.as_deref(), &found.code),
                        goods: found.kind == "goods",
                        expiry_tracked: found.expiry_tracked,
                        list_price_eur: found
                            .list_price
                            .filter(|_| found.default_currency == "EUR"),
                    },
                );
                continue;
            }

            // Yeni ürün.
            let Some(currency) = product.currency.clone().filter(|c| currencies.contains(c)) else {
                section.skipped += 1;
                self.warn(
                    "/urunler",
                    format!(
                        "{}: para birimi ({}) tanınmıyor; ürün aktarılmadı.",
                        product.name,
                        product.currency.as_deref().unwrap_or("boş")
                    ),
                );
                continue;
            };
            let Some(tax_rate_id) = product.vat_percent.and_then(|vat| {
                tax_rates
                    .iter()
                    .find(|(_, percent)| percent.normalize() == vat.normalize())
                    .map(|(id, _)| *id)
            }) else {
                section.skipped += 1;
                self.warn(
                    "/urunler",
                    format!("{}: KDV oranı tanınmıyor; ürün aktarılmadı.", product.name),
                );
                continue;
            };
            let code = match product.code.clone() {
                Some(code) if used_codes.insert(fold(&code)) => code,
                original => {
                    let mut number = 0;
                    let code = loop {
                        number += 1;
                        let code = format!("ESK-{number:04}");
                        if used_codes.insert(fold(&code)) {
                            break code;
                        }
                    };
                    generated.push(match original {
                        Some(original) => {
                            format!("{} ({original} kullanılıyor → {code})", product.name)
                        }
                        None => format!("{} → {code}", product.name),
                    });
                    code
                }
            };
            let id = Uuid::now_v7();
            let list_price = product
                .sale_price
                .filter(|price| *price > Decimal::ZERO)
                .map(round4);
            let units_per_box = product
                .units_per_box
                .filter(|n| *n > Decimal::ONE && n.fract().is_zero())
                .and_then(|n| n.to_i32());
            let reorder_level = product
                .min_stock
                .filter(|n| *n > Decimal::ZERO)
                .and_then(|n| n.round().to_i32());
            sqlx::query(
                "INSERT INTO products (id, code, name, brand, kind, tax_rate_id, default_currency,
                                       list_price, expiry_tracked, units_per_box, reorder_level,
                                       created_by)
                 VALUES ($1, $2, $3, $4, 'goods', $5, $6, $7, true, $8, $9, $10)",
            )
            .bind(id)
            .bind(&code)
            .bind(&product.name)
            .bind(&product.brand)
            .bind(tax_rate_id)
            .bind(&currency)
            .bind(list_price)
            .bind(units_per_box)
            .bind(reorder_level)
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            let label = product_label(&product.name, product.brand.as_deref(), &code);
            self.audit(
                tx,
                "product",
                Some(id),
                format!("Ürün eski programdan aktarıldı: {label}"),
            )
            .await?;
            link(tx, "product", product.id, id).await?;
            matched.insert(id);
            self.maps.products.insert(
                product.id,
                MappedProduct {
                    id,
                    label,
                    goods: true,
                    expiry_tracked: true,
                    list_price_eur: list_price.filter(|_| currency == "EUR"),
                },
            );
            section.added += 1;
        }
        if !generated.is_empty() {
            self.info(format!(
                "Stok kodu olmayan ürünlere kod verildi: {}.",
                generated.join("; ")
            ));
        }
        if !filled_labels.is_empty() {
            self.info(format!(
                "Boş alanları (liste fiyatı, kutu içeriği, kritik seviye) doldurulan ürünler: {}.",
                filled_labels.join("; ")
            ));
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Cariler
    // -------------------------------------------------------------------------

    async fn parties(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let customers: Vec<PartyFields> = self
            .source
            .customers
            .iter()
            .map(|c| PartyFields {
                legacy_id: c.id,
                name: c.name.clone(),
                phone: c.phone.clone(),
                email: c.email.clone(),
                address: c.address.clone(),
                tax_no: c.tax_no.clone(),
                iban: None,
                active: true,
            })
            .collect();
        let suppliers: Vec<PartyFields> = self
            .source
            .suppliers
            .iter()
            .map(|c| PartyFields {
                legacy_id: c.id,
                name: c.name.clone(),
                phone: c.phone.clone(),
                email: c.email.clone(),
                address: c.address.clone(),
                tax_no: c.tax_no.clone(),
                iban: None,
                active: true,
            })
            .collect();
        let staff: Vec<PartyFields> = self
            .source
            .staff
            .iter()
            .map(|s| PartyFields {
                legacy_id: s.id,
                name: s.name.clone(),
                phone: s.phone.clone(),
                email: None,
                address: None,
                tax_no: None,
                iban: s.iban.clone(),
                active: s.active,
            })
            .collect();
        self.party_role(tx, Role::Customer, "Müşteriler", customers)
            .await?;
        self.party_role(tx, Role::Supplier, "Tedarikçiler", suppliers)
            .await?;
        self.party_role(tx, Role::Employee, "Personel", staff)
            .await?;
        Ok(())
    }

    async fn party_role(
        &mut self,
        tx: &mut PgConnection,
        role: Role,
        title: &str,
        list: Vec<PartyFields>,
    ) -> Result<(), ApiError> {
        let mut existing: Vec<ExistingParty> = sqlx::query_as(
            "SELECT id, name, is_customer, is_supplier, is_employee, phone, email, address, tax_no,
                    iban, payment_term_days
               FROM parties ORDER BY created_at, id",
        )
        .fetch_all(&mut *tx)
        .await?;
        let linked = links(tx, role.link_kind()).await?;
        let mut section = section(title);
        let mut seen = HashSet::new();
        for fields in list {
            let key = fold(&fields.name);
            if !seen.insert(key.clone()) {
                section.skipped += 1;
                self.warn(
                    "/cariler",
                    format!(
                        "{}: eski programda aynı adla iki kez var; ikincisi aktarılmadı.",
                        fields.name
                    ),
                );
                continue;
            }
            let iban = input::compact_upper(fields.iban.clone());
            let iban = match iban {
                Some(iban) if input::is_valid_iban(&iban) => Some(iban),
                Some(_) => {
                    self.warn(
                        "/cariler",
                        format!("{}: IBAN geçerli değil; kartına yazılmadı.", fields.name),
                    );
                    None
                }
                None => None,
            };
            let index = linked
                .get(&fields.legacy_id)
                .and_then(|id| existing.iter().position(|p| p.id == *id))
                .or_else(|| existing.iter().position(|p| fold(&p.name) == key));
            let id = match index {
                Some(index) => {
                    let found = &mut existing[index];
                    let mut changed = Vec::new();
                    if !found.has(role) {
                        changed.push(match role {
                            Role::Customer => "müşteri",
                            Role::Supplier => "tedarikçi",
                            Role::Employee => "personel",
                        });
                    }
                    fn fill(
                        slot: &mut Option<String>,
                        value: &Option<String>,
                        label: &'static str,
                        changed: &mut Vec<&'static str>,
                    ) {
                        if slot.as_deref().is_none_or(|s| s.trim().is_empty())
                            && let Some(value) = value
                        {
                            *slot = Some(value.clone());
                            changed.push(label);
                        }
                    }
                    fill(&mut found.phone, &fields.phone, "telefon", &mut changed);
                    fill(&mut found.email, &fields.email, "e-posta", &mut changed);
                    fill(&mut found.address, &fields.address, "adres", &mut changed);
                    fill(&mut found.tax_no, &fields.tax_no, "vergi no", &mut changed);
                    fill(&mut found.iban, &iban, "IBAN", &mut changed);
                    if changed.is_empty() {
                        section.unchanged += 1;
                    } else {
                        sqlx::query(role.update_sql())
                            .bind(found.id)
                            .bind(&found.phone)
                            .bind(&found.email)
                            .bind(&found.address)
                            .bind(&found.tax_no)
                            .bind(&found.iban)
                            .execute(&mut *tx)
                            .await?;
                        match role {
                            Role::Customer => found.is_customer = true,
                            Role::Supplier => found.is_supplier = true,
                            Role::Employee => found.is_employee = true,
                        }
                        let id = found.id;
                        let name = found.name.clone();
                        self.audit(
                            tx,
                            "party",
                            Some(id),
                            format!(
                                "Cari eski programdan tamamlandı ({}): {name}",
                                changed.join(", ")
                            ),
                        )
                        .await?;
                        section.updated += 1;
                    }
                    existing[index].id
                }
                None => {
                    let id = Uuid::now_v7();
                    let currency = match role {
                        Role::Employee => Some("TRY".to_owned()),
                        _ => None,
                    };
                    sqlx::query(role.insert_sql())
                        .bind(id)
                        .bind(&fields.name)
                        .bind(&fields.phone)
                        .bind(&fields.email)
                        .bind(&fields.address)
                        .bind(&fields.tax_no)
                        .bind(&iban)
                        .bind(&currency)
                        .bind(fields.active)
                        .bind(self.user.id)
                        .execute(&mut *tx)
                        .await?;
                    self.audit(
                        tx,
                        "party",
                        Some(id),
                        format!("Cari eski programdan aktarıldı: {}", fields.name),
                    )
                    .await?;
                    existing.push(ExistingParty {
                        id,
                        name: fields.name.clone(),
                        is_customer: role == Role::Customer,
                        is_supplier: role == Role::Supplier,
                        is_employee: role == Role::Employee,
                        phone: fields.phone.clone(),
                        email: fields.email.clone(),
                        address: fields.address.clone(),
                        tax_no: fields.tax_no.clone(),
                        iban: iban.clone(),
                        payment_term_days: None,
                    });
                    section.added += 1;
                    id
                }
            };
            link(tx, role.link_kind(), fields.legacy_id, id).await?;
            if role == Role::Employee {
                self.employee_details(tx, id, fields.legacy_id).await?;
            }
            let party = existing.iter().find(|p| p.id == id);
            let mapped = MappedParty {
                id,
                name: party.map_or(fields.name.clone(), |p| p.name.clone()),
                payment_term_days: party.and_then(|p| p.payment_term_days),
            };
            match role {
                Role::Customer => self.maps.customers.insert(fields.legacy_id, mapped),
                Role::Supplier => self.maps.suppliers.insert(fields.legacy_id, mapped),
                Role::Employee => None,
            };
        }
        self.sections.push(section);
        Ok(())
    }

    /// Personel kartının ayrıntısı yoksa açılır. Maaş TL ise yazılır; Dirhem'de maaş TL
    /// tahakkuk edilir.
    async fn employee_details(
        &mut self,
        tx: &mut PgConnection,
        party_id: Uuid,
        legacy_id: i64,
    ) -> Result<(), ApiError> {
        let Some(staff) = self.source.staff.iter().find(|s| s.id == legacy_id) else {
            return Ok(());
        };
        let exists: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM employee_details WHERE party_id = $1)",
        )
        .bind(party_id)
        .fetch_one(&mut *tx)
        .await?;
        if exists {
            return Ok(());
        }
        let salary = self.source_salary(legacy_id);
        let (net, note) = match salary {
            Some((amount, currency)) if currency == "TRY" => (round2(amount), None),
            Some((amount, currency)) if amount > Decimal::ZERO => (
                Decimal::ZERO,
                Some(format!(
                    "{}: eski programdaki maaş {} {currency}; Dirhem'de maaş TL tahakkuk \
                     edilir. Personel kartında net maaşı yazın.",
                    staff.name,
                    format::decimal(round2(amount), 2)
                )),
            ),
            _ => (Decimal::ZERO, None),
        };
        sqlx::query(
            "INSERT INTO employee_details (party_id, job_title, hired_on, net_salary)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(party_id)
        .bind(self.source_job(legacy_id))
        .bind(self.source_hired(legacy_id))
        .bind(net)
        .execute(&mut *tx)
        .await?;
        if let Some(note) = note {
            self.warn("/personel", note);
        }
        Ok(())
    }

    fn source_salary(&self, legacy_id: i64) -> Option<(Decimal, String)> {
        let staff = self.source.staff.iter().find(|s| s.id == legacy_id)?;
        Some((staff_salary(staff)?, staff.currency.clone()?))
    }

    fn source_job(&self, legacy_id: i64) -> Option<String> {
        self.source
            .staff
            .iter()
            .find(|s| s.id == legacy_id)
            .and_then(|s| s.job_title.clone())
    }

    fn source_hired(&self, legacy_id: i64) -> Option<Date> {
        self.source
            .staff
            .iter()
            .find(|s| s.id == legacy_id)
            .and_then(|s| s.hired_on)
    }

    // -------------------------------------------------------------------------
    // Eski faturalar
    // -------------------------------------------------------------------------

    async fn invoices(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        #[allow(clippy::type_complexity)]
        let existing: Vec<(
            Uuid,
            String,
            Option<i32>,
            Option<Uuid>,
            (Option<Decimal>, Option<Decimal>, Decimal),
            bool,
            Option<String>,
            i64,
        )> = sqlx::query_as(
            "SELECT i.id, i.legacy_no, i.form_no, i.customer_id,
                    (i.net_amount, i.vat_amount, i.gross_amount), i.is_cancelled,
                    i.cancel_reason,
                    (SELECT count(*) FROM legacy_invoice_lines l
                      WHERE l.invoice_id = i.id AND l.unit_price IS NOT NULL)
               FROM legacy_invoices i",
        )
        .fetch_all(&mut *tx)
        .await?;
        let existing: HashMap<String, _> = existing
            .into_iter()
            .map(|row| (row.1.clone(), row))
            .collect();
        let customers: HashMap<i64, &str> = self
            .source
            .customers
            .iter()
            .map(|c| (c.id, c.name.as_str()))
            .collect();
        let products: HashMap<i64, &source::Product> =
            self.source.products.iter().map(|p| (p.id, p)).collect();
        let mut lines_of: HashMap<i64, Vec<&source::SaleLine>> = HashMap::new();
        for line in &self.source.sale_lines {
            lines_of.entry(line.sale_id).or_default().push(line);
        }
        let mut section = section("Eski faturalar");
        let mut odd_forms = Vec::new();
        let mut series: HashMap<i32, i32> = HashMap::new();
        let mut seen = HashSet::new();
        for sale in &self.source.sales {
            if !seen.insert(sale.number.clone()) {
                section.skipped += 1;
                self.warn(
                    "/eski-faturalar",
                    format!(
                        "{}: aynı numarayla iki fatura var; ikincisi aktarılmadı.",
                        sale.number
                    ),
                );
                continue;
            }
            if let Some((year, number)) = program_number(&sale.number) {
                let last = series.entry(year).or_default();
                *last = (*last).max(number);
            }
            let Ok(currency) = sale.currency.parse::<Currency>() else {
                section.skipped += 1;
                self.warn(
                    "/eski-faturalar",
                    format!(
                        "{}: para birimi ({}) tanınmıyor; fatura aktarılmadı.",
                        sale.number, sale.currency
                    ),
                );
                continue;
            };
            let form_no = sale.form_no.as_deref().and_then(|text| {
                let parsed = text.trim().parse::<i32>().ok().filter(|n| *n > 0);
                if parsed.is_none() {
                    odd_forms.push(format!("{} ({text})", sale.number));
                }
                parsed
            });
            let customer_id = sale
                .customer_id
                .and_then(|id| self.maps.customers.get(&id))
                .map(|c| c.id);
            let customer_name = sale
                .customer_id
                .and_then(|id| customers.get(&id).copied())
                .unwrap_or("(müşterisi bilinmiyor)")
                .to_owned();
            let gross = round2(sale.gross);
            let vat = round2(sale.vat.unwrap_or_default());
            let net = round2(sale.net.unwrap_or(gross - vat));
            let lines: Vec<NewLine> = lines_of
                .get(&sale.id)
                .into_iter()
                .flatten()
                .map(|line| {
                    let product = line.product_id.and_then(|id| products.get(&id));
                    NewLine {
                        product_id: line
                            .product_id
                            .and_then(|id| self.maps.products.get(&id))
                            .map(|p| p.id),
                        name: line
                            .name
                            .clone()
                            .or_else(|| product.map(|p| p.name.clone()))
                            .unwrap_or_else(|| "(ürün bilinmiyor)".to_owned()),
                        quantity: line
                            .quantity
                            .round_dp_with_strategy(0, RoundingStrategy::MidpointAwayFromZero)
                            .to_i32()
                            .unwrap_or(0),
                        unit_price: line.unit_price.map(round4),
                        vat_percent: line.vat_percent.map(|vat| vat.normalize()),
                    }
                })
                .collect();

            match existing.get(&sale.number) {
                Some((
                    id,
                    _,
                    old_form,
                    old_customer,
                    (old_net, old_vat, old_gross),
                    old_cancelled,
                    old_reason,
                    priced,
                )) => {
                    // KDV hariç tutar da karşılaştırılır: eski programda KDV dahil yazılmış
                    // faturanın düzeltilmiş yedeği satışın defterdeki tutarını düzeltir.
                    let header_changed = *old_form != form_no
                        || (old_customer.is_none() && customer_id.is_some())
                        || *old_gross != gross
                        || *old_net != Some(net)
                        || *old_vat != Some(vat)
                        || *old_cancelled != sale.cancelled
                        || *old_reason != sale.cancel_reason;
                    let replace_lines = *priced == 0 && !lines.is_empty();
                    if !header_changed && !replace_lines {
                        section.unchanged += 1;
                        continue;
                    }
                    if header_changed {
                        sqlx::query(
                            "UPDATE legacy_invoices
                                SET form_no = $2, customer_id = coalesce(customer_id, $3),
                                    net_amount = $4, vat_amount = $5, gross_amount = $6,
                                    is_cancelled = $7, cancel_reason = $8
                              WHERE id = $1",
                        )
                        .bind(id)
                        .bind(form_no)
                        .bind(customer_id)
                        .bind(net)
                        .bind(vat)
                        .bind(gross)
                        .bind(sale.cancelled)
                        .bind(&sale.cancel_reason)
                        .execute(&mut *tx)
                        .await?;
                    }
                    if replace_lines {
                        sqlx::query("DELETE FROM legacy_invoice_lines WHERE invoice_id = $1")
                            .bind(id)
                            .execute(&mut *tx)
                            .await?;
                        insert_lines(tx, *id, &lines).await?;
                    }
                    section.updated += 1;
                }
                None => {
                    let id = Uuid::now_v7();
                    sqlx::query(
                        "INSERT INTO legacy_invoices (id, legacy_no, form_no, customer_id,
                                                      customer_name, invoice_date, currency,
                                                      net_amount, vat_amount, gross_amount,
                                                      is_cancelled, cancel_reason)
                         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12)",
                    )
                    .bind(id)
                    .bind(&sale.number)
                    .bind(form_no)
                    .bind(customer_id)
                    .bind(&customer_name)
                    .bind(sale.at.date())
                    .bind(currency.code())
                    .bind(net)
                    .bind(vat)
                    .bind(gross)
                    .bind(sale.cancelled)
                    .bind(&sale.cancel_reason)
                    .execute(&mut *tx)
                    .await?;
                    insert_lines(tx, id, &lines).await?;
                    section.added += 1;
                }
            }
        }
        if !odd_forms.is_empty() {
            self.info(format!(
                "Matbu numarası sayı olmayan faturalar numarasız aktarıldı: {}.",
                odd_forms.join(", ")
            ));
        }
        let priced = self
            .source
            .sale_lines
            .iter()
            .filter(|line| line.unit_price.is_some())
            .count();
        if priced > 0 {
            self.info(
                "Eski faturaların kalem fiyatları aktarıldı: fatura keserken fiyat önerisi \
                 müşterinin eski fiyatını da gösterir.",
            );
        }
        self.sections.push(section);

        // Program fatura numarasının devri: en son yılın son numarası.
        let prefix = crate::settings::invoice_prefix(&mut *tx).await?;
        for (year, last) in &series {
            sqlx::query(
                "INSERT INTO document_series (doc_type, year, prefix, last_number)
                 VALUES ('sales_invoice', $1, $3, $2)
                 ON CONFLICT (doc_type, year) DO UPDATE
                    SET last_number = greatest(document_series.last_number, EXCLUDED.last_number)",
            )
            .bind(year)
            .bind(last)
            .bind(&prefix)
            .execute(&mut *tx)
            .await?;
        }
        if let Some(year) = series.keys().max() {
            let last: i32 = sqlx::query_scalar(
                "SELECT last_number FROM document_series
                  WHERE doc_type = 'sales_invoice' AND year = $1",
            )
            .bind(year)
            .fetch_one(&mut *tx)
            .await?;
            self.next_invoice_no = Some(format!("{prefix}-{year}-{:05}", last + 1));
        }
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Banka hesapları
    // -------------------------------------------------------------------------

    async fn bank_accounts(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let mut existing: Vec<(Uuid, String, Option<String>)> =
            sqlx::query_as("SELECT id, name, iban FROM money_accounts")
                .fetch_all(&mut *tx)
                .await?;
        let linked = links(tx, "bank").await?;
        let mut section = section("Banka hesapları");
        for bank in &self.source.banks {
            let Ok(currency) = bank.currency.parse::<Currency>() else {
                section.skipped += 1;
                self.warn(
                    "/kasa-banka",
                    format!(
                        "{}: para birimi ({}) tanınmıyor; hesap açılmadı.",
                        bank.bank, bank.currency
                    ),
                );
                continue;
            };
            let iban = input::compact_upper(bank.iban.clone());
            let valid_iban = iban.clone().filter(|iban| input::is_valid_iban(iban));
            let name = format!("{} {}", title_case(&bank.bank), currency.code());
            let found = linked
                .get(&bank.id)
                .copied()
                .filter(|id| existing.iter().any(|(e, _, _)| e == id))
                .or_else(|| {
                    existing
                        .iter()
                        .find(|(_, other, other_iban)| {
                            (valid_iban.is_some() && *other_iban == valid_iban)
                                || fold(other) == fold(&name)
                        })
                        .map(|(id, _, _)| *id)
                });
            if let Some(id) = found {
                link(tx, "bank", bank.id, id).await?;
                section.unchanged += 1;
                continue;
            }
            if iban.is_some() && valid_iban.is_none() {
                self.warn(
                    "/kasa-banka",
                    format!("{name}: IBAN geçerli değil; hesap IBAN'sız açıldı."),
                );
            }
            let input = MoneyAccountInput {
                kind: MoneyAccountKind::Bank,
                name: name.clone(),
                currency,
                iban: valid_iban.clone(),
                is_active: true,
            };
            let (account_id, code) = money_accounts::open_ledger_account(tx, &input).await?;
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO money_accounts (id, kind, name, currency, account_id, iban, is_active)
                 VALUES ($1, 'bank', $2, $3, $4, $5, true)",
            )
            .bind(id)
            .bind(&name)
            .bind(currency.code())
            .bind(account_id)
            .bind(&valid_iban)
            .execute(&mut *tx)
            .await?;
            self.audit(
                tx,
                "money_account",
                Some(id),
                format!("Banka hesabı eski programdan aktarıldı: {name} ({code})"),
            )
            .await?;
            link(tx, "bank", bank.id, id).await?;
            existing.push((id, name, valid_iban));
            section.added += 1;
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Demirbaşlar
    // -------------------------------------------------------------------------

    /// Belgenin TL ve EUR karşılığı için kur: Dirhem'deki kur, yoksa eski programın kuru.
    async fn rate(&self, date: Date, currency: Currency) -> Option<Decimal> {
        if currency == Currency::Try {
            return Some(Decimal::ONE);
        }
        if let Ok(found) = rates::rate_for(&self.state.db, date, currency).await {
            return Some(found.rate);
        }
        self.source
            .rates
            .range(..=(date, "~".to_owned()))
            .rev()
            .find(|((_, code), _)| code == currency.code())
            .map(|(_, rate)| *rate)
    }

    async fn fixed_assets(&mut self, tx: &mut PgConnection) -> Result<(), ApiError> {
        let existing: Vec<(Uuid, String, Date, Decimal, String)> =
            sqlx::query_as("SELECT id, name, acquired_on, cost, currency FROM fixed_assets")
                .fetch_all(&mut *tx)
                .await?;
        let linked = links(tx, "fixed_asset").await?;
        let suppliers: Vec<(Uuid, String)> =
            sqlx::query_as("SELECT id, name FROM parties WHERE is_supplier")
                .fetch_all(&mut *tx)
                .await?;
        let mut section = section("Demirbaşlar");
        let mut no_rate = Vec::new();
        let mut no_value = Vec::new();
        for asset in &self.source.fixed_assets {
            let mut name = asset.name.clone();
            if fold(&name) == "demirbas kaydi"
                && let Some(category) = &asset.category
            {
                name = category.clone();
            }
            if let Some(model) = &asset.model {
                name = format!("{name} · {model}");
            }
            let cost = round2(asset.total);
            let Ok(currency) = asset.currency.parse::<Currency>() else {
                section.skipped += 1;
                self.warn(
                    "/demirbaslar",
                    format!(
                        "{name}: para birimi ({}) tanınmıyor; demirbaş aktarılmadı.",
                        asset.currency
                    ),
                );
                continue;
            };
            let already = linked
                .get(&asset.id)
                .is_some_and(|id| existing.iter().any(|e| e.0 == *id))
                || existing
                    .iter()
                    .any(|(_, other, date, other_cost, other_currency)| {
                        fold(other) == fold(&name)
                            && *date == asset.date
                            && *other_cost == cost
                            && other_currency == currency.code()
                    });
            if already {
                section.unchanged += 1;
                continue;
            }
            if !asset.active {
                section.skipped += 1;
                self.info(format!("{name}: eski programda etkin değil; aktarılmadı."));
                continue;
            }
            if cost <= Decimal::ZERO {
                section.skipped += 1;
                no_value.push(name);
                continue;
            }
            let (Some(rate), Some(eur)) = (
                self.rate(asset.date, currency).await,
                self.rate(asset.date, Currency::Eur).await,
            ) else {
                section.skipped += 1;
                no_rate.push(format!("{name} ({})", format::date(asset.date)));
                continue;
            };
            let cost_try = round2(cost * rate);
            let cost_eur = round2(cost_try / eur);
            let supplier_id = asset.supplier.as_deref().and_then(|supplier| {
                suppliers
                    .iter()
                    .find(|(_, other)| fold(other) == fold(supplier))
                    .map(|(id, _)| *id)
            });
            let mut notes = Vec::new();
            if let Some(quantity) = asset.quantity.filter(|q| *q > Decimal::ONE) {
                notes.push(format!("{} adet", format::decimal(quantity.normalize(), 0)));
            }
            if let Some(serial) = &asset.serial {
                notes.push(format!("seri no {serial}"));
            }
            if let Some(location) = &asset.location {
                notes.push(format!("yer: {location}"));
            }
            if supplier_id.is_none()
                && let Some(supplier) = &asset.supplier
            {
                notes.push(format!("satıcı: {supplier}"));
            }
            if let Some(text) = &asset.notes {
                notes.push(text.clone());
            }
            notes.push("Eski programdan aktarıldı.".to_owned());
            let id = Uuid::now_v7();
            sqlx::query(
                "INSERT INTO fixed_assets (id, name, acquired_on, supplier_id, document_no,
                                           currency, cost, cost_try, cost_eur, notes, created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
            )
            .bind(id)
            .bind(&name)
            .bind(asset.date)
            .bind(supplier_id)
            .bind(&asset.doc_no)
            .bind(currency.code())
            .bind(cost)
            .bind(cost_try)
            .bind(cost_eur)
            .bind(notes.join("; "))
            .bind(self.user.id)
            .execute(&mut *tx)
            .await?;
            self.audit(
                tx,
                "fixed_asset",
                Some(id),
                format!(
                    "Demirbaş eski programdan aktarıldı: {name}, {} {}",
                    format::decimal(cost, 2),
                    currency.code()
                ),
            )
            .await?;
            link(tx, "fixed_asset", asset.id, id).await?;
            section.added += 1;
        }
        if !no_value.is_empty() {
            self.warn("/demirbaslar", format!(
                "Değeri belirlenmemiş {} demirbaş (ör. hibe ya da devirle gelenler) aktarılmadı: \
                 {}. Değeri belli olunca Demirbaşlar ekranından girin.",
                no_value.len(),
                no_value.join(", ")
            ));
        }
        if !no_rate.is_empty() {
            self.warn(
                "/kurlar",
                format!(
                    "Kuru bulunamayan demirbaşlar aktarılmadı (Kurlar ekranından o günün kurunu \
                 girip yeniden yükleyin): {}.",
                    no_rate.join(", ")
                ),
            );
        }
        if !self.source.fixed_assets.is_empty() {
            self.info(
                "Demirbaşlar yalnızca listeye girer; muhasebe kaydı ve amortisman müşavirdedir.",
            );
        }
        self.sections.push(section);
        Ok(())
    }

    // -------------------------------------------------------------------------
    // Açılış önerisi ve rapor
    // -------------------------------------------------------------------------

    fn as_of(&self) -> Date {
        self.taken_at
            .map(PrimitiveDateTime::date)
            .or_else(|| self.source.sales.iter().map(|s| s.at.date()).max())
            .unwrap_or(Date::MIN)
    }

    fn taken_at_text(&self) -> String {
        match self.taken_at {
            Some(at) => format!(
                "{} {:02}:{:02}",
                format::date(at.date()),
                at.hour(),
                at.minute()
            ),
            None => "bilinmiyor".to_owned(),
        }
    }

    async fn proposal(&mut self, tx: &mut PgConnection) -> Result<OpeningProposal, ApiError> {
        let accounts: Vec<(Uuid, String, String)> = sqlx::query_as(
            "SELECT id, name, currency FROM money_accounts WHERE is_active ORDER BY kind, name",
        )
        .fetch_all(&mut *tx)
        .await?;
        let accounts = accounts
            .into_iter()
            .filter_map(|(id, name, currency)| {
                Some(ProposedAccount {
                    money_account_id: id,
                    name,
                    currency: currency.parse().ok()?,
                })
            })
            .collect();
        let proposal = proposal::build(
            self.source,
            &self.maps,
            accounts,
            self.as_of(),
            self.taken_at_text(),
        );
        sqlx::query(
            "INSERT INTO opening_proposals (id, proposal, created_by) VALUES (1, $1, $2)
             ON CONFLICT (id) DO UPDATE
                SET proposal = EXCLUDED.proposal, created_at = now(), created_by = EXCLUDED.created_by",
        )
        .bind(sqlx::types::Json(&proposal))
        .bind(self.user.id)
        .execute(&mut *tx)
        .await?;
        Ok(proposal)
    }

    async fn finish(
        mut self,
        tx: &mut PgConnection,
        proposal: OpeningProposal,
        apply: bool,
    ) -> Result<OldProgramReport, ApiError> {
        let totals = |direction: OpeningDirection| {
            let mut sums: Vec<(Currency, Decimal)> = Vec::new();
            let mut count = 0;
            for item in proposal.items.iter().filter(|i| i.direction == direction) {
                count += 1;
                match sums.iter_mut().find(|(c, _)| *c == item.currency) {
                    Some((_, sum)) => *sum += item.amount,
                    None => sums.push((item.currency, item.amount)),
                }
            }
            sums.sort_by_key(|(currency, _)| *currency != Currency::Eur);
            let text = sums
                .iter()
                .map(|(currency, sum)| format!("{} {currency}", format::decimal(*sum, 2)))
                .collect::<Vec<_>>()
                .join(" · ");
            (count, text)
        };
        let (receivables, receivables_total) = totals(OpeningDirection::Receivable);
        let (payables, payables_total) = totals(OpeningDirection::Payable);
        let costed: Vec<_> = proposal
            .stock
            .iter()
            .filter(|line| !line.cost_is_estimated && line.unit_cost_eur.is_some())
            .collect();
        let costed_eur: Decimal = costed
            .iter()
            .map(|line| Decimal::from(line.quantity) * line.unit_cost_eur.unwrap_or_default())
            .sum();
        let opening = OldProgramOpening {
            receivables,
            receivables_total,
            payables,
            payables_total,
            stock_lines: u32::try_from(proposal.stock.len()).unwrap_or(u32::MAX),
            stock_pieces: proposal.stock.iter().map(|line| line.quantity).sum(),
            stock_costed_lines: u32::try_from(costed.len()).unwrap_or(u32::MAX),
            stock_costed_eur: format!("{} EUR", format::decimal(round2(costed_eur), 2)),
            accounts: u32::try_from(proposal.accounts.len()).unwrap_or(u32::MAX),
        };
        for note in &proposal.notes {
            self.notes.push(OldProgramNote {
                level: OldProgramNoteLevel::Warning,
                text: note.clone(),
                href: Some("/acilis".to_owned()),
            });
        }
        self.info(
            "Tahsilat ve ödeme geçmişi, alış ve ithalat belgeleri aktarılmaz: geçiş öncesine \
             aittir. Ödenmemiş fatura ve alışlar açılış önerisindedir.",
        );
        let last_form_no: Option<i32> =
            sqlx::query_scalar("SELECT max(form_no) FROM legacy_invoices")
                .fetch_one(&mut *tx)
                .await?;

        // Günlük ve denetim izi.
        let source_file = format!("eski program yedeği ({})", self.taken_at_text());
        for note in &self.notes {
            sqlx::query(
                "INSERT INTO legacy_import_log (source_file, severity, message)
                 VALUES ($1, $2, $3)",
            )
            .bind(&source_file)
            .bind(match note.level {
                OldProgramNoteLevel::Info => "info",
                OldProgramNoteLevel::Warning => "warning",
            })
            .bind(&note.text)
            .execute(&mut *tx)
            .await?;
        }
        let counts = self
            .sections
            .iter()
            .map(|s| format!("{} {}+{}", s.title.to_lowercase(), s.added, s.updated))
            .collect::<Vec<_>>()
            .join(", ");
        self.audit(
            tx,
            "legacy_import",
            None,
            format!(
                "Eski programdan aktarım, yedek {}: {counts} (eklenen+tamamlanan)",
                self.taken_at_text()
            ),
        )
        .await?;

        Ok(OldProgramReport {
            applied: apply,
            taken_at: self.taken_at_text(),
            database: self.database,
            sections: self.sections,
            next_invoice_no: self.next_invoice_no,
            last_form_no,
            opening,
            notes: self.notes,
        })
    }
}

fn staff_salary(staff: &source::Staff) -> Option<Decimal> {
    staff.salary.filter(|salary| *salary > Decimal::ZERO)
}

struct NewLine {
    product_id: Option<Uuid>,
    name: String,
    quantity: i32,
    unit_price: Option<Decimal>,
    vat_percent: Option<Decimal>,
}

async fn insert_lines(
    connection: &mut PgConnection,
    invoice_id: Uuid,
    lines: &[NewLine],
) -> Result<(), ApiError> {
    for line in lines {
        sqlx::query(
            "INSERT INTO legacy_invoice_lines (id, invoice_id, product_id, product_name, quantity,
                                               unit_price, vat_percent)
             VALUES ($1, $2, $3, $4, $5, $6, $7)",
        )
        .bind(Uuid::now_v7())
        .bind(invoice_id)
        .bind(line.product_id)
        .bind(&line.name)
        .bind(line.quantity)
        .bind(line.unit_price)
        .bind(line.vat_percent)
        .execute(&mut *connection)
        .await?;
    }
    Ok(())
}

/// `KM-2026-00236` → (2026, 236).
fn program_number(number: &str) -> Option<(i32, i32)> {
    let rest = number.strip_prefix("KM-")?;
    let (year, sequence) = rest.split_once('-')?;
    Some((year.parse().ok()?, sequence.parse().ok()?))
}

/// "GARANTİ BANKASI" → "Garanti Bankası"; karışık yazılmışsa olduğu gibi.
fn title_case(text: &str) -> String {
    if text.chars().any(char::is_lowercase) {
        return text.trim().to_owned();
    }
    text.split_whitespace()
        .map(|word| {
            let mut chars = word.chars();
            let Some(first) = chars.next() else {
                return String::new();
            };
            let rest: String = chars
                .map(|c| match c {
                    'I' => 'ı',
                    'İ' => 'i',
                    other => other.to_lowercase().next().unwrap_or(other),
                })
                .collect();
            format!("{first}{rest}")
        })
        .collect::<Vec<_>>()
        .join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn program_numbers() {
        assert_eq!(program_number("KM-2026-00236"), Some((2026, 236)));
        assert_eq!(program_number("GEC-20260714-0001"), None);
    }

    #[test]
    fn bank_names() {
        assert_eq!(title_case("GARANTİ BANKASI"), "Garanti Bankası");
        assert_eq!(title_case("ZİRAAT BANKASI"), "Ziraat Bankası");
        assert_eq!(title_case("İŞ BANKASI"), "İş Bankası");
        assert_eq!(title_case("Halk Bankası"), "Halk Bankası");
    }

    #[test]
    fn folds_names() {
        assert_eq!(fold("  ISIL   Kağıt "), "isil kagit");
        assert_eq!(fold("DEMİRBAŞ KAYDI"), "demirbas kaydi");
    }

    /// `DIRHEM_OLD_DUMP=<dosya>` verilirse gerçek yedeği okur ve tabloları yazar.
    #[test]
    fn reads_real_dump_when_given() {
        let Ok(path) = std::env::var("DIRHEM_OLD_DUMP") else {
            return;
        };
        let bytes = std::fs::read(path).unwrap();
        let archive = archive::read(&bytes).unwrap();
        let source = source::read(&archive).unwrap();
        println!(
            "{:?}: {} müşteri, {} ürün, {} satış, {} kalem, {} parti",
            archive.created_at,
            source.customers.len(),
            source.products.len(),
            source.sales.len(),
            source.sale_lines.len(),
            source.lots.len()
        );
    }
}
