//! İthalat dosyası (PLAN.md 4.2, 6.6; Faz 2 3.5).
//!
//! Akış: dosya açılır → tedarikçiye ön ödeme yapılır (ödemeler modülü, 159) → faturalar
//! dosyaya bağlanır (taslak alış) → mal gelir: faturalar kesinleşir, partiler açılır, avans
//! kapanır (kur farkı 646/656) → masraflar (navlun, gümrük …) partilere dağıtılır → dosya kapanır.
//!
//! Masraf mal gelmeden girilirse taslak kalır ve mal girişinde dağıtılır. Mal geldikten sonra
//! girilirse hemen dağıtılır: satılmamış kısmın payı partinin maliyetine (153), satılmış kısmınki
//! satılan malın maliyetine (621) gider ve partinin birim maliyeti artar.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    AllocationBasis, CurrentUser, DocumentStatus, ImportAdvance, ImportCost, ImportCostInput,
    ImportCostKind, ImportFile, ImportFileInput, ImportFileSummary, ImportStatus, LandedLot,
    PurchaseInvoiceSummary, ReceiveImport,
};
use dirhem_domain::amounts::Amounts;
use dirhem_domain::distribution::distribute_cost;
use dirhem_domain::posting::{
    AccountRef, ImportCost as CostPosting, ImportReceipt, JournalEntry, JournalLine, LotShare,
    PaidWith, Post, RuleKey, Settlement, Side,
};
use dirhem_domain::{Currency, Money, format};
use rust_decimal::{Decimal, RoundingStrategy};
use serde::Deserialize;
use sqlx::PgConnection;
use time::Date;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, input, ledger, purchases, rates, settings};

const FILE: &str = "import_file";
const COST: &str = "import_cost";

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/import-files", get(list))
        .route("/api/v1/import-files/{id}", get(one).put(save_file))
        .route(
            "/api/v1/import-files/{id}/costs/{cost_id}",
            put(save_cost).delete(delete_cost),
        )
        .route("/api/v1/import-files/{id}/receive", post(receive))
        .route("/api/v1/import-files/{id}/close", post(close))
}

fn status_of(text: &str) -> Result<ImportStatus, ApiError> {
    Ok(match text {
        "open" => ImportStatus::Open,
        "paid" => ImportStatus::Paid,
        "received" => ImportStatus::Received,
        "closed" => ImportStatus::Closed,
        "cancelled" => ImportStatus::Cancelled,
        other => {
            return Err(ApiError::internal(format!(
                "bilinmeyen dosya durumu: {other}"
            )));
        }
    })
}

fn kind_text(kind: ImportCostKind) -> &'static str {
    match kind {
        ImportCostKind::Freight => "freight",
        ImportCostKind::Customs => "customs",
        ImportCostKind::Transport => "transport",
        ImportCostKind::Broker => "broker",
        ImportCostKind::Bank => "bank",
        ImportCostKind::Other => "other",
        ImportCostKind::LumpSum => "lump_sum",
    }
}

fn kind_of(text: &str) -> ImportCostKind {
    match text {
        "freight" => ImportCostKind::Freight,
        "customs" => ImportCostKind::Customs,
        "transport" => ImportCostKind::Transport,
        "broker" => ImportCostKind::Broker,
        "bank" => ImportCostKind::Bank,
        "lump_sum" => ImportCostKind::LumpSum,
        _ => ImportCostKind::Other,
    }
}

fn kind_label(kind: ImportCostKind) -> &'static str {
    match kind {
        ImportCostKind::Freight => "navlun",
        ImportCostKind::Customs => "gümrük",
        ImportCostKind::Transport => "nakliye",
        ImportCostKind::Broker => "gümrükçü",
        ImportCostKind::Bank => "banka masrafı",
        ImportCostKind::Other => "diğer masraf",
        ImportCostKind::LumpSum => "toplu masraf",
    }
}

fn currency(text: &str) -> Result<Currency, ApiError> {
    text.parse()
        .map_err(|_| ApiError::internal(format!("geçersiz para birimi: {text}")))
}

fn money(amount: Decimal, currency: Currency) -> Result<Money, ApiError> {
    Money::new(amount, currency).map_err(|e| ApiError::internal(e.to_string()))
}

// ---------------------------------------------------------------------------
// Okuma
// ---------------------------------------------------------------------------

#[derive(sqlx::FromRow)]
struct FileRow {
    id: Uuid,
    file_no: String,
    status: String,
    supplier_id: Uuid,
    supplier_name: String,
    opened_on: Date,
    received_on: Option<Date>,
    allocation_basis: String,
    notes: Option<String>,
}

#[derive(sqlx::FromRow)]
struct CostRow {
    id: Uuid,
    kind: String,
    description: Option<String>,
    cost_date: Date,
    payee_id: Option<Uuid>,
    payee_name: Option<String>,
    money_account_id: Option<Uuid>,
    money_account_name: Option<String>,
    currency: String,
    amount: Decimal,
    vat_amount: Decimal,
    amount_try: Decimal,
    amount_eur: Decimal,
    status: String,
}

