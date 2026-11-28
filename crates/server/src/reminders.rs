//! Vade hatırlatmaları (Faz 5 3.1): `GET /api/v1/reminders`, `POST /api/v1/reminders/log`.
//!
//! Hatırlatmalar program içinde gösterilir (yönetici ve çalışan); müşteriye kendiliğinden mesaj
//! gitmez, kullanıcı hazır metinle elle ulaşır. Kural firma ayarıdır (`company_settings`):
//! alacağın vadesine kaç gün kala, vadesi geçince kaç günde bir; çekin vadesine kaç gün kala;
//! tekrarlayan giderin gününe kaç gün kala.
//!
//! Her kaynak ayrı bir işlevle aday kalemleri ve hatırlatma günlerini (`Cadence`) verir:
//! [`receivables`], [`cheques`] ve [`crate::recurring_expenses::reminders`]. Kalemin o gün
//! gösterilip gösterilmeyeceğine son kaydına (`reminder_log`) bakılarak ortak karar verilir.
//! Yeni bir kaynak (ör. kredi taksitleri) `ReminderKind`'a bir değer, bir kaynak işlevi,
//! [`candidates`] içinde bir satır ve [`cadence`] ile [`source_exists`] içinde birer kolla
//! eklenir.

use std::collections::HashMap;

use axum::extract::{Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, DocumentKind, PaymentDirection, Reminder, ReminderAction, ReminderKind,
    ReminderLogEntry, ReminderLogInput, ReminderRules, Reminders,
};
use dirhem_domain::reminders::Cadence;
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::cash::currency_of;
use crate::error::{ApiError, ApiJson};
use crate::{AppState, input, payments, recurring_expenses};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/reminders", get(list))
        .route("/api/v1/reminders/log", post(log))
}

// ---------------------------------------------------------------------------
// Kural (firma ayarı)
// ---------------------------------------------------------------------------

/// Hatırlatma kuralı; firma ayarları hiç kaydedilmediyse varsayılanlar.
pub async fn rules(connection: &mut PgConnection) -> Result<ReminderRules, ApiError> {
    let row: Option<(i32, i32, i32, i32)> = sqlx::query_as(
        "SELECT receivable_reminder_days, overdue_repeat_days, cheque_reminder_days,
                recurring_reminder_days
           FROM company_settings",
    )
    .fetch_optional(connection)
    .await?;
    let Some((receivable, repeat, cheque, recurring)) = row else {
        return Ok(ReminderRules::default());
    };
    let day = |value: i32| {
        u32::try_from(value)
            .map_err(|_| ApiError::internal("firma ayarları: geçersiz hatırlatma günü"))
    };
    Ok(ReminderRules {
        receivable_days_before: day(receivable)?,
        overdue_repeat_days: day(repeat)?,
        cheque_days_before: day(cheque)?,
        recurring_days_before: day(recurring)?,
    })
}

/// Firma ayarları kaydedilirken kuralın denetimi.
pub fn check_rules(errors: &mut input::Errors, rules: &ReminderRules) {
    for (field, value) in [
        ("receivable_days_before", rules.receivable_days_before),
        ("overdue_repeat_days", rules.overdue_repeat_days),
        ("cheque_days_before", rules.cheque_days_before),
        ("recurring_days_before", rules.recurring_days_before),
    ] {
        if value > 365 {
            errors.add(field, "Gün sayısı 0 ile 365 arasında olmalı.");
        }
    }
}

/// Kuralı firma ayarlarının satırına yazar (satır aynı işlemde açılmış olmalı).
pub async fn save_rules(
    connection: &mut PgConnection,
    rules: &ReminderRules,
) -> Result<(), ApiError> {
    let day = |value: u32| i32::try_from(value).unwrap_or(i32::MAX);
    sqlx::query(
        "UPDATE company_settings
            SET receivable_reminder_days = $1, overdue_repeat_days = $2,
                cheque_reminder_days = $3, recurring_reminder_days = $4",
    )
    .bind(day(rules.receivable_days_before))
    .bind(day(rules.overdue_repeat_days))
    .bind(day(rules.cheque_days_before))
    .bind(day(rules.recurring_days_before))
    .execute(connection)
    .await?;
    Ok(())
}

