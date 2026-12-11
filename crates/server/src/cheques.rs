//! Müşteriden alınan çekler (PLAN.md 6.3): portföy, bankada tahsil, tedarikçiye ciro,
//! karşılıksız ya da iade.
//!
//! Çek, çekle yapılan tahsilatla (`payments`, yöntem çek) portföye girer ve 101'e kapattığı
//! alacakların defter değeriyle yazılır (`value_try`, `value_eur`). Sonraki her işlem bu değerle
//! 101'den çıkar; kur farkı tahsil ya da ciro günü çıkar. Ciro, çekle yapılan bir tediyedir
//! (tedarikçinin alışlarını kapatır); iptali çeki portföye döndürür.

use axum::extract::{Path, Query, State};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    BounceCheque, Cheque, ChequeInput, ChequeStatus, CollectCheque, CurrentUser, EndorseCheque,
    Payment, PaymentDirection, Permission,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::posting::{ChequeBounce, ChequeCollection, ChequeEndorsement, Post, Settlement};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::payments::{self, AllocationValues};
use crate::{AppState, audit, authz, input, ledger, rates};

/// Tahsil ve karşılıksız fişlerinin kaynağı; kaynak kimliği çekin kimliği.
pub const SOURCE: &str = "cheque";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/cheques", get(list))
        .route("/api/v1/cheques/{id}", get(one))
        .route("/api/v1/cheques/{id}/collect", post(collect))
        .route("/api/v1/cheques/{id}/endorse", post(endorse))
        .route("/api/v1/cheques/{id}/bounce", post(bounce))
}

fn status_text(status: ChequeStatus) -> &'static str {
    match status {
        ChequeStatus::Portfolio => "portfolio",
        ChequeStatus::Collected => "collected",
        ChequeStatus::Endorsed => "endorsed",
        ChequeStatus::Bounced => "bounced",
        ChequeStatus::Returned => "returned",
    }
}

fn status_of(text: &str) -> Result<ChequeStatus, ApiError> {
    match text {
        "portfolio" => Ok(ChequeStatus::Portfolio),
        "collected" => Ok(ChequeStatus::Collected),
        "endorsed" => Ok(ChequeStatus::Endorsed),
        "bounced" => Ok(ChequeStatus::Bounced),
        "returned" => Ok(ChequeStatus::Returned),
        other => Err(ApiError::internal(format!(
            "bilinmeyen çek durumu: {other}"
        ))),
    }
}

#[derive(sqlx::FromRow)]
struct ChequeRow {
    id: Uuid,
    party_id: Uuid,
    party_name: String,
    cheque_no: String,
    bank_name: String,
    drawer: Option<String>,
    due_date: Date,
    days_to_due: i32,
    currency: String,
    amount: Decimal,
    status: String,
    status_date: Date,
    collected_into_id: Option<Uuid>,
    endorsed_to_id: Option<Uuid>,
    endorsed_to_name: Option<String>,
    value_try: Option<Decimal>,
    value_eur: Option<Decimal>,
    payment_id: Option<Uuid>,
    notes: Option<String>,
}

macro_rules! cheque_select {
    () => {
        "SELECT c.id, c.party_id, p.name AS party_name, c.cheque_no, c.bank_name, c.drawer,
                c.due_date,
                c.due_date - (now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings),
                                                          'Europe/Nicosia'))::date AS days_to_due,
                c.currency, c.amount, c.status, c.status_date, c.collected_into_id,
                c.endorsed_to_id, e.name AS endorsed_to_name, c.value_try, c.value_eur,
                pay.id AS payment_id, c.notes
           FROM cheques c
           JOIN parties p ON p.id = c.party_id
           LEFT JOIN parties e ON e.id = c.endorsed_to_id
           LEFT JOIN payments pay ON pay.cheque_id = c.id AND pay.direction = 'in'"
    };
}

impl TryFrom<ChequeRow> for Cheque {
    type Error = ApiError;

