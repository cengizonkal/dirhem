//! REST API'nin istek ve cevap tipleri.
//!
//! Sunucu ve arayüz bu crate'i paylaşır: sözleşme değişirse iki taraf da derlenmez.

use dirhem_domain::Currency;
pub use dirhem_domain::rates::{RateDateRule, RateKind};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

mod payments;
pub use payments::*;

mod imports;
pub use imports::*;
mod cash;
pub use cash::*;
mod e_invoice;
pub use e_invoice::*;
mod incoming;
pub use incoming::*;
mod expenses;
pub use expenses::*;
mod stock_ops;
pub use stock_ops::*;
mod opening;
pub use opening::*;
mod month_end;
pub use month_end::*;
mod legacy;
pub use legacy::*;
mod old_program;
pub use old_program::*;
mod transfer;
pub use transfer::*;
mod reports;
pub use reports::*;
mod dashboard;
pub use dashboard::*;
mod production;
pub use production::*;
mod fixed_assets;
pub use fixed_assets::*;
mod weekly;
pub use weekly::*;
mod delivery;
pub use delivery::*;
mod quotes;
pub use quotes::*;
mod period_end;
pub use period_end::*;
mod loans;
pub use loans::*;
mod reminders;
pub use reminders::*;
mod system;
pub use system::*;

/// `GET /api/v1/health` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Health {
    pub status: HealthStatus,
    /// Sunucunun sürümü. GitHub'daki etiketi `v` + sürümdür.
    pub version: String,
    /// Sürümün derlendiği commit (kısa hash; commit edilmemiş değişiklik varsa sonunda `+`).
    /// Yalnızca paketlenmiş sürümlerde var.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub commit: Option<String>,
    pub environment: Environment,
}

/// Sunucunun hangi ortam olduğu. Test ortamında arayüz uyarı şeridi gösterir.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    /// Gerçek kayıtların tutulduğu ortam.
    #[default]
    Live,
    /// Deneme ve eğitim ortamı; verileri gerçek değildir.
    Test,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Ok,
    /// Sunucu ayakta ama veritabanına ulaşamıyor.
    DatabaseUnavailable,
}

/// Hata cevabı (RFC 9457, `application/problem+json`).
///
/// Arayüz `code` alanına göre davranır; `title` kullanıcıya gösterilebilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Problem {
    #[serde(rename = "type")]
    pub kind: String,
    pub title: String,
    pub status: u16,
    pub code: ProblemCode,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Alan bazında hatalar; yalnızca `Validation` kodunda doludur.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub errors: Vec<FieldError>,
    /// Hatadan sonra yapılabilecek işler. Arayüz bunları hata kutusunda düğme olarak gösterir:
    /// kullanıcı ne yapacağını okumaz, düğmeye basar.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ProblemAction>,
    /// Beklenmeyen hatanın kodu (`Internal`). Aynı kod "Hata kayıtları" sayfasında hatanın
    /// ayrıntısıyla durur; kullanıcı kodu destek isterken yollar.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reference: Option<String>,
}

/// Hatadan sonra yapılabilecek bir iş: hata kutusundaki düğme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProblemAction {
    /// Düğmenin metni; işi söyler: "Kuru gir".
    pub label: String,
    /// Düğmenin açtığı sayfa (uygulama içi adres), ör. `/kurlar?tarih=2026-12-11&para=EUR`.
    pub href: String,
    /// Verilirse düğme yalnız bu izni olana görünür.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub needs: Option<Permission>,
}

impl ProblemAction {
    pub fn new(label: impl Into<String>, href: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            href: href.into(),
            needs: None,
        }
    }

    /// Düğme yalnız bu izni olana görünür.
    #[must_use]
    pub fn needs(mut self, permission: Permission) -> Self {
        self.needs = Some(permission);
        self
    }
}

/// Bir form alanındaki hata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FieldError {
    /// Alanın API'deki adı, ör. `code`.
    pub field: String,
    /// Kullanıcıya gösterilecek cümle.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProblemCode {
    /// Oturum yok ya da süresi dolmuş: giriş sayfasına dönülür.
    Unauthenticated,
    /// Kullanıcı adı ya da parola hatalı.
    InvalidCredentials,
    /// Art arda hatalı deneme yüzünden hesap geçici olarak kilitli.
    AccountLocked,
    /// İstek gövdesi okunamadı ya da eksik.
    BadRequest,
    /// Böyle bir uç ya da kayıt yok.
    NotFound,
    /// Oturum açık ama bu işlem için izin yok.
    Forbidden,
    /// Girilen bilgiler kurallara uymuyor; ayrıntı `errors` içinde.
    Validation,
    /// Kayıt başka bir kayıtla çakışıyor (ör. aynı stok kodu).
    Conflict,
    /// Sunucuda beklenmeyen hata.
    Internal,
}

/// `POST /api/v1/auth/login` isteği.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoginRequest {
    pub username: String,
    pub password: String,
}

/// Oturumu açık kullanıcı: `POST /api/v1/auth/login` ve `GET /api/v1/auth/me` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrentUser {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role: String,
    /// Rolün izinleri, ör. `invoice.cancel`.
    pub permissions: Vec<String>,
}

/// Baskı denemesi için hazır örnek belge: `GET /api/v1/print/samples`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrintSample {
    /// PDF'in adresindeki ad: `/api/v1/print/samples/{name}`.
    pub name: String,
    pub title: String,
}

/// İzinler. Roller izin kümeleridir; hangi rolün neyi yapabildiğini yönetici belirler.
/// Listeleme ve görüntüleme izin istemez: oturumu açık herkes kartları ve listeleri görür.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Permission {
    /// Ürün, cari ve kasa/banka kartı ekleme ve değiştirme.
    #[serde(rename = "card.write")]
    CardWrite,
    /// Maliyet ve kârı görme.
    #[serde(rename = "cost.view")]
    CostView,
    #[serde(rename = "invoice.cancel")]
    InvoiceCancel,
    /// Stokta olmayan malın satışına izin verme.
    #[serde(rename = "stock.pending_sale")]
    StockPendingSale,
    #[serde(rename = "rate.edit")]
    RateEdit,
    #[serde(rename = "period.lock")]
    PeriodLock,
    #[serde(rename = "user.manage")]
    UserManage,
    /// Değişiklik geçmişini görme.
    #[serde(rename = "audit.view")]
    AuditView,
    #[serde(rename = "settings.edit")]
    SettingsEdit,
    /// Personel kartları, maaş tahakkuku ve ödemesi.
    #[serde(rename = "payroll.manage")]
    PayrollManage,
    /// Maliye hesabıyla e-Fatura kesme.
    #[serde(rename = "invoice.e_invoice")]
    EInvoice,
}

