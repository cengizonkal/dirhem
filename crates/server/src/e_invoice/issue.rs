//! e-Fatura kesme, yeniden deneme, iptal ve deneme faturası.
//!
//! En büyük risk: fatura Maliye'de kesilir ama programda kesilmez ya da tersi. Sıra bunu önler
//! (docs/e-fatura-plani.md 4.2): deneme kaydı önce ayrı bir işlemle yazılır; stok ve yevmiye
//! açık bir işlemde hazırlanır; fatura gönderilir; işlem Maliye'nin cevabına göre kesinleşir ya
//! da geri alınır. Program herhangi bir anda kapanırsa kayıt `sending` kalır ve arka plan işi
//! Maliye'ye sorup iki tarafı eşitler ([`settle_open`]).

use axum::extract::State;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CurrentUser, DocumentStatus, EInvoiceAlert, EInvoiceAlerts, EInvoiceEnvironment, EInvoiceInfo,
    EInvoiceOffer, EInvoiceStamp, EInvoiceStatus, EInvoiceTrial, EInvoiceTrialInput,
    PendingApproval, Permission, SalesInvoice,
};
use dirhem_domain::e_invoice::{Number, cancel_until};
use dirhem_domain::format;
use rust_decimal::Decimal;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use super::account::{self, trouble};
use super::client::{Failure, Session};
use super::{document, settings_action, verify_url, wire};
use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, auth, authz, rates, sales};

/// Cihazın saati Maliye'den en çok bu kadar saniye farklı olabilir.
const MAX_SKEW_SECONDS: i64 = 300;

/// Numaranın ya da kodun Maliye'de kayıtlı olduğunu söyleyen hatalar.
const TAKEN: [&str; 3] = [
    "DOGRULAMA_KODU_ZATEN_KULLANILMIS",
    "FATURA_NO_ZATEN_KULLANILMIS",
    "KAYIT_ZATEN_MEVCUT",
];

pub fn routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/e-invoice/alerts", get(alerts))
        .route("/api/v1/e-invoice/trials", get(trials).post(send_trial))
}

// ---------------------------------------------------------------------------
// Gönderim kaydı
// ---------------------------------------------------------------------------

/// Maliye'ye gönderilen (ya da gönderilecek) fatura.
#[derive(Debug, Clone, sqlx::FromRow)]
pub struct Attempt {
    pub code: Uuid,
    pub invoice_id: Uuid,
    pub status: String,
    pub number: String,
    pub payload: sqlx::types::Json<wire::Invoice>,
    pub pending: sqlx::types::Json<Vec<PendingApproval>>,
    pub created_by: Uuid,
    /// İptal başladı, sonucu programa yazılmadı.
    pub cancelling: bool,
}

impl Attempt {
    fn vkn(&self) -> &str {
        self.payload.tedarikci.vkn.as_deref().unwrap_or_default()
    }
}

/// Satış faturasının gerçek ortamdaki canlı gönderimi.
async fn attempt_of(
    connection: &mut PgConnection,
    invoice_id: Uuid,
) -> Result<Option<Attempt>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT code, invoice_id, status, number, payload, pending, created_by,
                cancel_started_at IS NOT NULL AS cancelling
           FROM e_invoices
          WHERE invoice_id = $1 AND environment = 'production' AND status <> 'failed'",
    )
    .bind(invoice_id)
    .fetch_optional(connection)
    .await?)
}

/// Gönderimi yarım kalan taslak değiştirilemez ve silinemez: Maliye'de kesilmiş olabilir.
pub async fn ensure_not_sending(
    connection: &mut PgConnection,
    invoice_id: Uuid,
) -> Result<(), ApiError> {
    if attempt_of(connection, invoice_id).await?.is_some() {
        return Err(ApiError::Conflict(
            "Bu fatura Maliye'ye gönderildi ama sonucu henüz belli değil. Birkaç dakika sonra yeniden deneyin."
                .to_owned(),
        ));
    }
    Ok(())
}

/// Faturanın ekranda görünen e-Fatura bilgisi.
pub async fn info(
    connection: &mut PgConnection,
    invoice_id: Uuid,
    invoice_date: Date,
) -> Result<Option<EInvoiceInfo>, ApiError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(Uuid, String, String, Option<Decimal>, Option<String>, bool)> =
        sqlx::query_as(
            "SELECT code, number, status, stamp_fee, error, ubl IS NOT NULL
               FROM e_invoices
              WHERE invoice_id = $1 AND environment = 'production' AND status <> 'failed'",
        )
        .bind(invoice_id)
        .fetch_optional(connection)
        .await?;
    row.map(|(code, number, status, stamp_fee, error, has_ubl)| {
        Ok(EInvoiceInfo {
            code,
            number,
            status: status_of(&status)?,
            cancel_until: cancel_until(invoice_date),
            verify_url: verify_url(EInvoiceEnvironment::Production, code),
            stamp_fee,
            error,
            has_ubl,
        })
    })
    .transpose()
}

pub fn status_of(text: &str) -> Result<EInvoiceStatus, ApiError> {
    Ok(match text {
        "sending" => EInvoiceStatus::Sending,
        "waiting" => EInvoiceStatus::Waiting,
        "accepted" => EInvoiceStatus::Accepted,
        "refused" => EInvoiceStatus::Refused,
        "cancelled" => EInvoiceStatus::Cancelled,
        other => {
            return Err(ApiError::internal(format!(
                "bilinmeyen e-Fatura durumu: {other}"
            )));
        }
    })
}

