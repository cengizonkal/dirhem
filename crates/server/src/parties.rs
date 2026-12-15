//! Cari kartları: müşteriler ve tedarikçiler (PLAN.md 6.2).
//!
//! Müşteri, tedarikçi ve personel aynı tabloda durur. Bu uçlar müşteri ve tedarikçi rollerini
//! yönetir; personel kartı Faz 2'de gelir ve `is_employee` bayrağına burada dokunulmaz.

use axum::extract::{Path, Query, State};
use axum::http::StatusCode;
use axum::routing::get;
use axum::{Extension, Json, Router};
use dirhem_api_types::{
    CreditLimit, CurrentUser, Party, PartyInput, Permission, SupplierOrigin, SupplierPaymentTerms,
};
use rust_decimal::Decimal;
use serde::Deserialize;
use sqlx::PgConnection;
use uuid::Uuid;

use crate::error::{ApiError, ApiJson};
use crate::{AppState, audit, authz, input};

pub fn protected_routes() -> Router<AppState> {
    Router::new()
        .route("/api/v1/parties", get(list))
        .route("/api/v1/parties/{id}", get(one).put(save))
}

macro_rules! columns {
    () => {
        "id, name, is_customer, is_supplier, tax_office, tax_no, address, phone, email, \
         default_currency, payment_term_days, default_discount_percent, supplier_origin, \
         supplier_payment_terms, iban, swift, notes, is_active, is_e_invoice_user"
    };
}

#[derive(sqlx::FromRow)]
struct Row {
    id: Uuid,
    name: String,
    is_customer: bool,
    is_supplier: bool,
    tax_office: Option<String>,
    tax_no: Option<String>,
    address: Option<String>,
    phone: Option<String>,
    email: Option<String>,
    default_currency: Option<String>,
    payment_term_days: Option<i32>,
    default_discount_percent: Decimal,
    supplier_origin: Option<String>,
    supplier_payment_terms: Option<String>,
    iban: Option<String>,
    swift: Option<String>,
    notes: Option<String>,
    is_active: bool,
    is_e_invoice_user: bool,
}

impl Row {
    fn into_party(self, credit_limits: Vec<CreditLimit>) -> Result<Party, ApiError> {
        let id = self.id;
        let corrupt = |what: &str| ApiError::internal(format!("cari {id}: geçersiz {what}"));
        Ok(Party {
            id,
            fields: PartyInput {
                default_currency: self
                    .default_currency
                    .map(|code| code.parse())
                    .transpose()
                    .map_err(|_| corrupt("para birimi"))?,
                payment_term_days: self
                    .payment_term_days
                    .map(u32::try_from)
                    .transpose()
                    .map_err(|_| corrupt("vade"))?,
                supplier_origin: match self.supplier_origin.as_deref() {
                    None => None,
                    Some("abroad") => Some(SupplierOrigin::Abroad),
                    Some("turkey") => Some(SupplierOrigin::Turkey),
                    Some("trnc") => Some(SupplierOrigin::Trnc),
                    Some(_) => return Err(corrupt("tedarikçi yeri")),
                },
                supplier_payment_terms: match self.supplier_payment_terms.as_deref() {
                    None => None,
                    Some("prepaid") => Some(SupplierPaymentTerms::Prepaid),
                    Some("deferred") => Some(SupplierPaymentTerms::Deferred),
                    Some(_) => return Err(corrupt("ödeme koşulu")),
                },
                // numeric(5,2) `5.00` döndürür; istekteki `5` ile aynı biçime indirilir.
                default_discount_percent: self.default_discount_percent.normalize(),
                credit_limits,
                name: self.name,
                is_customer: self.is_customer,
                is_supplier: self.is_supplier,
                tax_office: self.tax_office,
                tax_no: self.tax_no,
                address: self.address,
                phone: self.phone,
                email: self.email,
                iban: self.iban,
                swift: self.swift,
                notes: self.notes,
                is_active: self.is_active,
                is_e_invoice_user: self.is_e_invoice_user,
            },
        })
    }
}

