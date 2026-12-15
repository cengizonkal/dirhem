//! Sunucuyla konuşan istemci. İstek ve cevap tipleri `dirhem-api-types`'tan gelir:
//! sözleşme değişirse arayüz derlenmez.

use dirhem_api_types::{
    AuditPage, Branding, CancelSalesInvoice, CompanySettings, CurrentUser, CustomerPrice,
    CustomerPriceInput, DateCheck, EInvoiceAlerts, ExchangeRateRow, FieldError, FirstAdminInput,
    Health, LoginRequest, Lookups, LotStock, ManualRate, MoneyAccount, MoneyAccountInput, Party,
    PartyInput, PostPreview, PostSalesInvoice, PriceHistoryRow, PriceSuggestion, PrintSample,
    Problem, ProblemCode, Product, ProductInput, RateForDate, RateKind, RatesStatus, Role,
    RoleInput, SalesInvoice, SalesInvoiceInput, SalesInvoiceSummary, SearchResults, Settings,
    SetupStatus, UserInput, UserSummary,
};
use dirhem_domain::Currency;
use gloo_net::http::{Method, Request, RequestBuilder, Response};
use serde::Serialize;
use serde::de::DeserializeOwned;
use uuid::Uuid;

use crate::problems;

#[derive(Debug, Clone, PartialEq)]
pub enum ApiError {
    /// Sunucu isteği reddetti; nedeni `Problem` içinde. Kutudadır: `Problem` düğmeleri ve hata
    /// kodunu da taşır, her API çağrısının `Result`'ı onun kadar büyümesin.
    Problem(Box<Problem>),
    /// Sunucuya ulaşılamadı: istek cihazdan çıkamadı ya da cevap gelmedi (ağ yok, cihaz ofis
    /// ağında değil).
    Unreachable,
    /// Program yeniden başlıyor: kapıdaki sunucu (Caddy) cevap verdi, program vermedi (502–504).
    /// Güncelleme kurulurken birkaç saniye böyledir.
    Restarting,
    /// Sunucunun cevabı okunamadı; yanında HTTP durum kodu. Çoğu zaman sekmedeki arayüz eskidir:
    /// program güncellenmiş, sayfa yenilenmemiştir.
    Unreadable(u16),
}

impl ApiError {
    /// Kullanıcıya gösterilecek cümle. Cümle nedeni ve yapılacak işi söyler.
    pub fn message(&self) -> String {
        match self {
            Self::Problem(problem) => problem.title.clone(),
            Self::Unreachable => {
                "Sunucuya ulaşılamadı. Cihazın ofis ağına bağlı olduğunu denetleyin, sonra yeniden deneyin."
                    .to_owned()
            }
            Self::Restarting => {
                "Program yeniden başlıyor (güncelleme kuruluyor olabilir). Bir dakika bekleyin, sonra yeniden deneyin."
                    .to_owned()
            }
            Self::Unreadable(PAYLOAD_TOO_LARGE) => {
                "Gönderilen dosya çok büyük. Daha küçük bir dosya seçin.".to_owned()
            }
            Self::Unreadable(_) => {
                "Sunucunun cevabı okunamadı. Program güncellenmiş olabilir: sayfayı yenileyin, sonra yeniden deneyin."
                    .to_owned()
            }
        }
    }

    pub fn is(&self, code: ProblemCode) -> bool {
        matches!(self, Self::Problem(problem) if problem.code == code)
    }

    /// Alan bazında doğrulama hataları; başka türlü hatada boş.
    pub fn field_errors(&self) -> &[FieldError] {
        match self {
            Self::Problem(problem) => &problem.errors,
            Self::Unreachable | Self::Restarting | Self::Unreadable(_) => &[],
        }
    }
}

const PAYLOAD_TOO_LARGE: u16 = 413;

/// Cevabı okunan ama gövdesi çözülemeyen başarılı isteğin durum kodu yerine yazılır.
const OK: u16 = 200;

impl From<gloo_net::Error> for ApiError {
    fn from(error: gloo_net::Error) -> Self {
        problems::note_failed_load();
        match error {
            // Gövde beklenen biçimde değil: sunucu ile arayüzün sürümü ayrı.
            gloo_net::Error::SerdeError(_) => Self::Unreadable(OK),
            // `fetch` hata verdi: ağ yok ya da sunucu kapalı.
            gloo_net::Error::JsError(_) | gloo_net::Error::GlooError(_) => Self::Unreachable,
        }
    }
}

/// Program yeniden başlarken kapıdaki sunucunun verdiği durum kodları.
fn is_restarting(status: u16) -> bool {
    matches!(status, 502..=504)
}

/// Okuma isteği sonuç vermezse yeniden denemeden önce beklenen süreler (ms). Toplamı
/// güncellemenin yeniden başlatmasını (birkaç saniye) karşılar.
const RETRY_WAITS: [i32; 3] = [700, 1500, 3000];