/// Gönderim olmadı: numara harcanmaz, nedeni kayıtta kalır.
async fn mark_failed(db: &sqlx::PgPool, code: Uuid, error: &str) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE e_invoices SET status = 'failed', error = $2, next_try_at = NULL WHERE code = $1",
    )
    .bind(code)
    .bind(error)
    .execute(db)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Maliye'nin cevabı
// ---------------------------------------------------------------------------

/// Gönderimin sonucu.
enum Outcome {
    /// Maliye'de kayıtlı.
    Accepted,
    /// Gönderildi, kayıtlı olup olmadığı bilinmiyor.
    Waiting(String),
    /// Kesin olarak kaydedilmedi; yeniden denenebilir.
    NotSent(ApiError),
    /// Kesin olarak reddedildi.
    Refused(ApiError),
}

/// Fatura Maliye'de kayıtlı mı.
enum Found {
    Yes,
    No,
    Unknown(Failure),
}

async fn find(session: &Session, vkn: &str, code: Uuid) -> Found {
    match session.invoice(vkn, code).await {
        Ok(Some(_)) => Found::Yes,
        Ok(None) => Found::No,
        Err(failure) => Found::Unknown(failure),
    }
}

async fn submit(
    state: &AppState,
    environment: EInvoiceEnvironment,
    session: &Session,
    attempt: &Attempt,
) -> Outcome {
    let vkn = attempt.vkn();
    let faults = match session.post_invoice(vkn, &attempt.payload).await {
        Ok(result) if result.basarili => return Outcome::Accepted,
        Ok(result) => result.hatalar,
        Err(failure @ (Failure::Unreachable(_) | Failure::Login)) => {
            return Outcome::NotSent(trouble(&failure));
        }
        Err(Failure::Refused(refusal)) if refusal.status < 500 => {
            let mut faults = refusal.faults;
            faults.insert(
                0,
                wire::Fault {
                    kod: refusal.code,
                    mesaj: refusal.message,
                    ..wire::Fault::default()
                },
            );
            faults
        }
        // Maliye'de hata oldu ya da cevap gelmedi: faturanın kaydedilip kaydedilmediği sorulur.
        Err(failure) => {
            tracing::warn!("e-Fatura {}: {}", attempt.number, failure.detail());
            return match find(session, vkn, attempt.code).await {
                Found::Yes => Outcome::Accepted,
                // Cevap geldiyse istek bitmiştir: kayıt yoksa olmayacaktır. Cevap gelmediyse
                // istek hâlâ işleniyor olabilir.
                Found::No if !matches!(failure, Failure::NoAnswer(_)) => {
                    Outcome::NotSent(trouble(&failure))
                }
                _ => Outcome::Waiting(failure.sentence()),
            };
        }
    };
    if faults
        .iter()
        .any(|fault| TAKEN.contains(&fault.kod.as_str()))
    {
        return match find(session, vkn, attempt.code).await {
            // Önceki denememiz ulaşmış.
            Found::Yes => Outcome::Accepted,
            Found::Unknown(failure) => Outcome::Waiting(failure.sentence()),
            Found::No => Outcome::Refused(number_taken(state, environment, session, attempt).await),
        };
    }
    Outcome::Refused(explain(&faults))
}

/// Numara Maliye'de başka faturada: program sırasını Maliye'deki son numaraya getirir.
async fn number_taken(
    state: &AppState,
    environment: EInvoiceEnvironment,
    session: &Session,
    attempt: &Attempt,
) -> ApiError {
    let last = async {
        let own: Number = attempt.number.parse().ok()?;
        let prefix = format!("{}-{:04}-{}-", own.vkn, own.year, own.branch);
        let last: Number = session
            .last_number(&own.vkn, &prefix)
            .await
            .ok()??
            .parse()
            .ok()?;
        (last.sequence >= own.sequence).then_some(last)
    }
    .await;
    let moved = match &last {
        Some(last) => document::set_floor(&state.db, environment, last)
            .await
            .is_ok(),
        None => false,
    };
    ApiError::Conflict(if moved {
        "Bu numara Maliye'de başka bir faturada kullanılmış. Program sırayı düzeltti; faturayı yeniden kesin."
            .to_owned()
    } else {
        format!(
            "{} numarası Maliye'de başka bir faturada kullanılmış. e-Fatura ayarlarında program için ayrı bir şube açın.",
            attempt.number
        )
    })
}

/// Ret nedenini ve düzeltme yolunu söyler. Ayrım koda göredir; bilinmeyen kodda Maliye'nin
/// kendi metni gösterilir.
fn explain(faults: &[wire::Fault]) -> ApiError {
    let find = |code: &str| faults.iter().find(|fault| fault.kod == code);
    let text = |code: &str| code.to_owned();
    if let Some(fault) = find("YETERSIZ_PUL_BAKIYESI").map(|first| {
        // Tutarlar ayrıntı satırındadır.
        faults
            .iter()
            .find(|fault| fault.parametreler.is_some())
            .unwrap_or(first)
    }) {
        let amount = |name: &str| fault.parameter(name).and_then(|text| text.parse().ok());
        return ApiError::Conflict(stamp_text(amount("gerekli"), amount("mevcut")));
    }
    if faults
        .iter()
        .any(|fault| fault.kod.starts_with("TEDARIKCI_"))
    {
        return ApiError::guided(
            text(
                "Satıcı bilgisi Maliye'deki kayıtla aynı değil. e-Fatura ayarlarında \"Bağlantıyı dene\" düğmesine basın, sonra yeniden kesin.",
            ),
            [settings_action()],
        );
    }
    if find("GECERSIZ_SUBE_KODU").is_some() {
        return ApiError::guided(
            text("Maliye şube kodunu tanımadı. e-Fatura ayarlarında şubeyi yeniden seçin."),
            [settings_action()],
        );
    }
    if find("GECERSIZ_VERGI_KODU").is_some() || find("GECERSIZ_BIRIM_TUR_KODU").is_some() {
        return ApiError::guided(
            text(
                "Maliye KDV ya da birim kodunu tanımadı. e-Fatura ayarlarında kodları yeniden seçin.",
            ),
            [settings_action()],
        );
    }
    let mut messages: Vec<&str> = Vec::new();
    for fault in faults {
        let message = fault.mesaj.trim();
        if !message.is_empty() && !messages.contains(&message) {
            messages.push(message);
        }
    }
    let mut reason = if messages.is_empty() {
        "neden bildirilmedi".to_owned()
    } else {
        messages.join(" ")
    };
    if !reason.ends_with(['.', '!', '?']) {
        reason.push('.');
    }
    ApiError::Conflict(format!("Maliye faturayı reddetti: {reason}"))
}

