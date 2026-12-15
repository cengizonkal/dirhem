//! Maliye hesapları: kullanıcı adı ve parola, satıcı bilgisi, şube, kod listeleri ve pul.
//!
//! Satıcı bilgisi elle yazılmaz, Maliye'den okunur: faturadaki unvan, belge no ve belge tipi
//! oradaki kayıtla harfi harfine aynı değilse fatura reddedilir.

use std::path::Path;

use axum::extract::{Path as UrlPath, State};
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, EInvoiceAccount, EInvoiceAccountInput, EInvoiceBranch, EInvoiceCode,
    EInvoiceEnabled, EInvoiceEnvironment, EInvoiceSellerInput, EInvoiceSettings, EInvoiceStamp,
    EInvoiceTaxpayer, Permission,
};
use dirhem_domain::e_invoice::{is_branch, is_vkn};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use sqlx::PgConnection;

use super::client::{Failure, Session};
use super::{secret, settings_action, wire};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

/// Programın önerdiği şube kodu: portaldan elle kesilen faturalar başka şube kullanır, iki
/// taraf aynı sıra numarasını almaz.
pub const DEFAULT_BRANCH: &str = "DIRHEM";

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/e-invoice/settings", get(read))
        .route("/api/v1/e-invoice/enabled", put(set_enabled))
        .route(
            "/api/v1/e-invoice/accounts/{environment}",
            put(save).delete(remove),
        )
        .route(
            "/api/v1/e-invoice/accounts/{environment}/check",
            post(check),
        )
        .route(
            "/api/v1/e-invoice/accounts/{environment}/seller",
            put(choose_seller),
        )
        .route(
            "/api/v1/e-invoice/accounts/{environment}/branches",
            post(open_branch),
        )
}

/// Son denetimde Maliye'den okunan listeler.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
struct Lists {
    taxpayers: Vec<EInvoiceTaxpayer>,
    branches: Vec<EInvoiceBranch>,
    tax_codes: Vec<EInvoiceCode>,
    unit_codes: Vec<EInvoiceCode>,
    currencies: Vec<String>,
}

/// Veritabanındaki hesap.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Account {
    environment: String,
    pub username: String,
    password: Vec<u8>,
    pub vkn: Option<String>,
    title: Option<String>,
    document_no: Option<String>,
    document_type: Option<String>,
    branch: Option<String>,
    branch_info: Option<sqlx::types::Json<EInvoiceBranch>>,
    tax_code: Option<String>,
    unit_code: Option<String>,
    lists: sqlx::types::Json<Lists>,
    stamp_balance: Option<Decimal>,
    stamp_fee: Option<Decimal>,
    stamp_exempt: bool,
    stamp_read_at: Option<String>,
    checked_at: Option<String>,
    pub enabled: bool,
}

/// Faturaya yazılacak satıcı: hesabın eksiksiz hâli.
#[derive(Debug, Clone)]
pub struct Seller {
    pub vkn: String,
    pub title: String,
    pub document_no: String,
    pub document_type: String,
    pub branch: EInvoiceBranch,
    pub tax_code: String,
    pub unit_code: String,
    pub currencies: Vec<String>,
}

impl Account {
    pub fn seller(&self) -> Option<Seller> {
        Some(Seller {
            vkn: self.vkn.clone()?,
            title: self.title.clone()?,
            document_no: self.document_no.clone()?,
            document_type: self.document_type.clone()?,
            branch: self.branch_info.as_ref()?.0.clone(),
            tax_code: self.tax_code.clone()?,
            unit_code: self.unit_code.clone()?,
            currencies: self.lists.currencies.clone(),
        })
    }

    pub fn stamp(&self) -> Option<EInvoiceStamp> {
        Some(EInvoiceStamp {
            balance: self.stamp_balance?,
            fee: self.stamp_fee,
            exempt: self.stamp_exempt,
            read_at: self.stamp_read_at.clone()?,
        })
    }