    fn try_from(row: ChequeRow) -> Result<Self, Self::Error> {
        Ok(Cheque {
            id: row.id,
            party_id: row.party_id,
            party_name: row.party_name,
            cheque_no: row.cheque_no,
            bank_name: row.bank_name,
            drawer: row.drawer,
            due_date: row.due_date,
            days_to_due: row.days_to_due,
            currency: payments::currency_of(&row.currency)?,
            amount: row.amount,
            status: status_of(&row.status)?,
            status_date: row.status_date,
            collected_into_id: row.collected_into_id,
            endorsed_to_id: row.endorsed_to_id,
            endorsed_to_name: row.endorsed_to_name,
            value_try: row.value_try,
            value_eur: row.value_eur,
            payment_id: row.payment_id,
            notes: row.notes,
        })
    }
}

pub async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<Cheque>, ApiError> {
    let row: Option<ChequeRow> = sqlx::query_as(concat!(cheque_select!(), " WHERE c.id = $1"))
        .bind(id)
        .fetch_optional(connection)
        .await?;
    row.map(Cheque::try_from).transpose()
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<Cheque>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::cheque)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    status: Option<ChequeStatus>,
    party_id: Option<Uuid>,
    /// Bu tarihe kadar vadesi gelenler (dahil): vadesi yaklaşan çekler.
    due_before: Option<String>,
}

/// Çekler, vade sırasıyla. Taslak tahsilattaki çek listelenmez.
async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Cheque>>, ApiError> {
    let due_before =
        match query.due_before.as_deref().map(str::trim) {
            None | Some("") => None,
            Some(text) => Some(input::parse_iso_date(text).ok_or_else(|| {
                ApiError::field("due_before", "Tarih YYYY-AA-GG biçiminde olmalı.")
            })?),
        };
    let rows: Vec<ChequeRow> = sqlx::query_as(concat!(
        cheque_select!(),
        " WHERE pay.status IN ('posted', 'cancelled')
            AND ($1::text IS NULL OR c.status = $1)
            AND ($2::uuid IS NULL OR c.party_id = $2)
            AND ($3::date IS NULL OR c.due_date <= $3)
          ORDER BY c.due_date, c.bank_name, c.cheque_no
          LIMIT 1000"
    ))
    .bind(query.status.map(status_text))
    .bind(query.party_id)
    .bind(due_before)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(Cheque::try_from)
        .collect::<Result<_, _>>()
        .map(Json)
}

/// Taslak tahsilatın çek kartını açar ya da günceller; kimliğini döndürür.
#[allow(clippy::too_many_arguments)]
pub async fn save_draft_cheque(
    connection: &mut PgConnection,
    user: &CurrentUser,
    existing: Option<Uuid>,
    party_id: Uuid,
    date: Date,
    currency: Currency,
    amount: Decimal,
    cheque: &ChequeInput,
) -> Result<Uuid, ApiError> {
    let id = existing.unwrap_or_else(Uuid::now_v7);
    let written = sqlx::query(
        "INSERT INTO cheques (id, party_id, cheque_no, bank_name, drawer, due_date, currency,
                             amount, status, status_date, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, 'portfolio', $9, $10)
         ON CONFLICT (id) DO UPDATE
            SET party_id = $2, cheque_no = $3, bank_name = $4, drawer = $5, due_date = $6,
                currency = $7, amount = $8, status_date = $9",
    )
    .bind(id)
    .bind(party_id)
    .bind(&cheque.cheque_no)
    .bind(&cheque.bank_name)
    .bind(&cheque.drawer)
    .bind(cheque.due_date)
    .bind(currency.code())
    .bind(amount)
    .bind(date)
    .bind(user.id)
    .execute(&mut *connection)
    .await;
    match written {
        Err(sqlx::Error::Database(error)) if error.is_unique_violation() => Err(ApiError::field(
            "cheque.cheque_no",
            "Bu bankanın bu numaralı çeki zaten kayıtlı.",
        )),
        other => {
            other?;
            Ok(id)
        }
    }
}