impl Permission {
    pub const ALL: [Permission; 11] = [
        Permission::CardWrite,
        Permission::CostView,
        Permission::InvoiceCancel,
        Permission::StockPendingSale,
        Permission::RateEdit,
        Permission::PeriodLock,
        Permission::UserManage,
        Permission::AuditView,
        Permission::SettingsEdit,
        Permission::PayrollManage,
        Permission::EInvoice,
    ];

    /// Veritabanındaki ve API'deki adı, ör. `card.write`.
    pub const fn as_str(self) -> &'static str {
        match self {
            Permission::CardWrite => "card.write",
            Permission::CostView => "cost.view",
            Permission::InvoiceCancel => "invoice.cancel",
            Permission::StockPendingSale => "stock.pending_sale",
            Permission::RateEdit => "rate.edit",
            Permission::PeriodLock => "period.lock",
            Permission::UserManage => "user.manage",
            Permission::AuditView => "audit.view",
            Permission::SettingsEdit => "settings.edit",
            Permission::PayrollManage => "payroll.manage",
            Permission::EInvoice => "invoice.e_invoice",
        }
    }
}

impl Permission {
    /// Rol ekranında görünen ad.
    pub const fn label(self) -> &'static str {
        match self {
            Permission::CardWrite => "Kart ekleme ve değiştirme",
            Permission::CostView => "Maliyet ve kârı görme",
            Permission::InvoiceCancel => "Fatura iptali",
            Permission::StockPendingSale => "Stokta olmayan malı satma izni",
            Permission::RateEdit => "Kur girme ve düzeltme",
            Permission::PeriodLock => "Dönem kilidi",
            Permission::UserManage => "Kullanıcı ve rol yönetimi",
            Permission::AuditView => "Değişiklik geçmişini görme",
            Permission::SettingsEdit => "Firma ayarları",
            Permission::PayrollManage => "Personel ve maaş",
            Permission::EInvoice => "e-Fatura kesme",
        }
    }

    /// Adın altında görünen açıklama.
    pub const fn description(self) -> &'static str {
        match self {
            Permission::CardWrite => "Ürün, cari ve kasa/banka kartları.",
            Permission::CostView => "Parti maliyetleri, kâr raporları.",
            Permission::InvoiceCancel => "Kesilmiş faturayı nedeniyle iptal etme.",
            Permission::StockPendingSale => {
                "Stoğu yetmeyen satırı \"stoğu bekleyen satış\" olarak onaylama."
            }
            Permission::RateEdit => "Günlük kur tablosuna elle kur girme.",
            Permission::PeriodLock => "Bir tarihe kadar kayıtları kilitleme.",
            Permission::UserManage => "Kullanıcı ekleme, parola sıfırlama, rollerin izinleri.",
            Permission::AuditView => "Bütün kullanıcıların işlemlerinin akışı.",
            Permission::SettingsEdit => "Unvan, vergi bilgileri, kur kuralı, uyarı eşikleri.",
            Permission::PayrollManage => "Personel kartları, maaş tahakkuku ve ödemesi.",
            Permission::EInvoice => {
                "İşletmenin Maliye hesabıyla e-Fatura kesme ve gelen e-Faturaları alma."
            }
        }
    }
}

impl CurrentUser {
    pub fn can(&self, permission: Permission) -> bool {
        self.permissions.iter().any(|p| p == permission.as_str())
    }
}

/// Form seçenekleri: `GET /api/v1/lookups`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lookups {
    pub tax_rates: Vec<TaxRate>,
    pub currencies: Vec<CurrencyInfo>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TaxRate {
    pub id: Uuid,
    pub name: String,
    #[serde(with = "rust_decimal::serde::str")]
    pub percent: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyInfo {
    pub code: Currency,
    pub name: String,
    pub symbol: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProductKind {
    /// Stoğu tutulan mal.
    #[default]
    Goods,
    /// Stok tutmayan kalem: montaj, tamir.
    Service,
}

/// Ürün kartının girilen alanları: `PUT /api/v1/products/{id}` gövdesi.
///
/// Kimliği arayüz üretir (UUIDv7). Aynı kimlikle gelen ikinci istek ikinci kayıt açmaz,
/// var olanı günceller.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductInput {
    /// Stok kodu; zorunlu ve tekil.
    pub code: String,
    pub name: String,
    pub brand: Option<String>,
    pub kind: ProductKind,
    pub category: Option<String>,
    pub tax_rate_id: Uuid,
    pub default_currency: Currency,
    #[serde(default, with = "optional_decimal_text")]
    pub list_price: Option<Decimal>,
    /// Son kullanma tarihi takip edilsin mi. Hizmette her zaman `false`.
    pub expiry_tracked: bool,
    /// Alış girişinde kutuyu adede çevirmek için.
    pub units_per_box: Option<u32>,
    /// Kritik stok seviyesi, adet.
    pub reorder_level: Option<u32>,
    pub is_active: bool,
}

/// Ürün kartı: `GET /api/v1/products` öğesi ve `PUT` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Product {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: ProductInput,
}

/// Tedarikçinin bulunduğu yer.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupplierOrigin {
    /// Yurt dışı.
    Abroad,
    Turkey,
    /// KKTC.
    Trnc,
}

/// Tedarikçiye ödeme koşulu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SupplierPaymentTerms {
    /// Ödeme mal gelmeden yapılır (ithalatta olağan).
    Prepaid,
    /// Vadeli; vade günü `payment_term_days`.
    Deferred,
}

/// Müşterinin bir para birimindeki risk limiti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CreditLimit {
    pub currency: Currency,
    pub amount: Decimal,
}