/// Kaynağın hatırlatma günleri. `item_date` alacak ve çekte vade, giderde dönemin ilk günüdür
/// (giderin kendi günü kaynak işlevinde hesaplanır; kayıt anında yalnızca "tekrar yok" gerekir).
pub fn cadence(kind: ReminderKind, item_date: Date, rules: &ReminderRules) -> Cadence {
    match kind {
        ReminderKind::Receivable => Cadence::Due {
            due: item_date,
            before: rules.receivable_days_before,
            every: rules.overdue_repeat_days,
        },
        ReminderKind::Cheque => Cadence::Due {
            due: item_date,
            before: rules.cheque_days_before,
            every: rules.overdue_repeat_days,
        },
        ReminderKind::RecurringExpense => Cadence::Once { from: item_date },
        // Kredi taksiti alacak kuralıyla: vadeye N gün kala, sonra tekrar.
        ReminderKind::LoanInstallment => Cadence::Due {
            due: item_date,
            before: rules.receivable_days_before,
            every: rules.overdue_repeat_days,
        },
    }
}

// ---------------------------------------------------------------------------
// Kaynaklar
// ---------------------------------------------------------------------------

/// Hatırlatılabilecek kalem ve hatırlatma günleri. `reminder.last` burada boştur.
pub struct Candidate {
    pub reminder: Reminder,
    pub cadence: Cadence,
}

pub fn days_between(from: Date, to: Date) -> i32 {
    i32::try_from((to - from).whole_days()).unwrap_or(i32::MAX)
}

/// Bütün kaynakların aday kalemleri.
async fn candidates(
    connection: &mut PgConnection,
    date: Date,
    rules: &ReminderRules,
) -> Result<Vec<Candidate>, ApiError> {
    let mut all = receivables(connection, date, rules).await?;
    all.extend(cheques(connection, date, rules).await?);
    all.extend(recurring_expenses::reminders(connection, date, rules).await?);
    Ok(all)
}

/// Müşterilerin açık faturaları ve geçişte devralınan açık alacaklar.
pub async fn receivables(
    connection: &mut PgConnection,
    date: Date,
    rules: &ReminderRules,
) -> Result<Vec<Candidate>, ApiError> {
    let documents =
        payments::open_documents(connection, PaymentDirection::In, None, None, false).await?;
    let party_ids: Vec<Uuid> = documents.iter().map(|d| d.party_id).collect();
    let phones: HashMap<Uuid, Option<String>> = sqlx::query_as::<_, (Uuid, Option<String>)>(
        "SELECT id, phone FROM parties WHERE id = ANY($1)",
    )
    .bind(&party_ids)
    .fetch_all(&mut *connection)
    .await?
    .into_iter()
    .collect();
    Ok(documents
        .into_iter()
        .map(|d| {
            // Numarasız açılış kaleminin numarası "Açılış" diye gelir; mesajda tarihiyle anılır.
            let document_no = (d.kind != DocumentKind::Opening || d.document_no != "Açılış")
                .then(|| d.document_no.clone());
            let title = match (d.kind, &document_no) {
                (DocumentKind::Opening, Some(no)) => format!("Açılış kalemi {no}"),
                (DocumentKind::Opening, None) => "Açılış kalemi".to_owned(),
                _ => format!("Fatura {}", d.document_no),
            };
            Candidate {
                cadence: cadence(ReminderKind::Receivable, d.due_date, rules),
                reminder: Reminder {
                    kind: ReminderKind::Receivable,
                    source_id: d.id,
                    item_date: d.due_date,
                    due_date: d.due_date,
                    days_left: days_between(date, d.due_date),
                    title,
                    document_kind: Some(d.kind),
                    document_no,
                    document_date: Some(d.document_date),
                    party_id: Some(d.party_id),
                    phone: phones.get(&d.party_id).cloned().flatten(),
                    party_name: Some(d.party_name),
                    currency: d.currency,
                    amount: d.open.original.amount(),
                    period: None,
                    last: None,
                },
            }
        })
        .collect())
}

/// Portföydeki alınan çekler (kesinleşmiş tahsilatla alınmış).
pub async fn cheques(
    connection: &mut PgConnection,
    date: Date,
    rules: &ReminderRules,
) -> Result<Vec<Candidate>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        String,
        Uuid,
        String,
        Option<String>,
        Date,
        String,
        Decimal,
    )> = sqlx::query_as(
        "SELECT c.id, c.cheque_no, c.bank_name, c.party_id, p.name, p.phone, c.due_date,
                c.currency, c.amount
           FROM cheques c
           JOIN parties p ON p.id = c.party_id
           JOIN payments pay ON pay.cheque_id = c.id AND pay.direction = 'in'
          WHERE pay.status = 'posted' AND c.status = 'portfolio'",
    )
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(
            |(id, cheque_no, bank_name, party_id, party_name, phone, due, currency, amount)| {
                Ok(Candidate {
                    cadence: cadence(ReminderKind::Cheque, due, rules),
                    reminder: Reminder {
                        kind: ReminderKind::Cheque,
                        source_id: id,
                        item_date: due,
                        due_date: due,
                        days_left: days_between(date, due),
                        title: format!("Çek {cheque_no} · {bank_name}"),
                        document_kind: None,
                        document_no: Some(cheque_no),
                        document_date: None,
                        party_id: Some(party_id),
                        party_name: Some(party_name),
                        phone,
                        currency: currency_of(&currency)?,
                        amount,
                        period: None,
                        last: None,
                    },
                })
            },
        )
        .collect()
}

