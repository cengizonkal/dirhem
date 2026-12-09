//! Tahsilat, tediye, çek, açık kalemler, cari ekstre ve bakiye listesi (PLAN.md 6.3).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Ödemenin yönü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentDirection {
    /// Tahsilat: müşteriden para (ya da çek) gelir; satış faturalarını kapatır.
    In,
    /// Tediye: tedarikçiye para gider; alış faturalarını kapatır ya da ithalat avansıdır.
    Out,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PaymentMethod {
    /// Havale / EFT.
    Transfer,
    Cash,
    /// Tahsilatta alınan çek; tediyede ciro edilen çek (`POST /api/v1/cheques/{id}/endorse`).
    Cheque,
}

/// Kapatılan belgenin türü.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum DocumentKind {
    SalesInvoice,
    PurchaseInvoice,
    /// Geçişte devralınan açık kalem (eski programın ödenmemiş faturası ya da borcu).
    Opening,
}

/// Bir belgenin kapatılan kısmı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AllocationInput {
    /// Eşleştirmenin kimliği; sonradan eşlemede arayüz üretir, tekrar eden istek ikinci
    /// eşleştirme açmaz. Taslakta boş bırakılır.
    #[serde(default)]
    pub id: Option<Uuid>,
    /// Tahsilatta satış faturası ya da açılış alacağı, tediyede alış faturası ya da açılış
    /// borcu.
    pub document_id: Uuid,
    /// Belgenin para biriminde kapanan tutar.
    pub settled_amount: Decimal,
}

/// Tahsilatta alınan çekin kartı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChequeInput {
    pub cheque_no: String,
    pub bank_name: String,
    /// Keşideci, müşteriden farklıysa.
    #[serde(default)]
    pub drawer: Option<String>,
    pub due_date: Date,
}

/// Taslak tahsilat ya da tediye: `PUT /api/v1/payments/{id}` gövdesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentInput {
    pub direction: PaymentDirection,
    pub party_id: Uuid,
    pub payment_date: Date,
    pub method: PaymentMethod,
    /// Havale ve nakitte paranın girdiği/çıktığı kasa ya da banka hesabı; çekte yok.
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    /// Çekle tahsilatta çekin kartı.
    #[serde(default)]
    pub cheque: Option<ChequeInput>,
    /// Ödemenin para birimi; kasa/banka hesabınınkiyle aynı olmalı.
    pub currency: Currency,
    pub amount: Decimal,
    /// Belgenin para birimi ödemeninkinden farklıysa çevirme kuru: 1 birim belge para birimi
    /// kaç birim ödeme para birimi eder (EUR fatura TL ile ödendi: 51,00). Fişe elle yazılır.
    #[serde(default)]
    pub conversion_rate: Option<Decimal>,
    /// Tediye ithalat ön ödemesiyse dosyası; ödeme 159 Verilen Sipariş Avansları'na yazılır,
    /// fatura kapatmaz.
    #[serde(default)]
    pub import_file_id: Option<Uuid>,
    #[serde(default)]
    pub notes: Option<String>,
    #[serde(default)]
    pub allocations: Vec<AllocationInput>,
}

/// Eşleştirme: ödemenin bir belgeyi (kısmen) kapatması.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allocation {
    pub id: Uuid,
    pub document_kind: DocumentKind,
    pub document_id: Uuid,
    /// Fatura numarası (satışta program numarası, alışta tedarikçinin numarası; açılış
    /// kaleminde eski belge numarası).
    pub document_no: String,
    pub document_date: Date,
    pub document_currency: Currency,
    /// Belgenin para biriminde kapanan.
    pub settled_amount: Decimal,
    /// Ödemenin para biriminde karşılığı.
    pub paid_amount: Decimal,
    /// Bu eşleştirmenin kur farkı, TL: artı kâr, eksi zarar.
    pub fx_difference_try: Decimal,
    /// Geri alındıysa.
    pub voided: bool,
}