/// Cari kartının girilen alanları: `PUT /api/v1/parties/{id}` gövdesi.
/// Bir cari hem müşteri hem tedarikçi olabilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyInput {
    /// Unvan ya da ad soyad.
    pub name: String,
    pub is_customer: bool,
    pub is_supplier: bool,
    pub tax_office: Option<String>,
    /// Bazı müşterilerde yok; zorunlu değil.
    pub tax_no: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    pub email: Option<String>,
    pub default_currency: Option<Currency>,
    /// Vade günü: 30, 60, 90 …
    pub payment_term_days: Option<u32>,
    /// Müşteriye varsayılan iskonto yüzdesi.
    pub default_discount_percent: Decimal,
    /// Para birimi bazında risk limitleri; yalnızca müşteride.
    pub credit_limits: Vec<CreditLimit>,
    /// Yalnızca tedarikçide.
    pub supplier_origin: Option<SupplierOrigin>,
    /// Yalnızca tedarikçide.
    pub supplier_payment_terms: Option<SupplierPaymentTerms>,
    /// Boşluksuz, büyük harfle saklanır.
    pub iban: Option<String>,
    pub swift: Option<String>,
    pub notes: Option<String>,
    pub is_active: bool,
    /// Müşteri e-Fatura kullanıyor: faturası kesilirken e-Fatura seçili gelir.
    #[serde(default)]
    pub is_e_invoice_user: bool,
}

/// Cari kartı: `GET /api/v1/parties` öğesi ve `PUT` cevabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Party {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: PartyInput,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MoneyAccountKind {
    Cash,
    Bank,
}

/// Kasa ya da banka hesabının girilen alanları: `PUT /api/v1/money-accounts/{id}` gövdesi.
/// Türü ve para birimi hesap açıldıktan sonra değişmez.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyAccountInput {
    pub kind: MoneyAccountKind,
    /// "Kasa TL", "İş Bankası EUR".
    pub name: String,
    pub currency: Currency,
    pub iban: Option<String>,
    pub is_active: bool,
}

/// Kasa ya da banka hesabı. Hesap planındaki hesabı (ör. `102.01`) açılırken kendiliğinden oluşur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyAccount {
    pub id: Uuid,
    #[serde(flatten)]
    pub fields: MoneyAccountInput,
    /// Hesap planındaki kodu: `100.01`, `102.02`.
    pub account_code: String,
}

/// Değişiklik geçmişinin bir satırı: `GET /api/v1/audit`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditEntry {
    pub id: i64,
    /// Firmanın saat dilimine göre: `24.11.2026 14:05`.
    pub at: String,
    /// İşlemi yapan kullanıcının görünen adı; zamanlanmış işlerde yok.
    pub user: Option<String>,
    /// `create`, `update`, `cancel` …
    pub action: String,
    /// `product`, `party` …
    pub entity_type: String,
    pub entity_id: Option<Uuid>,
    pub summary: String,
    /// İptal ve düzeltmelerde yazılan neden.
    pub reason: Option<String>,
    /// Değişen alanlar; ekleme kayıtlarında boş.
    pub changes: Vec<FieldChange>,
}

/// Bir alanın eski ve yeni değeri. Değerler API'deki JSON biçimindedir.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct FieldChange {
    pub field: String,
    pub old: serde_json::Value,
    pub new: serde_json::Value,
}

/// Değişiklik geçmişinin bir sayfası. Yeniden eskiye sıralıdır.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct AuditPage {
    pub entries: Vec<AuditEntry>,
    /// Sonraki (daha eski) sayfa için `before` değeri; son sayfada yok.
    pub next_before: Option<i64>,
}

/// Kullanıcı listesinin satırı: `GET /api/v1/users`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserSummary {
    pub id: Uuid,
    pub username: String,
    pub display_name: String,
    pub role_id: Uuid,
    pub role: String,
    pub is_active: bool,
    /// Art arda yanlış parola girildiği için geçici olarak kilitli.
    pub locked: bool,
    /// Son işlem zamanı (firmanın saat diliminde); hiç giriş yapmadıysa yok.
    pub last_seen: Option<String>,
}

/// Kullanıcı ekleme ve değiştirme: `PUT /api/v1/users/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct UserInput {
    pub username: String,
    pub display_name: String,
    pub role_id: Uuid,
    pub is_active: bool,
    /// Yeni kullanıcıda zorunlu. Düzenlemede doluysa parola sıfırlanır, kilit açılır ve
    /// kullanıcının açık oturumları kapanır.
    #[serde(default)]
    pub new_password: Option<String>,
}

/// Rol ve izinleri: `GET /api/v1/roles`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Role {
    pub id: Uuid,
    pub name: String,
    /// Hazır roller (Yönetici, Çalışan): adı değişmez.
    pub is_system: bool,
    pub permissions: Vec<Permission>,
    /// Bu roldeki aktif kullanıcı sayısı.
    pub user_count: u32,
}

/// Rol ekleme ve değiştirme: `PUT /api/v1/roles/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RoleInput {
    pub name: String,
    pub permissions: Vec<Permission>,
}

/// Firma ayarlarının değiştirilebilen alanları: `PUT /api/v1/settings` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CompanySettings {
    /// Unvan; faturada ve raporlarda görünür.
    pub legal_name: String,
    /// Menüde ve giriş ekranında görünen kısa ad ("Örnek Medikal"); yoksa unvan görünür.
    #[serde(default)]
    pub short_name: Option<String>,
    pub tax_office: Option<String>,
    pub tax_no: Option<String>,
    pub address: Option<String>,
    pub phone: Option<String>,
    /// Teklif ve ekstre başlığında.
    #[serde(default)]
    pub email: Option<String>,
    /// Satış faturası numarasının öneki: `KM` → `KM-2026-00236`. Büyük harf ve rakam, en çok 6.
    /// Bu yıl fatura kesildiyse değişmez (`Settings::invoice_prefix_locked`).
    #[serde(default = "default_invoice_prefix")]
    pub invoice_prefix: String,
    /// KKTC Merkez Bankası'nın hangi kurunun kullanılacağı (müşavirle netleşecek).
    pub rate_kind: RateKind,
    /// Belge tarihine hangi günün kurunun uygulanacağı.
    pub rate_date_rule: RateDateRule,
    /// SKT uyarı eşikleri, gün; büyükten küçüğe: `[180, 90]`.
    pub expiry_warn_days: Vec<u32>,
    /// Matbu faturaya sığan en çok kalem sayısı.
    pub invoice_max_lines: u32,
    /// İthalatta ödenen KDV indirilebiliyor mu (müşavire sorulacak). Hayırsa KDV de partilerin
    /// maliyetine girer.
    #[serde(default = "yes")]
    pub import_vat_deductible: bool,
    /// Vade hatırlatmalarının kuralı; JSON'da düz alanlar (`receivable_days_before` …).
    #[serde(flatten)]
    pub reminders: ReminderRules,
}