fn stamp_text(needed: Option<Decimal>, balance: Option<Decimal>) -> String {
    let amounts = match (needed, balance) {
        (Some(needed), Some(balance)) => format!(
            " Gerekli: {} TL, kalan: {} TL.",
            format::decimal(needed, 2),
            format::decimal(balance, 2)
        ),
        _ => String::new(),
    };
    format!(
        "Pul bakiyesi yetmiyor.{amounts} Maliye'nin e-Fatura sitesinden pul alın, sonra yeniden kesin."
    )
}

/// Hatanın kayda yazılan cümlesi.
fn sentence_of(error: &ApiError) -> String {
    match error {
        ApiError::Validation(errors) => errors
            .iter()
            .map(|e| e.message.as_str())
            .collect::<Vec<_>>()
            .join(" "),
        other => other.to_string(),
    }
}

// ---------------------------------------------------------------------------
// Kesme
// ---------------------------------------------------------------------------

/// Kesme bölümündeki e-Fatura seçeneği. e-Fatura kesme açık değilse `None`: sayfa yalnız matbu
/// formu gösterir.
pub async fn offer(
    connection: &mut PgConnection,
    user: &CurrentUser,
    invoice: &SalesInvoice,
) -> Result<Option<EInvoiceOffer>, ApiError> {
    let Some(account) = account::load(&mut *connection, EInvoiceEnvironment::Production)
        .await?
        .filter(|account| account.enabled)
    else {
        return Ok(None);
    };
    let Some(seller) = account.seller() else {
        return Ok(None);
    };
    let customer = document::Customer::load(&mut *connection, invoice.customer_id).await?;
    let (_, today) = document::issue_time(&mut *connection, invoice.invoice_date).await?;
    let next = document::next_number(
        &mut *connection,
        EInvoiceEnvironment::Production,
        &seller,
        invoice.invoice_date.year(),
    )
    .await?;
    let (problem, actions) = if user.can(Permission::EInvoice) {
        match document::problem(invoice, &customer, &seller, today) {
            Some(problem) => (Some(problem.text), problem.actions),
            None => (None, Vec::new()),
        }
    } else {
        (
            Some("e-Fatura kesme izniniz yok. Yöneticinize sorun.".to_owned()),
            Vec::new(),
        )
    };
    Ok(Some(EInvoiceOffer {
        suggested: customer.is_e_invoice_user,
        next_number: next.to_string(),
        stamp: account.stamp(),
        problem,
        actions,
        notes: document::notes(&customer),
    }))
}

/// Faturayı e-Fatura olarak keser.
///
/// İş kendi görevinde yürür: tarayıcı kapanırsa yarım kalmaz.
pub async fn issue(
    state: &AppState,
    user: &CurrentUser,
    id: Uuid,
    pending: Vec<PendingApproval>,
) -> Result<SalesInvoice, ApiError> {
    authz::require(user, Permission::EInvoice)?;
    let (state, user) = (state.clone(), user.clone());
    let ip = audit::client_ip();
    tokio::spawn(audit::CLIENT_IP.scope(ip, async move {
        let _turn = state.e_invoice.turn.lock().await;
        issue_in_turn(&state, &user, id, pending).await
    }))
    .await
    .map_err(ApiError::internal)?
}