/// Carilerin risk limitleri.
async fn credit_limits(
    connection: &mut PgConnection,
    ids: &[Uuid],
) -> Result<Vec<(Uuid, CreditLimit)>, ApiError> {
    let rows: Vec<(Uuid, String, Decimal)> = sqlx::query_as(
        "SELECT party_id, currency, amount FROM party_credit_limits
          WHERE party_id = ANY($1)",
    )
    .bind(ids)
    .fetch_all(connection)
    .await?;
    rows.into_iter()
        .map(|(party_id, currency, amount)| {
            let currency = currency.parse().map_err(|_| {
                ApiError::internal(format!("cari {party_id}: geçersiz risk limiti para birimi"))
            })?;
            Ok((
                party_id,
                CreditLimit {
                    currency,
                    amount: amount.normalize(),
                },
            ))
        })
        .collect()
}

async fn load(connection: &mut PgConnection, rows: Vec<Row>) -> Result<Vec<Party>, ApiError> {
    let ids: Vec<Uuid> = rows.iter().map(|row| row.id).collect();
    let mut limits = credit_limits(&mut *connection, &ids).await?;
    rows.into_iter()
        .map(|row| {
            let mut own: Vec<CreditLimit> = limits
                .extract_if(.., |(party_id, _)| *party_id == row.id)
                .map(|(_, limit)| limit)
                .collect();
            // Kaydederken de bu sırayla dizilir (`normalize`); iki taraf aynı olmalı ki
            // denetim izi değişmeyen limiti değişmiş saymasın.
            own.sort_by_key(|limit| limit.currency);
            row.into_party(own)
        })
        .collect()
}

#[derive(Deserialize, Default, Clone, Copy, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
enum RoleFilter {
    #[default]
    All,
    Customer,
    Supplier,
}

#[derive(Deserialize)]
struct ListQuery {
    /// Unvan, vergi numarası ya da telefonda aranacak metin.
    #[serde(default)]
    q: String,
    #[serde(default)]
    role: RoleFilter,
    #[serde(default)]
    include_inactive: bool,
}

async fn list(
    State(state): State<AppState>,
    Query(query): Query<ListQuery>,
) -> Result<Json<Vec<Party>>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let rows: Vec<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM parties
          WHERE (is_customer OR is_supplier)
            AND ($1 OR is_active)
            AND ($2 <> 'customer' OR is_customer)
            AND ($2 <> 'supplier' OR is_supplier)
            AND search_fold(name || ' ' || coalesce(tax_no, '') || ' ' || coalesce(phone, ''))
                LIKE '%' || search_fold($3) || '%'
          ORDER BY name COLLATE \"tr-x-icu\"
          LIMIT 500"
    ))
    .bind(query.include_inactive)
    .bind(match query.role {
        RoleFilter::All => "all",
        RoleFilter::Customer => "customer",
        RoleFilter::Supplier => "supplier",
    })
    .bind(input::like_needle(&query.q))
    .fetch_all(&mut *connection)
    .await?;
    load(&mut connection, rows).await.map(Json)
}

async fn one(State(state): State<AppState>, Path(id): Path<Uuid>) -> Result<Json<Party>, ApiError> {
    let mut connection = state.db.acquire().await?;
    let row: Option<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM parties WHERE id = $1 AND (is_customer OR is_supplier)"
    ))
    .bind(id)
    .fetch_optional(&mut *connection)
    .await?;
    let row = row.ok_or_else(crate::error::missing::party)?;
    let mut parties = load(&mut connection, vec![row]).await?;
    parties
        .pop()
        .ok_or_else(crate::error::missing::party)
        .map(Json)
}