async fn load(connection: &mut PgConnection, id: Uuid) -> Result<Option<ImportFile>, ApiError> {
    let file: Option<FileRow> = sqlx::query_as(
        "SELECT f.id, f.file_no, f.status, f.supplier_id, p.name AS supplier_name, f.opened_on,
                f.received_on, f.allocation_basis, f.notes
           FROM import_files f JOIN parties p ON p.id = f.supplier_id WHERE f.id = $1",
    )
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let Some(file) = file else {
        return Ok(None);
    };
    #[allow(clippy::type_complexity)]
    let invoices: Vec<(
        Uuid,
        String,
        Uuid,
        String,
        String,
        Date,
        Date,
        String,
        Decimal,
    )> = sqlx::query_as(
        "SELECT i.id, i.status, i.supplier_id, p.name, i.supplier_invoice_no, i.invoice_date,
                    i.due_date, i.currency, i.gross_amount
               FROM purchase_invoices i JOIN parties p ON p.id = i.supplier_id
              WHERE i.import_file_id = $1 AND i.status <> 'cancelled'
              ORDER BY i.invoice_date, i.supplier_invoice_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    let advances = advance_rows(connection, id).await?;
    let costs: Vec<CostRow> = sqlx::query_as(
        "SELECT c.id, c.kind, c.description, c.cost_date, c.payee_id, p.name AS payee_name,
                c.money_account_id, m.name AS money_account_name, c.currency, c.amount,
                c.vat_amount, c.amount_try, c.amount_eur, c.status
           FROM import_costs c
           LEFT JOIN parties p ON p.id = c.payee_id
           LEFT JOIN money_accounts m ON m.id = c.money_account_id
          WHERE c.import_file_id = $1 AND c.status <> 'cancelled'
          ORDER BY c.cost_date, c.created_at",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;
    #[allow(clippy::type_complexity)]
    let lots: Vec<(Uuid, String, i32, i32, String, Decimal, Decimal, Decimal)> = sqlx::query_as(
        "SELECT lo.id, pr.name || coalesce(' · ' || pr.brand, '') || ' · ' || pr.code,
                l.quantity, b.quantity, lo.cost_currency, lo.unit_cost_orig, lo.unit_cost_try,
                lo.unit_cost_eur
           FROM purchase_invoices i
           JOIN purchase_invoice_lines l ON l.invoice_id = i.id
           JOIN purchase_line_lots pl ON pl.line_id = l.id
           JOIN lots lo ON lo.id = pl.lot_id
           JOIN lot_balances b ON b.lot_id = lo.id
           JOIN products pr ON pr.id = l.product_id
          WHERE i.import_file_id = $1 AND i.status = 'posted'
          ORDER BY i.invoice_date, l.line_no",
    )
    .bind(id)
    .fetch_all(&mut *connection)
    .await?;

    Ok(Some(ImportFile {
        id: file.id,
        file_no: file.file_no,
        status: status_of(&file.status)?,
        supplier_id: file.supplier_id,
        supplier_name: file.supplier_name,
        opened_on: file.opened_on,
        received_on: file.received_on,
        allocation_basis: if file.allocation_basis == "quantity" {
            AllocationBasis::Quantity
        } else {
            AllocationBasis::Value
        },
        notes: file.notes,
        invoices: invoices
            .into_iter()
            .map(
                |(id, status, supplier_id, supplier_name, no, date, due, cur, gross)| {
                    Ok(PurchaseInvoiceSummary {
                        id,
                        status: purchases::status_of(&status)?,
                        supplier_id,
                        supplier_name,
                        supplier_invoice_no: no,
                        invoice_date: date,
                        due_date: due,
                        currency: currency(&cur)?,
                        gross_amount: gross,
                        import_file_id: Some(file.id),
                        // Dosyanın sayfası ödeme durumunu ön ödemelerden gösterir.
                        open_amount: None,
                    })
                },
            )
            .collect::<Result<_, ApiError>>()?,
        advances: advances
            .iter()
            .map(|a| {
                Ok(ImportAdvance {
                    payment_id: a.id,
                    payment_no: a.payment_no.clone(),
                    payment_date: a.payment_date,
                    currency: currency(&a.currency)?,
                    amount: a.amount,
                    used: a.used,
                })
            })
            .collect::<Result<_, ApiError>>()?,
        costs: costs
            .into_iter()
            .map(|c| {
                Ok(ImportCost {
                    id: c.id,
                    input: ImportCostInput {
                        kind: kind_of(&c.kind),
                        description: c.description,
                        cost_date: c.cost_date,
                        payee_id: c.payee_id,
                        money_account_id: c.money_account_id,
                        currency: currency(&c.currency)?,
                        amount: c.amount,
                        vat_amount: c.vat_amount,
                    },
                    status: purchases::status_of(&c.status)?,
                    payee_name: c.payee_name,
                    money_account_name: c.money_account_name,
                    amount_try: c.amount_try,
                    amount_eur: c.amount_eur,
                })
            })
            .collect::<Result<_, ApiError>>()?,
        lots: lots
            .into_iter()
            .map(
                |(lot_id, product, quantity, on_hand, cur, orig, try_cost, eur)| {
                    Ok(LandedLot {
                        lot_id,
                        product,
                        quantity: u32::try_from(quantity).unwrap_or_default(),
                        on_hand: u32::try_from(on_hand).unwrap_or_default(),
                        currency: currency(&cur)?,
                        unit_cost: orig.normalize(),
                        unit_cost_try: try_cost.normalize(),
                        unit_cost_eur: eur.normalize(),
                    })
                },
            )
            .collect::<Result<_, ApiError>>()?,
    }))
}

/// Dosyanın kesinleşmiş ön ödemeleri ve faturalara kapanan kısımları.
#[derive(sqlx::FromRow)]
struct AdvanceRow {
    id: Uuid,
    payment_no: Option<String>,
    payment_date: Date,
    currency: String,
    amount: Decimal,
    amount_try: Decimal,
    amount_eur: Decimal,
    used: Decimal,
}

async fn advance_rows(
    connection: &mut PgConnection,
    file_id: Uuid,
) -> Result<Vec<AdvanceRow>, ApiError> {
    Ok(sqlx::query_as(
        "SELECT p.id, p.payment_no, p.payment_date, p.currency, p.amount, p.amount_try,
                p.amount_eur,
                coalesce((SELECT sum(a.paid_amount) FROM payment_allocations a
                           WHERE a.payment_id = p.id AND a.voided_at IS NULL), 0) AS used
           FROM payments p
          WHERE p.import_file_id = $1 AND p.status = 'posted' AND p.direction = 'out'
          ORDER BY p.payment_date, p.payment_no",
    )
    .bind(file_id)
    .fetch_all(&mut *connection)
    .await?)
}

async fn one(
    State(state): State<AppState>,
    Path(id): Path<Uuid>,
) -> Result<Json<ImportFile>, ApiError> {
    let mut connection = state.db.acquire().await?;
    load(&mut connection, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)
        .map(Json)
}

#[derive(Deserialize)]
struct ListQuery {
    #[serde(default)]
    q: String,
    status: Option<String>,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<ImportFileSummary>>, ApiError> {
    #[allow(clippy::type_complexity)]
    let rows: Vec<(Uuid, String, String, String, Date, Option<Date>, i64)> = sqlx::query_as(
        "SELECT f.id, f.file_no, f.status, p.name, f.opened_on, f.received_on,
                (SELECT count(*) FROM purchase_invoices i
                  WHERE i.import_file_id = f.id AND i.status <> 'cancelled')
           FROM import_files f JOIN parties p ON p.id = f.supplier_id
          WHERE ($1::text IS NULL OR f.status = $1)
            AND search_fold(f.file_no || ' ' || p.name) LIKE '%' || search_fold($2) || '%'
          ORDER BY f.status IN ('closed', 'cancelled'), f.opened_on DESC
          LIMIT 500",
    )
    .bind(query.status.filter(|s| !s.trim().is_empty()))
    .bind(input::like_needle(&query.q))
    .fetch_all(&state.db)
    .await?;
    rows.into_iter()
        .map(|(id, file_no, status, supplier, opened, received, count)| {
            Ok(ImportFileSummary {
                id,
                file_no,
                status: status_of(&status)?,
                supplier_name: supplier,
                opened_on: opened,
                received_on: received,
                invoice_count: u32::try_from(count).unwrap_or_default(),
            })
        })
        .collect::<Result<_, _>>()
        .map(Json)
}

// ---------------------------------------------------------------------------
// Dosya
// ---------------------------------------------------------------------------

async fn save_file(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<ImportFileInput>,
) -> Result<(StatusCode, Json<ImportFile>), ApiError> {
    let notes = input::optional(input.notes.clone());
    let mut tx = state.db.begin().await?;
    let old = load(&mut tx, id).await?;
    let supplier: Option<(String, bool)> =
        sqlx::query_as("SELECT name, is_supplier AND is_active FROM parties WHERE id = $1")
            .bind(input.supplier_id)
            .fetch_optional(&mut *tx)
            .await?;
    let mut errors = input::Errors::default();
    let supplier_name = match supplier {
        Some((name, true)) => name,
        _ => {
            errors.add("supplier_id", "Etkin bir tedarikçi seçin.");
            String::new()
        }
    };
    errors.max_len_opt("notes", notes.as_ref(), "Not", 1000);
    if let Some(old) = &old {
        if !matches!(old.status, ImportStatus::Open | ImportStatus::Paid) {
            return Err(ApiError::Conflict(
                "Malı gelmiş dosyanın bilgileri değişmez.".to_owned(),
            ));
        }
        if old.supplier_id != input.supplier_id
            && (!old.invoices.is_empty() || !old.advances.is_empty())
        {
            errors.add(
                "supplier_id",
                "Faturası ya da ön ödemesi olan dosyanın tedarikçisi değişmez.",
            );
        }
    }
    errors.finish()?;
    let basis = match input.allocation_basis {
        AllocationBasis::Value => "value",
        AllocationBasis::Quantity => "quantity",
    };
    let file_no = match &old {
        Some(old) => {
            sqlx::query(
                "UPDATE import_files SET supplier_id = $2, opened_on = $3, allocation_basis = $4,
                        notes = $5 WHERE id = $1",
            )
            .bind(id)
            .bind(input.supplier_id)
            .bind(input.opened_on)
            .bind(basis)
            .bind(&notes)
            .execute(&mut *tx)
            .await?;
            old.file_no.clone()
        }
        None => {
            let year = input.opened_on.year();
            let (prefix, number) = ledger::next_number(&mut tx, FILE, year, "IMP").await?;
            let file_no = format!("{prefix}-{year}-{number:04}");
            sqlx::query(
                "INSERT INTO import_files (id, file_no, supplier_id, opened_on, allocation_basis,
                                           notes, created_by)
                 VALUES ($1, $2, $3, $4, $5, $6, $7)",
            )
            .bind(id)
            .bind(&file_no)
            .bind(input.supplier_id)
            .bind(input.opened_on)
            .bind(basis)
            .bind(&notes)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
            file_no
        }
    };
    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: FILE,
            entity_id: Some(id),
            noun: "İthalat dosyası",
            label: &format!("{file_no} · {supplier_name}"),
        },
        old.as_ref()
            .map(|o| ImportFileInput {
                supplier_id: o.supplier_id,
                opened_on: o.opened_on,
                allocation_basis: o.allocation_basis,
                notes: o.notes.clone(),
            })
            .as_ref(),
        &ImportFileInput { notes, ..input },
    )
    .await?;
    let saved = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)?;
    tx.commit().await?;
    let status = if old.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(saved)))
}