async fn issue_in_turn(
    state: &AppState,
    user: &CurrentUser,
    id: Uuid,
    pending: Vec<PendingApproval>,
) -> Result<SalesInvoice, ApiError> {
    let environment = EInvoiceEnvironment::Production;
    let mut connection = state.db.acquire().await?;
    let invoice = sales::load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice.status != DocumentStatus::Draft {
        // Aynı isteğin tekrarı: fatura zaten kesinleşmişse olduğu gibi döner.
        return Ok(invoice);
    }
    let unfinished = attempt_of(&mut connection, id).await?;
    let account = account::load(&mut connection, environment)
        .await?
        .filter(|account| account.enabled)
        .ok_or_else(|| ApiError::guided("e-Fatura kesme açık değil.", [settings_action()]))?;
    let seller = account.seller().ok_or_else(|| {
        ApiError::guided(
            "e-Fatura hesabı hazır değil. e-Fatura ayarlarında eksikleri tamamlayın.",
            [settings_action()],
        )
    })?;
    let customer = document::Customer::load(&mut connection, invoice.customer_id).await?;
    let (issued_at, today) = document::issue_time(&mut connection, invoice.invoice_date).await?;
    drop(connection);
    let session = account::session(state, environment, &account)?;

    // Önceki gönderim yarım kaldıysa önce sonucu öğrenilir.
    if let Some(attempt) = unfinished {
        match find(&session, attempt.vkn(), attempt.code).await {
            Found::Yes => return complete(state, user, &attempt, None).await,
            Found::No => {
                mark_failed(&state.db, attempt.code, "Gönderim tamamlanmadı.").await?;
            }
            Found::Unknown(failure) => return Err(trouble(&failure)),
        }
    }
    if let Some(problem) = document::problem(&invoice, &customer, &seller, today) {
        return Err(problem.into_error());
    }

    // Maliye'ye ulaşılabildiği, saat ve pul göndermeden önce öğrenilir.
    let stamp = account::refresh_stamp(state, environment, &session, &seller.vkn)
        .await
        .map_err(|failure| trouble(&failure))?;
    check_clock(state)?;
    if let Some(fee) = stamp.fee
        && !stamp.exempt
        && stamp.balance < fee
    {
        return Err(ApiError::Conflict(stamp_text(
            Some(fee),
            Some(stamp.balance),
        )));
    }

    let (_, rate, _) =
        rates::document_rates(&state.db, invoice.invoice_date, invoice.currency).await?;
    let attempt = record_attempt(
        state,
        environment,
        user,
        &invoice,
        &customer,
        &seller,
        issued_at,
        rate,
        pending,
    )
    .await?;
    // Okumayla kayıt arasında taslak değiştiyse gönderilmez. Bundan sonra değişemez:
    // `ensure_not_sending`.
    let current = sales::load(&mut *state.db.acquire().await?, id).await?;
    let unchanged = current.is_some_and(|mut current| {
        current.e_invoice = None;
        current == invoice
    });
    if !unchanged {
        let text = "Fatura az önce değişti. Sayfayı yenileyin ve yeniden kesin.";
        mark_failed(&state.db, attempt.code, text).await?;
        return Err(ApiError::Conflict(text.to_owned()));
    }
    complete(state, user, &attempt, Some(&session)).await
}

/// Cihazın saati yanlışsa fatura yanlış saatle kesilir ve doğrulama kodu geçersiz olur (Pi'de
/// saat pili yoktur; açılışta internet yoksa saat geride kalır).
fn check_clock(state: &AppState) -> Result<(), ApiError> {
    let skew = state.e_invoice.client.skew_seconds();
    if skew.abs() <= MAX_SKEW_SECONDS {
        return Ok(());
    }
    Err(ApiError::Conflict(format!(
        "Cihazın saati yanlış ({} dakika {}). Cihazı internete bağlayıp yeniden başlatın, sonra yeniden kesin.",
        (skew.abs() + 30) / 60,
        if skew > 0 { "geri" } else { "ileri" }
    )))
}

/// Numarayı, kodu ve gönderilecek metni kendi işleminde kaydeder.
#[allow(clippy::too_many_arguments)]
async fn record_attempt(
    state: &AppState,
    environment: EInvoiceEnvironment,
    user: &CurrentUser,
    invoice: &SalesInvoice,
    customer: &document::Customer,
    seller: &account::Seller,
    issued_at: String,
    rate: Decimal,
    pending: Vec<PendingApproval>,
) -> Result<Attempt, ApiError> {
    let mut tx = state.db.begin().await?;
    let year = invoice.invoice_date.year();
    let number = document::next_number(&mut tx, environment, seller, year).await?;
    let code = Uuid::now_v7();
    let payload = document::build(
        invoice,
        customer,
        seller,
        document::Issue {
            number: &number,
            code,
            issued_at,
            rate,
        },
    )?;
    let attempt = Attempt {
        code,
        invoice_id: invoice.id,
        status: "sending".to_owned(),
        number: number.to_string(),
        payload: sqlx::types::Json(payload),
        pending: sqlx::types::Json(pending),
        created_by: user.id,
        cancelling: false,
    };
    sqlx::query(
        "INSERT INTO e_invoices (code, environment, invoice_id, number, branch, year, sequence,
                                 payload, pending, created_by)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10)",
    )
    .bind(code)
    .bind(environment.as_str())
    .bind(invoice.id)
    .bind(&attempt.number)
    .bind(&number.branch)
    .bind(year)
    .bind(i32::try_from(number.sequence).map_err(ApiError::internal)?)
    .bind(&attempt.payload)
    .bind(&attempt.pending)
    .bind(user.id)
    .execute(&mut *tx)
    .await?;
    tx.commit().await?;
    Ok(attempt)
}