fn yes() -> bool {
    true
}

/// Ayar hiç kaydedilmediyse satış faturasının öneki.
pub const DEFAULT_INVOICE_PREFIX: &str = "KM";

pub(crate) fn default_invoice_prefix() -> String {
    DEFAULT_INVOICE_PREFIX.to_owned()
}

/// Firma ayarları: `GET /api/v1/settings`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// Ayarlar hiç kaydedilmediyse `false`; alanlar varsayılan değerlerdir.
    pub configured: bool,
    #[serde(flatten)]
    pub fields: CompanySettings,
    /// Bu tarih ve öncesine kayıt atılamaz; ayrı izinle değişir.
    pub period_lock_date: Option<Date>,
    /// Dirhem'deki ilk kaydın günü (açılış yazıldıysa genellikle geçiş günü); kayıt yoksa
    /// `None`. Ay sonu sayfaları bundan önceki dönemi "önceki programda" diye gösterir.
    #[serde(default)]
    pub books_start: Option<Date>,
    /// Bu yıl bu önekle fatura kesildi: önek yıl içinde değişmez.
    #[serde(default)]
    pub invoice_prefix_locked: bool,
    /// Firma logosu yüklendi mi (`GET /api/v1/branding`).
    #[serde(default)]
    pub has_logo: bool,
    /// e-Fatura kesme açık mı. Kapalıysa arayüz e-Fatura'dan söz etmez.
    #[serde(default)]
    pub e_invoice: bool,
}

/// Giriş ekranında ve menüde görünen firma: `GET /api/v1/branding` (oturum istemez).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Branding {
    /// Kısa ad; yoksa unvan. Firma bilgisi girilmediyse yok.
    pub name: Option<String>,
    /// Logonun adresi (`/api/v1/branding/logo?v=…`); logo yoksa yok. Logo değişince adres de
    /// değişir.
    pub logo_url: Option<String>,
}

/// İlk kurulumun durumu: `GET /api/v1/setup` (oturum istemez).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SetupStatus {
    /// Hiç kullanıcı yok: giriş ekranı yerine ilk yöneticinin formu açılır.
    pub needs_admin: bool,
}

/// İlk yönetici: `POST /api/v1/setup/admin` gövdesi. Yalnız hiç kullanıcı yokken kabul edilir;
/// cevap, oturumu açılan kullanıcıdır (`CurrentUser`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct FirstAdminInput {
    pub display_name: String,
    pub username: String,
    pub password: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RateSource {
    /// KKTC Merkez Bankası (09.12.2026'dan beri).
    Kktcmb,
    /// TCMB: 09.12.2026'ya kadar çekilen kurlar.
    Tcmb,
    Manual,
}

/// Günlük kur tablosunun bir satırı: `GET /api/v1/rates`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExchangeRateRow {
    /// Bülten tarihi.
    pub date: Date,
    pub currency: Currency,
    pub kind: RateKind,
    /// 1 birim döviz kaç TL; altı basamak.
    pub rate: Decimal,
    pub source: RateSource,
    /// Elle girildiyse giren kullanıcının adı.
    pub entered_by: Option<String>,
}

/// Elle kur girişi ya da düzeltmesi: `PUT /api/v1/rates/{date}/{currency}/{kind}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ManualRate {
    pub rate: Decimal,
}

/// Kur çekme işinin son durumu: `GET /api/v1/rates/status`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RatesStatus {
    /// Tablodaki en yeni bülten tarihi.
    pub latest_date: Option<Date>,
    /// Son deneme zamanı (firmanın saat diliminde) ve sonucu.
    pub last_run_at: Option<String>,
    pub last_run_ok: Option<bool>,
    pub last_run_message: Option<String>,
    /// Kullanıcıya gösterilecek uyarı; her şey yolundaysa yok.
    pub warning: Option<String>,
}

/// Bir belge tarihine uygulanacak kur: `GET /api/v1/rates/for?date=&currency=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct RateForDate {
    pub currency: Currency,
    pub kind: RateKind,
    pub rate: Decimal,
    /// Kurun alındığı bülten tarihi.
    pub rate_date: Date,
    /// Kur beklenenden eski: kaynak cevap vermemiş ya da kur girilmemiş olabilir.
    pub stale: bool,
}

/// Belge tarihinin ön denetimi: `GET /api/v1/date-check?date=&currency=`. Form, kullanıcı tarihi
/// seçince sorar; kayıt sırasında çıkacak hatayı önceden gösterir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateCheck {
    pub warnings: Vec<DateWarning>,
}

/// Belge tarihindeki bir sorun: dönem kilitli, kur yok ya da kur eski.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DateWarning {
    /// Kayıttaki hatayla aynı cümle.
    pub text: String,
    /// Bu tarihle kayıt yapılamaz (dönem kilitli, kur yok). `false`: yalnız dikkat (kur eski).
    pub blocks: bool,
    /// Sorunu giderecek sayfanın düğmeleri ("Kuru gir").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub actions: Vec<ProblemAction>,
}

/// Bir partinin eldeki miktarı: `GET /api/v1/stock`. Salt okunur; partiler alış, açılış ve
/// sayımla oluşur.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotStock {
    pub lot_id: Uuid,
    pub product_id: Uuid,
    pub product_code: String,
    pub product_name: String,
    pub product_brand: Option<String>,
    /// SKT; takip edilmeyen üründe yok.
    pub expiry_date: Option<Date>,
    /// SKT'ye kalan gün (firmanın saat dilimine göre bugünden); geçmişse eksi.
    pub days_left: Option<i32>,
    pub lot_no: Option<String>,
    pub received_on: Date,
    /// Adet.
    pub quantity: u32,
    /// Birim maliyet; yalnızca `cost.view` izniyle dolu.
    pub cost: Option<LotCost>,
    /// Partiyi açan kayıt (alış, üretim, sayım, açılış, ödünç).
    #[serde(default)]
    pub source: Option<LotSource>,
}

