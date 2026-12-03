//! Hesap bildirisi: carinin bugün açık faturaları, bekleme günü, gecikmesi ve durumuyla. Eski
//! programın "Hesap bildirisi"nin karşılığıdır; müşteriye PDF olarak gönderilir.
//!
//! Açık faturalar ve açılış kalemleri vade listesiyle aynı kaynaktan gelir
//! (`payments::open_documents`). Faturaya eşlenmemiş tahsilat ya da ödeme bölümün altında
//! düşülür; böylece net tutar carinin bakiyesiyle aynı yere varır.

use std::collections::BTreeMap;

use axum::extract::{Path, Query, State};
use axum::response::IntoResponse;
use axum::routing::get;
use axum::{Json, Router};
use dirhem_api_types::{OpenStatement, OpenStatementItem, OpenStatementSection, PaymentDirection};
use dirhem_domain::aging::{self, AgingStatus};
use dirhem_domain::{Currency, format};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgPool;
use uuid::Uuid;

use crate::cash::currency_of;
use crate::error::ApiError;
use crate::{AppState, payments, settings};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/parties/{id}/open-statement", get(open_statement))
        .route(
            "/api/v1/parties/{id}/open-statement.pdf",
            get(open_statement_pdf),
        )
}

#[derive(Deserialize)]
struct OpenStatementQuery {
    /// Verilirse yalnız o para biriminin bölümleri.
    currency: Option<Currency>,
}

/// Carinin kartından hesap bildirisine gerekenler.
struct PartyCard {
    name: String,
    default_currency: Option<Currency>,
    address: Option<String>,
    tax_office: Option<String>,
    tax_no: Option<String>,
    phone: Option<String>,
}

async fn party_card(db: &PgPool, party_id: Uuid) -> Result<PartyCard, ApiError> {
    #[allow(clippy::type_complexity)]
    let row: Option<(
        String,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
        Option<String>,
    )> = sqlx::query_as(
        "SELECT name, default_currency, address, tax_office, tax_no, phone
           FROM parties WHERE id = $1",
    )
    .bind(party_id)
    .fetch_optional(db)
    .await?;
    let (name, default_currency, address, tax_office, tax_no, phone) =
        row.ok_or(ApiError::NotFound)?;
    Ok(PartyCard {
        name,
        default_currency: default_currency.as_deref().map(currency_of).transpose()?,
        address,
        tax_office,
        tax_no,
        phone,
    })
}

/// Hesap bildirisi: önce alacaklar, sonra borçlarımız; her yönde carinin para birimi önce.
async fn build(
    db: &PgPool,
    party_id: Uuid,
    party: &PartyCard,
    only: Option<Currency>,
) -> Result<OpenStatement, ApiError> {
    let mut connection = db.acquire().await?;
    let today = payments::today(&mut connection).await?;
    let mut documents = Vec::new();
    for direction in [PaymentDirection::In, PaymentDirection::Out] {
        let found =
            payments::open_documents(&mut connection, direction, None, Some(party_id), false)
                .await?;
        documents.extend(found.into_iter().map(|document| (direction, document)));
    }
    // Faturaya eşlenmemiş tahsilat ve ödemeler (avans), yön ve para birimine göre.
    let unapplied: Vec<(String, String, Decimal)> = sqlx::query_as(
        "SELECT direction, currency, sum(unapplied)
           FROM (SELECT pay.direction, pay.currency,
                        pay.amount - coalesce((SELECT sum(a.paid_amount) FROM payment_allocations a
                                                WHERE a.payment_id = pay.id AND a.voided_at IS NULL), 0)
                            AS unapplied
                   FROM payments pay
                  WHERE pay.party_id = $1 AND pay.status = 'posted') p
          WHERE unapplied > 0
          GROUP BY direction, currency",
    )
    .bind(party_id)
    .fetch_all(&mut *connection)
    .await?;

    // Sıra anahtarı: yön (alacak önce), carinin para birimi önce, sonra koduyla.
    let key = |direction: PaymentDirection, currency: Currency| {
        (
            direction == PaymentDirection::Out,
            Some(currency) != party.default_currency,
            currency.code(),
        )
    };
    let mut sections: BTreeMap<_, OpenStatementSection> = BTreeMap::new();
    for (direction, document) in documents {
        if only.is_some_and(|wanted| wanted != document.currency) {
            continue;
        }
        let waiting = aging::waiting_days(document.document_date, today);
        let open = document.open.original.amount();
        let section = sections
            .entry(key(direction, document.currency))
            .or_insert_with(|| empty_section(direction, document.currency));
        section.total_open += open;
        section.items.push(OpenStatementItem {
            document_kind: document.kind,
            document_id: document.id,
            document_no: document.document_no,
            document_date: document.document_date,
            due_date: document.due_date,
            gross_amount: document.gross,
            open_amount: open,
            waiting_days: waiting,
            overdue_days: aging::overdue_days(document.due_date, today),
            status: AgingStatus::from_waiting_days(waiting),
        });
    }
    for (direction, currency, amount) in unapplied {
        let direction = match direction.as_str() {
            "in" => PaymentDirection::In,
            "out" => PaymentDirection::Out,
            other => return Err(ApiError::internal(format!("bilinmeyen yön: {other}"))),
        };
        let currency = currency_of(&currency)?;
        if only.is_some_and(|wanted| wanted != currency) {
            continue;
        }
        sections
            .entry(key(direction, currency))
            .or_insert_with(|| empty_section(direction, currency))
            .unapplied += amount;
    }
    let sections = sections
        .into_values()
        .map(|mut section| {
            section.items.sort_by(|a, b| {
                (a.document_date, &a.document_no).cmp(&(b.document_date, &b.document_no))
            });
            section.net = section.total_open - section.unapplied;
            section
        })
        .collect();
    Ok(OpenStatement {
        party_id,
        party_name: party.name.clone(),
        as_of: today,
        sections,
    })
}