/// İsteği yollayan ek. `send` yerine kullanılır.
///
/// Okuma isteği (GET) sunucuya ulaşamazsa ya da program yeniden başlıyorsa kısa aralarla
/// yeniden denenir: güncellemenin birkaç saniyelik yeniden başlatması sayfada hata olarak
/// görünmez. Yazma istekleri yeniden denenmez: kullanıcı hatayı görür ve düğmeye yeniden basar.
pub(crate) trait Fetch {
    async fn fetch(self) -> Result<Response, ApiError>;
}

impl Fetch for RequestBuilder {
    async fn fetch(self) -> Result<Response, ApiError> {
        self.build()?.fetch().await
    }
}

impl Fetch for Request {
    async fn fetch(self) -> Result<Response, ApiError> {
        STARTED.with(|count| count.set(count.get().wrapping_add(1)));
        if self.method() != Method::GET {
            return Ok(self.send().await?);
        }
        // Tarayıcının isteği bir kez yollanır; her deneme için kopyası alınır (GET'in gövdesi yok).
        let original: web_sys::Request = self.into();
        let mut waits = RETRY_WAITS.iter();
        loop {
            let attempt = original.clone().map_err(|_| ApiError::Unreachable)?;
            let outcome = Request::from(attempt).send().await;
            let transient = match &outcome {
                Ok(response) => is_restarting(response.status()),
                Err(gloo_net::Error::JsError(_)) => true,
                Err(_) => false,
            };
            match waits.next() {
                Some(wait) if transient => pause(*wait).await,
                _ => return Ok(outcome?),
            }
        }
    }
}

/// Verilen süre (ms) kadar bekler.
pub async fn pause(millis: i32) {
    let promise = js_sys::Promise::new(&mut |resolve, _| {
        let _ = leptos::prelude::window()
            .set_timeout_with_callback_and_timeout_and_arguments_0(&resolve, millis);
    });
    let _ = wasm_bindgen_futures::JsFuture::from(promise).await;
}

thread_local! {
    /// Yollanan isteklerin sayacı (`requests_started`).
    static STARTED: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Şimdiye kadar yollanan istek sayısı. "Yeniden dene" bununla anlar: düğmeden sonra sayı
/// arttıysa bir yükleme yeniden başlamıştır (`ui::LoadError`).
pub fn requests_started() -> u32 {
    STARTED.with(std::cell::Cell::get)
}

thread_local! {
    /// Oturum bitince çağrılan iş (`on_session_end`).
    static SESSION_END: std::cell::RefCell<Option<Box<dyn Fn()>>> =
        const { std::cell::RefCell::new(None) };
}

/// Sunucu "oturum yok" dediğinde çağrılacak işi kurar; `App` bir kez çağırır. Oturum form
/// doluyken biterse çerçeve sayfayı kapatmadan yeniden giriş ister (`shell.rs`, `ReLogin`).
pub fn on_session_end(run: impl Fn() + 'static) {
    SESSION_END.with(|slot| *slot.borrow_mut() = Some(Box::new(run)));
}

/// Oturumu açık kullanıcı; oturum yoksa `None`.
pub async fn me() -> Result<Option<CurrentUser>, ApiError> {
    let response = Request::get("/api/v1/auth/me").fetch().await?;
    match read(response).await {
        Ok(user) => Ok(Some(user)),
        Err(error) if error.is(ProblemCode::Unauthenticated) => Ok(None),
        Err(error) => Err(error),
    }
}

pub async fn login(username: String, password: String) -> Result<CurrentUser, ApiError> {
    let response = Request::post("/api/v1/auth/login")
        .json(&LoginRequest { username, password })?
        .fetch()
        .await?;
    read(response).await
}

pub async fn logout() -> Result<(), ApiError> {
    let response = Request::post("/api/v1/auth/logout").fetch().await?;
    if response.ok() {
        Ok(())
    } else {
        Err(problem(response).await)
    }
}

pub async fn health() -> Result<Health, ApiError> {
    read(Request::get("/api/v1/health").fetch().await?).await
}

/// Baskı denemesi için hazır örnek belgeler.
pub async fn print_samples() -> Result<Vec<PrintSample>, ApiError> {
    read(Request::get("/api/v1/print/samples").fetch().await?).await
}

/// Form seçenekleri: KDV oranları, para birimleri.
pub async fn lookups() -> Result<Lookups, ApiError> {
    read(Request::get("/api/v1/lookups").fetch().await?).await
}

/// Ürün listesi. `search` ad, marka ve kodda aranır; Türkçe harf ve büyük/küçük harf ayrımı yok.
pub async fn products(search: String, include_inactive: bool) -> Result<Vec<Product>, ApiError> {
    let request = Request::get("/api/v1/products").query([
        ("q", search.as_str()),
        ("include_inactive", flag(include_inactive)),
    ]);
    read(request.fetch().await?).await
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
    read(request.fetch().await?).await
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
    read(request.fetch().await?).await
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
    read(request.fetch().await?).await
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
    read(request.fetch().await?).await
}

pub async fn delete_logo() -> Result<Settings, ApiError> {
    read(Request::delete("/api/v1/settings/logo").fetch().await?).await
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
    read(request.fetch().await?).await
}

/// Genel arama: ürün ve cari.
pub async fn search(text: String) -> Result<SearchResults, ApiError> {
    read(
        Request::get("/api/v1/search")
            .query([("q", text.as_str())])
            .fetch()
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
            .fetch()
            .await?,
    )
    .await
}

/// Belge tarihine uygulanacak kur. `date`: `2026-11-24`.
pub async fn rate_for(date: String, currency: Currency) -> Result<RateForDate, ApiError> {
    read(
        Request::get("/api/v1/rates/for")
            .query([("date", date.as_str()), ("currency", currency.code())])
            .fetch()
            .await?,
    )
    .await
}

/// Belge tarihinin ön denetimi (dönem kilidi, kur). `date`: `2026-11-24`.
pub async fn date_check(date: String, currency: Currency) -> Result<DateCheck, ApiError> {
    read(
        Request::get("/api/v1/date-check")
            .query([("date", date.as_str()), ("currency", currency.code())])
            .fetch()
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
            .fetch()
            .await?,
    )
    .await
}

/// e-Fatura uyarıları: ana sayfa ve alış listesi.
pub async fn e_invoice_alerts() -> Result<EInvoiceAlerts, ApiError> {
    get("/api/v1/e-invoice/alerts").await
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
            .fetch()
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
            .fetch()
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
            .fetch()
            .await?,
    )
    .await
}