async fn close(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
) -> Result<Json<ImportFile>, ApiError> {
    let mut tx = state.db.begin().await?;
    let file = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)?;
    match file.status {
        ImportStatus::Closed => return Ok(Json(file)),
        ImportStatus::Received => {}
        _ => {
            return Err(ApiError::Conflict(
                "Dosya ancak mal geldikten sonra kapanır.".to_owned(),
            ));
        }
    }
    if file.costs.iter().any(|c| c.status == DocumentStatus::Draft) {
        return Err(ApiError::Conflict("Dağıtılmamış masraf var.".to_owned()));
    }
    sqlx::query("UPDATE import_files SET status = 'closed' WHERE id = $1")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "close",
            entity_type: FILE,
            entity_id: Some(id),
            summary: format!("İthalat dosyası kapandı: {}", file.file_no),
            changes: None,
        },
    )
    .await?;
    let closed = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)?;
    tx.commit().await?;
    Ok(Json(closed))
}

// ---------------------------------------------------------------------------
// Mal girişi
// ---------------------------------------------------------------------------

/// Mal geldi: dosyanın taslak faturaları kesinleşir (partiler açılır, avans kapanır), taslak
/// masraflar dağıtılır. Tek transaction.
async fn receive(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(request): ApiJson<ReceiveImport>,
) -> Result<Json<ImportFile>, ApiError> {
    let settings = settings::load(&state.db).await?;
    let mut tx = state.db.begin().await?;
    let status: String =
        sqlx::query_scalar("SELECT status FROM import_files WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    match status.as_str() {
        "received" | "closed" => {
            let file = load(&mut tx, id)
                .await?
                .ok_or_else(crate::error::missing::import_file)?;
            return Ok(Json(file));
        }
        "cancelled" => return Err(ApiError::Conflict("Dosya iptal edilmiş.".to_owned())),
        _ => {}
    }
    let drafts: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM purchase_invoices
          WHERE import_file_id = $1 AND status = 'draft' ORDER BY invoice_date, supplier_invoice_no",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    if drafts.is_empty() {
        return Err(ApiError::Conflict(
            "Dosyada mal girişi yapılacak fatura yok; önce tedarikçinin faturasını dosyaya bağlayın."
                .to_owned(),
        ));
    }
    // Ön ödemeler kilitlenir: aynı avans iki faturaya iki kez kapanmasın.
    sqlx::query("SELECT id FROM payments WHERE import_file_id = $1 FOR UPDATE")
        .bind(id)
        .execute(&mut *tx)
        .await?;
    let mut advances = advance_rows(&mut tx, id).await?;

    for invoice_id in drafts {
        sqlx::query("UPDATE purchase_invoices SET received_on = $2 WHERE id = $1")
            .bind(invoice_id)
            .bind(request.received_on)
            .execute(&mut *tx)
            .await?;
        let invoice =
            match purchases::begin_post(&mut tx, invoice_id, settings.period_lock_date).await? {
                Ok(invoice) => invoice,
                Err(_) => continue,
            };
        let (doc_rates, rate_try, eur_rate_try) =
            rates::document_rates(&state.db, invoice.invoice_date, invoice.currency).await?;
        let lines = purchases::receive_lines(&mut tx, &user, &invoice, doc_rates).await?;
        let gross = money(invoice.gross_amount, invoice.currency)?;

        // Avanslar, aynı para birimindekiler ödeme sırasıyla faturaya kapanır.
        let mut left = gross;
        let mut settlements = Vec::new();
        let mut used_now = Vec::new();
        for advance in advances.iter_mut() {
            if left.is_zero() || currency(&advance.currency)? != invoice.currency {
                continue;
            }
            let remaining = advance.amount - advance.used;
            if remaining <= Decimal::ZERO {
                continue;
            }
            let settled = money(remaining.min(left.amount()), invoice.currency)?;
            let full = Amounts {
                original: money(advance.amount, invoice.currency)?,
                try_amount: money(advance.amount_try, Currency::Try)?,
                eur_amount: money(advance.amount_eur, Currency::Eur)?,
            };
            // Açık kısım: tamamı eksi daha önce kullanılanın defter değeri.
            let open = if advance.used.is_zero() {
                full
            } else {
                full.checked_sub(
                    full.portion(money(advance.used, invoice.currency)?)
                        .map_err(|e| ApiError::internal(e.to_string()))?,
                )
                .map_err(|e| ApiError::internal(e.to_string()))?
            };
            let book = if settled == open.original {
                open
            } else {
                open.portion(settled)
                    .map_err(|e| ApiError::internal(e.to_string()))?
            };
            let at_invoice_rate = doc_rates
                .to_try(settled)
                .map_err(|e| ApiError::internal(e.to_string()))?;
            settlements.push(Settlement { open, settled });
            used_now.push((
                advance.id,
                settled.amount(),
                at_invoice_rate.amount() - book.try_amount.amount(),
            ));
            advance.used += settled.amount();
            left = left
                .checked_sub(settled)
                .map_err(|e| ApiError::internal(e.to_string()))?;
        }

        let entry = ImportReceipt {
            supplier_id: invoice.supplier_id,
            rates: doc_rates,
            lines,
            advances: settlements,
        }
        .post()
        .map_err(|e| ApiError::internal(e.to_string()))?;
        let description = format!(
            "İthalat mal girişi {} · {}",
            invoice.supplier_invoice_no, invoice.supplier_name
        );
        ledger::write(
            &mut tx,
            &user,
            ledger::Header {
                date: invoice.invoice_date,
                description: &description,
                source_type: purchases::DOC_TYPE,
                source_id: invoice_id,
            },
            &entry,
        )
        .await?;
        for (payment_id, amount, fx) in used_now {
            sqlx::query(
                "INSERT INTO payment_allocations (id, payment_id, purchase_invoice_id,
                                                  settled_amount, paid_amount, fx_difference_try,
                                                  created_by)
                 VALUES ($1, $2, $3, $4, $4, $5, $6)",
            )
            .bind(Uuid::now_v7())
            .bind(payment_id)
            .bind(invoice_id)
            .bind(amount)
            .bind(fx)
            .bind(user.id)
            .execute(&mut *tx)
            .await?;
        }
        let gross_amounts = doc_rates
            .amounts(gross)
            .map_err(|e| ApiError::internal(e.to_string()))?;
        sqlx::query(
            "UPDATE purchase_invoices
                SET status = 'posted', rate_try = $2, eur_rate_try = $3, gross_try = $4,
                    gross_eur = $5, posted_at = now(), posted_by = $6
              WHERE id = $1",
        )
        .bind(invoice_id)
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(gross_amounts.try_amount.amount())
        .bind(gross_amounts.eur_amount.amount())
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    }

    sqlx::query("UPDATE import_files SET status = 'received', received_on = $2 WHERE id = $1")
        .bind(id)
        .bind(request.received_on)
        .execute(&mut *tx)
        .await?;
    let drafts: Vec<Uuid> = sqlx::query_scalar(
        "SELECT id FROM import_costs WHERE import_file_id = $1 AND status = 'draft'
          ORDER BY cost_date, created_at",
    )
    .bind(id)
    .fetch_all(&mut *tx)
    .await?;
    for cost_id in drafts {
        post_cost(&mut tx, &state.db, &user, id, cost_id).await?;
    }
    let file = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "receive",
            entity_type: FILE,
            entity_id: Some(id),
            summary: format!(
                "İthalat malı geldi: {} · {} fatura, {} parti stoğa girdi",
                file.file_no,
                file.invoices.len(),
                file.lots.len()
            ),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(Json(file))
}

