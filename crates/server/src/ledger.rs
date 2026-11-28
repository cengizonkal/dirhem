//! Yevmiye fişlerinin yazılması ve belge numaraları.
//!
//! Fiş `domain::posting` içinde üretilir (dengeli olduğu tipin kuralıdır); burada hesaplar
//! çözülür (kural anahtarı → `posting_rules`, kasa/banka → `money_accounts.account_id`) ve
//! fiş, belgeyle aynı transaction içinde yazılır. Veritabanı dengeyi, dönem kilidini ve
//! değişmezliği ayrıca denetler.

use std::collections::HashMap;

use dirhem_api_types::CurrentUser;
use dirhem_domain::posting::{AccountRef, JournalEntry};
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::ApiError;

/// Fişin üst bilgisi.
pub struct Header<'a> {
    pub date: Date,
    /// "Satış faturası KM-2026-00236 · X Tüp Bebek"
    pub description: &'a str,
    /// `sales_invoice`, `payment` …
    pub source_type: &'static str,
    pub source_id: Uuid,
}

/// Fişi yazar; fişin kimliğini döndürür.
pub async fn write(
    connection: &mut PgConnection,
    user: &CurrentUser,
    header: Header<'_>,
    entry: &JournalEntry,
) -> Result<Uuid, ApiError> {
    let accounts = resolve_accounts(connection, entry).await?;
    let entry_id = insert_header(connection, user, &header, None).await?;
    for (index, line) in entry.lines().iter().enumerate() {
        let account_id = accounts[&line.account()];
        let amounts = line.amounts();
        insert_line(
            connection,
            LineRow {
                entry_id,
                line_no: index as i32 + 1,
                account_id,
                party_id: line.party_id(),
                lot_id: line.lot_id(),
                debit_try: line.debit_try().amount(),
                credit_try: line.credit_try().amount(),
                currency: amounts.original.currency().code(),
                amount_orig: amounts.original.amount(),
                amount_eur: amounts.eur_amount.amount(),
            },
        )
        .await?;
    }
    Ok(entry_id)
}

/// Bir belgenin fişlerinin ters fişini yazar (iptal). Asıl fiş değişmez; ikisi birlikte her
/// hesabı, cariyi ve partiyi sıfırlar. Ters fiş asıl fişin tarihini taşır: iptal, belgenin
/// ait olduğu dönemi düzeltir.
pub async fn reverse_source(
    connection: &mut PgConnection,
    user: &CurrentUser,
    source_type: &'static str,
    source_id: Uuid,
    description: &str,
) -> Result<(), ApiError> {
    let entries: Vec<(Uuid, Date)> = sqlx::query_as(
        "SELECT e.id, e.entry_date FROM journal_entries e
          WHERE e.source_type = $1 AND e.source_id = $2 AND e.reverses_id IS NULL
            AND NOT EXISTS (SELECT 1 FROM journal_entries r WHERE r.reverses_id = e.id)
          ORDER BY e.entry_no",
    )
    .bind(source_type)
    .bind(source_id)
    .fetch_all(&mut *connection)
    .await?;
    for (original_id, date) in entries {
        let header = Header {
            date,
            description,
            source_type,
            source_id,
        };
        let reversal_id = insert_header(connection, user, &header, Some(original_id)).await?;
        let lines: Vec<LineData> = sqlx::query_as(
            "SELECT line_no, account_id, party_id, lot_id, debit_try, credit_try, currency,
                    amount_orig, amount_eur
               FROM journal_lines WHERE entry_id = $1 ORDER BY line_no",
        )
        .bind(original_id)
        .fetch_all(&mut *connection)
        .await?;
        for line in lines {
            insert_line(
                connection,
                LineRow {
                    entry_id: reversal_id,
                    line_no: line.line_no,
                    account_id: line.account_id,
                    party_id: line.party_id,
                    lot_id: line.lot_id,
                    // Borç ve alacak yer değiştirir.
                    debit_try: line.credit_try,
                    credit_try: line.debit_try,
                    currency: &line.currency,
                    amount_orig: line.amount_orig,
                    amount_eur: line.amount_eur,
                },
            )
            .await?;
        }
    }
    Ok(())
}

#[derive(sqlx::FromRow)]
struct LineData {
    line_no: i32,
    account_id: Uuid,
    party_id: Option<Uuid>,
    lot_id: Option<Uuid>,
    debit_try: Decimal,
    credit_try: Decimal,
    currency: String,
    amount_orig: Decimal,
    amount_eur: Decimal,
}

struct LineRow<'a> {
    entry_id: Uuid,
    line_no: i32,
    account_id: Uuid,
    party_id: Option<Uuid>,
    lot_id: Option<Uuid>,
    debit_try: Decimal,
    credit_try: Decimal,
    currency: &'a str,
    amount_orig: Decimal,
    amount_eur: Decimal,
}

