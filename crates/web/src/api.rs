//! Sunucuyla konuşan istemci. İstek ve cevap tipleri `dirhem-api-types`'tan gelir:
//! sözleşme değişirse arayüz derlenmez.

use dirhem_api_types::{
    AuditPage, Branding, CancelSalesInvoice, CompanySettings, CurrentUser, CustomerPrice,
    CustomerPriceInput, ExchangeRateRow, FieldError, FirstAdminInput, Health, LoginRequest,
    Lookups, LotStock, ManualRate, MoneyAccount, MoneyAccountInput, Party, PartyInput, PostPreview,
    PostSalesInvoice, PriceHistoryRow, PriceSuggestion, PrintSample, Problem, ProblemCode, Product,
    ProductInput, RateForDate, RateKind, RatesStatus, Role, RoleInput, SalesInvoice,
    SalesInvoiceInput, SalesInvoiceSummary, SearchResults, Settings, SetupStatus, UserInput,
    UserSummary,
};
use dirhem_domain::Currency;
use gloo_net::http::{Request, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// Sunucu isteği reddetti; nedeni `Problem` içinde.
    Problem(Problem),
    /// Sunucuya ulaşılamadı ya da cevabı anlaşılamadı.
    Unreachable,
}

impl ApiError {
    /// Kullanıcıya gösterilecek cümle.
    pub fn message(&self) -> String {
        match self {
            Self::Problem(problem) => problem.title.clone(),
            Self::Unreachable => "Sunucuya ulaşılamadı. Ağ bağlantınızı kontrol edin.".to_owned(),
        }
    }

    pub fn is(&self, code: ProblemCode) -> bool {
        matches!(self, Self::Problem(problem) if problem.code == code)
    }

    /// Alan bazında doğrulama hataları; başka türlü hatada boş.
    pub fn field_errors(&self) -> &[FieldError] {
        match self {
            Self::Problem(problem) => &problem.errors,
            Self::Unreachable => &[],
        }
    }
}

impl From<gloo_net::Error> for ApiError {
    fn from(_: gloo_net::Error) -> Self {
        Self::Unreachable
    }
}

/// Oturumu açık kullanıcı; oturum yoksa `None`.
pub async fn me() -> Result<Option<CurrentUser>, ApiError> {
    let response = Request::get("/api/v1/auth/me").send().await?;
    match read(response).await {
        Ok(user) => Ok(Some(user)),
        Err(error) if error.is(ProblemCode::Unauthenticated) => Ok(None),
        Err(error) => Err(error),
    }
}

pub async fn login(username: String, password: String) -> Result<CurrentUser, ApiError> {
    let response = Request::post("/api/v1/auth/login")
        .json(&LoginRequest { username, password })?
        .send()
        .await?;
    read(response).await
}

pub async fn logout() -> Result<(), ApiError> {
    let response = Request::post("/api/v1/auth/logout").send().await?;
    if response.ok() {
        Ok(())
    } else {
        Err(problem(response).await)
    }
}

pub async fn health() -> Result<Health, ApiError> {
    read(Request::get("/api/v1/health").send().await?).await
}

/// Baskı denemesi için hazır örnek belgeler.
pub async fn print_samples() -> Result<Vec<PrintSample>, ApiError> {
    read(Request::get("/api/v1/print/samples").send().await?).await
}

/// Form seçenekleri: KDV oranları, para birimleri.
pub async fn lookups() -> Result<Lookups, ApiError> {
    read(Request::get("/api/v1/lookups").send().await?).await
}

/// Ürün listesi. `search` ad, marka ve kodda aranır; Türkçe harf ve büyük/küçük harf ayrımı yok.
pub async fn products(search: String, include_inactive: bool) -> Result<Vec<Product>, ApiError> {
    let request = Request::get("/api/v1/products").query([
        ("q", search.as_str()),
        ("include_inactive", flag(include_inactive)),
    ]);
    read(request.send().await?).await
}

pub async fn product(id: Uuid) -> Result<Product, ApiError> {
    get(&format!("/api/v1/products/{id}")).await
}

/// Ürünü ekler ya da günceller. Aynı kimlikle tekrar gönderilirse ikinci kayıt açılmaz.
pub async fn save_product(id: Uuid, input: &ProductInput) -> Result<Product, ApiError> {
    put(&format!("/api/v1/products/{id}"), input).await
}