/// Faturayı programda keser ve (`session` verildiyse) Maliye'ye gönderir. `session` yoksa
/// Maliye'de kayıtlı olduğu bilinen fatura programda tamamlanır.
async fn complete(
    state: &AppState,
    user: &CurrentUser,
    attempt: &Attempt,
    session: Option<&Session>,
) -> Result<SalesInvoice, ApiError> {
    let mut tx = state.db.begin().await?;
    let prepared = sales::post_in(
        &mut tx,
        state,
        user,
        attempt.invoice_id,
        sales::Form::EInvoice(&attempt.number),
        &attempt.pending,
    )
    .await;
    if let Err(error) = prepared {
        tx.rollback().await?;
        let text = sentence_of(&error);
        if session.is_some() {
            mark_failed(&state.db, attempt.code, &text).await?;
        } else {
            // Maliye'de var, programda kesilemiyor: kayıt durur, ana sayfa uyarır.
            sqlx::query("UPDATE e_invoices SET error = $2 WHERE code = $1")
                .bind(attempt.code)
                .bind(&text)
                .execute(&state.db)
                .await?;
        }
        return Err(error);
    }
    let outcome = match session {
        Some(session) => submit(state, EInvoiceEnvironment::Production, session, attempt).await,
        None => Outcome::Accepted,
    };
    match outcome {
        Outcome::Accepted => {
            accept(&mut tx, attempt.code).await?;
        }
        Outcome::Waiting(text) => {
            sqlx::query(
                "UPDATE e_invoices
                    SET status = 'waiting', error = $2, tries = 1,
                        next_try_at = now() + interval '1 minute'
                  WHERE code = $1",
            )
            .bind(attempt.code)
            .bind(text)
            .execute(&mut *tx)
            .await?;
        }
        Outcome::NotSent(error) | Outcome::Refused(error) => {
            tx.rollback().await?;
            let text = sentence_of(&error);
            mark_failed(&state.db, attempt.code, &text).await?;
            audit::record(
                &mut *state.db.acquire().await?,
                user,
                audit::Entry {
                    action: "refuse",
                    entity_type: sales::DOC_TYPE,
                    entity_id: Some(attempt.invoice_id),
                    summary: format!("e-Fatura kesilemedi ({}): {text}", attempt.number),
                    changes: None,
                },
            )
            .await?;
            return Err(error);
        }
    }
    let posted = sales::load(&mut tx, attempt.invoice_id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    tx.commit().await?;
    Ok(posted)
}

async fn accept(connection: &mut PgConnection, code: Uuid) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE e_invoices
            SET status = 'accepted', error = NULL, accepted_at = now(), tries = 0,
                next_try_at = now()
          WHERE code = $1",
    )
    .bind(code)
    .execute(connection)
    .await?;
    Ok(())
}

// ---------------------------------------------------------------------------
// Yarım kalan ve cevap bekleyen gönderimler
// ---------------------------------------------------------------------------

/// Cevap bekleyen faturayı aynı numara ve kodla yeniden gönderir. Maliye ikinci kayıt açmaz;
/// "zaten kullanılmış" der ve fatura koduyla sorulur.
async fn retry(state: &AppState, session: &Session, attempt: &Attempt) -> Result<(), ApiError> {
    match submit(state, EInvoiceEnvironment::Production, session, attempt).await {
        Outcome::Accepted => accept(&mut *state.db.acquire().await?, attempt.code).await,
        Outcome::Refused(error) => {
            let text = sentence_of(&error);
            tracing::warn!("e-Fatura {} reddedildi: {text}", attempt.number);
            sqlx::query(
                "UPDATE e_invoices SET status = 'refused', error = $2, next_try_at = NULL
                  WHERE code = $1",
            )
            .bind(attempt.code)
            .bind(text)
            .execute(&state.db)
            .await?;
            Ok(())
        }
        Outcome::Waiting(text) => postpone(state, attempt.code, &text).await,
        Outcome::NotSent(error) => postpone(state, attempt.code, &sentence_of(&error)).await,
    }
}

/// Sonraki denemeyi geciktirir: 2, 4, 8 … en çok 60 dakika sonra.
async fn postpone(state: &AppState, code: Uuid, error: &str) -> Result<(), ApiError> {
    sqlx::query(
        "UPDATE e_invoices
            SET error = $2, tries = tries + 1,
                next_try_at = now() + make_interval(mins => least(60, 2 ^ least(tries, 6))::int)
          WHERE code = $1",
    )
    .bind(code)
    .bind(error)
    .execute(&state.db)
    .await?;
    Ok(())
}

/// Arka plan işi: yarım kalan gönderimleri tamamlar ya da geri alır, cevap bekleyenleri yeniden
/// gönderir, kabul edilenlerin resmî dosyasını indirir.
pub async fn settle_open(state: &AppState) -> Result<(), ApiError> {
    let due: Vec<Uuid> = sqlx::query_scalar(
        "SELECT code FROM e_invoices
          WHERE environment = 'production'
            AND ((status = 'sending' AND created_at < now() - interval '2 minutes')
                 OR (status = 'waiting' AND coalesce(next_try_at, now()) <= now())
                 OR (status = 'accepted' AND cancel_started_at < now() - interval '2 minutes')
                 OR (status = 'accepted' AND ubl IS NULL AND tries < 10
                     AND coalesce(next_try_at, now()) <= now()))
          ORDER BY created_at LIMIT 20",
    )
    .fetch_all(&state.db)
    .await?;
    if due.is_empty() {
        return Ok(());
    }
    let Some(account) = account::load(
        &mut *state.db.acquire().await?,
        EInvoiceEnvironment::Production,
    )
    .await?
    else {
        return Ok(());
    };
    let session = account::session(state, EInvoiceEnvironment::Production, &account)?;
    for code in due {
        // Kullanıcının kesmesi araya girebilsin diye sıra her fatura için ayrı alınır.
        let _turn = state.e_invoice.turn.lock().await;
        if let Err(error) = settle(state, &session, code).await {
            tracing::warn!("e-Fatura {code}: {error}");
        }
    }
    Ok(())
}