    /// Hazır olmak için yapılacaklar, sırayla; metin kullanıcıya ne yapacağını söyler.
    fn missing(&self) -> Vec<String> {
        if self.checked_at.is_none() {
            return vec!["\"Bağlantıyı dene\" düğmesine basın.".to_owned()];
        }
        let mut list = Vec::new();
        if self.vkn.is_none() {
            list.push("Fatura kesilecek mükellefi seçin.".to_owned());
            return list;
        }
        // Maliye bu alanlar boşken de kayıttakinden farklıyken de faturayı reddeder (test
        // ortamında denendi, 15.12.2026): kullanıcının elle yazması işe yaramaz.
        let absent: Vec<&str> = [
            (self.title.is_none(), "unvan"),
            (self.document_no.is_none(), "belge no"),
            (self.document_type.is_none(), "belge tipi"),
        ]
        .into_iter()
        .filter_map(|(absent, name)| absent.then_some(name))
        .collect();
        if !absent.is_empty() {
            list.push(format!(
                "Maliye'deki mükellef kaydında eksik var: {}. Maliye bu kayıtla fatura kabul etmez. Eksiği Vergi Dairesi'ne yazdırın, sonra \"Bağlantıyı dene\" düğmesine basın.",
                absent.join(", ")
            ));
        }
        if self.branch_info.is_none() {
            list.push("Bir şube seçin ya da yeni şube açın.".to_owned());
        }
        if self.tax_code.is_none() {
            list.push("KDV'nin kodunu seçin.".to_owned());
        }
        if self.unit_code.is_none() {
            list.push("Adedin birim kodunu seçin.".to_owned());
        }
        list
    }

    fn into_api(self, environment: EInvoiceEnvironment) -> EInvoiceAccount {
        let missing = self.missing();
        let stamp = self.stamp();
        let lists = self.lists.0;
        EInvoiceAccount {
            environment,
            username: self.username,
            vkn: self.vkn,
            title: self.title,
            document_no: self.document_no,
            document_type: self.document_type,
            branch: self.branch_info.map(|info| info.0),
            tax_code: self.tax_code,
            unit_code: self.unit_code,
            taxpayers: lists.taxpayers,
            branches: lists.branches,
            tax_codes: lists.tax_codes,
            unit_codes: lists.unit_codes,
            currencies: lists.currencies,
            stamp,
            checked_at: self.checked_at,
            enabled: self.enabled,
            missing,
        }
    }
}

/// Ortamın hesabı; kaydedilmediyse `None`.
pub async fn load(
    connection: &mut PgConnection,
    environment: EInvoiceEnvironment,
) -> Result<Option<Account>, ApiError> {
    Ok(sqlx::query_as(concat!(
        "SELECT environment, username, password, vkn, title, document_no, document_type, branch,
                branch_info, tax_code, unit_code, lists, stamp_balance, stamp_fee, stamp_exempt, ",
        local_time!("stamp_read_at"),
        " AS stamp_read_at, ",
        local_time!("checked_at"),
        " AS checked_at, enabled
           FROM e_invoice_accounts WHERE environment = $1"
    ))
    .bind(environment.as_str())
    .fetch_optional(connection)
    .await?)
}

/// Hesabın Maliye oturumu.
pub fn session(
    state: &AppState,
    environment: EInvoiceEnvironment,
    account: &Account,
) -> Result<Session, ApiError> {
    let password = secret::decrypt(&state.secret_dir, &account.environment, &account.password)
        .map_err(|error| match error {
            secret::SecretError::Decrypt => ApiError::guided(
                "Maliye parolası bu cihazda açılamıyor. e-Fatura ayarlarında parolayı yeniden yazın.",
                [settings_action()],
            ),
            other => ApiError::internal(other),
        })?;
    Ok(state
        .e_invoice
        .client
        .session(environment, account.username.clone(), password))
}