/// Partiyi açan kaydın türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LotSourceKind {
    Opening,
    Purchase,
    Loan,
    Production,
    Count,
}

/// Partiyi açan kayıt: türü ve kimliği (alışta alış faturası, üretimde üretim girişi, sayımda
/// sayım).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotSource {
    pub kind: LotSourceKind,
    pub id: Uuid,
}

/// Ürünün satılabilir stoğu: `GET /api/v1/products/stock?ids=`. Ürün seçicide ve fatura
/// satırında gösterilir. Hizmet listede yer almaz (stoğu yoktur).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProductStock {
    pub product_id: Uuid,
    /// Bugün satılabilir adet: SKT'si geçmemiş (ya da SKT'siz) partilerdeki.
    pub available: u32,
    /// SKT'si geçmiş partilerdeki adet; satılamaz.
    pub expired: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotCost {
    /// Alışın para birimi ve o para birimindeki birim maliyet.
    pub currency: Currency,
    pub unit_cost: Decimal,
    pub unit_cost_try: Decimal,
    pub unit_cost_eur: Decimal,
    /// Açılış dağıtımı ya da ödünç: tahmini maliyet.
    pub estimated: bool,
}

/// Genel arama sonucu: `GET /api/v1/search?q=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchResults {
    pub products: Vec<SearchHit>,
    pub parties: Vec<SearchHit>,
    /// Satış faturaları: program numarası, matbu numara.
    #[serde(default)]
    pub invoices: Vec<SearchHit>,
    /// Mevcut programdan aktarılan eski faturalar: eski numara, matbu numara.
    #[serde(default)]
    pub legacy_invoices: Vec<SearchHit>,
    /// Teklif ve proformalar: numara (`TK-2026-0007`).
    #[serde(default)]
    pub quotes: Vec<SearchHit>,
    /// Tahsilat ve ödemeler: numara (`TH-2026-00001`, `TD-…`). Kimlik ödemenin kimliğidir.
    #[serde(default)]
    pub payments: Vec<SearchHit>,
    /// Alınan çekler: çek numarası. Kimlik çekle gelen tahsilatın kimliğidir.
    #[serde(default)]
    pub cheques: Vec<SearchHit>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SearchHit {
    pub id: Uuid,
    /// Ürün: "ad · marka · kod"; cari: unvan.
    pub label: String,
    /// Ek bilgi: cari için "Müşteri", "Tedarikçi"; pasifse "pasif".
    pub detail: String,
}

/// Belgenin durumu.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentStatus {
    /// Serbestçe düzenlenir ve silinir; stok ve muhasebeye yansımaz.
    Draft,
    /// Kesinleşmiş: numara almış, stok ve yevmiye yazılmış; değiştirilemez.
    Posted,
    /// İptal edilmiş: ters kayıtları yazılmış.
    Cancelled,
}

/// Satırın bir partiden aldığı miktar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct LotPick {
    pub lot_id: Uuid,
    pub quantity: u32,
}

/// Satış faturası satırı (taslakta düzenlenen alanlar).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesLineInput {
    /// Satırın kimliği; arayüz üretir (UUIDv7).
    pub id: Uuid,
    pub product_id: Uuid,
    /// Faturaya basılan ad; varsayılanı ürünün adı.
    pub description: String,
    /// Adet.
    pub quantity: u32,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub vat_percent: Decimal,
    /// Kullanıcının seçtiği partiler. Boşsa kesinleşirken SKT'si en yakın partilerden (FEFO)
    /// seçilir.
    #[serde(default)]
    pub lots: Vec<LotPick>,
}

/// Taslak satış faturası: `PUT /api/v1/sales-invoices/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesInvoiceInput {
    pub customer_id: Uuid,
    pub invoice_date: Date,
    /// Boşsa fatura tarihi + müşterinin vade günü.
    #[serde(default)]
    pub due_date: Option<Date>,
    pub currency: Currency,
    #[serde(default)]
    pub notes: Option<String>,
    pub lines: Vec<SalesLineInput>,
}

/// Kesinleşmiş satırın düştüğü parti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct IssuedLot {
    pub lot_id: Uuid,
    pub quantity: u32,
    pub expiry_date: Option<Date>,
}

/// Satış faturası satırı, hesaplanmış tutarlarıyla.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesLine {
    #[serde(flatten)]
    pub input: SalesLineInput,
    pub product_code: String,
    /// İskonto düşülmüş, KDV hariç.
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    /// Kesinleşmiş faturada satırın düştüğü partiler.
    pub issued: Vec<IssuedLot>,
    /// Stoğu bekleyen (henüz partiye eşlenmemiş) miktar.
    pub pending_quantity: u32,
}

/// Satış faturası: `GET /api/v1/sales-invoices/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesInvoice {
    pub id: Uuid,
    pub status: DocumentStatus,
    /// Program numarası (`KM-2026-00236`); kesinleşince verilir.
    pub invoice_no: Option<String>,
    /// Matbu form numarası; kesinleşince yazılır. e-Fatura'da yok.
    pub form_no: Option<u32>,
    /// e-Fatura olarak kesilen (ya da gönderimi yarım kalan) faturanın Maliye bilgisi.
    #[serde(default)]
    pub e_invoice: Option<EInvoiceInfo>,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub invoice_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    pub gross_amount: Decimal,
    /// Kesinleşmiş faturanın kurları ve karşılıkları; taslakta yok.
    pub rate_try: Option<Decimal>,
    pub eur_rate_try: Option<Decimal>,
    pub gross_try: Option<Decimal>,
    pub gross_eur: Option<Decimal>,
    pub notes: Option<String>,
    /// "İptal et ve yeniden kes": bu taslak hangi faturanın yerine.
    pub replaces_id: Option<Uuid>,
    pub cancel_reason: Option<String>,
    /// Faturaya dönüştürülen teklif ya da proforma.
    #[serde(default)]
    pub quote: Option<QuoteRef>,
    /// Hazırlık ve teslim durumu.
    #[serde(default)]
    pub delivery: Delivery,
    /// Kesinleşmiş faturanın ödenmemiş kısmı, fatura para biriminde: tutardan, kesinleşmiş
    /// tahsilatların bu faturaya eşlenen (geri alınmamış) kısımları düşülür. Başka para
    /// birimindeki tahsilat da fatura para birimindeki karşılığıyla düşülür. Taslakta ve iptalde
    /// yok.
    #[serde(default)]
    pub open_amount: Option<Decimal>,
    pub lines: Vec<SalesLine>,
}

