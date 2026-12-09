//! Kasa ve banka hesaplarının API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{MoneyAccount, MoneyAccountInput, MoneyAccountKind, ProblemCode};
use dirhem_domain::Currency;
use dirhem_domain::posting::RuleKey;
use sqlx::PgPool;
use uuid::Uuid;

fn bank(name: &str, currency: Currency) -> MoneyAccountInput {
    MoneyAccountInput {
        kind: MoneyAccountKind::Bank,
        name: name.to_owned(),
        currency,
        iban: Some("TR33 0006 1005 1978 6457 8413 26".to_owned()),
        is_active: true,
    }
}

fn cash(currency: Currency) -> MoneyAccountInput {
    MoneyAccountInput {
        kind: MoneyAccountKind::Cash,
        name: format!("Kasa {currency}"),
        currency,
        iban: Some("TR330006100519786457841326".to_owned()),
        is_active: true,
    }
}

fn url(id: Uuid) -> String {
    format!("/api/v1/money-accounts/{id}")
}

async fn account(db: &PgPool, code: &str) -> (String, bool, bool) {
    sqlx::query_as("SELECT name, is_postable, is_active FROM accounts WHERE code = $1")
        .bind(code)
        .fetch_one(db)
        .await
        .unwrap()
}

#[sqlx::test(migrations = "../../migrations")]
async fn each_account_opens_its_own_ledger_account(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let eur = Uuid::now_v7();
    let created = client
        .put(&url(eur), &bank("İş Bankası EUR", Currency::Eur))
        .await;
    assert_eq!(created.status, StatusCode::CREATED);
    let created: MoneyAccount = created.json();
    assert_eq!(created.account_code, "102.01");
    assert_eq!(
        created.fields.iban.as_deref(),
        Some("TR330006100519786457841326")
    );

    let tl: MoneyAccount = client
        .put(&url(Uuid::now_v7()), &bank("İş Bankası TL", Currency::Try))
        .await
        .json();
    assert_eq!(tl.account_code, "102.02");
    let till: MoneyAccount = client
        .put(&url(Uuid::now_v7()), &cash(Currency::Try))
        .await
        .json();
    assert_eq!(till.account_code, "100.01");
    // Kasada IBAN tutulmaz.
    assert_eq!(till.fields.iban, None);

    assert_eq!(
        account(&db, "102.01").await,
        ("İş Bankası EUR".to_owned(), true, true)
    );
    // Üst hesaplar artık ana hesaptır: doğrudan kayıt atılmaz.
    assert!(!account(&db, "102").await.1);
    assert!(!account(&db, "100").await.1);

    let list: Vec<MoneyAccount> = client.get("/api/v1/money-accounts").await.json();
    let names: Vec<_> = list.iter().map(|a| a.fields.name.as_str()).collect();
    assert_eq!(names, ["Kasa TRY", "İş Bankası EUR", "İş Bankası TL"]);
    assert_eq!(client.get(&url(eur)).await.json::<MoneyAccount>(), created);
}

#[sqlx::test(migrations = "../../migrations")]
async fn renaming_and_deactivating_follow_the_ledger_account(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = bank("İş Bankası EUR", Currency::Eur);
    client.put(&url(id), &input).await;

    input.name = "İşbank EUR".to_owned();
    input.is_active = false;
    let reply = client.put(&url(id), &input).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json::<MoneyAccount>().account_code, "102.01");
    assert_eq!(
        account(&db, "102.01").await,
        ("İşbank EUR".to_owned(), true, false)
    );
    let list: Vec<MoneyAccount> = client.get("/api/v1/money-accounts").await.json();
    assert!(list.is_empty());
    let list: Vec<MoneyAccount> = client
        .get("/api/v1/money-accounts?include_inactive=true")
        .await
        .json();
    assert_eq!(list.len(), 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn kind_and_currency_are_fixed_once_opened(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let mut input = bank("İş Bankası EUR", Currency::Eur);
    client.put(&url(id), &input).await;

    input.currency = Currency::Usd;
    let problem = client.put(&url(id), &input).await.problem();
    assert_eq!(problem.code, ProblemCode::Validation);
    assert_eq!(problem.errors[0].field, "currency");

    let mut input = cash(Currency::Eur);
    input.name = "İş Bankası EUR".to_owned();
    let problem = client.put(&url(id), &input).await.problem();
    assert_eq!(problem.errors[0].field, "kind");
}

#[sqlx::test(migrations = "../../migrations")]
async fn names_are_unique_and_input_is_checked(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    client
        .put(&url(Uuid::now_v7()), &bank("İş Bankası EUR", Currency::Eur))
        .await;
    let reply = client
        .put(&url(Uuid::now_v7()), &bank("iş bankası eur", Currency::Usd))
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);

    let mut input = bank(" ", Currency::Usd);
    input.iban = Some("TR330006100519786457841327".to_owned());
    let problem = client.put(&url(Uuid::now_v7()), &input).await.problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["name", "iban"]);
    // Reddedilen istek hesap planında iz bırakmaz.
    let children: i64 =
        sqlx::query_scalar("SELECT count(*) FROM accounts WHERE parent_id IS NOT NULL")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(children, 1);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_repeat_opens_nothing_new_and_leaves_no_trace(db: PgPool) {
    let client = Client::signed_in(&db, "ali", "Yönetici").await;
    let id = Uuid::now_v7();
    let input = bank("İş Bankası EUR", Currency::Eur);
    client.put(&url(id), &input).await;
    let again: MoneyAccount = client.put(&url(id), &input).await.json();
    assert_eq!(again.account_code, "102.01");
    let (accounts, traces): (i64, i64) = sqlx::query_as(
        "SELECT (SELECT count(*) FROM accounts WHERE code LIKE '102.%'),
                (SELECT count(*) FROM audit_log WHERE entity_type = 'money_account')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert_eq!((accounts, traces), (1, 1));
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_posting_rule_points_to_a_seeded_account(db: PgPool) {
    let rules: Vec<(String, String)> = sqlx::query_as(
        "SELECT r.rule_key, a.code FROM posting_rules r JOIN accounts a ON a.id = r.account_id
          ORDER BY r.rule_key",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    // Koddaki her muhasebe kuralı göçte başlangıç hesabına bağlanmış olmalı.
    for key in RuleKey::ALL {
        assert!(
            rules.contains(&(key.as_str().to_owned(), key.seed_account_code().to_owned())),
            "{key} eşlenmemiş: {rules:?}"
        );
    }
    assert!(rules.contains(&("money.cash".to_owned(), "100".to_owned())));
    assert!(rules.contains(&("money.bank".to_owned(), "102".to_owned())));
    assert_eq!(rules.len(), RuleKey::ALL.len() + 2, "{rules:?}");
}