fn empty_section(direction: PaymentDirection, currency: Currency) -> OpenStatementSection {
    OpenStatementSection {
        direction,
        currency,
        items: Vec::new(),
        total_open: Decimal::ZERO,
        unapplied: Decimal::ZERO,
        net: Decimal::ZERO,
    }
}

async fn open_statement(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<OpenStatementQuery>,
) -> Result<Json<OpenStatement>, ApiError> {
    let party = party_card(&state.db, party_id).await?;
    build(&state.db, party_id, &party, query.currency)
        .await
        .map(Json)
}

/// Bölümün başlığı, üstteki özetteki adı ve eşlenmemiş satırının adı.
fn section_labels(direction: PaymentDirection) -> (&'static str, &'static str, &'static str) {
    match direction {
        PaymentDirection::In => ("Açık faturalar", "Bakiye", "Eşlenmemiş tahsilat"),
        PaymentDirection::Out => (
            "Ödenecek alış faturaları",
            "Bizim borcumuz",
            "Eşlenmemiş ödeme",
        ),
    }
}

/// Hesap bildirisinin PDF'i (düz A4): müşteriye gönderilir ya da basılır.
async fn open_statement_pdf(
    State(state): State<AppState>,
    Path(party_id): Path<Uuid>,
    Query(query): Query<OpenStatementQuery>,
) -> Result<axum::response::Response, ApiError> {
    use dirhem_print::{Header, OpenStatementDoc, OpenStatementPrintSection, OpenStatementRow};

    let party = party_card(&state.db, party_id).await?;
    let statement = build(&state.db, party_id, &party, query.currency).await?;
    // Müşteri faturayı matbu numarasıyla bilir: çıktı program numarası yerine onu basar.
    let form_numbers = {
        let mut connection = state.db.acquire().await?;
        payments::form_numbers(&mut connection, party_id).await?
    };
    let company = settings::load(&state.db).await?.fields;
    let printed_at: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE coalesce((SELECT timezone FROM company_settings), 'Europe/Nicosia'),
                        'DD.MM.YYYY HH24:MI')",
    )
    .fetch_one(&state.db)
    .await?;
    let tax = |office: Option<String>, no: Option<String>| {
        [office, no]
            .into_iter()
            .flatten()
            .filter(|part| !part.trim().is_empty())
            .collect::<Vec<_>>()
            .join(" · ")
    };
    let days = |days: i32| format!("{days} gün");
    let sections = statement
        .sections
        .iter()
        .map(|section| {
            let (title, headline, unapplied_label) = section_labels(section.direction);
            let code = section.currency.to_string();
            OpenStatementPrintSection {
                title: format!("{title} · {code}"),
                headline: headline.to_owned(),
                currency: code,
                rows: section
                    .items
                    .iter()
                    .map(|item| OpenStatementRow {
                        date: format::date(item.document_date),
                        document: form_numbers
                            .get(&item.document_id)
                            .unwrap_or(&item.document_no)
                            .clone(),
                        due: format::date(item.due_date),
                        amount: format::decimal(item.gross_amount, 2),
                        open: format::decimal(item.open_amount, 2),
                        waiting: days(item.waiting_days),
                        overdue: item.overdue_days.map(days).unwrap_or_default(),
                        status: item.status.label().to_owned(),
                        level: match item.status {
                            AgingStatus::Waiting => "waiting",
                            AgingStatus::Attention => "attention",
                            AgingStatus::Late => "late",
                            AgingStatus::Critical => "critical",
                        }
                        .to_owned(),
                    })
                    .collect(),
                total_open: format::decimal(section.total_open, 2),
                unapplied_label: unapplied_label.to_owned(),
                unapplied: if section.unapplied.is_zero() {
                    String::new()
                } else {
                    format::decimal(section.unapplied, 2)
                },
                net: format::decimal(section.net, 2),
            }
        })
        .collect();
    let doc = OpenStatementDoc {
        company: crate::settings::print_header(&company),
        logo: crate::logo::load(&state.db).await?,
        party: Header {
            name: party.name,
            address: party.address.unwrap_or_default(),
            tax: tax(party.tax_office, party.tax_no),
            phone: party.phone.unwrap_or_default(),
        },
        as_of: format::date(statement.as_of),
        sections,
        printed_at,
        note: aging::NOTE.to_owned(),
    };
    let rendered = tokio::task::spawn_blocking(move || doc.render())
        .await
        .map_err(ApiError::internal)?
        .map_err(ApiError::internal)?;
    Ok((
        [
            (
                axum::http::header::CONTENT_TYPE,
                "application/pdf".to_owned(),
            ),
            (
                axum::http::header::CONTENT_DISPOSITION,
                "inline; filename=\"hesap-bildirisi.pdf\"".to_owned(),
            ),
        ],
        rendered.pdf,
    )
        .into_response())
}