/// Cari listesinin rol süzgeci.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PartyRole {
    #[default]
    All,
    Customer,
    Supplier,
}

impl PartyRole {
    fn as_str(self) -> &'static str {
        match self {
            PartyRole::All => "all",
            PartyRole::Customer => "customer",
            PartyRole::Supplier => "supplier",
        }
    }
}

/// Cari listesi. `search` unvan, vergi numarası ve telefonda aranır.
pub async fn parties(
    search: String,
    role: PartyRole,
    include_inactive: bool,
) -> Result<Vec<Party>, ApiError> {
    let request = Request::get("/api/v1/parties").query([
        ("q", search.as_str()),
        ("role", role.as_str()),
        ("include_inactive", flag(include_inactive)),
    ]);
    read(request.send().await?).await
}

pub async fn party(id: Uuid) -> Result<Party, ApiError> {
    get(&format!("/api/v1/parties/{id}")).await
}

pub async fn save_party(id: Uuid, input: &PartyInput) -> Result<Party, ApiError> {
    put(&format!("/api/v1/parties/{id}"), input).await
}

pub async fn money_accounts(include_inactive: bool) -> Result<Vec<MoneyAccount>, ApiError> {
    let request = Request::get("/api/v1/money-accounts")
        .query([("include_inactive", flag(include_inactive))]);
    read(request.send().await?).await
}

pub async fn money_account(id: Uuid) -> Result<MoneyAccount, ApiError> {
    get(&format!("/api/v1/money-accounts/{id}")).await
}

pub async fn save_money_account(
    id: Uuid,
    input: &MoneyAccountInput,
) -> Result<MoneyAccount, ApiError> {
    put(&format!("/api/v1/money-accounts/{id}"), input).await
}

/// Değişiklik geçmişi süzgeçleri. Boş alanlar süzmez.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AuditQuery {
    pub entity_type: Option<String>,
    pub entity_id: Option<Uuid>,
    pub user_id: Option<Uuid>,
    pub action: Option<String>,
    /// `YYYY-MM-DD`
    pub from: Option<String>,
    pub to: Option<String>,
    /// Bu kimlikten eski kayıtlar.
    pub before: Option<i64>,
    pub limit: Option<u32>,
}

pub async fn audit(query: &AuditQuery) -> Result<AuditPage, ApiError> {
    let mut params: Vec<(&str, String)> = Vec::new();
    let mut add = |key, value: Option<String>| {
        if let Some(value) = value.filter(|v| !v.is_empty()) {
            params.push((key, value));
        }
    };
    add("entity_type", query.entity_type.clone());
    add("entity_id", query.entity_id.map(|id| id.to_string()));
    add("user_id", query.user_id.map(|id| id.to_string()));
    add("action", query.action.clone());
    add("from", query.from.clone());
    add("to", query.to.clone());
    add("before", query.before.map(|id| id.to_string()));
    add("limit", query.limit.map(|n| n.to_string()));
    let request = Request::get("/api/v1/audit").query(params);
    read(request.send().await?).await
}

pub async fn users() -> Result<Vec<UserSummary>, ApiError> {
    get("/api/v1/users").await
}

pub async fn save_user(id: Uuid, input: &UserInput) -> Result<UserSummary, ApiError> {
    put(&format!("/api/v1/users/{id}"), input).await
}

pub async fn roles() -> Result<Vec<Role>, ApiError> {
    get("/api/v1/roles").await
}

pub async fn save_role(id: Uuid, input: &RoleInput) -> Result<Role, ApiError> {
    put(&format!("/api/v1/roles/{id}"), input).await
}

pub async fn settings() -> Result<Settings, ApiError> {
    get("/api/v1/settings").await
}

pub async fn save_settings(input: &CompanySettings) -> Result<Settings, ApiError> {
    put("/api/v1/settings", input).await
}

/// Firma logosunu yükler: seçilen resim olduğu gibi gider, sunucu küçültür.
pub async fn upload_logo(file: &web_sys::File) -> Result<Settings, ApiError> {
    let request = Request::put("/api/v1/settings/logo")
        .header("Content-Type", &file.type_())
        .body(leptos::wasm_bindgen::JsValue::from(file.clone()))?;
    read(request.send().await?).await
}