/// Bağlantı hatasını kullanıcının göreceği hataya çevirir; ayrıntı günlüğe yazılır.
pub fn trouble(failure: &Failure) -> ApiError {
    tracing::warn!("e-Fatura: {}", failure.detail());
    match failure {
        Failure::Unreachable(_) | Failure::NoAnswer(_) | Failure::Unreadable(_) => {
            ApiError::Conflict(format!(
                "{} İnternet bağlantısını denetleyin, sonra yeniden deneyin.",
                failure.sentence()
            ))
        }
        Failure::Login => ApiError::guided(
            format!(
                "{} e-Fatura ayarlarında ikisini de denetleyin.",
                failure.sentence()
            ),
            [settings_action()],
        ),
        Failure::Refused(_) => ApiError::Conflict(failure.sentence()),
    }
}

fn environment_of(text: &str) -> Result<EInvoiceEnvironment, ApiError> {
    EInvoiceEnvironment::ALL
        .into_iter()
        .find(|environment| environment.as_str() == text)
        .ok_or(ApiError::NotFound)
}

async fn settings(connection: &mut PgConnection) -> Result<EInvoiceSettings, ApiError> {
    let mut own = Vec::with_capacity(2);
    for environment in EInvoiceEnvironment::ALL {
        own.push(
            load(&mut *connection, environment)
                .await?
                .map(|account| account.into_api(environment)),
        );
    }
    let test = own.pop().flatten();
    let production = own.pop().flatten();
    let has_emblem = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM e_invoice_emblem)")
        .fetch_one(&mut *connection)
        .await?;
    Ok(EInvoiceSettings {
        production,
        test,
        has_emblem,
    })
}

async fn read(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    settings(&mut *state.db.acquire().await?).await.map(Json)
}

/// Kullanıcı adını ve parolayı kaydeder. Kullanıcı değişirse eski hesabın bilgileri silinir.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    UrlPath(environment): UrlPath<String>,
    ApiJson(input): ApiJson<EInvoiceAccountInput>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = environment_of(&environment)?;
    let username = input.username.trim().to_owned();
    let password = input.password.filter(|text| !text.is_empty());
    let mut tx = state.db.begin().await?;
    let old = load(&mut tx, environment).await?;
    let mut errors = input::Errors::default();
    errors.required("username", &username, "Kullanıcı adı", 100);
    let new_user = old.as_ref().is_none_or(|old| old.username != username);
    if password.is_none() && new_user {
        errors.add("password", "Parolayı yazın.");
    }
    errors.finish()?;
    let Some(password) = password else {
        // Aynı kullanıcı, yeni parola yok: değişen bir şey yok.
        return settings(&mut tx).await.map(Json);
    };
    {
        let dir = state.secret_dir.clone();
        let (context, plain) = (environment.as_str(), password.clone());
        let sealed =
            tokio::task::spawn_blocking(move || secret::encrypt(Path::new(&dir), context, &plain))
                .await
                .map_err(ApiError::internal)?
                .map_err(ApiError::internal)?;
        sqlx::query(
            "INSERT INTO e_invoice_accounts (environment, username, password, updated_by)
             VALUES ($1, $2, $3, $4)
             ON CONFLICT (environment) DO UPDATE
                SET username = $2, password = $3, updated_at = now(), updated_by = $4",
        )
        .bind(environment.as_str())
        .bind(&username)
        .bind(&sealed)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        if new_user && old.is_some() {
            forget_seller(&mut tx, environment).await?;
        }
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: "e_invoice_account",
            entity_id: None,
            summary: format!(
                "e-Fatura hesabı kaydedildi: {username} ({})",
                environment.label()
            ),
            changes: None,
        },
    )
    .await?;
    let saved = settings(&mut tx).await?;
    tx.commit().await?;
    state.e_invoice.client.forget(environment);
    Ok(Json(saved))
}

/// Kullanıcı değişti: eski kullanıcının mükellefi ve listeleri geçersizdir.
async fn forget_seller(
    connection: &mut PgConnection,
    environment: EInvoiceEnvironment,
) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE e_invoice_accounts
            SET enabled = false, vkn = NULL, title = NULL, document_no = NULL,
                document_type = NULL, branch = NULL, branch_info = NULL, tax_code = NULL,
                unit_code = NULL, lists = '{}', stamp_balance = NULL, stamp_fee = NULL,
                stamp_exempt = false, stamp_read_at = NULL, checked_at = NULL
          WHERE environment = $1",
    )
    .bind(environment.as_str())
    .execute(connection)
    .await?;
    Ok(())
}

