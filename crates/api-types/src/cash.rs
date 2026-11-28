//! Kasa ve banka: hareket dökümü, bakiyeler, virman ve döviz bozdurma, işletme sahibinin
//! aldığı ve koyduğu para (PLAN.md 6.4).

use dirhem_domain::Currency;
use rust_decimal::Decimal;
use serde::{Deserialize, Serialize};
use time::Date;
use uuid::Uuid;

use crate::{DocumentStatus, MoneyAccountKind};

/// Kasa/banka hesabının güncel bakiyesi: `GET /api/v1/money-accounts/balances`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyAccountBalance {
    pub id: Uuid,
    pub name: String,
    pub kind: MoneyAccountKind,
    pub currency: Currency,
    /// Hesap planındaki kodu: `102.01`.
    pub account_code: String,
    pub is_active: bool,
    /// Hesabın kendi para birimindeki bakiyesi.
    pub balance: Decimal,
    /// Defterdeki TL karşılığı.
    pub balance_try: Decimal,
    /// Rapor için EUR karşılığı (defter değeri).
    pub balance_eur: Decimal,
}

/// Hesap dökümünün bir satırı.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyMovement {
    pub date: Date,
    /// Yevmiye fiş numarası.
    pub entry_no: i32,
    pub description: String,
    /// Hareketi doğuran belge: `payment`, `money_transfer`, `expense` …
    pub source_type: String,
    pub source_id: Uuid,
    /// Hesabın para biriminde giren ve çıkan.
    pub money_in: Decimal,
    pub money_out: Decimal,
    /// Bu satırdan sonraki bakiye.
    pub balance: Decimal,
    /// TL karşılıkları.
    pub try_in: Decimal,
    pub try_out: Decimal,
    pub balance_try: Decimal,
}

/// Hesap dökümü: `GET /api/v1/money-accounts/{id}/movements?from=&to=`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyAccountStatement {
    pub account: MoneyAccountBalance,
    pub from: Option<Date>,
    pub to: Option<Date>,
    /// Devir: başlangıç tarihinden önceki bakiye.
    pub opening: Decimal,
    pub opening_try: Decimal,
    pub movements: Vec<MoneyMovement>,
    pub closing: Decimal,
    pub closing_try: Decimal,
}

/// Virman ya da döviz bozdurma: `PUT /api/v1/money-transfers/{id}`.
/// İki hesabın para birimi aynıysa virman, farklıysa bozdurmadır.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyTransferInput {
    pub transfer_date: Date,
    pub from_account_id: Uuid,
    pub to_account_id: Uuid,
    /// Çıkan hesaptan çıkan tutar (o hesabın para biriminde).
    pub from_amount: Decimal,
    /// Giren hesaba giren tutar; virmanda boş (çıkanla aynı), bozdurmada zorunlu.
    #[serde(default)]
    pub to_amount: Option<Decimal>,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct MoneyTransfer {
    pub id: Uuid,
    pub status: DocumentStatus,
    pub transfer_date: Date,
    pub from_account_id: Uuid,
    pub from_account_name: String,
    pub from_currency: Currency,
    pub to_account_id: Uuid,
    pub to_account_name: String,
    pub to_currency: Currency,
    pub from_amount: Decimal,
    pub to_amount: Decimal,
    /// Bozdurmada kur farkı (TL): artı kâr (646), eksi zarar (656).
    pub fx_difference_try: Decimal,
    pub notes: Option<String>,
    pub cancel_reason: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OwnerMovementDirection {
    /// İşletme sahibi kasadan para aldı.
    Withdrawal,
    /// İşletme sahibi kasaya para koydu.
    Deposit,
}

/// İşletme sahibinin parası: `PUT /api/v1/owner-movements/{id}`. Gider değildir.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerMovementInput {
    pub moved_on: Date,
    pub direction: OwnerMovementDirection,
    pub money_account_id: Uuid,
    /// Hesabın para biriminde.
    pub amount: Decimal,
    #[serde(default)]
    pub notes: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OwnerMovement {
    pub id: Uuid,
    pub status: DocumentStatus,
    #[serde(flatten)]
    pub input: OwnerMovementInput,
    pub money_account_name: String,
    pub currency: Currency,
    pub cancel_reason: Option<String>,
}

/// Kasa/banka belgelerinin, masrafın ve maaşın iptali: `POST …/{id}/cancel`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CancelDocument {
    /// Zorunlu.
    pub reason: String,
}