/// Faturanın kaynağı olan teklif: numarası ve kimliği.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct QuoteRef {
    pub id: Uuid,
    /// Teklif taslakken faturaya dönmez; numarası her zaman vardır.
    pub quote_no: String,
}

/// Malın hazırlanıp teslim edilmesi (`sales_invoices.delivery_status`).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Delivery {
    /// Teslim edildiyse zamanı, firmanın saat dilimine göre (`24.11.2026 14:05`); boşsa
    /// hazırlanıyor.
    pub delivered_at: Option<String>,
    /// Teslim edildi olarak işaretleyen kullanıcının görünen adı.
    pub delivered_by: Option<String>,
}

impl Delivery {
    pub fn is_delivered(&self) -> bool {
        self.delivered_at.is_some()
    }
}

/// Fatura listesinin satırı: `GET /api/v1/sales-invoices`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalesInvoiceSummary {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub invoice_no: Option<String>,
    pub form_no: Option<u32>,
    /// e-Fatura numarası; matbu faturada yok.
    #[serde(default)]
    pub e_invoice_no: Option<String>,
    #[serde(default)]
    pub e_invoice_status: Option<EInvoiceStatus>,
    pub customer_id: Uuid,
    pub customer_name: String,
    pub invoice_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub gross_amount: Decimal,
    pub line_count: u32,
    /// Kesinleşmiş faturanın ödenmemiş kısmı, fatura para biriminde (`SalesInvoice`
    /// ile aynı). Taslakta ve iptalde yok.
    #[serde(default)]
    pub open_amount: Option<Decimal>,
}

/// Stoğu bekleyen satışın nedeni.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PendingReason {
    /// Ödünç mal gelecek.
    LoanExpected,
    /// Üretilecek.
    ToBeProduced,
    /// Alış henüz girilmedi.
    PurchaseNotEntered,
    Other,
}

/// Stoğu yetmeyen satırın stoksuz kısmına yönetici onayı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct PendingApproval {
    pub line_id: Uuid,
    pub reason: PendingReason,
}

/// Kesinleştirme: `POST /api/v1/sales-invoices/{id}/post` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostSalesInvoice {
    /// Yazıcıdaki matbu formun numarası; kullanıcı onaylar.
    pub form_no: u32,
    /// Stoğu yetmeyen satırlar için onay (`stock.pending_sale` izni).
    #[serde(default)]
    pub pending: Vec<PendingApproval>,
}

/// Kesinleştirmeden önce gösterilecek bilgiler: `GET /api/v1/sales-invoices/{id}/preview`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PostPreview {
    /// Fatura para biriminin kuru (TL faturada yok).
    pub rate: Option<RateForDate>,
    /// Rapor için EUR kuru.
    pub eur_rate: Option<RateForDate>,
    /// Kur bulunamadıysa nedeni.
    pub rate_problem: Option<String>,
    /// Kur sorununda yapılabilecek işler ("Kuru gir"): arayüz nedenin altında düğme gösterir.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub rate_actions: Vec<ProblemAction>,
    /// Önerilen matbu numara: son kullanılan + 1 (boşa giden formlar atlanır).
    pub suggested_form_no: u32,
    /// Stoğu yetmeyen satırlar.
    pub shortages: Vec<Shortage>,
    /// Faturaya kesinleşince verilecek numaranın tahmini (`KM-2026-00236`).
    pub next_invoice_no: String,
    /// e-Fatura kesme açıksa seçenek; yoksa yalnız matbu form vardır.
    #[serde(default)]
    pub e_invoice: Option<EInvoiceOffer>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Shortage {
    pub line_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub requested: u32,
    /// Fatura tarihinde satılabilir (SKT'si geçmemiş) miktar.
    pub available: u32,
}

/// İptal: `POST /api/v1/sales-invoices/{id}/cancel` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelSalesInvoice {
    /// Zorunlu.
    pub reason: String,
}

/// Önerilen fiyatın kaynağı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PriceSource {
    /// Müşteriyle anlaşılmış fiyat.
    Agreed,
    /// Bu ürünün bu müşteriye kesilen son faturadaki fiyatı.
    LastInvoice,
    /// Ürün kartındaki liste fiyatı.
    ListPrice,
}

/// Fatura satırı için fiyat önerisi: `GET /api/v1/prices/suggest`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceSuggestion {
    pub unit_price: Decimal,
    pub source: PriceSource,
    /// Son fatura fiyatıysa o faturanın tarihi ve numarası.
    pub invoice_date: Option<Date>,
    pub invoice_no: Option<String>,
}

/// Bir ürünün bir müşteriye kesilmiş fiyatları: `GET /api/v1/prices/history`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PriceHistoryRow {
    pub invoice_id: Uuid,
    pub invoice_no: String,
    pub invoice_date: Date,
    pub currency: Currency,
    pub unit_price: Decimal,
    pub discount_percent: Decimal,
    pub quantity: u32,
    /// Eski programdan aktarılan fatura (eski fatura): `invoice_id` eski faturanın kimliğidir
    /// (`/eski-faturalar/{id}`), `invoice_no` eski numarasıdır.
    #[serde(default)]
    pub legacy: bool,
}

/// Müşterinin anlaşmalı fiyatı: `GET /api/v1/customer-prices?customer_id=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerPrice {
    pub product_id: Uuid,
    /// "ad · marka · kod"
    pub product: String,
    pub currency: Currency,
    pub unit_price: Decimal,
    /// Bu ürünün bu müşteriye son fatura fiyatı (aynı para biriminde), karşılaştırma için.
    pub last_invoice_price: Option<Decimal>,
    pub updated_by: String,
}