/// Çeki kilitler; portföyde ve tahsilatı kesinleşmiş olmasını ister. Çekin 101'deki değerini
/// döndürür.
async fn portfolio_cheque(
    connection: &mut PgConnection,
    id: Uuid,
) -> Result<(Cheque, Amounts), ApiError> {
    sqlx::query("SELECT id FROM cheques WHERE id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *connection)
        .await?;
    let cheque = load(connection, id)
        .await?
        .ok_or_else(crate::error::missing::cheque)?;
    let value = cheque_value(&cheque)?;
    Ok((cheque, value))
}

fn cheque_value(cheque: &Cheque) -> Result<Amounts, ApiError> {
    let (Some(value_try), Some(value_eur)) = (cheque.value_try, cheque.value_eur) else {
        return Err(ApiError::Conflict(
            "Çekin tahsilatı henüz kesinleşmemiş.".to_owned(),
        ));
    };
    Ok(Amounts {
        original: payments::money(cheque.amount, cheque.currency)?,
        try_amount: payments::money(value_try, Currency::Try)?,
        eur_amount: payments::money(value_eur, Currency::Eur)?,
    })
}

fn not_in_portfolio(cheque: &Cheque) -> ApiError {
    ApiError::Conflict(format!(
        "Çek portföyde değil ({}).",
        match cheque.status {
            ChequeStatus::Portfolio => "portföyde",
            ChequeStatus::Collected => "tahsil edildi",
            ChequeStatus::Endorsed => "ciro edildi",
            ChequeStatus::Bounced => "karşılıksız",
            ChequeStatus::Returned => "iade edildi",
        }
    ))
}

fn cheque_label(cheque: &Cheque) -> String {
    format!(
        "{} {} · {} · {} {}",
        cheque.bank_name,
        cheque.cheque_no,
        cheque.party_name,
        format::decimal(cheque.amount, 2),
        cheque.currency
    )
}

/// Çekin bankada tahsili: kasa/banka (tahsil günü kuruyla) / 101 (çekin değeriyle), fark kur
/// farkı.
async fn collect(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<CollectCheque>,
) -> Result<Json<Cheque>, ApiError> {
    let mut tx = state.db.begin().await?;
    let (cheque, value) = portfolio_cheque(&mut tx, id).await?;
    if cheque.status == ChequeStatus::Collected
        && cheque.collected_into_id == Some(request.money_account_id)
    {
        return Ok(Json(cheque));
    }
    if cheque.status != ChequeStatus::Portfolio {
        return Err(not_in_portfolio(&cheque));
    }
    let account: Option<(String, bool)> =
        sqlx::query_as("SELECT currency, is_active FROM money_accounts WHERE id = $1")
            .bind(request.money_account_id)
            .fetch_optional(&mut *tx)
            .await?;
    match account {
        Some((currency, true)) if currency == cheque.currency.code() => {}
        Some((currency, true)) => {
            return Err(ApiError::field(
                "money_account_id",
                &format!("Çek {}; hesap {currency}.", cheque.currency),
            ));
        }
        _ => {
            return Err(ApiError::field(
                "money_account_id",
                "Etkin bir kasa ya da banka hesabı seçin.",
            ));
        }
    }
    payments::ensure_open_period(&state.db, request.date).await?;
    let (rates, ..) = rates::document_rates(&state.db, request.date, cheque.currency).await?;
    let entry = ChequeCollection {
        money_account_id: request.money_account_id,
        cheque_value: value,
        rates,
    }
    .post()
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let label = cheque_label(&cheque);
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: request.date,
            description: &format!("Çek tahsili: {label}"),
            source_type: SOURCE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    sqlx::query(
        "UPDATE cheques SET status = 'collected', collected_into_id = $2, status_date = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(request.money_account_id)
    .bind(request.date)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "collect",
            entity_type: SOURCE,
            entity_id: Some(id),
            summary: format!("Çek tahsil edildi: {label}"),
            changes: None,
        },
    )
    .await?;
    let updated = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::cheque)?;
    tx.commit().await?;
    Ok(Json(updated))
}