/// Tahsilat ya da tediye: `GET /api/v1/payments/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payment {
    pub id: Uuid,
    pub status: DocumentStatus,
    /// `TH-2026-00012` (tahsilat), `TD-2026-00007` (tediye); kesinleşince verilir.
    pub payment_no: Option<String>,
    pub direction: PaymentDirection,
    pub party_id: Uuid,
    pub party_name: String,
    pub payment_date: Date,
    pub method: PaymentMethod,
    pub money_account_id: Option<Uuid>,
    pub money_account_name: Option<String>,
    pub cheque: Option<Cheque>,
    pub currency: Currency,
    pub amount: Decimal,
    pub conversion_rate: Option<Decimal>,
    pub import_file_id: Option<Uuid>,
    /// Kesinleşmiş ödemenin kurları ve karşılıkları.
    pub rate_try: Option<Decimal>,
    pub eur_rate_try: Option<Decimal>,
    pub amount_try: Option<Decimal>,
    pub amount_eur: Option<Decimal>,
    /// Hiçbir belgeye eşlenmemiş kısım (ödemenin para biriminde): avans ya da sonra eşlenecek.
    pub unapplied: Decimal,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
    pub allocations: Vec<Allocation>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PaymentSummary {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub payment_no: Option<String>,
    pub direction: PaymentDirection,
    pub party_id: Uuid,
    pub party_name: String,
    pub payment_date: Date,
    pub method: PaymentMethod,
    pub currency: Currency,
    pub amount: Decimal,
    pub unapplied: Decimal,
}

/// İptal: `POST /api/v1/payments/{id}/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelPayment {
    pub reason: String,
}

/// Kesinleşmiş ödemenin eşlenmemiş kısmını belgelere eşleme:
/// `POST /api/v1/payments/{id}/allocations`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MatchPayment {
    pub allocations: Vec<AllocationInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ChequeStatus {
    /// Elde, vadesini bekliyor.
    Portfolio,
    /// Bankada tahsil edildi.
    Collected,
    /// Tedarikçiye ciro edildi.
    Endorsed,
    /// Karşılıksız çıktı; müşterinin borcu geri açıldı.
    Bounced,
    /// Müşteriye iade edildi (ya da tahsilat iptal edildi).
    Returned,
}

/// Alınan çek: `GET /api/v1/cheques`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cheque {
    pub id: Uuid,
    pub party_id: Uuid,
    pub party_name: String,
    pub cheque_no: String,
    pub bank_name: String,
    pub drawer: Option<String>,
    pub due_date: Date,
    /// Vadeye kalan gün (geçtiyse eksi).
    pub days_to_due: i32,
    pub currency: Currency,
    pub amount: Decimal,
    pub status: ChequeStatus,
    pub status_date: Date,
    pub collected_into_id: Option<Uuid>,
    pub endorsed_to_id: Option<Uuid>,
    pub endorsed_to_name: Option<String>,
    /// 101'deki defter değeri (kesinleşmiş tahsilatta).
    pub value_try: Option<Decimal>,
    pub value_eur: Option<Decimal>,
    /// Çekin alındığı tahsilat.
    pub payment_id: Option<Uuid>,
    pub notes: Option<String>,
}

/// Çekin bankada tahsili: `POST /api/v1/cheques/{id}/collect`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CollectCheque {
    pub date: Date,
    pub money_account_id: Uuid,
}

/// Çekin tedarikçiye cirosu: `POST /api/v1/cheques/{id}/endorse`. Bir tediye (çekle)
/// oluşturur; kimliğini arayüz üretir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EndorseCheque {
    pub payment_id: Uuid,
    pub date: Date,
    pub supplier_id: Uuid,
    #[serde(default)]
    pub conversion_rate: Option<Decimal>,
    #[serde(default)]
    pub allocations: Vec<AllocationInput>,
}

/// Karşılıksız çıkma ya da müşteriye iade: `POST /api/v1/cheques/{id}/bounce`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BounceCheque {
    pub date: Date,
    /// `true`: müşteriye iade; `false`: karşılıksız.
    #[serde(default)]
    pub returned: bool,
    pub reason: String,
}

/// Açık kalem: ödenmemiş (ya da kısmen ödenmiş) fatura. `GET /api/v1/open-items`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenItem {
    pub document_kind: DocumentKind,
    pub document_id: Uuid,
    pub direction: PaymentDirection,
    pub document_no: String,
    pub party_id: Uuid,
    pub party_name: String,
    pub document_date: Date,
    pub due_date: Date,
    /// Vadeden bu yana geçen gün; vadesi gelmemişse eksi (vadeye kalan gün).
    pub overdue_days: i32,
    pub currency: Currency,
    pub gross_amount: Decimal,
    pub open_amount: Decimal,
}