/// Anlaşmalı fiyatı sabitleme: `PUT /api/v1/customer-prices/{customer}/{product}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomerPriceInput {
    pub currency: Currency,
    pub unit_price: Decimal,
}

/// Alış faturası satırı. Her satır kesinleşince bir parti açar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseLineInput {
    /// Satırın kimliği; arayüz üretir.
    pub id: Uuid,
    pub product_id: Uuid,
    /// Adet ("5 kutu × 100" arayüzde adede çevrilir).
    pub quantity: u32,
    pub unit_price: Decimal,
    pub vat_percent: Decimal,
    /// SKT; SKT takibi olan üründe zorunlu.
    #[serde(default)]
    pub expiry_date: Option<Date>,
    #[serde(default)]
    pub lot_no: Option<String>,
}

/// Taslak alış faturası: `PUT /api/v1/purchase-invoices/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseInvoiceInput {
    pub supplier_id: Uuid,
    /// Tedarikçinin fatura numarası; aynı tedarikçide tekrar edemez.
    pub supplier_invoice_no: String,
    pub invoice_date: Date,
    /// Boşsa fatura tarihi + tedarikçinin vade günü.
    #[serde(default)]
    pub due_date: Option<Date>,
    /// Malın geldiği gün; boşsa fatura tarihi. İthalatta faturadan sonra olabilir.
    #[serde(default)]
    pub received_on: Option<Date>,
    pub currency: Currency,
    /// İthalat dosyasına bağlıysa.
    #[serde(default)]
    pub import_file_id: Option<Uuid>,
    #[serde(default)]
    pub notes: Option<String>,
    /// Kalemlerin birim fiyatı KDV dahil yazıldı (tedarikçinin faturası fiyatları öyle
    /// gösteriyorsa). KDV kalemin KDV dahil tutarının içinden çıkar; genel toplam faturadakine
    /// kuruşu kuruşuna eşit olur.
    #[serde(default)]
    pub prices_include_vat: bool,
    pub lines: Vec<PurchaseLineInput>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseLine {
    #[serde(flatten)]
    pub input: PurchaseLineInput,
    pub product_code: String,
    pub product_name: String,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    /// Kesinleşince açılan parti ve birim maliyeti (alış para biriminde; ithalatta masraf
    /// payları eklenmiş).
    pub lot_id: Option<Uuid>,
    pub unit_cost: Option<Decimal>,
}

/// Alış faturası: `GET /api/v1/purchase-invoices/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseInvoice {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub supplier_invoice_no: String,
    pub invoice_date: Date,
    pub due_date: Date,
    pub received_on: Option<Date>,
    pub currency: Currency,
    pub import_file_id: Option<Uuid>,
    /// Kalemlerin birim fiyatı KDV dahil (`PurchaseInvoiceInput` ile aynı).
    #[serde(default)]
    pub prices_include_vat: bool,
    pub net_amount: Decimal,
    pub vat_amount: Decimal,
    pub gross_amount: Decimal,
    pub rate_try: Option<Decimal>,
    pub eur_rate_try: Option<Decimal>,
    pub gross_try: Option<Decimal>,
    pub gross_eur: Option<Decimal>,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
    /// Gelen e-Fatura'dan kaydedildiyse o faturanın doğrulama kodu.
    #[serde(default)]
    pub incoming_code: Option<Uuid>,
    /// Kesinleşmiş alışın ödenmemiş kısmı, fatura para biriminde: tutardan, kesinleşmiş
    /// ödemelerin (ithalat dosyasının ön ödemeleri dahil) bu faturaya eşlenen, geri alınmamış
    /// kısımları düşülür. Taslakta ve iptalde yok.
    #[serde(default)]
    pub open_amount: Option<Decimal>,
    pub lines: Vec<PurchaseLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PurchaseInvoiceSummary {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub supplier_id: Uuid,
    pub supplier_name: String,
    pub supplier_invoice_no: String,
    pub invoice_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub gross_amount: Decimal,
    pub import_file_id: Option<Uuid>,
    /// Kesinleşmiş alışın ödenmemiş kısmı (`PurchaseInvoice` ile aynı). Taslakta ve iptalde yok.
    #[serde(default)]
    pub open_amount: Option<Decimal>,
}

/// Ürünün son alış fiyatı: `GET /api/v1/purchase-invoices/last-price?product_id=&supplier_id=`.
/// Kesinleşmiş alışlardan; tedarikçi verilmişse önce onun son alışı, yoksa herhangi birinin.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastPurchasePrice {
    /// Faturaya yazıldığı gibi: `prices_include_vat` ise KDV dahil.
    pub unit_price: Decimal,
    /// O alışta birim fiyatlar KDV dahil yazılmıştı.
    #[serde(default)]
    pub prices_include_vat: bool,
    /// Kalemin KDV oranı; fiyatı KDV dahil ↔ hariç çevirmek için.
    #[serde(default)]
    pub vat_percent: Decimal,
    pub currency: Currency,
    pub invoice_date: Date,
    pub invoice_id: Uuid,
    pub supplier_id: Uuid,
    pub supplier_name: String,
}

impl LastPurchasePrice {
    /// Son alış fiyatı, istenen biçimde (KDV dahil ya da hariç). Öteki biçimde yazılmışsa
    /// kalemin KDV oranıyla çevrilir ve birim fiyatın dört basamağına yuvarlanır: öneridir,
    /// faturanın hesabında kullanılmaz.
    pub fn unit_price_as(&self, include_vat: bool) -> Decimal {
        let hundred = Decimal::ONE_HUNDRED;
        let with_vat = hundred + self.vat_percent;
        let converted = match (self.prices_include_vat, include_vat) {
            (false, true) => self.unit_price.checked_mul(with_vat).map(|p| p / hundred),
            (true, false) if with_vat > Decimal::ZERO => {
                self.unit_price.checked_mul(hundred).map(|p| p / with_vat)
            }
            _ => None,
        };
        converted
            .map(|price| {
                price
                    .round_dp_with_strategy(4, rust_decimal::RoundingStrategy::MidpointAwayFromZero)
                    .normalize()
            })
            .unwrap_or(self.unit_price)
    }
}