// ---------------------------------------------------------------------------
// Masraflar
// ---------------------------------------------------------------------------

async fn save_cost(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path((id, cost_id)): Path<(Uuid, Uuid)>,
    ApiJson(input): ApiJson<ImportCostInput>,
) -> Result<(StatusCode, Json<ImportFile>), ApiError> {
    let settings = settings::load(&state.db).await?;
    let description = input::optional(input.description.clone());
    let amount = input.amount.normalize();
    let vat = input.vat_amount.normalize();
    let mut errors = input::Errors::default();
    errors.decimal("amount", amount, "Tutar", 2, input::amount_limit());
    if amount <= Decimal::ZERO && !errors.has("amount") {
        errors.add("amount", "Tutar sıfırdan büyük olmalı.");
    }
    errors.decimal("vat_amount", vat, "KDV", 2, input::amount_limit());
    if input.payee_id.is_some() == input.money_account_id.is_some() {
        errors.add(
            "payee_id",
            "Masrafı kesen cariyi ya da ödendiği kasa/banka hesabını seçin (yalnızca birini).",
        );
    }
    errors.max_len_opt("description", description.as_ref(), "Açıklama", 200);
    // Kasadan/bankadan ödenen masraf o hesabın para biriminde olmalı: 3.500 TL'lik masraf
    // EUR hesabından "ödenirse" hesaptan 3.500 EUR çıkmış görünür.
    if let Some(account) = input.money_account_id {
        let found: Option<(String, bool)> =
            sqlx::query_as("SELECT currency, is_active FROM money_accounts WHERE id = $1")
                .bind(account)
                .fetch_optional(&state.db)
                .await?;
        match found {
            None => errors.add("money_account_id", "Hesap bulunamadı."),
            Some((_, false)) => errors.add(
                "money_account_id",
                "Bu hesap kullanımda değil. Başka bir hesap seçin.",
            ),
            Some((currency, true)) if currency != input.currency.code() => errors.add(
                "money_account_id",
                format!(
                    "Bu hesap {currency}; masraf {}. Masrafın para biriminde bir hesap seçin.",
                    input.currency
                ),
            ),
            Some(_) => {}
        }
    }
    errors.finish()?;

    let mut tx = state.db.begin().await?;
    let file_status: String =
        sqlx::query_scalar("SELECT status FROM import_files WHERE id = $1 FOR UPDATE")
            .bind(id)
            .fetch_optional(&mut *tx)
            .await?
            .ok_or(ApiError::NotFound)?;
    if matches!(file_status.as_str(), "closed" | "cancelled") {
        return Err(ApiError::Conflict(
            "Kapalı dosyaya masraf eklenmez.".to_owned(),
        ));
    }
    let existing: Option<(Uuid, String)> =
        sqlx::query_as("SELECT import_file_id, status FROM import_costs WHERE id = $1 FOR UPDATE")
            .bind(cost_id)
            .fetch_optional(&mut *tx)
            .await?;
    if let Some((file, status)) = &existing {
        if *file != id {
            return Err(ApiError::Conflict(
                "Bu masraf başka bir dosyada.".to_owned(),
            ));
        }
        if status != "draft" {
            // Kesinleşmiş masraf değişmez; aynı isteğin tekrarı olduğu gibi döner.
            let file = load(&mut tx, id)
                .await?
                .ok_or_else(crate::error::missing::import_file)?;
            return Ok((StatusCode::OK, Json(file)));
        }
    }
    if let Some(payee) = input.payee_id {
        let ok: bool = sqlx::query_scalar(
            "SELECT EXISTS (SELECT 1 FROM parties WHERE id = $1 AND is_supplier AND is_active)",
        )
        .bind(payee)
        .fetch_one(&mut *tx)
        .await?;
        if !ok {
            return Err(ApiError::field(
                "payee_id",
                "Masrafı kesen cari etkin bir tedarikçi olmalı.",
            ));
        }
    }
    let (rate_try, eur_rate_try) =
        rates::provisional_rates(&state.db, input.cost_date, input.currency).await;
    let amount_try = money(amount * rate_try, Currency::Try)?.amount();
    let amount_eur = match input.currency {
        Currency::Eur => amount,
        _ => money(amount_try / eur_rate_try, Currency::Eur)?.amount(),
    };
    if existing.is_none() {
        sqlx::query(
            "INSERT INTO import_costs (id, import_file_id, kind, description, cost_date, payee_id,
                                       money_account_id, currency, amount, vat_amount, rate_try,
                                       eur_rate_try, amount_try, amount_eur, vat_deductible,
                                       created_by)
             VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16)",
        )
        .bind(cost_id)
        .bind(id)
        .bind(kind_text(input.kind))
        .bind(&description)
        .bind(input.cost_date)
        .bind(input.payee_id)
        .bind(input.money_account_id)
        .bind(input.currency.code())
        .bind(amount)
        .bind(vat)
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(amount_try)
        .bind(amount_eur)
        .bind(settings.fields.import_vat_deductible)
        .bind(user.id)
        .execute(&mut *tx)
        .await?;
    } else {
        sqlx::query(
            "UPDATE import_costs
                SET kind = $2, description = $3, cost_date = $4, payee_id = $5,
                    money_account_id = $6, currency = $7, amount = $8, vat_amount = $9,
                    rate_try = $10, eur_rate_try = $11, amount_try = $12, amount_eur = $13
              WHERE id = $1",
        )
        .bind(cost_id)
        .bind(kind_text(input.kind))
        .bind(&description)
        .bind(input.cost_date)
        .bind(input.payee_id)
        .bind(input.money_account_id)
        .bind(input.currency.code())
        .bind(amount)
        .bind(vat)
        .bind(rate_try)
        .bind(eur_rate_try)
        .bind(amount_try)
        .bind(amount_eur)
        .execute(&mut *tx)
        .await?;
    }
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: if existing.is_none() {
                "create"
            } else {
                "update"
            },
            entity_type: COST,
            entity_id: Some(cost_id),
            summary: format!(
                "İthalat masrafı: {} {} {}",
                kind_label(input.kind),
                format::decimal(amount, 2),
                input.currency
            ),
            changes: None,
        },
    )
    .await?;
    // Mal gelmişse masraf hemen dağıtılır.
    if file_status == "received" {
        post_cost(&mut tx, &state.db, &user, id, cost_id).await?;
    }
    let file = load(&mut tx, id)
        .await?
        .ok_or_else(crate::error::missing::import_file)?;
    tx.commit().await?;
    let status = if existing.is_none() {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(file)))
}