/// Çekin tedarikçiye cirosu: çekle yapılan bir tediye (320 / 101). Tedarikçinin alışlarını
/// kapatabilir; kapanmayan kısım tedarikçide avans olarak kalır.
async fn endorse(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<EndorseCheque>,
) -> Result<Json<Payment>, ApiError> {
    let mut tx = state.db.begin().await?;
    if let Some(existing) = payments::load(&mut tx, request.payment_id).await? {
        if existing.cheque.as_ref().is_some_and(|c| c.id == id) {
            return Ok(Json(existing));
        }
        return Err(ApiError::Conflict(
            "Bu kimlik başka bir ödemede.".to_owned(),
        ));
    }
    let (cheque, value) = portfolio_cheque(&mut tx, id).await?;
    if cheque.status != ChequeStatus::Portfolio {
        return Err(not_in_portfolio(&cheque));
    }
    let supplier: Option<(String, bool)> =
        sqlx::query_as("SELECT name, is_supplier AND is_active FROM parties WHERE id = $1")
            .bind(request.supplier_id)
            .fetch_optional(&mut *tx)
            .await?;
    let supplier_name = match supplier {
        Some((name, true)) => name,
        _ => {
            return Err(ApiError::field("supplier_id", "Etkin bir tedarikçi seçin."));
        }
    };
    payments::ensure_open_period(&state.db, request.date).await?;

    let mut errors = input::Errors::default();
    if let Some(rate) = request.conversion_rate
        && rate <= Decimal::ZERO
    {
        errors.add("conversion_rate", "Çevirme kuru sıfırdan büyük olmalı.");
    }
    let other = payments::documents_currency(
        &mut tx,
        PaymentDirection::Out,
        &request.allocations,
        cheque.currency,
    )
    .await?;
    let conversion = payments::conversion_for(
        &mut errors,
        request.conversion_rate,
        &request.allocations,
        other,
        cheque.currency,
    );
    let checked = payments::check_allocations(
        &mut tx,
        &mut errors,
        PaymentDirection::Out,
        request.supplier_id,
        cheque.currency,
        conversion,
        &request.allocations,
        true,
    )
    .await?;
    let used: Decimal = checked.iter().map(|(_, _, paid)| paid.amount()).sum();
    if used > cheque.amount {
        errors.add("allocations", "Eşlenen tutar çeki aşıyor.");
    }
    errors.finish()?;

    let (rates, rate_try, eur_rate_try) =
        rates::document_rates(&state.db, request.date, cheque.currency).await?;
    let entry = ChequeEndorsement {
        supplier_id: request.supplier_id,
        cheque_value: value,
        rates,
        settlements: checked
            .iter()
            .map(|(document, settled, _)| Settlement {
                open: document.open,
                settled: *settled,
            })
            .collect(),
        conversion,
    }
    .post()
    .map_err(|e| ApiError::internal(e.to_string()))?;

    let payment_id = request.payment_id;
    let payment_no =
        payments::next_payment_no(&mut tx, PaymentDirection::Out, request.date).await?;
    sqlx::query(
        "INSERT INTO payments (id, status, payment_no, direction, party_id, payment_date, method,
                               cheque_id, currency, amount, conversion_rate, rate_try, eur_rate_try,
                               amount_try, amount_eur, created_by, posted_at, posted_by)
         VALUES ($1, 'posted', $2, 'out', $3, $4, 'cheque', $5, $6, $7, $8, $9, $10, $11, $12, $13,
                 now(), $13)",
    )
    .bind(payment_id)
    .bind(&payment_no)
    .bind(request.supplier_id)
    .bind(request.date)
    .bind(id)
    .bind(cheque.currency.code())
    .bind(cheque.amount)
    .bind(request.conversion_rate)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(value.try_amount.amount())
    .bind(value.eur_amount.amount())
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    for ((document, settled, paid), allocation) in checked.iter().zip(&request.allocations) {
        let allocation_id = payments::insert_allocation(
            &mut tx,
            &user,
            payment_id,
            document,
            *settled,
            *paid,
            allocation.id,
        )
        .await?;
        let values = AllocationValues {
            settled: document
                .open
                .portion(*settled)
                .map_err(|e| ApiError::internal(e.to_string()))?,
            paid: rates
                .amounts(*paid)
                .map_err(|e| ApiError::internal(e.to_string()))?,
        };
        payments::store_values(&mut tx, allocation_id, PaymentDirection::Out, values).await?;
    }
    let label = cheque_label(&cheque);
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: request.date,
            description: &format!("Çek cirosu {payment_no}: {label} → {supplier_name}"),
            source_type: payments::DOC_TYPE,
            source_id: payment_id,
        },
        &entry,
    )
    .await?;
    sqlx::query(
        "UPDATE cheques SET status = 'endorsed', endorsed_to_id = $2, status_date = $3
          WHERE id = $1",
    )
    .bind(id)
    .bind(request.supplier_id)
    .bind(request.date)
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "endorse",
            entity_type: SOURCE,
            entity_id: Some(id),
            summary: format!("Çek ciro edildi ({payment_no}): {label} → {supplier_name}"),
            changes: None,
        },
    )
    .await?;
    let payment = payments::load(&mut tx, payment_id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    tx.commit().await?;
    Ok(Json(payment))
}