/// Cariyi ekler ya da günceller. Kimliği istemci üretir: aynı istek iki kez gelirse
/// ikinci kayıt açılmaz.
async fn save(
    State(state): State<AppState>,
    Extension(user): Extension<CurrentUser>,
    Path(id): Path<Uuid>,
    ApiJson(input): ApiJson<PartyInput>,
) -> Result<(StatusCode, Json<Party>), ApiError> {
    authz::require(&user, Permission::CardWrite)?;
    let input = normalize(input);
    validate(&input)?;

    let mut tx = state.db.begin().await?;
    let existing: Option<Row> = sqlx::query_as(concat!(
        "SELECT ",
        columns!(),
        " FROM parties WHERE id = $1 FOR UPDATE"
    ))
    .bind(id)
    .fetch_optional(&mut *tx)
    .await?;
    let old = match existing {
        Some(row) => load(&mut tx, vec![row]).await?.pop(),
        None => None,
    };
    let created = old.is_none();

    let sql = if created {
        "INSERT INTO parties (id, name, is_customer, is_supplier, tax_office, tax_no, address, phone,
                              email, default_currency, payment_term_days, default_discount_percent,
                              supplier_origin, supplier_payment_terms, iban, swift, notes, is_active,
                              created_by, is_e_invoice_user)
         VALUES ($1, $2, $3, $4, $5, $6, $7, $8, $9, $10, $11, $12, $13, $14, $15, $16, $17, $18, $19,
                 $20)"
    } else {
        // Personel olarak da kayıtlı bir cari müşteri/tedarikçi rolünden çıkarılabilir;
        // CHECK (is_customer OR is_supplier OR is_employee) bunu korur.
        "UPDATE parties
            SET name = $2, is_customer = $3, is_supplier = $4, tax_office = $5, tax_no = $6,
                address = $7, phone = $8, email = $9, default_currency = $10,
                payment_term_days = $11, default_discount_percent = $12, supplier_origin = $13,
                supplier_payment_terms = $14, iban = $15, swift = $16, notes = $17, is_active = $18,
                is_e_invoice_user = $20
          WHERE id = $1 AND $19::uuid IS NOT NULL"
    };
    sqlx::query(sql)
        .bind(id)
        .bind(&input.name)
        .bind(input.is_customer)
        .bind(input.is_supplier)
        .bind(&input.tax_office)
        .bind(&input.tax_no)
        .bind(&input.address)
        .bind(&input.phone)
        .bind(&input.email)
        .bind(input.default_currency.map(|c| c.code()))
        .bind(input.payment_term_days.map(i64::from))
        .bind(input.default_discount_percent)
        .bind(input.supplier_origin.map(|origin| match origin {
            SupplierOrigin::Abroad => "abroad",
            SupplierOrigin::Turkey => "turkey",
            SupplierOrigin::Trnc => "trnc",
        }))
        .bind(input.supplier_payment_terms.map(|terms| match terms {
            SupplierPaymentTerms::Prepaid => "prepaid",
            SupplierPaymentTerms::Deferred => "deferred",
        }))
        .bind(&input.iban)
        .bind(&input.swift)
        .bind(&input.notes)
        .bind(input.is_active)
        .bind(user.id)
        .bind(input.is_e_invoice_user)
        .execute(&mut *tx)
        .await?;

    let old_limits = old.as_ref().map(|p| &p.fields.credit_limits);
    if old_limits != Some(&input.credit_limits) {
        sqlx::query("DELETE FROM party_credit_limits WHERE party_id = $1")
            .bind(id)
            .execute(&mut *tx)
            .await?;
        for limit in &input.credit_limits {
            sqlx::query(
                "INSERT INTO party_credit_limits (party_id, currency, amount) VALUES ($1, $2, $3)",
            )
            .bind(id)
            .bind(limit.currency.code())
            .bind(limit.amount)
            .execute(&mut *tx)
            .await?;
        }
    }

    audit::record_save(
        &mut tx,
        &user,
        audit::Card {
            entity_type: "party",
            entity_id: Some(id),
            noun: "Cari",
            label: &input.name,
        },
        old.as_ref().map(|old| &old.fields),
        &input,
    )
    .await?;
    tx.commit().await?;

    let status = if created {
        StatusCode::CREATED
    } else {
        StatusCode::OK
    };
    Ok((status, Json(Party { id, fields: input })))
}