/// Cari ekstresi: `GET /api/v1/parties/{id}/statement?currency=&from=&to=`. Tutarlar carinin
/// o para birimindeki hesabıdır; artı bakiye cari bize borçlu demektir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Statement {
    pub party_id: Uuid,
    pub party_name: String,
    pub currency: Currency,
    pub from: Option<Date>,
    pub to: Option<Date>,
    /// Devir bakiyesi (`from`'dan önceki hareketlerin toplamı).
    pub opening_balance: Decimal,
    pub lines: Vec<StatementLine>,
    pub closing_balance: Decimal,
    /// Geçiş öncesi hareketler (eski programın faturaları, aktarım dosyasının geçmiş tahsilat ve
    /// ödemeleri): bilgi içindir, bakiyeye girmez. Bakiye sütunu kendi içindeki toplamdır.
    #[serde(default)]
    pub history: Vec<StatementLine>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StatementLine {
    pub date: Date,
    /// Kaynak belge türü: `sales_invoice`, `purchase_invoice`, `payment`, `payment_allocation`,
    /// `cheque` …
    pub source_type: String,
    pub source_id: Uuid,
    pub description: String,
    /// Cari hesaba borç (cari bize borçlanır) ve alacak.
    pub debit: Decimal,
    pub credit: Decimal,
    pub balance: Decimal,
    /// Satır bir ters kayıttır: belge iptal edildi.
    #[serde(default)]
    pub reversal: bool,
    /// Satırın belgesinin numarası (fatura, açılış kalemi, tahsilat, ödeme, çek, masraf);
    /// belgesi ya da numarası yoksa boş.
    #[serde(default)]
    pub document_no: Option<String>,
    /// Belgenin kendi tarihi. Açılış kaleminde eski faturanın tarihidir; satırın tarihi
    /// (`date`) açılış günüdür.
    #[serde(default)]
    pub document_date: Option<Date>,
    /// Fatura ya da açılış kaleminin vadesi.
    #[serde(default)]
    pub due_date: Option<Date>,
    /// Belgenin bugün ödenmemiş kısmı varsa belge tarihinden bugüne geçen gün ("bekleme").
    #[serde(default)]
    pub waiting_days: Option<i32>,
}

/// Hesap bildirisi: carinin bugün açık faturaları, bekleme günü ve durumuyla.
/// `GET /api/v1/parties/{id}/open-statement?currency=`. Eski programın "Hesap bildirisi"dir;
/// müşteriye gönderilir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenStatement {
    pub party_id: Uuid,
    pub party_name: String,
    /// Rapor tarihi: bugün. Bekleme ve gecikme bu güne göredir.
    pub as_of: Date,
    /// Yön ve para birimi başına bir bölüm: önce alacaklar, carinin para birimi önce. Açık
    /// faturası ya da eşlenmemiş ödemesi olmayan bölüm yazılmaz.
    pub sections: Vec<OpenStatementSection>,
}

/// Hesap bildirisinin bir bölümü: bir yönün bir para birimindeki açık faturaları.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenStatementSection {
    /// `In`: carinin bize borcu (satış faturaları); `Out`: bizim cariye borcumuz (alış).
    pub direction: PaymentDirection,
    pub currency: Currency,
    /// Fatura tarihi sırasıyla, eskisi önce.
    pub items: Vec<OpenStatementItem>,
    pub total_open: Decimal,
    /// Faturaya eşlenmemiş tahsilat (alacakta) ya da ödeme (borçta); yoksa sıfır.
    pub unapplied: Decimal,
    /// `total_open − unapplied`.
    pub net: Decimal,
}

/// Hesap bildirisinin satırı: açık fatura ya da açılış kalemi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OpenStatementItem {
    pub document_kind: DocumentKind,
    pub document_id: Uuid,
    pub document_no: String,
    pub document_date: Date,
    pub due_date: Date,
    pub gross_amount: Decimal,
    pub open_amount: Decimal,
    /// Fatura tarihinden bugüne geçen gün.
    pub waiting_days: i32,
    /// Vadeden bu yana geçen gün; vadesi gelmemişse yok.
    pub overdue_days: Option<i32>,
    pub status: dirhem_domain::aging::AgingStatus,
}

