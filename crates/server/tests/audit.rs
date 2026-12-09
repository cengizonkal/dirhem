//! Değişiklik geçmişi API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{AuditPage, MoneyAccountInput, MoneyAccountKind, ProblemCode};
use dirhem_domain::Currency;
use sqlx::PgPool;
use uuid::Uuid;

fn bank(name: &str) -> MoneyAccountInput {
    MoneyAccountInput {
        kind: MoneyAccountKind::Bank,
        name: name.to_owned(),
        currency: Currency::Eur,
        iban: None,
        is_active: true,
    }
}

async fn page(client: &Client, query: &str) -> AuditPage {
    let reply = client.get(&format!("/api/v1/audit{query}")).await;
    assert_eq!(reply.status, StatusCode::OK, "{query}");
    reply.json()
}

fn summaries(page: &AuditPage) -> Vec<&str> {
    page.entries.iter().map(|e| e.summary.as_str()).collect()
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_card_shows_its_own_history_to_everyone(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let id = Uuid::now_v7();
    admin
        .put(&format!("/api/v1/money-accounts/{id}"), &bank("Banka A"))
        .await;
    employee
        .put(&format!("/api/v1/money-accounts/{id}"), &bank("Banka B"))
        .await;
    admin
        .put(
            &format!("/api/v1/money-accounts/{}", Uuid::now_v7()),
            &bank("Başka"),
        )
        .await;

    let history = page(
        &employee,
        &format!("?entity_type=money_account&entity_id={id}"),
    )
    .await;
    assert_eq!(
        summaries(&history),
        [
            "Kasa/banka hesabı değiştirildi: Banka B (102.01)",
            "Kasa/banka hesabı eklendi: Banka A (102.01)",
        ]
    );
    let change = &history.entries[0];
    assert_eq!(change.user.as_deref(), Some("calisan"));
    assert_eq!(change.action, "update");
    assert_eq!(change.changes.len(), 1);
    assert_eq!(change.changes[0].field, "name");
    assert_eq!(change.changes[0].old, "Banka A");
    assert_eq!(change.changes[0].new, "Banka B");
    // Zaman firmanın saat diliminde, gün.ay.yıl saat:dakika.
    assert_eq!(change.at.len(), "24.11.2026 14:05".len());
    assert!(history.entries[1].changes.is_empty());
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_general_feed_needs_permission(db: PgPool) {
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    for query in ["", "?entity_type=money_account"] {
        let reply = employee.get(&format!("/api/v1/audit{query}")).await;
        assert_eq!(reply.status, StatusCode::FORBIDDEN, "{query}");
        assert_eq!(reply.problem().code, ProblemCode::Forbidden);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_feed_filters_and_pages(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    for name in ["A", "B", "C"] {
        admin
            .put(
                &format!("/api/v1/money-accounts/{}", Uuid::now_v7()),
                &bank(name),
            )
            .await;
    }
    employee
        .put(
            &format!("/api/v1/money-accounts/{}", Uuid::now_v7()),
            &bank("D"),
        )
        .await;

    let all = page(&admin, "").await;
    assert_eq!(all.entries.len(), 4);
    assert_eq!(all.next_before, None);

    let employee_id: Uuid = sqlx::query_scalar("SELECT id FROM users WHERE username = 'calisan'")
        .fetch_one(&db)
        .await
        .unwrap();
    let theirs = page(&admin, &format!("?user_id={employee_id}")).await;
    assert_eq!(
        summaries(&theirs),
        ["Kasa/banka hesabı eklendi: D (102.04)"]
    );
    assert!(page(&admin, "?action=update").await.entries.is_empty());
    assert!(
        page(&admin, "?entity_type=product")
            .await
            .entries
            .is_empty()
    );

    // Bugün dahil; yarından itibaren boş.
    let today: String =
        sqlx::query_scalar("SELECT to_char(now() AT TIME ZONE 'Europe/Nicosia', 'YYYY-MM-DD')")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(
        page(&admin, &format!("?from={today}&to={today}"))
            .await
            .entries
            .len(),
        4
    );
    let tomorrow: String = sqlx::query_scalar(
        "SELECT to_char(now() AT TIME ZONE 'Europe/Nicosia' + interval '1 day', 'YYYY-MM-DD')",
    )
    .fetch_one(&db)
    .await
    .unwrap();
    assert!(
        page(&admin, &format!("?from={tomorrow}"))
            .await
            .entries
            .is_empty()
    );

    let first = page(&admin, "?limit=3").await;
    assert_eq!(first.entries.len(), 3);
    let before = first.next_before.expect("bir sayfa daha olmalı");
    let second = page(&admin, &format!("?limit=3&before={before}")).await;
    assert_eq!(
        summaries(&second),
        ["Kasa/banka hesabı eklendi: A (102.01)"]
    );
    assert_eq!(second.next_before, None);

    let reply = admin.get("/api/v1/audit?from=2026-02-31").await;
    assert_eq!(reply.status, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(reply.problem().errors[0].field, "from");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_trace_records_which_device_made_the_change(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici")
        .await
        .via_address("192.168.1.20");
    admin
        .put(
            &format!("/api/v1/money-accounts/{}", Uuid::now_v7()),
            &bank("A"),
        )
        .await;
    let ip: Option<String> = sqlx::query_scalar("SELECT host(ip) FROM audit_log")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(ip.as_deref(), Some("192.168.1.20"));
}