/// Karşılıksız çıkan ya da müşteriye iade edilen çek: 120 / 101 (çekin değeriyle).
/// Müşterinin borcu geri açılır: çekin kapattığı faturalar yeniden açık olur, çekle yapılan
/// tahsilat iptal edilmiş sayılır (fişi bu kayıtla dengelenir).
async fn bounce(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<BounceCheque>,
) -> Result<Json<Cheque>, ApiError> {
    // Tahsilatı geri alan bir düzeltmedir: iptal izni ister.
    authz::require(&user, Permission::InvoiceCancel)?;
    let reason = request.reason.trim().to_owned();
    let mut errors = input::Errors::default();
    errors.required("reason", &reason, "Neden", 500);
    errors.finish()?;
    let mut tx = state.db.begin().await?;
    let (cheque, value) = portfolio_cheque(&mut tx, id).await?;
    let target = if request.returned {
        ChequeStatus::Returned
    } else {
        ChequeStatus::Bounced
    };
    if cheque.status == target {
        return Ok(Json(cheque));
    }
    if cheque.status != ChequeStatus::Portfolio {
        return Err(not_in_portfolio(&cheque));
    }
    payments::ensure_open_period(&state.db, request.date).await?;
    let payment_id = cheque
        .payment_id
        .ok_or_else(|| ApiError::internal("çekin tahsilatı yok"))?;
    sqlx::query("SELECT id FROM payments WHERE id = $1 FOR UPDATE")
        .bind(payment_id)
        .execute(&mut *tx)
        .await?;
    let payment = payments::load(&mut tx, payment_id)
        .await?
        .ok_or_else(crate::error::missing::payment)?;
    let what = if request.returned {
        "Çek iade edildi"
    } else {
        "Çek karşılıksız"
    };
    payments::unwind_allocations(&mut tx, &user, &payment, &format!("{what}: {reason}")).await?;
    let entry = ChequeBounce {
        customer_id: cheque.party_id,
        cheque_value: value,
    }
    .post()
    .map_err(|e| ApiError::internal(e.to_string()))?;
    let label = cheque_label(&cheque);
    ledger::write(
        &mut tx,
        &user,
        ledger::Header {
            date: request.date,
            description: &format!("{what}: {label}"),
            source_type: SOURCE,
            source_id: id,
        },
        &entry,
    )
    .await?;
    sqlx::query(
        "UPDATE payments
            SET status = 'cancelled', cancelled_at = now(), cancelled_by = $2, cancel_reason = $3
          WHERE id = $1",
    )
    .bind(payment_id)
    .bind(user.id)
    .bind(format!("{what}: {reason}"))
    .execute(&mut *tx)
    .await?;
    sqlx::query(
        "UPDATE cheques SET status = $2, status_date = $3, notes = concat_ws(' · ', notes, $4::text)
          WHERE id = $1",
    )
    .bind(id)
    .bind(status_text(target))
    .bind(request.date)
    .bind(format!("{what}: {reason}"))
    .execute(&mut *tx)
    .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: if request.returned { "return" } else { "bounce" },
            entity_type: SOURCE,
            entity_id: Some(id),
            summary: format!("{what}: {label} · {reason}"),
            changes: None,
        },
    )
    .await?;
    let updated = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::cheque)?;
    tx.commit().await?;
    Ok(Json(updated))
}
