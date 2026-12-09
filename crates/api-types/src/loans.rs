//! Kredi ve taksit takibi (Faz 5 3.4): işletmenin bankadan aldığı kredi, ödeme planı,
//! kullandırım, taksit ödemesi ve erken kapama.

use dirhem_domain::Currency;
pub use dirhem_domain::loan::{PlanFrequency, PlanMethod};
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Kredi kartı: `PUT /api/v1/loans/{id}`. Kullandırıldıktan sonra tutar, para birimi,
/// kullandırım tarihi, hesap ve masraf değişmez.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanInput {
    /// Kredinin adı: "İş Bankası işletme kredisi".
    pub name: String,
    /// Bankanın kredi numarası.
    #[serde(default)]
    pub reference: Option<String>,
    /// Krediyi veren banka.
    pub lender_name: String,
    /// Bankanın cari kartı, varsa.
    #[serde(default)]
    pub party_id: Option<Uuid>,
    /// Kullandırımın yattığı kasa/banka hesabı (kredinin para biriminde); taksitler de
    /// varsayılan olarak buradan ödenir.
    pub money_account_id: Uuid,
    pub currency: Currency,
    /// Kredi tutarı (anapara).
    pub principal: Decimal,
    /// Bankanın kullandırımda kestiği masraf (tahsis ücreti, dosya masrafı).
    #[serde(default)]
    pub disbursement_fee: Decimal,
    /// Yıllık faiz oranı, yüzde; yalnızca bilgi (planı üretirken öneri).
    #[serde(default)]
    pub interest_rate: Option<Decimal>,
    pub disbursed_on: Date,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanStatus {
    /// Kullandırılmadı: kart ve plan serbestçe değişir.
    Draft,
    /// Kullandırıldı, anaparası kapanmadı.
    Active,
    /// Anaparanın tamamı ödendi.
    Closed,
}

impl LoanStatus {
    pub const fn label(self) -> &'static str {
        match self {
            LoanStatus::Draft => "kullandırılmadı",
            LoanStatus::Active => "devam ediyor",
            LoanStatus::Closed => "kapandı",
        }
    }
}

/// Planın bir taksiti: `PUT /api/v1/loans/{id}/installments` gövdesinin satırı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanInstallmentInput {
    /// İstemcinin ürettiği kimlik (UUIDv7); var olan taksit kendi kimliğiyle gelir.
    pub id: Uuid,
    pub due_date: Date,
    pub principal: Decimal,
    #[serde(default)]
    pub interest: Decimal,
    /// BSİV, masraf.
    #[serde(default)]
    pub charges: Decimal,
}

/// Ödeme planı: `PUT /api/v1/loans/{id}/installments`. Planın tamamı gelir; ödenmiş taksitler
/// değişmeden yer alır. Anapara toplamı kredi tutarına eşit olmalı. Sıra vadeye göredir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanPlanInput {
    pub installments: Vec<LoanInstallmentInput>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InstallmentState {
    /// Ödenmedi, vadesi gelmedi (ya da bugün).
    Open,
    /// Ödenmedi, vadesi geçti.
    Overdue,
    /// Ödendi.
    Paid,
    /// Kredi erken kapandı; taksit o ödemeyle kapandı.
    Settled,
}

