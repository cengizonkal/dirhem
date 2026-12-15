//! Cari kartlarının API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{
    CreditLimit, Party, PartyInput, ProblemCode, SupplierOrigin, SupplierPaymentTerms,
};
use dirhem_domain::Currency;
use rust_decimal::{Decimal, dec};
use sqlx::PgPool;
use uuid::Uuid;

fn clinic() -> PartyInput {
    PartyInput {
        name: "X Tüp Bebek Merkezi".to_owned(),
        is_customer: true,
        is_supplier: false,
        tax_office: Some("Lefkoşa".to_owned()),
        tax_no: Some("123456789".to_owned()),
        address: Some("Lefkoşa".to_owned()),
        phone: Some("0392 000 00 00".to_owned()),
        email: Some("info@xtupbebek.com".to_owned()),
        default_currency: Some(Currency::Eur),
        payment_term_days: Some(60),
        default_discount_percent: dec!(5),
        credit_limits: vec![CreditLimit {
            currency: Currency::Eur,
            amount: dec!(10000),
        }],
        supplier_origin: None,
        supplier_payment_terms: None,
        iban: None,
        swift: None,
        notes: None,
        is_active: true,
        is_e_invoice_user: false,
    }
}

fn supplier() -> PartyInput {
    PartyInput {
        name: "Ilık Lab GmbH".to_owned(),
        is_customer: false,
        is_supplier: true,
        tax_office: None,
        tax_no: None,
        address: None,
        phone: None,
        email: None,
        default_currency: Some(Currency::Eur),
        payment_term_days: None,
        default_discount_percent: Decimal::ZERO,
        credit_limits: Vec::new(),
        supplier_origin: Some(SupplierOrigin::Abroad),
        supplier_payment_terms: Some(SupplierPaymentTerms::Prepaid),
        iban: Some("DE89370400440532013000".to_owned()),
        swift: Some("COBADEFFXXX".to_owned()),
        notes: None,
        is_active: true,
        is_e_invoice_user: false,
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/parties/{id}")
}

async fn names(client: &Client, query: &str) -> Vec<String> {
    let list: Vec<Party> = client.get(&format!("/api/v1/parties{query}")).await.json();
    list.into_iter().map(|p| p.fields.name).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_customer_is_created_read_and_updated(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = clinic();

    let created = client.put(&url(id), &input).await;
    assert_eq!(created.status, StatusCode::CREATED);
    let expected = Party {
        id,
        fields: input.clone(),
    };
    assert_eq!(created.json::<Party>(), expected);
    assert_eq!(client.get(&url(id)).await.json::<Party>(), expected);

    input.payment_term_days = Some(90);
    input.credit_limits = vec![
        CreditLimit {
            currency: Currency::Try,
            amount: dec!(50000),
        },
        CreditLimit {
            currency: Currency::Eur,
            amount: dec!(12000.50),
        },
    ];
    assert_eq!(client.put(&url(id), &input).await.status, StatusCode::OK);
    let read: Party = client.get(&url(id)).await.json();
    assert_eq!(read.fields.payment_term_days, Some(90));
    // Limitler para birimi sırasıyla döner.
    assert_eq!(
        read.fields
            .credit_limits
            .iter()
            .map(|l| (l.currency, l.amount))
            .collect::<Vec<_>>(),
        [(Currency::Try, dec!(50000)), (Currency::Eur, dec!(12000.5))]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unknown_party_is_not_found(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let reply = client.get(&url(Uuid::now_v7())).await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_list_filters_by_role_search_and_activity(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    client.put(&url(Uuid::now_v7()), &clinic()).await;
    client.put(&url(Uuid::now_v7()), &supplier()).await;
    let mut both = clinic();
    both.name = "Çift Rol Ltd".to_owned();
    both.is_supplier = true;
    both.tax_no = Some("987".to_owned());
    client.put(&url(Uuid::now_v7()), &both).await;
    let mut passive = supplier();
    passive.name = "Eski Tedarikçi".to_owned();
    passive.is_active = false;
    client.put(&url(Uuid::now_v7()), &passive).await;

    assert_eq!(
        names(&client, "").await,
        ["Çift Rol Ltd", "Ilık Lab GmbH", "X Tüp Bebek Merkezi"]
    );
    assert_eq!(
        names(&client, "?role=customer").await,
        ["Çift Rol Ltd", "X Tüp Bebek Merkezi"]
    );
    assert_eq!(
        names(&client, "?role=supplier&include_inactive=true").await,
        ["Çift Rol Ltd", "Eski Tedarikçi", "Ilık Lab GmbH"]
    );
    // Türkçe harf ve büyük/küçük harf ayrımı yok; vergi numarası ve telefonda da aranır.
    assert_eq!(names(&client, "?q=ILIK").await, ["Ilık Lab GmbH"]);
    assert_eq!(names(&client, "?q=t%C3%BCp").await, ["X Tüp Bebek Merkezi"]);
    assert_eq!(names(&client, "?q=987").await, ["Çift Rol Ltd"]);
    assert_eq!(
        names(&client, "?q=0392").await,
        ["Çift Rol Ltd", "X Tüp Bebek Merkezi"]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn fields_that_do_not_fit_the_role_are_cleared(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = supplier();
    // Tedarikçide iskonto ve risk limiti anlamsızdır.
    input.default_discount_percent = dec!(10);
    input.credit_limits = clinic().credit_limits;
    let saved: Party = client.put(&url(Uuid::now_v7()), &input).await.json();
    assert_eq!(saved.fields.default_discount_percent, Decimal::ZERO);
    assert!(saved.fields.credit_limits.is_empty());

    let mut input = clinic();
    input.supplier_origin = Some(SupplierOrigin::Turkey);
    input.supplier_payment_terms = Some(SupplierPaymentTerms::Deferred);
    input.iban = Some(" tr33 0006 1005 1978 6457 8413 26 ".to_owned());
    input.email = Some("  ".to_owned());
    let saved: Party = client.put(&url(Uuid::now_v7()), &input).await.json();
    assert_eq!(saved.fields.supplier_origin, None);
    assert_eq!(saved.fields.supplier_payment_terms, None);
    assert_eq!(
        saved.fields.iban.as_deref(),
        Some("TR330006100519786457841326")
    );
    assert_eq!(saved.fields.email, None);
}

#[sqlx::test(migrations = "../../migrations")]
async fn invalid_input_is_rejected_field_by_field(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let mut input = clinic();
    input.name = " ".to_owned();
    input.is_customer = false;
    input.email = Some("info@xtupbebek".to_owned());
    input.iban = Some("TR330006100519786457841327".to_owned());
    input.swift = Some("1234".to_owned());
    input.payment_term_days = Some(5000);
    let reply = client.put(&url(Uuid::now_v7()), &input).await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem = reply.problem();
    assert_eq!(problem.code, ProblemCode::Validation);
    let mut fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    fields.sort_unstable();
    assert_eq!(
        fields,
        [
            "email",
            "iban",
            "name",
            "payment_term_days",
            "roles",
            "swift"
        ]
    );

    let mut input = clinic();
    input.default_discount_percent = dec!(100.5);
    input.credit_limits.push(CreditLimit {
        currency: Currency::Eur,
        amount: dec!(1),
    });
    let problem = client.put(&url(Uuid::now_v7()), &input).await.problem();
    let mut fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    fields.sort_unstable();
    assert_eq!(fields, ["credit_limits", "default_discount_percent"]);
    let count: i64 = sqlx::query_scalar("SELECT count(*) FROM parties")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(count, 0);
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_change_leaves_a_trace_and_a_repeat_does_not(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = clinic();
    // İki para biriminde limit: veritabanından okunan sıra, kaydedilen sırayla aynı olmalı.
    input.credit_limits.push(CreditLimit {
        currency: Currency::Try,
        amount: dec!(1000),
    });
    client.put(&url(id), &input).await;
    client.put(&url(id), &input).await;
    input
        .credit_limits
        .retain(|limit| limit.currency == Currency::Eur);
    input.credit_limits[0].amount = dec!(20000);
    client.put(&url(id), &input).await;

    let rows: Vec<(String, String, Option<serde_json::Value>)> =
        sqlx::query_as("SELECT action, summary, changes FROM audit_log ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(rows.len(), 2, "{rows:?}");
    assert_eq!(rows[0].1, "Cari eklendi: X Tüp Bebek Merkezi");
    assert_eq!(rows[1].1, "Cari değiştirildi: X Tüp Bebek Merkezi");
    assert_eq!(
        rows[1].2,
        Some(serde_json::json!({"credit_limits": [
            [{"currency": "TRY", "amount": "1000"}, {"currency": "EUR", "amount": "10000"}],
            [{"currency": "EUR", "amount": "20000"}]
        ]}))
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn writing_needs_the_card_permission(db: PgPool) {
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.put(&url(Uuid::now_v7()), &clinic()).await.status,
        StatusCode::CREATED
    );
    sqlx::query("INSERT INTO roles (id, name) VALUES ($1, 'Salt okur')")
        .bind(Uuid::now_v7())
        .execute(&db)
        .await
        .unwrap();
    let reader = Client::signed_in(&db, "okur", "Salt okur").await;
    assert_eq!(
        reader.put(&url(Uuid::now_v7()), &supplier()).await.status,
        StatusCode::FORBIDDEN
    );
    assert_eq!(names(&reader, "").await, ["X Tüp Bebek Merkezi"]);
    assert_eq!(
        Client::anonymous(&db).get("/api/v1/parties").await.status,
        StatusCode::UNAUTHORIZED
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_employee_record_stays_out_of_the_card_list(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let user: Uuid = sqlx::query_scalar("SELECT id FROM users")
        .fetch_one(&db)
        .await
        .unwrap();
    let id = Uuid::now_v7();
    sqlx::query(
        "INSERT INTO parties (id, name, is_employee, created_by) VALUES ($1, 'Personel', true, $2)",
    )
    .bind(id)
    .bind(user)
    .execute(&db)
    .await
    .unwrap();
    assert!(names(&client, "").await.is_empty());
    assert_eq!(client.get(&url(id)).await.status, StatusCode::NOT_FOUND);
}