pub async fn customer_prices(customer_id: Uuid) -> Result<Vec<CustomerPrice>, ApiError> {
    let customer = customer_id.to_string();
    read(
        Request::get("/api/v1/customer-prices")
            .query([("customer_id", customer.as_str())])
            .fetch()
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
        .fetch()
        .await?,
    )
    .await
}

pub async fn delete_customer_price(customer_id: Uuid, product_id: Uuid) -> Result<(), ApiError> {
    empty(
        Request::delete(&format!(
            "/api/v1/customer-prices/{customer_id}/{product_id}"
        ))
        .fetch()
        .await?,
    )
    .await
}

pub(crate) fn flag(value: bool) -> &'static str {
    if value { "true" } else { "false" }
}

pub(crate) async fn get<T: DeserializeOwned>(url: &str) -> Result<T, ApiError> {
    read(Request::get(url).fetch().await?).await
}

pub(crate) async fn put<B: Serialize, T: DeserializeOwned>(
    url: &str,
    body: &B,
) -> Result<T, ApiError> {
    read(Request::put(url).json(body)?.fetch().await?).await
}

pub(crate) async fn post<B: Serialize, T: DeserializeOwned>(
    url: &str,
    body: &B,
) -> Result<T, ApiError> {
    read(Request::post(url).json(body)?.fetch().await?).await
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

/// Başarısız cevabı hataya çevirir. Sunucunun hatası `Problem` olarak gelir; gövde okunamazsa
/// neden durum kodundan anlaşılır. Hatanın ekleri (düğmeler, hata kodu) hata kutuları için
/// saklanır (`problems::remember`); oturum bittiyse çerçeveye haber verilir. İstek bir sayfa
/// yüklemesiyse "Yeniden dene" onu yeniden çalıştırır (`problems::note_failed_load`).
async fn problem(response: Response) -> ApiError {
    problems::note_failed_load();
    let status = response.status();
    match response.json::<Problem>().await {
        Ok(problem) => {
            if problem.code == ProblemCode::Unauthenticated {
                SESSION_END.with(|slot| {
                    if let Some(run) = slot.borrow().as_ref() {
                        run();
                    }
                });
            }
            problems::remember(&problem);
            ApiError::Problem(Box::new(problem))
        }
        Err(_) if is_restarting(status) => ApiError::Restarting,
        Err(_) => ApiError::Unreadable(status),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn each_failure_says_what_to_do() {
        assert!(ApiError::Unreachable.message().contains("ofis ağına"));
        assert!(ApiError::Restarting.message().contains("yeniden başlıyor"));
        assert!(
            ApiError::Unreadable(500)
                .message()
                .contains("sayfayı yenileyin")
        );
        assert!(ApiError::Unreadable(413).message().contains("çok büyük"));
    }

    #[test]
    fn only_gateway_statuses_mean_restart() {
        assert!(is_restarting(502) && is_restarting(503) && is_restarting(504));
        assert!(!is_restarting(500) && !is_restarting(404) && !is_restarting(200));
    }
}