/// Carinin özeti: `GET /api/v1/parties/{id}/summary`. Cari sayfasının üstünde gösterilir:
/// bakiye, borç ve alacak toplamları, açık ve vadesi geçmiş kalemler, son hareketler.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartySummary {
    pub party_id: Uuid,
    /// Para birimi bazında hesap; hareketi ya da açık kalemi olmayan para birimi yazılmaz.
    pub accounts: Vec<PartyAccount>,
    /// Bakiyelerin bugünün kuruyla EUR karşılığı toplamı; kur yoksa boş.
    pub total_eur: Option<Decimal>,
    /// Son cari hareketleri (ekstre satırları), yeniden eskiye.
    pub recent: Vec<PartyMovement>,
    /// Kesinleşmiş son tahsilat (cariden gelen) ve son ödeme (cariye giden).
    pub last_collection: Option<LastPayment>,
    pub last_disbursement: Option<LastPayment>,
    /// Cariden alınıp portföyde bekleyen (henüz tahsil edilmemiş) çekler.
    pub portfolio_cheques: Vec<ChequeTotal>,
    /// Kesinleşmiş ama tamamı belgelere eşlenmemiş tahsilat ve ödemeler (avans): bakiye ile
    /// açık tutarlar arasındaki fark bunlardır.
    #[serde(default)]
    pub advances: Vec<PartyAdvance>,
}

/// Carinin eşlenmemiş avansı: kesinleşmiş tahsilat ya da ödemenin belgelere eşlenmeyen kısmı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyAdvance {
    pub payment_id: Uuid,
    pub payment_no: Option<String>,
    pub direction: PaymentDirection,
    pub currency: Currency,
    /// Eşlenmeyen kısım (ödemenin para biriminde).
    pub unapplied: Decimal,
    /// İthalat ön ödemesi: fatura kapatmaz, mal gelince faturaya sayılır.
    pub import_prepayment: bool,
}

/// Carinin bir para birimindeki hesabı. Artı bakiye cari bize borçlu demektir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyAccount {
    pub currency: Currency,
    /// Cariye borç yazılanların toplamı (satış faturası, cariye yapılan ödeme …).
    pub debit: Decimal,
    /// Cariye alacak yazılanların toplamı (tahsilat, alış faturası …).
    pub credit: Decimal,
    /// `debit − credit`.
    pub balance: Decimal,
    /// Açık satış faturaları ve açılış alacakları; vadesi geçmiş kısmı.
    pub receivable_open: Decimal,
    pub receivable_overdue: Decimal,
    /// Açık alış faturaları ve açılış borçları; vadesi geçmiş kısmı.
    pub payable_open: Decimal,
    pub payable_overdue: Decimal,
}

/// Cari özetindeki hareket: ekstre satırı, para birimiyle.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyMovement {
    pub date: Date,
    pub source_type: String,
    pub source_id: Uuid,
    pub description: String,
    pub currency: Currency,
    pub debit: Decimal,
    pub credit: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LastPayment {
    pub id: Uuid,
    pub payment_no: Option<String>,
    pub payment_date: Date,
    pub method: PaymentMethod,
    pub currency: Currency,
    pub amount: Decimal,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChequeTotal {
    pub currency: Currency,
    pub count: u32,
    pub amount: Decimal,
}

/// Bakiye listesinin satırı: `GET /api/v1/balances`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PartyBalance {
    pub party_id: Uuid,
    pub party_name: String,
    /// Para birimi bazında bakiye; artı cari bize borçlu, eksi biz cariye borçluyuz.
    pub balances: Vec<CurrencyBalance>,
    /// Bugünün kuruyla EUR karşılığı toplamı; kur yoksa boş.
    pub total_eur: Option<Decimal>,
    /// Carinin en eski açık satış faturasının (ya da devralınan alacağının) tarihi; yoksa boş.
    pub oldest_receivable: Option<Date>,
    /// Carinin en eski açık alış faturasının (ya da devralınan borcumuzun) tarihi; yoksa boş.
    pub oldest_payable: Option<Date>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CurrencyBalance {
    pub currency: Currency,
    pub amount: Decimal,
}