async fn remove(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    UrlPath(environment): UrlPath<String>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = environment_of(&environment)?;
    let mut tx = state.db.begin().await?;
    let open: bool = sqlx::query_scalar(
        "SELECT EXISTS (SELECT 1 FROM e_invoices
                         WHERE environment = $1 AND status IN ('sending', 'waiting'))",
    )
    .bind(environment.as_str())
    .fetch_one(&mut *tx)
    .await?;
    if open {
        return Err(ApiError::Conflict(
            "Maliye'den cevap bekleyen fatura var. Sonuç belli olunca hesabı silin.".to_owned(),
        ));
    }
    let deleted = sqlx::query("DELETE FROM e_invoice_accounts WHERE environment = $1")
        .bind(environment.as_str())
        .execute(&mut *tx)
        .await?
        .rows_affected();
    if deleted > 0 {
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "delete",
                entity_type: "e_invoice_account",
                entity_id: None,
                summary: format!("e-Fatura hesabı silindi ({})", environment.label()),
                changes: None,
            },
        )
        .await?;
    }
    let saved = settings(&mut tx).await?;
    tx.commit().await?;
    state.e_invoice.client.forget(environment);
    Ok(Json(saved))
}

/// Maliye'de o ortamın kayıtlı hesabı.
async fn existing(
    connection: &mut PgConnection,
    environment: EInvoiceEnvironment,
) -> Result<Account, ApiError> {
    load(connection, environment)
        .await?
        .ok_or_else(|| ApiError::Conflict("Önce kullanıcı adını ve parolayı kaydedin.".to_owned()))
}

/// "Bağlantıyı dene": giriş yapar, satıcı bilgisini, şubeleri, kod listelerini, pul durumunu ve
/// amblemi okur.
async fn check(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    UrlPath(environment): UrlPath<String>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = environment_of(&environment)?;
    refresh(&state, environment, None).await?;
    settings(&mut *state.db.acquire().await?).await.map(Json)
}

/// Hesabın bilgilerini Maliye'den yeniden okur. `vkn` verilirse o mükellef seçilir.
async fn refresh(
    state: &AppState,
    environment: EInvoiceEnvironment,
    vkn: Option<String>,
) -> Result<(), ApiError> {
    // Ağ beklenirken veritabanı bağlantısı tutulmaz.
    let account = existing(&mut *state.db.acquire().await?, environment).await?;
    let session = session(state, environment, &account)?;
    let found = read_account(&session, &account, vkn)
        .await
        .map_err(|failure| trouble(&failure))?;
    let has_emblem: bool = sqlx::query_scalar("SELECT EXISTS (SELECT 1 FROM e_invoice_emblem)")
        .fetch_one(&state.db)
        .await?;
    // Amblem inmezse hesap yine kaydedilir; ayar sayfası eksik olduğunu söyler.
    let emblem = if has_emblem {
        None
    } else {
        match state.e_invoice.client.emblem().await {
            Ok(svg) => Some(svg),
            Err(failure) => {
                tracing::warn!("e-Fatura amblemi alınamadı: {}", failure.detail());
                None
            }
        }
    };
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "UPDATE e_invoice_accounts
            SET vkn = $2, title = $3, document_no = $4, document_type = $5, branch = $6,
                branch_info = $7, tax_code = $8, unit_code = $9, lists = $10, stamp_balance = $11,
                stamp_fee = $12, stamp_exempt = $13, stamp_read_at = now(), checked_at = now(),
                enabled = enabled AND $14
          WHERE environment = $1",
    )
    .bind(environment.as_str())
    .bind(&found.vkn)
    .bind(&found.title)
    .bind(&found.document_no)
    .bind(&found.document_type)
    .bind(found.branch.as_ref().map(|branch| &branch.code))
    .bind(found.branch.as_ref().map(sqlx::types::Json))
    .bind(&found.tax_code)
    .bind(&found.unit_code)
    .bind(sqlx::types::Json(&found.lists))
    .bind(found.stamp_balance)
    .bind(found.stamp_fee)
    .bind(found.stamp_exempt)
    .bind(
        found.vkn.is_some()
            && found.title.is_some()
            && found.document_no.is_some()
            && found.document_type.is_some()
            && found.branch.is_some()
            && found.tax_code.is_some()
            && found.unit_code.is_some(),
    )
    .execute(&mut *tx)
    .await?;
    if let Some(svg) = emblem {
        sqlx::query(
            "INSERT INTO e_invoice_emblem (svg) VALUES ($1)
             ON CONFLICT (id) DO UPDATE SET svg = $1, fetched_at = now()",
        )
        .bind(svg.as_bytes())
        .execute(&mut *tx)
        .await?;
    }
    tx.commit().await?;
    Ok(())
}