async fn delete_cost(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path((id, cost_id)): Path<(Uuid, Uuid)>,
) -> Result<StatusCode, ApiError> {
    let mut tx = state.db.begin().await?;
    let found: Option<String> = sqlx::query_scalar(
        "SELECT status FROM import_costs WHERE id = $1 AND import_file_id = $2 FOR UPDATE",
    )
    .bind(cost_id)
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    match found.as_deref() {
        None => return Ok(StatusCode::NO_CONTENT),
        Some("draft") => {}
        Some(_) => {
            return Err(ApiError::Conflict("Dağıtılmış masraf silinmez.".to_owned()));
        }
    }
    sqlx::query("DELETE FROM import_costs WHERE id = $1")
        .bind(cost_id)
        .execute(&mut *tx)
        .await?;
    audit::record(
        &mut tx,
        &user,
        audit::Entry {
            action: "delete",
            entity_type: COST,
            entity_id: Some(cost_id),
            summary: "Taslak ithalat masrafı silindi".to_owned(),
            changes: None,
        },
    )
    .await?;
    tx.commit().await?;
    Ok(StatusCode::NO_CONTENT)
}

/// Dosyanın kesinleşmiş alış kalemi ve açtığı parti.
#[derive(sqlx::FromRow)]
struct LotLine {
    line_id: Uuid,
    lot_id: Uuid,
    quantity: i32,
    on_hand: i32,
    net_amount: Decimal,
    rate_try: Decimal,
    cost_currency: String,
}

