//! Geçiş günü açılışı (PLAN.md 4.4; Faz 2 3.13): stok, açık kalemler, kasa/banka bakiyeleri.
//! Her açılış kendi fişini yazar; karşı hesap `opening.equity` (başlangıçta 500 Sermaye).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

/// Açılış stoğunun bir satırı: geçiş günü sayılan miktar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningStockLine {
    pub product_id: Uuid,
    #[serde(default)]
    pub expiry_date: Option<Date>,
    pub quantity: u32,
    /// Tipik satış fiyatı (EUR); boşsa ürünün liste fiyatı. Toplu alımın bedeli ürünlere
    /// "miktar × tipik fiyat" oranında dağıtılır.
    #[serde(default)]
    pub typical_price: Option<Decimal>,
    /// Bilinen birim maliyet, EUR (ör. eski programdaki alıştan). Doluysa satır dağıtıma
    /// girmez; boşsa toplu alımın bedelinden pay alır.
    #[serde(default)]
    pub unit_cost_eur: Option<Decimal>,
    /// Bilinen maliyet de tahmindir (ör. aynı ürünün başka bir alışından): parti "tahmini
    /// maliyet" işaretlenir. Dağıtımdan pay alan satır her zaman tahminidir.
    #[serde(default)]
    pub cost_is_estimated: bool,
}

/// Açılış stoğu: `POST /api/v1/opening/stock` (ön izleme: `…/stock/preview`).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningStockInput {
    /// İsteğin kimliği; tekrar eden istek ikinci açılış yapmaz.
    pub id: Uuid,
    pub counted_on: Date,
    /// Toplu alımın tahmini bedeli, EUR (ör. 10.000): birim maliyeti girilmemiş satırlara
    /// dağıtılır. Bütün satırların maliyeti girildiyse 0.
    pub total_cost_eur: Decimal,
    pub lines: Vec<OpeningStockLine>,
}

/// Bir açılış satırının dağıtılmış maliyeti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningStockCost {
    pub product_id: Uuid,
    pub product: String,
    pub quantity: u32,
    pub typical_price: Decimal,
    /// Bedelden düşen pay, EUR.
    pub share_eur: Decimal,
    /// Birim maliyet, EUR (dört basamak).
    pub unit_cost_eur: Decimal,
    /// Maliyet tahmin: dağıtımdan pay aldı ya da girilen maliyet tahmin olarak işaretlendi.
    #[serde(default)]
    pub estimated: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningStockPreview {
    pub lines: Vec<OpeningStockCost>,
    /// Açılış günü EUR/TRY kuru.
    pub eur_rate_try: Decimal,
    pub total_try: Decimal,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningDirection {
    /// Müşterinin ödenmemiş faturası.
    Receivable,
    /// Tedarikçiye ödenmemiş borç.
    Payable,
}

/// Geçiş günü açık kalem: eski programdaki ödenmemiş fatura ya da borç.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningItemInput {
    pub id: Uuid,
    pub party_id: Uuid,
    pub direction: OpeningDirection,
    /// Eski fatura numarası.
    #[serde(default)]
    pub doc_no: Option<String>,
    pub doc_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub amount: Decimal,
}

/// Açık kalemlerin açılışı: `POST /api/v1/opening/items`. Kalemler açılış günü kuruyla
/// değerlenir; sonradan tahsilat/ödemeyle kapanır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningItemsInput {
    pub id: Uuid,
    pub as_of: Date,
    pub items: Vec<OpeningItemInput>,
}

/// Yazılmış bir açık kalem: `GET /api/v1/opening/items/{id}`. Cari sayfasındaki "Son işlemler"
/// bölümünden, ekstreden ve tahsilat/ödeme sayfasından açılır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningItemDetail {
    pub id: Uuid,
    pub party_id: Uuid,
    pub party_name: String,
    pub direction: OpeningDirection,
    pub doc_no: Option<String>,
    pub doc_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub amount: Decimal,
    /// Henüz kapanmamış kısım.
    pub open_amount: Decimal,
    /// Açılışın günü (geçiş günü): kalem bu günün kuruyla değerlenir. Açılış fişi bulunamazsa
    /// boş.
    pub opened_on: Option<Date>,
    /// Kalemi kapatan kesinleşmiş tahsilat ve ödemeler (geri alınmamış eşleştirmeler). Biri
    /// varsa para birimi ve tutar değişmez, kalem silinmez.
    pub payments: Vec<OpeningItemPayment>,
}

/// Açık kalemi kapatan tahsilat ya da ödeme.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningItemPayment {
    pub payment_id: Uuid,
    pub payment_no: Option<String>,
    pub payment_date: Date,
    /// Kalemin para biriminde kapanan tutar.
    pub settled_amount: Decimal,
}

/// Yazılmış açık kalemin düzeltmesi: `PUT /api/v1/opening/items/{id}`. Cari ve yön değişmez
/// (yanlış cariye yazılan kalem silinir, doğrusu açılış sayfasından girilir). Para birimi ya da
/// tutar değişirse fark açılış günü tarihli bir düzeltme fişiyle açılış hesabına yazılır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningItemEdit {
    #[serde(default)]
    pub doc_no: Option<String>,
    pub doc_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningMoneyBalance {
    pub money_account_id: Uuid,
    /// Hesabın para biriminde.
    pub amount: Decimal,
}