/// Maliye'den okunan hesap.
#[derive(Default)]
struct Found {
    vkn: Option<String>,
    title: Option<String>,
    document_no: Option<String>,
    document_type: Option<String>,
    branch: Option<EInvoiceBranch>,
    tax_code: Option<String>,
    unit_code: Option<String>,
    lists: Lists,
    stamp_balance: Option<Decimal>,
    stamp_fee: Option<Decimal>,
    stamp_exempt: bool,
}

async fn read_account(
    session: &Session,
    account: &Account,
    wanted: Option<String>,
) -> Result<Found, Failure> {
    let taxpayers: Vec<EInvoiceTaxpayer> = session
        .taxpayers()
        .await?
        .into_iter()
        .filter_map(|taxpayer| {
            Some(EInvoiceTaxpayer {
                vkn: taxpayer.vkn.filter(|vkn| is_vkn(vkn))?,
                title: taxpayer.unvan.unwrap_or_default(),
            })
        })
        .collect();
    let vkn = wanted
        .or_else(|| account.vkn.clone())
        .filter(|vkn| taxpayers.iter().any(|taxpayer| taxpayer.vkn == *vkn))
        .or_else(|| match taxpayers.as_slice() {
            [only] => Some(only.vkn.clone()),
            _ => None,
        });
    let mut found = Found {
        lists: Lists {
            taxpayers,
            tax_codes: session
                .tax_codes()
                .await?
                .into_iter()
                .map(|row| EInvoiceCode {
                    code: row.vergi_kodu,
                    name: row.ad,
                })
                .collect(),
            unit_codes: code_list(session.unit_codes().await?),
            currencies: session
                .currencies()
                .await?
                .into_iter()
                .map(|row| row.kod)
                .collect(),
            branches: Vec::new(),
        },
        ..Found::default()
    };
    found.tax_code = pick(account.tax_code.as_deref(), &found.lists.tax_codes, |row| {
        let name = row.name.to_uppercase();
        name.contains("KDV") || name.contains("KATMA DEĞER")
    });
    found.unit_code = pick(
        account.unit_code.as_deref(),
        &found.lists.unit_codes,
        |row| row.code == "C62",
    );
    let Some(vkn) = vkn else {
        return Ok(found);
    };
    let taxpayer = session.taxpayer(&vkn).await?;
    found.title = filled(taxpayer.unvan);
    found.document_no = filled(taxpayer.belge_no);
    found.document_type = filled(taxpayer.belge_tipi);
    found.stamp_balance = taxpayer.pul_bakiyesi;
    let fee = session.stamp_fee(&vkn).await?;
    found.stamp_fee = fee.birim_ucret;
    found.stamp_exempt = fee.muaf;
    found.lists.branches = session
        .branches(&vkn)
        .await?
        .into_iter()
        .filter_map(branch_of)
        .collect();
    let has = |code: &str| {
        found
            .lists
            .branches
            .iter()
            .find(|branch| branch.code == code)
            .cloned()
    };
    // Mükellef değiştiyse eski şube onun değildir.
    let own = account
        .branch
        .as_deref()
        .filter(|_| account.vkn.as_deref() == Some(vkn.as_str()));
    found.branch = own.and_then(has).or_else(|| has(DEFAULT_BRANCH));
    found.vkn = Some(vkn);
    Ok(found)
}