/// Kredilerin ödenmemiş taksitleri (`loans::due_installments`); vadesine kural kadar gün kalanlar
/// ve geçmişler. Alacaklı banka "cari" adı olarak görünür; müşteriye ulaşma düğmeleri yoktur.
pub async fn loan_installments(
    db: &sqlx::PgPool,
    date: Date,
    rules: &ReminderRules,
) -> Result<Vec<Candidate>, ApiError> {
    let until = date
        .checked_add(time::Duration::days(i64::from(
            rules.receivable_days_before,
        )))
        .unwrap_or(date);
    let due = crate::loans::due_installments(db, until).await?;
    Ok(due
        .into_iter()
        .map(|d| Candidate {
            cadence: cadence(ReminderKind::LoanInstallment, d.due_date, rules),
            reminder: Reminder {
                kind: ReminderKind::LoanInstallment,
                source_id: d.installment_id,
                item_date: d.due_date,
                due_date: d.due_date,
                days_left: days_between(date, d.due_date),
                title: format!("Kredi {} · {}. taksit", d.loan_name, d.seq),
                document_kind: None,
                document_no: None,
                document_date: None,
                party_id: None,
                party_name: Some(d.lender_name),
                phone: None,
                currency: d.currency,
                amount: d.total,
                period: None,
                last: None,
            },
        })
        .collect())
}

/// Kaynak kalem var mı (kayıt atılmadan önce).
async fn source_exists(
    connection: &mut PgConnection,
    kind: ReminderKind,
    id: Uuid,
) -> Result<bool, ApiError> {
    let query = match kind {
        ReminderKind::Receivable => {
            "SELECT EXISTS (SELECT 1 FROM sales_invoices WHERE id = $1)
                 OR EXISTS (SELECT 1 FROM opening_items WHERE id = $1 AND direction = 'receivable')"
        }
        ReminderKind::Cheque => "SELECT EXISTS (SELECT 1 FROM cheques WHERE id = $1)",
        ReminderKind::RecurringExpense => {
            "SELECT EXISTS (SELECT 1 FROM recurring_expenses WHERE id = $1)"
        }
        ReminderKind::LoanInstallment => {
            "SELECT EXISTS (SELECT 1 FROM loan_installments WHERE id = $1)"
        }
    };
    Ok(sqlx::query_scalar(query)
        .bind(id)
        .fetch_one(connection)
        .await?)
}

// ---------------------------------------------------------------------------
// Kayıtlar
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct LogRow {
    id: Uuid,
    kind: String,
    source_id: Uuid,
    item_date: Date,
    action: String,
    note: Option<String>,
    next_on: Option<Date>,
    user_name: String,
    at: String,
}