/// Kasa ve banka açılış bakiyeleri: `POST /api/v1/opening/money`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningMoneyInput {
    pub id: Uuid,
    pub as_of: Date,
    pub balances: Vec<OpeningMoneyBalance>,
}

/// Açılışın türü: sayfadaki adımlardan hangisiyle yazıldığı.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OpeningKind {
    /// Açılış stoğu.
    Stock,
    /// Açık kalemler (ödenmemiş faturalar ve borçlar).
    Items,
    /// Kasa ve banka bakiyeleri.
    Money,
    /// Aktarım dosyasından: portföydeki çekler ya da öteki bilanço hesapları.
    Other,
}

/// Yapılmış bir açılış: `GET /api/v1/opening`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningEntry {
    pub id: Uuid,
    pub kind: OpeningKind,
    /// Açılışın günü (geçiş ya da sayım günü).
    pub date: Date,
    pub description: String,
    pub total_try: Decimal,
    /// Yazılan tutarlar kendi para birimlerinde: kasa ve banka bakiyesinde hesap başına, açık
    /// kalemde yön ve para birimi başına, stokta EUR bedel.
    #[serde(default)]
    pub amounts: Vec<OpeningAmount>,
    /// Açılışın yazıldığı gün (firmanın saat dilimiyle) ve yazan kullanıcı.
    pub created_on: Date,
    pub created_by: String,
}

/// Açılışta yazılan bir tutar.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningAmount {
    /// Hesabın adı; açık kalemde "Alacak" ya da "Borç"; stokta "Stok".
    pub label: String,
    /// Kasa ve banka bakiyesinde hesabın kimliği.
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    pub currency: Currency,
    /// Eksi tutar eksi bakiyedir (ör. kredili mevduat hesabı).
    pub amount: Decimal,
}

/// Geçiş gününde ve öncesinde hareketi olan kasa/banka hesabı:
/// `GET /api/v1/opening/money-movements?as_of=`. Açılış bakiyesi bu hareketlerden önceki
/// bakiye olmalıdır; yoksa hareket iki kez sayılır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningMovementCount {
    pub money_account_id: Uuid,
    /// Açılış dışındaki kayıtların sayısı (iptal edilenler sayılmaz).
    pub count: u32,
}

/// Açılış durumu ve numaraların devri.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningStatus {
    /// Yazılmış açılışlar; aynı türden birden çok olabilir (her gönderim ayrı bir açılıştır).
    pub entries: Vec<OpeningEntry>,
    /// Bu yılın son program fatura numarası (sıradaki bunun bir fazlası).
    pub last_invoice_number: i32,
    /// Devralınan arşivdeki en büyük matbu numara.
    pub legacy_max_form_no: Option<i32>,
    /// Fatura numarasının en son devralındığı gün; devralınmadıysa `None`.
    pub series_set_on: Option<Date>,
    /// Satış faturası numarasının öneki (firma ayarları): `KM`.
    #[serde(default = "crate::default_invoice_prefix")]
    pub invoice_prefix: String,
}

/// Program fatura numarasının devri: `PUT /api/v1/opening/series`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct InvoiceSeriesInput {
    pub year: i32,
    /// Eski programın kestiği son numara (ör. 235 → sıradaki KM-2026-00236).
    pub last_number: i32,
}

/// Eski programın yedeğinden hesaplanan açılış önerisi: `GET /api/v1/opening/proposal`.
/// Açılış sayfası formları bununla doldurur; kullanıcı sayıma ve ekstreye göre düzeltip
/// gönderir. Öneri kendi başına hiçbir şey yazmaz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpeningProposal {
    /// Yedeğin alındığı gün: öneri bu günün durumudur.
    pub as_of: Date,
    /// Yedeğin alındığı an, ekranda gösterilen biçimde ("27.11.2026 09:55").
    pub taken_at: String,
    pub items: Vec<ProposedItem>,
    pub stock: Vec<ProposedStock>,
    pub accounts: Vec<ProposedAccount>,
    /// Öneriyle ilgili uyarılar (ör. stoğu partilerle tutmayan ürünler).
    pub notes: Vec<String>,
}

/// Önerilen açık kalem: ödenmemiş fatura ya da alış.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedItem {
    pub party_id: Uuid,
    pub party: String,
    pub direction: OpeningDirection,
    pub doc_no: Option<String>,
    pub doc_date: Date,
    pub due_date: Date,
    pub currency: Currency,
    /// Kalan tutar.
    pub amount: Decimal,
    /// Belgenin tutarı (kısmi ödenmişse kalandan büyüktür).
    pub doc_amount: Decimal,
    /// Kontrol edilmesi gereken bir durum varsa.
    pub note: Option<String>,
}

/// Önerilen açılış stoğu satırı: eski programda kalan parti.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedStock {
    pub product_id: Uuid,
    pub product: String,
    pub expiry_date: Option<Date>,
    pub quantity: u32,
    /// Bilinen ya da tahmini birim maliyet, EUR; yoksa satır dağıtımdan pay alır.
    pub unit_cost_eur: Option<Decimal>,
    pub cost_is_estimated: bool,
    /// Eski programdaki ortalama EUR satış fiyatı ya da liste fiyatı.
    pub typical_price: Option<Decimal>,
    /// Maliyetin nereden geldiği ve kontrol edilmesi gerekenler.
    pub note: Option<String>,
}

/// Bakiyesi girilecek kasa/banka hesabı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ProposedAccount {
    pub money_account_id: Uuid,
    pub name: String,
    pub currency: Currency,
}