/// Alış iptali: `POST /api/v1/purchase-invoices/{id}/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelPurchaseInvoice {
    pub reason: String,
}

/// Matbu fatura formunun ölçüleri, milimetre: `GET|PUT /api/v1/print-layouts/invoice-form`.
/// Gerçek formla denenip buradan düzeltilir; kalem sınırı firma ayarındandır.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct InvoiceFormLayout {
    /// Üst yarıda gövdenin sayfanın üstünden uzaklığı.
    pub first_top: f64,
    /// Alt yarıda gövdenin sayfanın üstünden uzaklığı.
    pub second_top: f64,
    /// Gövdenin sol kenardan uzaklığı.
    pub left: f64,
    pub row_height: f64,
    pub first_row_height: f64,
    /// Sütun genişlikleri: kod, açıklama, miktar, birim fiyat, iskonto, KDV, tutar.
    pub columns: [f64; 7],
    /// Yazı boyutu, punto.
    pub font_size: f64,
    pub zebra: bool,
}

/// Belge eki: `GET /api/v1/attachments?entity_type=&entity_id=`. Dosya
/// `PUT /api/v1/attachments/{id}?entity_type=&entity_id=&file_name=` ile ham gövde olarak yüklenir,
/// `GET /api/v1/attachments/{id}/file` ile iner.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Attachment {
    pub id: Uuid,
    pub entity_type: String,
    pub entity_id: Uuid,
    pub file_name: String,
    pub content_type: String,
    pub size_bytes: u64,
    /// Firmanın saat dilimine göre.
    pub uploaded_at: String,
    pub uploaded_by: String,
}

/// İsteğe bağlı ondalık sayı, JSON'da metin: `"42.5"` ya da `null`.
///
/// `rust_decimal::serde::str_option` `#[serde(flatten)]` içinde `null`'ı okuyamaz
/// (serde ara belleği `null`'ı "unit" olarak verir); `Product` düzleştirildiği için bu kullanılır.
mod optional_decimal_text {
    use rust_decimal::Decimal;
    use serde::de::Error;
    use serde::{Deserialize, Deserializer, Serializer};

    pub fn serialize<S: Serializer>(
        value: &Option<Decimal>,
        serializer: S,
    ) -> Result<S::Ok, S::Error> {
        match value {
            Some(value) => serializer.serialize_some(&value.to_string()),
            None => serializer.serialize_none(),
        }
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(
        deserializer: D,
    ) -> Result<Option<Decimal>, D::Error> {
        Option::<String>::deserialize(deserializer)?
            .map(|text| text.parse().map_err(D::Error::custom))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use rust_decimal::dec;

    use super::*;

    fn product(list_price: Option<Decimal>) -> Product {
        Product {
            id: Uuid::nil(),
            fields: ProductInput {
                code: "DSH-100".to_owned(),
                name: "100 MM DISH".to_owned(),
                brand: None,
                kind: ProductKind::Goods,
                category: None,
                tax_rate_id: Uuid::nil(),
                default_currency: Currency::Eur,
                list_price,
                expiry_tracked: true,
                units_per_box: None,
                reorder_level: None,
                is_active: true,
            },
        }
    }

    fn last_price(unit_price: Decimal, prices_include_vat: bool) -> LastPurchasePrice {
        LastPurchasePrice {
            unit_price,
            prices_include_vat,
            vat_percent: dec!(5),
            currency: Currency::Eur,
            invoice_date: Date::from_calendar_date(2026, time::Month::December, 2).unwrap(),
            invoice_id: Uuid::nil(),
            supplier_id: Uuid::nil(),
            supplier_name: "Lab Tedarik".to_owned(),
        }
    }

    #[test]
    fn the_last_purchase_price_converts_between_vat_included_and_excluded() {
        // Aynı biçimde: yazıldığı gibi.
        assert_eq!(
            last_price(dec!(3.10), false).unit_price_as(false),
            dec!(3.1)
        );
        assert_eq!(last_price(dec!(0.60), true).unit_price_as(true), dec!(0.6));
        // KDV hariç 3,10 → dahil 3,255; KDV dahil 0,60 → hariç 0,5714 (0,571428…).
        assert_eq!(
            last_price(dec!(3.10), false).unit_price_as(true),
            dec!(3.255)
        );
        assert_eq!(
            last_price(dec!(0.60), true).unit_price_as(false),
            dec!(0.5714)
        );
    }

    #[test]
    fn a_last_purchase_price_from_an_older_server_reads_as_vat_excluded() {
        let json = r#"{"unit_price":"3.1","currency":"EUR","invoice_date":"2026-12-02",
            "invoice_id":"00000000-0000-0000-0000-000000000000",
            "supplier_id":"00000000-0000-0000-0000-000000000000","supplier_name":"Lab Tedarik"}"#;
        let price: LastPurchasePrice = serde_json::from_str(json).unwrap();
        assert!(!price.prices_include_vat);
        assert_eq!(price.unit_price_as(true), dec!(3.1));
    }

    #[test]
    fn a_product_survives_a_json_round_trip_with_and_without_a_price() {
        for price in [Some(dec!(42.50)), None] {
            let original = product(price);
            let json = serde_json::to_string(&original).unwrap();
            assert_eq!(
                serde_json::from_str::<Product>(&json).unwrap(),
                original,
                "{json}"
            );
            let input: ProductInput = serde_json::from_str(&json).unwrap();
            assert_eq!(input, original.fields);
        }
    }

    #[test]
    fn the_list_price_is_text_in_json() {
        let json = serde_json::to_value(product(Some(dec!(42.50)))).unwrap();
        assert_eq!(json["list_price"], "42.50");
        let json = serde_json::to_value(product(None)).unwrap();
        assert_eq!(json["list_price"], serde_json::Value::Null);
    }

    #[test]
    fn a_missing_list_price_means_none() {
        let mut json = serde_json::to_value(product(None)).unwrap();
        json.as_object_mut().unwrap().remove("list_price");
        assert_eq!(
            serde_json::from_value::<Product>(json).unwrap(),
            product(None)
        );
    }
}