impl InstallmentState {
    pub const fn label(self) -> &'static str {
        match self {
            InstallmentState::Open => "bekliyor",
            InstallmentState::Overdue => "gecikmiş",
            InstallmentState::Paid => "ödendi",
            InstallmentState::Settled => "erken kapandı",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanInstallment {
    #[serde(flatten)]
    pub input: LoanInstallmentInput,
    pub seq: i32,
    /// Anapara + faiz + masraf.
    pub total: Decimal,
    pub state: InstallmentState,
    /// Ödendiyse ödemesi.
    pub payment_id: Option<Uuid>,
    pub paid_on: Option<Date>,
    /// Ödenen toplam (faiz ve masraf plandakinden farklı olabilir).
    pub paid_amount: Option<Decimal>,
}

/// Kullandırım belgesi.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanDisbursement {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub disbursed_on: Date,
    pub money_account_id: Uuid,
    pub money_account_name: String,
    pub principal: Decimal,
    pub fee: Decimal,
    pub rate_try: Decimal,
    /// Anaparanın defter değeri (kullandırım kuruyla).
    pub principal_try: Decimal,
    pub principal_eur: Decimal,
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanPaymentKind {
    /// Plandaki bir taksitin ödemesi.
    Installment,
    /// Erken kapama: kalan anaparanın tamamı tek ödemeyle.
    Payoff,
}

/// Taksit ödemesi ya da erken kapama: `PUT /api/v1/loan-payments/{id}`. Kaydedilince kesinleşir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanPaymentInput {
    pub loan_id: Uuid,
    pub kind: LoanPaymentKind,
    /// Taksit ödemesinde zorunlu; erken kapamada boş.
    #[serde(default)]
    pub installment_id: Option<Uuid>,
    pub paid_on: Date,
    /// Paranın çıktığı kasa/banka hesabı (kredinin para biriminde).
    pub money_account_id: Uuid,
    /// Ödenen faiz; boşsa plandaki (erken kapamada sıfır).
    #[serde(default)]
    pub interest: Option<Decimal>,
    /// Ödenen BSİV/masraf/komisyon; boşsa plandaki (erken kapamada sıfır).
    #[serde(default)]
    pub charges: Option<Decimal>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanPayment {
    pub id: Uuid,
    pub loan_id: Uuid,
    pub loan_name: String,
    pub kind: LoanPaymentKind,
    pub installment_id: Option<Uuid>,
    /// Taksitin sıra numarası.
    pub installment_seq: Option<i32>,
    pub status: DocumentStatus,
    pub paid_on: Date,
    pub money_account_id: Uuid,
    pub money_account_name: String,
    pub currency: Currency,
    /// Kapanan anapara (taksitin anaparası ya da erken kapamada kalanın tamamı).
    pub principal: Decimal,
    pub interest: Decimal,
    pub charges: Decimal,
    /// Ödenen toplam.
    pub amount: Decimal,
    pub rate_try: Decimal,
    /// Hesaptan çıkan paranın TL karşılığı (ödeme günü kuruyla).
    pub amount_try: Decimal,
    /// Kapanan anaparanın defter değeri (kullandırım kuruyla).
    pub principal_book_try: Decimal,
    /// Kur farkı (TL): artı kâr (646), eksi zarar (656).
    pub fx_difference_try: Decimal,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LoanMovementKind {
    Disbursement,
    Installment,
    Payoff,
}

/// Kredi ekstresinin satırı: kullandırım ve ödemeler, tarih sırasıyla. İptal edilenler de
/// görünür ama kalan anaparaya katılmaz.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanMovement {
    pub date: Date,
    pub kind: LoanMovementKind,
    /// Kullandırımın ya da ödemenin kimliği.
    pub document_id: Uuid,
    pub status: DocumentStatus,
    pub description: String,
    /// Kullandırılan anapara (borç artışı).
    pub principal_in: Decimal,
    /// Ödenen anapara (borç azalışı).
    pub principal_out: Decimal,
    pub interest: Decimal,
    pub charges: Decimal,
    /// Hesaba giren (kullandırımda) ya da hesaptan çıkan (ödemede) para.
    pub money: Decimal,
    pub money_account_name: String,
    pub fx_difference_try: Decimal,
    /// Bu satırdan sonra kalan anapara.
    pub balance: Decimal,
    pub cancel_reason: Option<String>,
}

/// Kredi kartı ve ayrıntısı: `GET /api/v1/loans/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Loan {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: LoanInput,
    pub party_name: Option<String>,
    pub money_account_name: String,
    pub status: LoanStatus,
    /// Kesinleşmiş kullandırım; kullandırılmadıysa yok.
    pub disbursement: Option<LoanDisbursement>,
    pub installments: Vec<LoanInstallment>,
    /// Ödemeler (iptaller dahil), tarih sırasıyla.
    pub payments: Vec<LoanPayment>,
    /// Kredi ekstresi.
    pub movements: Vec<LoanMovement>,
    /// Kalan anapara (kredinin para biriminde); kullandırılmadıysa kredi tutarı.
    pub remaining_principal: Decimal,
    /// Kalan anaparanın defter değeri (TL, kullandırım kuruyla).
    pub remaining_principal_try: Decimal,
    pub paid_principal: Decimal,
    pub paid_interest: Decimal,
    pub paid_charges: Decimal,
    /// Ödemelerin kur farkı toplamı (TL): artı kâr, eksi zarar.
    pub fx_difference_try: Decimal,
    pub overdue_count: u32,
    pub overdue_amount: Decimal,
    /// Kullandırım yok, ödeme yok: kart silinebilir.
    pub deletable: bool,
}

/// Kredi listesinin satırı: `GET /api/v1/loans`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LoanSummary {
    pub id: Uuid,
    pub name: String,
    pub reference: Option<String>,
    pub lender_name: String,
    pub currency: Currency,
    pub principal: Decimal,
    pub disbursed_on: Date,
    pub status: LoanStatus,
    pub remaining_principal: Decimal,
    pub remaining_principal_try: Decimal,
    pub next_due_date: Option<Date>,
    pub next_amount: Option<Decimal>,
    pub overdue_count: u32,
    pub overdue_amount: Decimal,
}

/// Ödenmemiş taksit: `GET /api/v1/loans/installments?due_before=`. Vade hatırlatması için.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DueInstallment {
    pub loan_id: Uuid,
    pub loan_name: String,
    pub lender_name: String,
    pub installment_id: Uuid,
    pub seq: i32,
    pub due_date: Date,
    pub currency: Currency,
    pub principal: Decimal,
    pub interest: Decimal,
    pub charges: Decimal,
    pub total: Decimal,
    /// Kredinin hesabı (taksitin varsayılan ödendiği yer).
    pub money_account_id: Uuid,
    pub money_account_name: String,
    /// Vadesi geçti mi (bugüne göre).
    pub overdue: bool,
}
