//! Giderler, personel ve maaş (PLAN.md 6.8, 6.9).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::DocumentStatus;

/// Gider kategorisi ve hesabı: `GET /api/v1/expense-categories`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpenseCategory {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: ExpenseCategoryInput,
    pub account_code: String,
    pub account_name: String,
}

/// `PUT /api/v1/expense-categories/{id}` (`settings.edit` izni).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpenseCategoryInput {
    pub name: String,
    /// Hesap planındaki gider hesabı (`GET /api/v1/expense-accounts`).
    pub account_id: Uuid,
    pub is_active: bool,
    /// Personel maliyeti raporuna girer (ör. sosyal sigorta primleri).
    #[serde(default)]
    pub personnel_cost: bool,
    /// Bu kategorinin fişlerinde KDV oranı (yüzde); masraf fişi kategori seçilince bunu alır.
    /// Boşsa oran fişte yazılır.
    #[serde(default)]
    pub vat_percent: Option<Decimal>,
}

/// Gider kategorisine bağlanabilecek hesap.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AccountOption {
    pub id: Uuid,
    pub code: String,
    pub name: String,
}

/// Masraf fişi: `PUT /api/v1/expenses/{id}`. Kaydedilince kesinleşir; düzeltme iptal ile.
/// Belgenin fotoğrafı ya da PDF'i `attachments` tablosuna `entity_type = 'expense'` ve masrafın
/// kimliğiyle bağlanır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpenseInput {
    pub expense_date: Date,
    pub category_id: Uuid,
    pub description: String,
    #[serde(default)]
    pub document_no: Option<String>,
    /// Veresiye: borçlanılan cari (tedarikçi). Ya bu ya kasa/banka.
    #[serde(default)]
    pub payee_id: Option<Uuid>,
    /// Peşin: ödendiği kasa/banka hesabı (para birimi masrafınkiyle aynı).
    #[serde(default)]
    pub money_account_id: Option<Uuid>,
    pub currency: Currency,
    /// KDV hariç tutar.
    pub net_amount: Decimal,
    #[serde(default)]
    pub vat_percent: Decimal,
    /// Belgedeki KDV tutarı; boşsa net × oran.
    #[serde(default)]
    pub vat_amount: Option<Decimal>,
    /// KDV indirilebiliyor mu; hayırsa gidere girer.
    #[serde(default = "yes")]
    pub vat_deductible: bool,
    #[serde(default)]
    pub notes: Option<String>,
    /// Prim fişinin personeli (isteğe bağlı): fiş personelin sayfasında da görünür.
    #[serde(default)]
    pub employee_id: Option<Uuid>,
}

fn yes() -> bool {
    true
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Expense {
    pub id: Uuid,
    pub status: DocumentStatus,
    #[serde(flatten)]
    pub input: ExpenseInput,
    pub category_name: String,
    pub payee_name: Option<String>,
    pub money_account_name: Option<String>,
    #[serde(default)]
    pub employee_name: Option<String>,
    pub gross_amount: Decimal,
    pub gross_try: Decimal,
    pub gross_eur: Decimal,
    pub cancel_reason: Option<String>,
    /// Fişin belge eki sayısı (fotoğraf ya da PDF).
    #[serde(default)]
    pub attachment_count: u32,
    /// Eski programdan gelen geçiş öncesi masrafı: ödemesi açılış bakiyelerindedir, ödendiği
    /// hesap ya da carisi yoktur.
    #[serde(default)]
    pub before_opening: bool,
}

/// Personel kartı: `PUT /api/v1/employees/{id}` (`payroll.manage` izni).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmployeeInput {
    /// Ad soyad.
    pub name: String,
    #[serde(default)]
    pub national_id: Option<String>,
    #[serde(default)]
    pub phone: Option<String>,
    #[serde(default)]
    pub hired_on: Option<Date>,
    #[serde(default)]
    pub job_title: Option<String>,
    /// Aylık net maaş, TL.
    pub net_salary: Decimal,
    #[serde(default)]
    pub iban: Option<String>,
    pub is_active: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Employee {
    pub id: Uuid,
    #[serde(flatten)]
    pub input: EmployeeInput,
    /// 335'teki bakiye: artı ise personele borç (ödenmemiş maaş), TL.
    pub balance_try: Decimal,
}

/// Aylık maaş tahakkuku: `PUT /api/v1/payroll/accruals/{id}`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayrollAccrualInput {
    pub employee_id: Uuid,
    /// Ayın ilk günü: `2026-11-01`.
    pub period: Date,
    /// Boşsa personel kartındaki net maaş.
    #[serde(default)]
    pub net_salary: Option<Decimal>,
    /// Prim, fazla mesai (elle).
    #[serde(default)]
    pub extras: Decimal,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PayrollAccrual {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub employee_id: Uuid,
    pub employee_name: String,
    pub period: Date,
    pub net_salary: Decimal,
    pub extras: Decimal,
    pub currency: Currency,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
    /// Eski programdan gelen geçiş öncesi maaşı: ödendi, personelin bakiyesine girmez.
    #[serde(default)]
    pub before_opening: bool,
}

/// Maaş ödemesi: `PUT /api/v1/payroll/payments/{id}`. Kasadan ya da bankadan, personelin 335'teki
/// alacağını kapatır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalaryPaymentInput {
    pub employee_id: Uuid,
    pub payment_date: Date,
    /// Para birimi maaşınkiyle (TL) aynı olmalı.
    pub money_account_id: Uuid,
    pub amount: Decimal,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SalaryPayment {
    pub id: Uuid,
    pub status: DocumentStatus,
    /// `MO-2026-0001`
    pub payment_no: String,
    #[serde(flatten)]
    pub input: SalaryPaymentInput,
    pub employee_name: String,
    pub money_account_name: String,
    pub currency: Currency,
    pub cancel_reason: Option<String>,
}

/// Personel ekstresinin satırı (335).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmployeeStatementLine {
    pub date: Date,
    pub description: String,
    pub source_type: String,
    pub source_id: Uuid,
    /// Tahakkuk (personelin alacağı) ve ödeme, TL.
    pub accrued: Decimal,
    pub paid: Decimal,
    /// Personele kalan borç.
    pub balance: Decimal,
}

/// Personel ekstresi: `GET /api/v1/employees/{id}/statement?from=&to=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct EmployeeStatement {
    pub employee_id: Uuid,
    pub employee_name: String,
    pub opening: Decimal,
    pub lines: Vec<EmployeeStatementLine>,
    pub closing: Decimal,
}