/// Metinleri kırpar, boşları "yok" sayar; rolüne uymayan alanları temizler.
fn normalize(mut input: PartyInput) -> PartyInput {
    input.name = input.name.trim().to_owned();
    for field in [
        &mut input.tax_office,
        &mut input.tax_no,
        &mut input.address,
        &mut input.phone,
        &mut input.email,
        &mut input.notes,
    ] {
        *field = input::optional(field.take());
    }
    input.iban = input::compact_upper(input.iban);
    input.swift = input::compact_upper(input.swift);
    input.default_discount_percent = input.default_discount_percent.normalize();
    for limit in &mut input.credit_limits {
        limit.amount = limit.amount.normalize();
    }
    input.credit_limits.sort_by_key(|limit| limit.currency);
    if !input.is_customer {
        // İskonto, risk limiti ve e-Fatura işareti yalnızca müşteride anlamlı.
        input.is_e_invoice_user = false;
        input.default_discount_percent = Decimal::ZERO;
        input.credit_limits.clear();
    }
    if !input.is_supplier {
        input.supplier_origin = None;
        input.supplier_payment_terms = None;
    }
    input
}

fn validate(input: &PartyInput) -> Result<(), ApiError> {
    let mut errors = input::Errors::default();
    errors.required("name", &input.name, "Unvan", 200);
    if !input.is_customer && !input.is_supplier {
        errors.add("roles", "Müşteri, tedarikçi ya da ikisini birden seçin.");
    }
    errors.max_len_opt(
        "tax_office",
        input.tax_office.as_ref(),
        "Vergi dairesi",
        100,
    );
    errors.max_len_opt("tax_no", input.tax_no.as_ref(), "Vergi numarası", 20);
    if input.is_e_invoice_user
        && !input.tax_no.as_ref().is_some_and(|no| {
            let digits: String = no.chars().filter(|c| !c.is_whitespace()).collect();
            dirhem_domain::e_invoice::is_vkn(&digits)
        })
    {
        errors.add(
            "tax_no",
            "e-Fatura kullanan müşterinin 9 haneli VKN'sini yazın.",
        );
    }
    errors.max_len_opt("address", input.address.as_ref(), "Adres", 500);
    errors.max_len_opt("phone", input.phone.as_ref(), "Telefon", 50);
    errors.max_len_opt("notes", input.notes.as_ref(), "Notlar", 2000);
    if let Some(email) = &input.email {
        if !input::looks_like_email(email) {
            errors.add("email", "E-posta adresi geçersiz. Örnek: info@firma.com");
        }
        errors.max_len("email", email, "E-posta", 200);
    }
    if let Some(iban) = &input.iban
        && !input::is_valid_iban(iban)
    {
        errors.add("iban", "IBAN geçersiz; harfleri ve rakamları kontrol edin.");
    }
    if let Some(swift) = &input.swift
        && !input::is_valid_swift(swift)
    {
        errors.add(
            "swift",
            "SWIFT kodu 8 ya da 11 karakter olmalı. Örnek: ISBKTRIS",
        );
    }
    if input.payment_term_days.is_some_and(|days| days > 3650) {
        errors.add("payment_term_days", "Vade en çok 3650 gün olabilir.");
    }
    errors.decimal(
        "default_discount_percent",
        input.default_discount_percent,
        "İskonto",
        2,
        Decimal::from(101),
    );
    if input.default_discount_percent > Decimal::from(100) {
        errors.add("default_discount_percent", "İskonto en çok %100 olabilir.");
    }
    for (index, limit) in input.credit_limits.iter().enumerate() {
        errors.decimal(
            "credit_limits",
            limit.amount,
            "Risk limiti",
            2,
            input::amount_limit(),
        );
        if input.credit_limits[..index]
            .iter()
            .any(|other| other.currency == limit.currency)
        {
            errors.add(
                "credit_limits",
                format!("{} için birden fazla risk limiti girilmiş.", limit.currency),
            );
        }
    }
    errors.finish()
}