fn filled(text: Option<String>) -> Option<String> {
    // Boşluk kırpılmaz: unvan Maliye'deki kayıtla birebir aynı olmalı.
    text.filter(|text| !text.trim().is_empty())
}

fn code_list(rows: Vec<wire::CodeRow>) -> Vec<EInvoiceCode> {
    rows.into_iter()
        .map(|row| EInvoiceCode {
            name: row.aciklama.unwrap_or_else(|| row.kod.clone()),
            code: row.kod,
        })
        .collect()
}

/// Kayıtlı kod listede varsa o; yoksa koşula uyan tek satır. Birden çoksa kullanıcı seçer.
fn pick(
    current: Option<&str>,
    rows: &[EInvoiceCode],
    suits: impl Fn(&EInvoiceCode) -> bool,
) -> Option<String> {
    if let Some(current) = current
        && rows.iter().any(|row| row.code == current)
    {
        return Some(current.to_owned());
    }
    let mut matching = rows.iter().filter(|row| suits(row));
    let first = matching.next()?;
    matching.next().is_none().then(|| first.code.clone())
}

/// Kullanılabilir şube: etkin, kodu numaraya yazılabilir, adresi tam.
fn branch_of(row: wire::Branch) -> Option<EInvoiceBranch> {
    if row.pasif_edilme_tarihi.is_some() {
        return None;
    }
    Some(EInvoiceBranch {
        code: row.sube_kod.filter(|code| is_branch(code))?,
        city: filled(row.sehir)?,
        address: filled(row.adres_satir1)?,
        address2: filled(row.adres_satir2),
        phone: filled(row.telefon),
        email: filled(row.email),
    })
}