async fn insert_header(
    connection: &mut PgConnection,
    user: &CurrentUser,
    header: &Header<'_>,
    reverses_id: Option<Uuid>,
) -> Result<Uuid, ApiError> {
    let year = header.date.year();
    let (_, entry_no) = next_number(connection, "journal_entry", year, "Y").await?;
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO journal_entries (id, fiscal_year, entry_no, entry_date, description,
                                      source_type, source_id, reverses_id, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9)",
    )
    .bind(id)
    .bind(year)
    .bind(entry_no)
    .bind(header.date)
    .bind(header.description)
    .bind(header.source_type)
    .bind(header.source_id)
    .bind(reverses_id)
    .bind(user.id)
    .execute(&mut *connection)
    .await?;
    Ok(id)
}

async fn insert_line(connection: &mut PgConnection, line: LineRow<'_>) -> Result<(), ApiError> {
    sqlx::query(
        "INSERT INTO journal_lines (id, entry_id, line_no, account_id, party_id, lot_id,
                                    debit_try, credit_try, currency, amount_orig, amount_eur)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11)",
    )
    .bind(Uuid::now_v7())
    .bind(line.entry_id)
    .bind(line.line_no)
    .bind(line.account_id)
    .bind(line.party_id)
    .bind(line.lot_id)
    .bind(line.debit_try)
    .bind(line.credit_try)
    .bind(line.currency)
    .bind(line.amount_orig)
    .bind(line.amount_eur)
    .execute(&mut *connection)
    .await?;
    Ok(())
}

/// Fişteki her hesap referansının hesap planındaki kimliği.
async fn resolve_accounts(
    connection: &mut PgConnection,
    entry: &JournalEntry,
) -> Result<HashMap<AccountRef, Uuid>, ApiError> {
    let mut resolved = HashMap::new();
    let mut rule_keys = Vec::new();
    let mut money_accounts = Vec::new();
    for line in entry.lines() {
        match line.account() {
            AccountRef::Rule(key) => rule_keys.push(key.as_str().to_owned()),
            AccountRef::MoneyAccount(id) => money_accounts.push(id),
            AccountRef::Account(id) => {
                resolved.insert(AccountRef::Account(id), id);
            }
        }
    }
    let rules: Vec<(String, Uuid)> =
        sqlx::query_as("SELECT rule_key, account_id FROM posting_rules WHERE rule_key = ANY($1)")
            .bind(&rule_keys)
            .fetch_all(&mut *connection)
            .await?;
    let money: Vec<(Uuid, Uuid)> =
        sqlx::query_as("SELECT id, account_id FROM money_accounts WHERE id = ANY($1)")
            .bind(&money_accounts)
            .fetch_all(&mut *connection)
            .await?;
    for line in entry.lines() {
        let account = line.account();
        if resolved.contains_key(&account) {
            continue;
        }
        let found = match account {
            AccountRef::Rule(key) => rules
                .iter()
                .find(|(rule, _)| rule == key.as_str())
                .map(|(_, id)| *id),
            AccountRef::MoneyAccount(id) => money
                .iter()
                .find(|(money_id, _)| *money_id == id)
                .map(|(_, account)| *account),
            AccountRef::Account(id) => Some(id),
        };
        let id = found.ok_or_else(|| match account {
            AccountRef::Rule(key) => ApiError::Conflict(format!(
                "\"{key}\" muhasebe kuralının hesabı tanımlı değil; hesap eşlemelerini kontrol edin."
            )),
            _ => ApiError::Conflict("Kasa ya da banka hesabı bulunamadı.".to_owned()),
        })?;
        resolved.insert(account, id);
    }
    Ok(resolved)
}

/// Boşluksuz sıradaki numara: `document_series` satırı aynı transaction içinde artırılır ve
/// kilitlenir; transaction geri alınırsa numara da geri alınır (SEQUENCE gibi boşluk bırakmaz).
/// Yılın ilk numarasında satır `default_prefix` ile açılır.
pub async fn next_number(
    connection: &mut PgConnection,
    doc_type: &str,
    year: i32,
    default_prefix: &str,
) -> Result<(String, i32), ApiError> {
    sqlx::query(
        "INSERT INTO document_series (doc_type, year, prefix) VALUES ($1, $2, $3)
         ON CONFLICT (doc_type, year) DO NOTHING",
    )
    .bind(doc_type)
    .bind(year)
    .bind(default_prefix)
    .execute(&mut *connection)
    .await?;
    let next: (String, i32) = sqlx::query_as(
        "UPDATE document_series SET last_number = last_number + 1
          WHERE doc_type = $1 AND year = $2
         RETURNING prefix, last_number",
    )
    .bind(doc_type)
    .bind(year)
    .fetch_one(&mut *connection)
    .await?;
    Ok(next)
}