/// Masrafı dosyanın partilerine dağıtır ve kesinleştirir.
async fn post_cost(
    connection: &mut PgConnection,
    db: &sqlx::PgPool,
    user: &CurrentUser,
    file_id: Uuid,
    cost_id: Uuid,
) -> Result<(), ApiError> {
    #[allow(clippy::type_complexity)]
    let (kind, cost_date, payee_id, money_account_id, cur, amount, vat_amount, deductible): (
        String,
        Date,
        Option<Uuid>,
        Option<Uuid>,
        String,
        Decimal,
        Decimal,
        bool,
    ) = sqlx::query_as(
        "SELECT kind, cost_date, payee_id, money_account_id, currency, amount, vat_amount,
                vat_deductible
           FROM import_costs WHERE id = $1",
    )
    .bind(cost_id)
    .fetch_one(&mut *connection)
    .await?;
    let cost_currency = currency(&cur)?;
    let basis: String =
        sqlx::query_scalar("SELECT allocation_basis FROM import_files WHERE id = $1")
            .bind(file_id)
            .fetch_one(&mut *connection)
            .await?;
    let lines: Vec<LotLine> = sqlx::query_as(
        "SELECT l.id AS line_id, pl.lot_id, l.quantity, b.quantity AS on_hand, l.net_amount,
                i.rate_try, lo.cost_currency
           FROM purchase_invoices i
           JOIN purchase_invoice_lines l ON l.invoice_id = i.id
           JOIN purchase_line_lots pl ON pl.line_id = l.id
           JOIN lots lo ON lo.id = pl.lot_id
           JOIN lot_balances b ON b.lot_id = lo.id
          WHERE i.import_file_id = $1 AND i.status = 'posted'
          ORDER BY i.invoice_date, l.line_no
          FOR UPDATE OF lo",
    )
    .bind(file_id)
    .fetch_all(&mut *connection)
    .await?;
    if lines.is_empty() {
        return Err(ApiError::Conflict(
            "Dosyada stoğa girmiş kalem yok; masraf dağıtılamaz.".to_owned(),
        ));
    }
    let weights: Vec<Decimal> = lines
        .iter()
        .map(|l| {
            if basis == "quantity" {
                Decimal::from(l.quantity)
            } else {
                l.net_amount * l.rate_try
            }
        })
        .collect();

    let (doc_rates, rate_try, eur_rate_try) =
        rates::document_rates(db, cost_date, cost_currency).await?;
    let internal = |e: &dyn std::fmt::Display| ApiError::internal(e.to_string());
    let net = doc_rates
        .amounts(money(amount, cost_currency)?)
        .map_err(|e| internal(&e))?;
    let vat = doc_rates
        .amounts(money(vat_amount, cost_currency)?)
        .map_err(|e| internal(&e))?;
    let shares =
        distribute_cost(net.try_amount, net.eur_amount, &weights).map_err(|e| internal(&e))?;
    let cost = CostPosting {
        paid_with: match (payee_id, money_account_id) {
            (Some(payee), _) => PaidWith::Supplier(payee),
            (None, Some(account)) => PaidWith::MoneyAccount(account),
            (None, None) => return Err(ApiError::internal("masrafın ödeme yeri yok")),
        },
        net,
        vat,
        vat_deductible: deductible,
        allocations: lines
            .iter()
            .zip(&shares)
            .map(|(line, share)| LotShare {
                lot_id: line.lot_id,
                share: *share,
            })
            .collect(),
    };
    let lot_costs = cost.lot_costs().map_err(|e| internal(&e))?;
    let entry = cost.post().map_err(|e| internal(&e))?;
    let label = format!(
        "İthalat masrafı ({}) {} {}",
        kind_label(kind_of(&kind)),
        format::decimal(amount, 2),
        cost_currency
    );
    ledger::write(
        connection,
        user,
        ledger::Header {
            date: cost_date,
            description: &label,
            source_type: COST,
            source_id: cost_id,
        },
        &entry,
    )
    .await?;

    // Satılmış kısmın payı satılan malın maliyetine aktarılır; partinin birim maliyeti artar.
    let mut adjustment = Vec::new();
    for (line, lot_cost) in lines.iter().zip(&lot_costs) {
        let quantity = Decimal::from(line.quantity);
        let sold = Decimal::from(line.quantity - line.on_hand);
        let share_try = lot_cost.share.try_amount.amount();
        let share_eur = lot_cost.share.eur_amount.amount();
        if sold > Decimal::ZERO {
            let part_try = money(share_try * sold / quantity, Currency::Try)?;
            let part_eur = money(share_eur * sold / quantity, Currency::Eur)?;
            if !part_try.is_zero() {
                let amounts = Amounts {
                    original: part_try,
                    try_amount: part_try,
                    eur_amount: part_eur,
                };
                adjustment.push(
                    JournalLine::new(AccountRef::Rule(RuleKey::Cogs), Side::Debit, amounts)
                        .map_err(|e| internal(&e))?,
                );
                adjustment.push(
                    JournalLine::new(AccountRef::Rule(RuleKey::StockGoods), Side::Credit, amounts)
                        .map_err(|e| internal(&e))?
                        .with_lot(line.lot_id),
                );
            }
        }
        let per_unit = |total: Decimal| {
            (total / quantity).round_dp_with_strategy(4, RoundingStrategy::MidpointAwayFromZero)
        };
        let add_try = per_unit(share_try);
        let add_eur = per_unit(share_eur);
        let add_orig = match currency(&line.cost_currency)? {
            Currency::Try => add_try,
            Currency::Eur => add_eur,
            _ => per_unit(share_try / line.rate_try),
        };
        sqlx::query(
            "UPDATE lots SET unit_cost_orig = unit_cost_orig + $2, unit_cost_try = unit_cost_try + $3,
                             unit_cost_eur = unit_cost_eur + $4
              WHERE id = $1",
        )
        .bind(line.lot_id)
        .bind(add_orig)
        .bind(add_try)
        .bind(add_eur)
        .execute(&mut *connection)
        .await?;
        sqlx::query(
            "INSERT INTO import_cost_allocations (cost_id, line_id, amount_try, amount_eur)
             VALUES ($1, $2, $3, $4)",
        )
        .bind(cost_id)
        .bind(line.line_id)
        .bind(share_try)
        .bind(share_eur)
        .execute(&mut *connection)
        .await?;
    }
    if !adjustment.is_empty() {
        let entry = JournalEntry::new(adjustment).map_err(|e| internal(&e))?;
        ledger::write(
            connection,
            user,
            ledger::Header {
                date: cost_date,
                description: &format!("{label}: satılmış malın payı"),
                source_type: COST,
                source_id: cost_id,
            },
            &entry,
        )
        .await?;
    }
    sqlx::query(
        "UPDATE import_costs
            SET status = 'posted', rate_try = $2, eur_rate_try = $3, amount_try = $4,
                amount_eur = $5, posted_at = now(), posted_by = $6
          WHERE id = $1",
    )
    .bind(cost_id)
    .bind(rate_try)
    .bind(eur_rate_try)
    .bind(net.try_amount.amount())
    .bind(net.eur_amount.amount())
    .bind(user.id)
    .execute(&mut *connection)
    .await?;
    Ok(())
}