/// Mükellef, şube ve kod seçimi.
async fn choose_seller(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    UrlPath(environment): UrlPath<String>,
    ApiJson(input): ApiJson<EInvoiceSellerInput>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = environment_of(&environment)?;
    let account = existing(&mut *state.db.acquire().await?, environment).await?;
    let lists = &account.lists.0;
    let unknown = |field: &str| {
        ApiError::field(
            field,
            "Seçilen değer Maliye'nin listesinde yok. \"Bağlantıyı dene\" düğmesine basın.",
        )
    };
    if let Some(vkn) = input.vkn.filter(|vkn| account.vkn.as_ref() != Some(vkn)) {
        if !lists.taxpayers.iter().any(|row| row.vkn == vkn) {
            return Err(unknown("vkn"));
        }
        refresh(&state, environment, Some(vkn)).await?;
        return settings(&mut *state.db.acquire().await?).await.map(Json);
    }
    let branch = match &input.branch {
        Some(code) => Some(
            lists
                .branches
                .iter()
                .find(|branch| branch.code == *code)
                .ok_or_else(|| unknown("branch"))?,
        ),
        None => None,
    };
    for (field, code, rows) in [
        ("tax_code", &input.tax_code, &lists.tax_codes),
        ("unit_code", &input.unit_code, &lists.unit_codes),
    ] {
        if let Some(code) = code
            && !rows.iter().any(|row| row.code == *code)
        {
            return Err(unknown(field));
        }
    }
    let mut tx = state.db.begin().await?;
    sqlx::query(
        "UPDATE e_invoice_accounts
            SET branch = coalesce($2, branch), branch_info = coalesce($3, branch_info),
                tax_code = coalesce($4, tax_code), unit_code = coalesce($5, unit_code),
                updated_at = now(), updated_by = $6
          WHERE environment = $1",
    )
    .bind(environment.as_str())
    .bind(branch.map(|branch| &branch.code))
    .bind(branch.map(sqlx::types::Json))
    .bind(&input.tax_code)
    .bind(&input.unit_code)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "update",
            entity_type: "e_invoice_account",
            entity_id: None,
            summary: match branch {
                Some(branch) => format!(
                    "e-Fatura şubesi seçildi: {} ({})",
                    branch.code,
                    environment.label()
                ),
                None => format!("e-Fatura kodları değiştirildi ({})", environment.label()),
            },
            changes: None,
        },
    )
    .await?;
    let saved = settings(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

/// Maliye'de yeni şube açar ve onu seçer.
async fn open_branch(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    UrlPath(environment): UrlPath<String>,
    ApiJson(input): ApiJson<EInvoiceBranch>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = environment_of(&environment)?;
    let branch = EInvoiceBranch {
        code: input.code.trim().to_owned(),
        city: input.city.trim().to_owned(),
        address: input.address.trim().to_owned(),
        address2: input::optional(input.address2),
        phone: input::optional(input.phone),
        email: input::optional(input.email),
    };
    let mut errors = input::Errors::default();
    if !is_branch(&branch.code) {
        errors.add(
            "code",
            "Şube kodu 1–9 karakter olmalı: büyük harf (A–Z) ya da rakam.",
        );
    }
    errors.required("city", &branch.city, "Şehir", 100);
    errors.required("address", &branch.address, "Adres", 255);
    errors.max_len_opt("address2", branch.address2.as_ref(), "Adres (devamı)", 255);
    errors.max_len_opt("phone", branch.phone.as_ref(), "Telefon", 20);
    errors.max_len_opt("email", branch.email.as_ref(), "E-posta", 100);
    if branch
        .email
        .as_ref()
        .is_some_and(|email| !input::looks_like_email(email))
    {
        errors.add("email", "E-posta adresini ad@firma.com biçiminde yazın.");
    }
    errors.finish()?;
    let account = existing(&mut *state.db.acquire().await?, environment).await?;
    let Some(vkn) = account.vkn.clone() else {
        return Err(ApiError::Conflict(
            "Önce \"Bağlantıyı dene\" düğmesine basın ve mükellefi seçin.".to_owned(),
        ));
    };
    if account
        .lists
        .branches
        .iter()
        .any(|other| other.code == branch.code)
    {
        return Err(ApiError::field(
            "code",
            "Bu kodla bir şube var. Onu listeden seçin ya da başka kod yazın.",
        ));
    }
    let session = session(&state, environment, &account)?;
    session
        .create_branch(
            &vkn,
            &wire::Branch {
                sube_kod: Some(branch.code.clone()),
                ulke_kodu: Some("XCT".to_owned()),
                sehir: Some(branch.city.clone()),
                adres_satir1: Some(branch.address.clone()),
                adres_satir2: branch.address2.clone(),
                telefon: branch.phone.clone(),
                email: branch.email.clone(),
                pasif_edilme_tarihi: None,
            },
        )
        .await
        .map_err(|failure| trouble(&failure))?;
    let mut tx = state.db.begin().await?;
    let mut lists = account.lists.0;
    lists.branches.push(branch.clone());
    sqlx::query(
        "UPDATE e_invoice_accounts
            SET branch = $2, branch_info = $3, lists = $4, updated_at = now(), updated_by = $5
          WHERE environment = $1",
    )
    .bind(environment.as_str())
    .bind(&branch.code)
    .bind(sqlx::types::Json(&branch))
    .bind(sqlx::types::Json(&lists))
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "create",
            entity_type: "e_invoice_account",
            entity_id: None,
            summary: format!(
                "Maliye'de şube açıldı: {} ({})",
                branch.code,
                environment.label()
            ),
            changes: None,
        },
    )
    .await?;
    let saved = settings(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

/// e-Fatura kesmeyi açar ya da kapatır. Açılınca "Faturayı kes" bölümünde seçenek çıkar.
async fn set_enabled(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<EInvoiceEnabled>,
) -> Result<Json<EInvoiceSettings>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let mut tx = state.db.begin().await?;
    let current = settings(&mut tx).await?;
    let Some(account) = &current.production else {
        return Err(ApiError::Conflict(
            "Önce gerçek ortamın hesabını kaydedin.".to_owned(),
        ));
    };
    if input.enabled {
        if let Some(first) = account.missing.first() {
            return Err(ApiError::Conflict(format!("Hesap hazır değil. {first}")));
        }
        if !current.has_emblem {
            return Err(ApiError::Conflict(
                "Baskıdaki amblem indirilemedi. \"Bağlantıyı dene\" düğmesine yeniden basın."
                    .to_owned(),
            ));
        }
    }
    if account.enabled != input.enabled {
        sqlx::query(
            "UPDATE e_invoice_accounts SET enabled = $1, updated_at = now(), updated_by = $2
              WHERE environment = 'production'",
        )
        .bind(input.enabled)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
        audit::record(
            &mut tx,
            &user,
            audit::Entry {
                action: "update",
                entity_type: "e_invoice_account",
                entity_id: None,
                summary: if input.enabled {
                    "e-Fatura kesme açıldı".to_owned()
                } else {
                    "e-Fatura kesme kapatıldı".to_owned()
                },
                changes: None,
            },
        )
        .await?;
    }
    let saved = settings(&mut tx).await?;
    tx.commit().await?;
    Ok(Json(saved))
}