pub async fn delete_logo() -> Result<Settings, ApiError> {
    read(Request::delete("/api/v1/settings/logo").send().await?).await
}

/// Giriş ekranının ve menünün firma bilgisi (oturum istemez).
pub async fn branding() -> Result<Branding, ApiError> {
    get("/api/v1/branding").await
}

/// İlk kurulumun durumu (oturum istemez): hiç kullanıcı yoksa ilk yöneticinin formu açılır.
pub async fn setup_status() -> Result<SetupStatus, ApiError> {
    get("/api/v1/setup").await
}

/// İlk yöneticiyi açar ve oturumunu başlatır.
pub async fn create_first_admin(input: &FirstAdminInput) -> Result<CurrentUser, ApiError> {
    post("/api/v1/setup/admin", input).await
}

/// Son 30 günün kurları.
pub async fn rates() -> Result<Vec<ExchangeRateRow>, ApiError> {
    get("/api/v1/rates").await
}

pub async fn rates_status() -> Result<RatesStatus, ApiError> {
    get("/api/v1/rates/status").await
}

/// Elle kur girişi. `date`: `2026-11-24`.
pub async fn save_rate(
    date: &str,
    currency: Currency,
    kind: RateKind,
    input: &ManualRate,
) -> Result<ExchangeRateRow, ApiError> {
    put(
        &format!("/api/v1/rates/{date}/{currency}/{}", kind.as_str()),
        input,
    )
    .await
}

pub async fn stock(search: String, include_empty: bool) -> Result<Vec<LotStock>, ApiError> {
    let request = Request::get("/api/v1/stock").query([
        ("q", search.as_str()),
        ("include_empty", flag(include_empty)),
    ]);
    read(request.send().await?).await
}

/// Genel arama: ürün ve cari.
pub async fn search(text: String) -> Result<SearchResults, ApiError> {
    read(
        Request::get("/api/v1/search")
            .query([("q", text.as_str())])
            .send()
            .await?,
    )
    .await
}

/// Bir ürünün eldeki partileri (SKT'si en yakın önce).
pub async fn product_lots(product_id: Uuid) -> Result<Vec<LotStock>, ApiError> {
    let product_id = product_id.to_string();
    read(
        Request::get("/api/v1/stock")
            .query([("product_id", product_id.as_str())])
            .send()
            .await?,
    )
    .await
}

/// Belge tarihine uygulanacak kur. `date`: `2026-11-24`.
pub async fn rate_for(date: String, currency: Currency) -> Result<RateForDate, ApiError> {
    read(
        Request::get("/api/v1/rates/for")
            .query([("date", date.as_str()), ("currency", currency.code())])
            .send()
            .await?,
    )
    .await
}

/// Satış faturaları. Boş süzgeçler süzmez.
pub async fn sales_invoices(
    search: String,
    status: String,
    from: String,
    to: String,
) -> Result<Vec<SalesInvoiceSummary>, ApiError> {
    let mut params = vec![("q", search)];
    for (key, value) in [("status", status), ("from", from), ("to", to)] {
        if !value.is_empty() {
            params.push((key, value));
        }
    }
    read(
        Request::get("/api/v1/sales-invoices")
            .query(params)
            .send()
            .await?,
    )
    .await
}

pub async fn sales_invoice(id: Uuid) -> Result<SalesInvoice, ApiError> {
    get(&format!("/api/v1/sales-invoices/{id}")).await
}

/// Taslağı kaydeder (ekler ya da günceller).
pub async fn save_sales_invoice(
    id: Uuid,
    input: &SalesInvoiceInput,
) -> Result<SalesInvoice, ApiError> {
    put(&format!("/api/v1/sales-invoices/{id}"), input).await
}

pub async fn delete_sales_invoice(id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!("/api/v1/sales-invoices/{id}"))
            .send()
            .await?,
    )
    .await
}

/// Kesinleştirmeden önce: kur, sıradaki numara, önerilen matbu numara, stok eksikleri.
pub async fn sales_preview(id: Uuid) -> Result<PostPreview, ApiError> {
    get(&format!("/api/v1/sales-invoices/{id}/preview")).await
}