async fn settle(state: &AppState, session: &Session, code: Uuid) -> Result<(), ApiError> {
    // Sıra beklenirken durum değişmiş olabilir: yeniden okunur.
    let Some(attempt): Option<Attempt> = sqlx::query_as(
        "SELECT code, invoice_id, status, number, payload, pending, created_by,
                cancel_started_at IS NOT NULL AS cancelling
           FROM e_invoices WHERE code = $1",
    )
    .bind(code)
    .fetch_optional(&state.db)
    .await?
    else {
        return Ok(());
    };
    match attempt.status.as_str() {
        "sending" => match find(session, attempt.vkn(), code).await {
            Found::Yes => {
                let user = auth::session::user_by_id(&state.db, attempt.created_by)
                    .await?
                    .ok_or_else(|| ApiError::internal("e-Fatura: kullanıcı yok"))?;
                complete(state, &user, &attempt, None).await.map(|_| ())
            }
            Found::No => mark_failed(&state.db, code, "Gönderim tamamlanmadı.").await,
            Found::Unknown(failure) => Err(trouble(&failure)),
        },
        "waiting" => retry(state, session, &attempt).await,
        "accepted" if attempt.cancelling => settle_cancel(state, session, &attempt).await,
        "accepted" => fetch_details(state, session, &attempt).await,
        _ => Ok(()),
    }
}

/// İptal yarıda kaldı (program kapandı ya da Maliye cevap vermedi). Maliye'de iptal olmuşsa
/// kullanıcıya söylenir: programdaki iptalin nedeni ve denetimleri onundur.
async fn settle_cancel(
    state: &AppState,
    session: &Session,
    attempt: &Attempt,
) -> Result<(), ApiError> {
    let error = match cancelled_there(session, attempt).await {
        None => return Ok(()),
        Some(false) => None,
        Some(true) => {
            Some("Bu fatura Maliye'de iptal edildi ama programda kesili. Programda da iptal edin.")
        }
    };
    sqlx::query("UPDATE e_invoices SET cancel_started_at = NULL, error = $2 WHERE code = $1")
        .bind(attempt.code)
        .bind(error)
        .execute(&state.db)
        .await?;
    Ok(())
}

/// Resmî XML'i (UBL) ve pul ücretini indirir. Tüzük fatura dosyasının saklanmasını ister (m.17).
async fn fetch_details(
    state: &AppState,
    session: &Session,
    attempt: &Attempt,
) -> Result<(), ApiError> {
    let read = async {
        let detail = session.invoice(attempt.vkn(), attempt.code).await?;
        let ubl = session.ubl(attempt.vkn(), attempt.code).await?;
        Ok::<_, Failure>((detail.and_then(|detail| detail.pul_ucreti), ubl))
    };
    match read.await {
        Ok((fee, ubl)) => {
            sqlx::query(
                "UPDATE e_invoices SET ubl = $2, stamp_fee = $3, tries = 0 WHERE code = $1",
            )
            .bind(attempt.code)
            .bind(ubl)
            .bind(fee)
            .execute(&state.db)
            .await?;
            // Fatura pul harcadı. Bakiye okunamazsa saatlik iş okur.
            if let Err(failure) = account::refresh_stamp(
                state,
                EInvoiceEnvironment::Production,
                session,
                attempt.vkn(),
            )
            .await
            {
                tracing::warn!("e-Fatura pul bakiyesi: {}", failure.detail());
            }
            Ok(())
        }
        Err(failure) => {
            tracing::warn!("e-Fatura {} dosyası: {}", attempt.number, failure.detail());
            sqlx::query(
                "UPDATE e_invoices
                    SET tries = tries + 1,
                        next_try_at = now()
                            + make_interval(mins => least(60, 2 ^ least(tries, 6))::int)
                  WHERE code = $1",
            )
            .bind(attempt.code)
            .execute(&state.db)
            .await?;
            Ok(())
        }
    }
}

/// Ana sayfadaki uyarılar. Fatura kesebilen herkes görür; hesap bilgisi vermez.
async fn alerts(State(state): State<AppState>) -> Result<Json<EInvoiceAlerts>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, String, String, Option<String>)> = sqlx::query_as(
        "SELECT e.invoice_id, e.number, p.name, e.status, e.error
           FROM e_invoices e
           JOIN sales_invoices i ON i.id = e.invoice_id
           JOIN parties p ON p.id = i.customer_id
          WHERE e.environment = 'production' AND i.status <> 'cancelled'
            AND (e.status IN ('waiting', 'refused')
                 OR (e.status = 'sending' AND e.created_at < now() - interval '2 minutes')
                 OR (e.status = 'accepted' AND e.error IS NOT NULL))
          ORDER BY e.created_at",
    )
    .fetch_all(&state.db)
    .await?;
    let invoices = rows
        .into_iter()
        .map(|(invoice_id, number, customer_name, status, error)| {
            let reason = error.unwrap_or_default();
            let (text, needs_action) = match status.as_str() {
                "refused" => (
                    format!("{reason} Faturayı iptal edin ve yeniden kesin."),
                    true,
                ),
                "accepted" => (reason, true),
                // Maliye'de kayıtlı, programda kesilemedi.
                "sending" if !reason.is_empty() => (
                    format!("Maliye'de kesildi ama programda kesilemedi: {reason} Nedeni giderin; program kendisi tamamlar."),
                    true,
                ),
                _ => (
                    "Maliye'nin onayı bekleniyor. Program kendisi yeniden soruyor.".to_owned(),
                    false,
                ),
            };
            EInvoiceAlert {
                invoice_id,
                number,
                customer_name,
                text,
                needs_action,
            }
        })
        .collect();
    let account = account::load(
        &mut *state.db.acquire().await?,
        EInvoiceEnvironment::Production,
    )
    .await?;
    let incoming = account
        .as_ref()
        .is_some_and(|account| account.vkn.is_some());
    let stamp = account
        .filter(|account| account.enabled)
        .and_then(|account| account.stamp())
        .and_then(|stamp| stamp.invoices_left())
        .filter(|left| *left <= EInvoiceStamp::LOW)
        .map(|left| {
            if left == 0 {
                "e-Fatura pulu bitti. Maliye'nin e-Fatura sitesinden pul alın.".to_owned()
            } else {
                format!(
                    "e-Fatura pulu azaldı: {left} fatura yetecek kadar kaldı. Maliye'nin e-Fatura sitesinden pul alın."
                )
            }
        });
    let (incoming_waiting, incoming_cancelled) =
        super::incoming::alerts(&mut *state.db.acquire().await?).await?;
    Ok(Json(EInvoiceAlerts {
        invoices,
        stamp,
        incoming,
        incoming_waiting,
        incoming_cancelled,
    }))
}