macro_rules! log_select {
    () => {
        "SELECT l.id, l.kind, l.source_id, l.item_date, l.action, l.note, l.next_on,
                u.display_name AS user_name,
                to_char(l.created_at AT TIME ZONE
                            coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI') AS at
           FROM reminder_log l
           JOIN users u ON u.id = l.created_by"
    };
}

fn entry(row: LogRow) -> Result<ReminderLogEntry, ApiError> {
    Ok(ReminderLogEntry {
        id: row.id,
        action: ReminderAction::from_db(&row.action).ok_or_else(|| {
            ApiError::internal(format!("bilinmeyen hatırlatma işi: {}", row.action))
        })?,
        note: row.note,
        next_on: row.next_on,
        user_name: row.user_name,
        at: row.at,
    })
}

/// Kalemlerin son kayıtları: (tür, kaynak, gün) → kayıt.
async fn last_entries(
    connection: &mut PgConnection,
    sources: &[Uuid],
) -> Result<HashMap<(String, Uuid, Date), ReminderLogEntry>, ApiError> {
    // Kalemin kayıtları yeniden eskiye; ilk görülen sonuncusudur.
    let rows: Vec<LogRow> = sqlx::query_as(concat!(
        log_select!(),
        " WHERE l.source_id = ANY($1)
          ORDER BY l.kind, l.source_id, l.item_date, l.created_at DESC, l.id DESC"
    ))
    .bind(sources)
    .fetch_all(connection)
    .await?;
    let mut last = HashMap::new();
    for row in rows {
        let key = (row.kind.clone(), row.source_id, row.item_date);
        if let std::collections::hash_map::Entry::Vacant(slot) = last.entry(key) {
            slot.insert(entry(row)?);
        }
    }
    Ok(last)
}

#[derive(Deserialize)]
struct ListQuery {
    /// Bu günün hatırlatmaları (`YYYY-MM-DD`); boşsa bugün.
    date: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Reminders>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let date = match query.date.as_deref().map(str::trim) {
        None | Some("") => payments::today(&mut connection).await?,
        Some(text) => input::parse_iso_date(text)
            .ok_or_else(|| ApiError::field("date", "Tarih YYYY-AA-GG biçiminde olmalı."))?,
    };
    let rules = rules(&mut connection).await?;
    let mut candidates = candidates(&mut connection, date, &rules).await?;
    // Krediler maliyet iznindedir (`server::loans`); taksitleri de yalnızca o izin görür.
    if user.can(dirhem_api_types::Permission::CostView) {
        candidates.extend(loan_installments(&state.db, date, &rules).await?);
    }
    let sources: Vec<Uuid> = candidates.iter().map(|c| c.reminder.source_id).collect();
    let mut last = last_entries(&mut connection, &sources).await?;
    let mut today = Vec::new();
    let mut later = Vec::new();
    for Candidate {
        mut reminder,
        cadence,
    } in candidates
    {
        reminder.last = last.remove(&(
            reminder.kind.as_str().to_owned(),
            reminder.source_id,
            reminder.item_date,
        ));
        let next = reminder.last.as_ref().map(|entry| entry.next_on);
        if cadence.shows_on(date, next) {
            today.push(reminder);
        } else if next.flatten().is_some_and(|next| next > date) {
            later.push(reminder);
        }
    }
    let order = |r: &Reminder| {
        (
            r.due_date,
            r.kind,
            r.party_name.clone().unwrap_or_default(),
            r.title.clone(),
        )
    };
    today.sort_by_key(order);
    later.sort_by_key(|r| {
        (
            r.last.as_ref().and_then(|l| l.next_on),
            r.due_date,
            r.title.clone(),
        )
    });
    Ok(Json(Reminders { date, today, later }))
}

/// Hatırlatıldı, ertelendi ya da atlandı kaydı. Aynı kimlikle tekrar gelen istek ikinci kayıt
/// açmaz. Hatırlatılan kalem kuraldaki sonraki güne, ertelenen seçilen güne kadar listeden
/// düşer; atlanan bir daha görünmez.
async fn log(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<ReminderLogInput>,
) -> Result<(StatusCode, Json<ReminderLogEntry>), ApiError> {
    if input.kind == ReminderKind::LoanInstallment {
        crate::authz::require(&user, dirhem_api_types::Permission::CostView)?;
    }
    let note = input::optional(input.note.clone());
    let mut errors = input::Errors::default();
    errors.max_len_opt("note", note.as_ref(), "Not", 500);
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let existing: Option<LogRow> = sqlx::query_as(concat!(log_select!(), " WHERE l.id = $1"))
        .bind(input.id)
        .fetch_optional(&mut *tx)
        .await?;
    if let Some(row) = existing {
        return Ok((StatusCode::OK, Json(entry(row)?)));
    }
    let today = payments::today(&mut tx).await?;
    let next_on = match input.action {
        ReminderAction::Reminded => {
            let rules = rules(&mut tx).await?;
            cadence(input.kind, input.item_date, &rules).next_after(today)
        }
        ReminderAction::Snoozed => match input.snooze_until {
            Some(until) if until >= today => Some(until),
            Some(_) => {
                return Err(ApiError::field(
                    "snooze_until",
                    "Ertelenen gün bugün ya da sonrası olmalı.",
                ));
            }
            None => {
                return Err(ApiError::field(
                    "snooze_until",
                    "Hatırlatmanın yeniden görüneceği günü seçin.",
                ));
            }
        },
        ReminderAction::Skipped => None,
    };
    if !source_exists(&mut tx, input.kind, input.source_id).await? {
        return Err(ApiError::field(
            "source_id",
            "Hatırlatılacak kalem bulunamadı.",
        ));
    }
    sqlx::query(
        "INSERT INTO reminder_log (id, kind, source_id, item_date, action, note, next_on, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8)",
    )
    .bind(input.id)
    .bind(input.kind.as_str())
    .bind(input.source_id)
    .bind(input.item_date)
    .bind(input.action.as_str())
    .bind(&note)
    .bind(next_on)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    let row: LogRow = sqlx::query_as(concat!(log_select!(), " WHERE l.id = $1"))
        .bind(input.id)
        .fetch_one(&mut *tx)
        .await?;
    tx.commit().await?;
    Ok((StatusCode::CREATED, Json(entry(row)?)))
}