/// Pul durumunu Maliye'den okur ve saklar. Göndermeden hemen önce ve saatte bir çağrılır.
pub async fn refresh_stamp(
    state: &AppState,
    environment: EInvoiceEnvironment,
    session: &Session,
    vkn: &str,
) -> Result<EInvoiceStamp, Failure> {
    let taxpayer = session.taxpayer(vkn).await?;
    let fee = session.stamp_fee(vkn).await?;
    let balance = taxpayer.pul_bakiyesi.unwrap_or_default();
    let read_at: Result<String, sqlx::Error> = sqlx::query_scalar(concat!(
        "UPDATE e_invoice_accounts
            SET stamp_balance = $2, stamp_fee = $3, stamp_exempt = $4, stamp_read_at = now()
          WHERE environment = $1
        RETURNING ",
        local_time!("stamp_read_at")
    ))
    .bind(environment.as_str())
    .bind(balance)
    .bind(fee.birim_ucret)
    .bind(fee.muaf)
    .fetch_one(&state.db)
    .await;
    Ok(EInvoiceStamp {
        balance,
        fee: fee.birim_ucret,
        exempt: fee.muaf,
        read_at: read_at.unwrap_or_default(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn row(code: &str, name: &str) -> EInvoiceCode {
        EInvoiceCode {
            code: code.to_owned(),
            name: name.to_owned(),
        }
    }

    #[test]
    fn a_code_is_picked_only_when_it_is_certain() {
        let vat = |row: &EInvoiceCode| row.name.contains("KDV");
        let rows = [row("0001", "Stopaj"), row("0002", "KDV")];
        assert_eq!(pick(None, &rows, vat), Some("0002".to_owned()));
        assert_eq!(pick(Some("0001"), &rows, vat), Some("0001".to_owned()));
        assert_eq!(pick(Some("0009"), &rows, vat), Some("0002".to_owned()));
        let two = [row("0002", "KDV"), row("0003", "KDV (özel)")];
        assert_eq!(pick(None, &two, vat), None);
        assert_eq!(pick(None, &[], vat), None);
    }

    #[test]
    fn passive_and_incomplete_branches_are_left_out() {
        let full = wire::Branch {
            sube_kod: Some("KASA1".to_owned()),
            sehir: Some("Lefkoşa".to_owned()),
            adres_satir1: Some("1. Sokak".to_owned()),
            ..wire::Branch::default()
        };
        assert!(branch_of(full.clone()).is_some());
        assert!(
            branch_of(wire::Branch {
                pasif_edilme_tarihi: Some("2026-01-01T00:00:00Z".to_owned()),
                ..full.clone()
            })
            .is_none()
        );
        assert!(
            branch_of(wire::Branch {
                sube_kod: Some("kasa".to_owned()),
                ..full.clone()
            })
            .is_none()
        );
        assert!(
            branch_of(wire::Branch {
                sehir: None,
                ..full
            })
            .is_none()
        );
    }
}