// ---------------------------------------------------------------------------
// İptal
// ---------------------------------------------------------------------------

/// İptalden önce: cevap bekleyen faturanın sonucu öğrenilir. Sonuç belli değilse iptal edilmez:
/// Maliye'de kesili kalabilir.
pub async fn settle_before_cancel(state: &AppState, invoice_id: Uuid) -> Result<(), ApiError> {
    let attempt = attempt_of(&mut *state.db.acquire().await?, invoice_id).await?;
    let Some(attempt) = attempt.filter(|attempt| attempt.status == "waiting") else {
        return Ok(());
    };
    let session = production_session(state).await?;
    retry(state, &session, &attempt).await?;
    let after = attempt_of(&mut *state.db.acquire().await?, invoice_id).await?;
    if after.is_some_and(|attempt| attempt.status == "waiting") {
        return Err(ApiError::Conflict(
            "Maliye bu faturaya henüz cevap vermedi. Sonuç belli olunca iptal edin; program kendisi yeniden soruyor."
                .to_owned(),
        ));
    }
    Ok(())
}

async fn production_session(state: &AppState) -> Result<Session, ApiError> {
    let account = account::load(
        &mut *state.db.acquire().await?,
        EInvoiceEnvironment::Production,
    )
    .await?
    .ok_or_else(|| {
        ApiError::guided(
            "Gerçek ortamın Maliye hesabı kayıtlı değil. e-Fatura ayarlarında hesabı kaydedin.",
            [settings_action()],
        )
    })?;
    account::session(state, EInvoiceEnvironment::Production, &account)
}

/// Maliye'de kayıtlı fatura için iptal süresini denetler ve iptalin başladığını kendi işleminde
/// yazar. Program tam iptal sırasında kapanırsa arka plan işi bu izden iki tarafı karşılaştırır.
pub async fn begin_cancel(
    state: &AppState,
    invoice_id: Uuid,
    invoice_date: Date,
) -> Result<(), ApiError> {
    let mut connection = state.db.acquire().await?;
    let Some(attempt) = attempt_of(&mut connection, invoice_id)
        .await?
        .filter(|attempt| attempt.status == "accepted")
    else {
        return Ok(());
    };
    let (_, today) = document::issue_time(&mut connection, invoice_date).await?;
    if let Some(problem) = document::cancel_problem(invoice_date, today) {
        return Err(ApiError::Conflict(problem));
    }
    sqlx::query("UPDATE e_invoices SET cancel_started_at = now() WHERE code = $1")
        .bind(attempt.code)
        .execute(&mut *connection)
        .await?;
    Ok(())
}

/// Maliye'de iptal eder. Programın iptali aynı işlemde hazırlanmıştır ve bu başarılıysa
/// kesinleşir. Maliye'nin reddettiği fatura orada yoktur; yalnız programda iptal edilir.
pub async fn cancel(
    state: &AppState,
    connection: &mut PgConnection,
    invoice_id: Uuid,
) -> Result<(), ApiError> {
    let Some(attempt) = attempt_of(&mut *connection, invoice_id)
        .await?
        .filter(|attempt| attempt.status == "accepted")
    else {
        return Ok(());
    };
    let session = production_session(state).await?;
    if let Err(failure) = session.cancel(attempt.vkn(), attempt.code).await {
        // Cevap gelmediyse iptal olmuş olabilir: sorulur.
        let done = !matches!(failure, Failure::Unreachable(_) | Failure::Login)
            && cancelled_there(&session, &attempt).await == Some(true);
        if !done {
            return Err(match &failure {
                Failure::Refused(refusal) if refusal.has("FATURA_IPTAL_SURESI_GECMIS") => {
                    ApiError::Conflict(
                        "Maliye iptal süresinin geçtiğini bildirdi. İade için müşavirinize danışın."
                            .to_owned(),
                    )
                }
                _ => trouble(&failure),
            });
        }
    }
    sqlx::query(
        "UPDATE e_invoices
            SET status = 'cancelled', cancelled_at = now(), cancel_started_at = NULL
          WHERE code = $1",
    )
    .bind(attempt.code)
    .execute(connection)
    .await?;
    Ok(())
}

/// Fatura Maliye'de iptal edilmiş mi; öğrenilemezse `None`.
async fn cancelled_there(session: &Session, attempt: &Attempt) -> Option<bool> {
    match session.invoice(attempt.vkn(), attempt.code).await {
        Ok(Some(detail)) => Some(detail.iptal_edildigi_tarih.is_some()),
        Ok(None) => Some(false),
        Err(_) => None,
    }
}

// ---------------------------------------------------------------------------
// Deneme faturası
// ---------------------------------------------------------------------------