pub async fn post_sales_invoice(
    id: Uuid,
    input: &PostSalesInvoice,
) -> Result<SalesInvoice, ApiError> {
    post(&format!("/api/v1/sales-invoices/{id}/post"), input).await
}

pub async fn cancel_sales_invoice(
    id: Uuid,
    input: &CancelSalesInvoice,
) -> Result<SalesInvoice, ApiError> {
    post(&format!("/api/v1/sales-invoices/{id}/cancel"), input).await
}

/// İptal edilmiş faturanın kopyasını `new_id` kimliğiyle taslak olarak açar.
pub async fn reissue_sales_invoice(id: Uuid, new_id: Uuid) -> Result<SalesInvoice, ApiError> {
    #[derive(Serialize)]
    struct Body {
        id: Uuid,
    }
    post(
        &format!("/api/v1/sales-invoices/{id}/reissue"),
        &Body { id: new_id },
    )
    .await
}

/// Fatura satırı için fiyat önerisi; öneri yoksa `None`.
pub async fn price_suggestion(
    customer_id: Uuid,
    product_id: Uuid,
    currency: Currency,
) -> Result<Option<PriceSuggestion>, ApiError> {
    let (customer, product) = (customer_id.to_string(), product_id.to_string());
    read(
        Request::get("/api/v1/prices/suggest")
            .query([
                ("customer_id", customer.as_str()),
                ("product_id", product.as_str()),
                ("currency", currency.code()),
            ])
            .send()
            .await?,
    )
    .await
}

pub async fn price_history(
    customer_id: Uuid,
    product_id: Uuid,
) -> Result<Vec<PriceHistoryRow>, ApiError> {
    let (customer, product) = (customer_id.to_string(), product_id.to_string());
    read(
        Request::get("/api/v1/prices/history")
            .query([
                ("customer_id", customer.as_str()),
                ("product_id", product.as_str()),
            ])
            .send()
            .await?,
    )
    .await
}

pub async fn customer_prices(customer_id: Uuid) -> Result<Vec<CustomerPrice>, ApiError> {
    let customer = customer_id.to_string();
    read(
        Request::get("/api/v1/customer-prices")
            .query([("customer_id", customer.as_str())])
            .send()
            .await?,
    )
    .await
}

/// Anlaşmalı fiyatı sabitler ya da değiştirir.
pub async fn save_customer_price(
    customer_id: Uuid,
    product_id: Uuid,
    input: &CustomerPriceInput,
) -> Result<(), ApiError> {
    empty(
        Request::put(&format!(
            "/api/v1/customer-prices/{customer_id}/{product_id}"
        ))
        .json(input)?
        .send()
        .await?,
    )
    .await
}

pub async fn delete_customer_price(customer_id: Uuid, product_id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!(
            "/api/v1/customer-prices/{customer_id}/{product_id}"
        ))
        .send()
        .await?,
    )
    .await
}

pub(crate) fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

pub(crate) async fn get<T: DeserializeOwned>(url: &str) -> Result<T, ApiError> {
    read(Request::get(url).send().await?).await
}

pub(crate) async fn put<B: Serialize, T: DeserializeOwned>(
    url: &str,
    body: &B,
) -> Result<T, ApiError> {
    read(Request::put(url).json(body)?.send().await?).await
}

pub(crate) async fn post<B: Serialize, T: DeserializeOwned>(
    url: &str,
    body: &B,
) -> Result<T, ApiError> {
    read(Request::post(url).json(body)?.send().await?).await
}

/// Gövdesiz cevap (204) bekleyen istek.
pub(crate) async fn empty(response: Response) -> Result<(), ApiError> {
    if response.ok() {
        Ok(())
    } else {
        Err(problem(response).await)
    }
}

pub(crate) async fn read<T: DeserializeOwned>(response: Response) -> Result<T, ApiError> {
    if response.ok() {
        Ok(response.json().await?)
    } else {
        Err(problem(response).await)
    }
}

async fn problem(response: Response) -> ApiError {
    match response.json::<Problem>().await {
        Ok(problem) => ApiError::Problem(problem),
        Err(_) => ApiError::Unreachable,
    }
}