/// Seçilen satış faturasının kopyasını test ortamına gönderir. Stok, yevmiye ve fatura değişmez.
async fn send_trial(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    ApiJson(input): ApiJson<EInvoiceTrialInput>,
) -> Result<Json<EInvoiceTrial>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    let environment = EInvoiceEnvironment::Test;
    let _turn = state.e_invoice.turn.lock().await;
    let mut connection = state.db.acquire().await?;
    let account = account::load(&mut connection, environment)
        .await?
        .ok_or_else(|| ApiError::Conflict("Önce test ortamının hesabını kaydedin.".to_owned()))?;
    let seller = account.seller().ok_or_else(|| {
        ApiError::Conflict(
            "Test ortamının hesabı hazır değil. Önce hesap bölümündeki eksikleri tamamlayın."
                .to_owned(),
        )
    })?;
    let mut invoice = sales::load(&mut connection, input.invoice_id)
        .await?
        .ok_or_else(crate::error::missing::sales_invoice)?;
    if invoice.lines.is_empty() {
        return Err(ApiError::Conflict(
            "Bu faturada kalem yok. Kalemi olan bir fatura seçin.".to_owned(),
        ));
    }
    let customer = document::Customer::load(&mut connection, invoice.customer_id).await?;
    let (_, today) = document::issue_time(&mut connection, invoice.invoice_date).await?;
    // Eski fatura da denenebilsin: deneme her zaman bugünün tarihini taşır.
    invoice.invoice_date = today;
    let (issued_at, _) = document::issue_time(&mut connection, today).await?;
    drop(connection);
    if let Some(problem) = document::problem(&invoice, &customer, &seller, today) {
        return Err(problem.into_error());
    }
    let (_, rate, _) = rates::document_rates(&state.db, today, invoice.currency).await?;
    let session = account::session(&state, environment, &account)?;
    let attempt = record_attempt(
        &state,
        environment,
        &user,
        &invoice,
        &customer,
        &seller,
        issued_at,
        rate,
        Vec::new(),
    )
    .await?;
    match submit(&state, environment, &session, &attempt).await {
        Outcome::Accepted => accept(&mut *state.db.acquire().await?, attempt.code).await?,
        Outcome::Waiting(text) => mark_failed(&state.db, attempt.code, &text).await?,
        Outcome::NotSent(error) | Outcome::Refused(error) => {
            mark_failed(&state.db, attempt.code, &sentence_of(&error)).await?;
        }
    }
    trial_rows(&state, Some(attempt.code))
        .await?
        .pop()
        .map(Json)
        .ok_or_else(|| ApiError::internal("deneme kaydı yok"))
}

async fn trials(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
) -> Result<Json<Vec<EInvoiceTrial>>, ApiError> {
    authz::require(&user, Permission::SettingsEdit)?;
    trial_rows(&state, None).await.map(Json)
}

async fn trial_rows(state: &AppState, code: Option<Uuid>) -> Result<Vec<EInvoiceTrial>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(
        Uuid,
        String,
        Uuid,
        String,
        String,
        Decimal,
        String,
        bool,
        Option<String>,
    )> = sqlx::query_as(concat!(
        "SELECT e.code, e.number, e.invoice_id, p.name, i.currency, i.gross_amount, ",
        local_time!("e.created_at"),
        ", e.status = 'accepted', e.error
           FROM e_invoices e
           JOIN sales_invoices i ON i.id = e.invoice_id
           JOIN parties p ON p.id = i.customer_id
          WHERE e.environment = 'test' AND ($1::uuid IS NULL OR e.code = $1)
          ORDER BY e.created_at DESC LIMIT 20"
    ))
    .bind(code)
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(
            |(
                code,
                number,
                invoice_id,
                customer_name,
                currency,
                gross,
                sent_at,
                accepted,
                error,
            )| {
                Ok(EInvoiceTrial {
                    code,
                    number,
                    invoice_id,
                    customer_name,
                    currency: currency
                        .parse()
                        .map_err(|_| ApiError::internal("fatura: geçersiz para birimi"))?,
                    gross_amount: gross,
                    sent_at,
                    accepted,
                    error,
                    verify_url: verify_url(EInvoiceEnvironment::Test, code),
                })
            },
        )
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fault(code: &str, message: &str) -> wire::Fault {
        wire::Fault {
            kod: code.to_owned(),
            mesaj: message.to_owned(),
            ..wire::Fault::default()
        }
    }

    #[test]
    fn known_refusals_tell_what_to_do() {
        let mut detail = fault("YETERSIZ_PUL_BAKIYESI", "Yetersiz pul bakiyesi.");
        detail.parametreler = Some(serde_json::json!({"gerekli": "7.50", "mevcut": 2.5}));
        let error = explain(&[fault("YETERSIZ_PUL_BAKIYESI", "Yetersiz"), detail]);
        assert_eq!(
            error.to_string(),
            "Pul bakiyesi yetmiyor. Gerekli: 7,50 TL, kalan: 2,50 TL. Maliye'nin e-Fatura sitesinden pul alın, sonra yeniden kesin."
        );
        let error = explain(&[fault("TEDARIKCI_UNVAN_UYUSMUYOR", "Uyuşmuyor")]);
        assert_eq!(error.actions()[0].href, "/e-fatura");
    }

    #[test]
    fn an_unknown_refusal_shows_the_ministry_text_once() {
        let error = explain(&[
            fault("YENI_KOD", "Bir kural bozuldu"),
            fault("YENI_KOD", "Bir kural bozuldu"),
        ]);
        assert_eq!(
            error.to_string(),
            "Maliye faturayı reddetti: Bir kural bozuldu."
        );
    }
}
