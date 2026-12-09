//! Kullanıcı ve rol yönetimi API testleri.

use crate::common;

use axum::http::StatusCode;
use common::Client;
use dirhem_api_types::{Permission, ProblemCode, Role, RoleInput, UserInput, UserSummary};
use sqlx::PgPool;
use uuid::Uuid;

async fn role_id(db: &PgPool, name: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM roles WHERE name = $1")
        .bind(name)
        .fetch_one(db)
        .await
        .unwrap()
}

async fn user_id(db: &PgPool, username: &str) -> Uuid {
    sqlx::query_scalar("SELECT id FROM users WHERE username = $1")
        .bind(username)
        .fetch_one(db)
        .await
        .unwrap()
}

fn new_user(role_id: Uuid) -> UserInput {
    UserInput {
        username: " Ayse.K ".to_owned(),
        display_name: "Ayşe Kaya".to_owned(),
        role_id,
        is_active: true,
        new_password: Some("ilk-parola-123".to_owned()),
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_admin_adds_a_user_who_can_then_log_in(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee_role = role_id(&db, "Çalışan").await;
    let id = Uuid::now_v7();
    let reply = admin
        .put(&format!("/api/v1/users/{id}"), &new_user(employee_role))
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let saved: UserSummary = reply.json();
    assert_eq!(saved.username, "ayse.k");
    assert_eq!(saved.role, "Çalışan");

    assert!(
        Client::log_in(&db, "ayse.k", "ilk-parola-123")
            .await
            .is_some()
    );
    let list: Vec<UserSummary> = admin.get("/api/v1/users").await.json();
    let names: Vec<_> = list.iter().map(|u| u.display_name.as_str()).collect();
    assert_eq!(names, ["ali", "Ayşe Kaya"]);
    assert!(list[1].last_seen.is_some(), "giriş yaptı");

    // Parola hiçbir biçimde denetim izine girmez.
    let traces: Vec<(String, Option<serde_json::Value>)> =
        sqlx::query_as("SELECT summary, changes FROM audit_log WHERE entity_type = 'user'")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(traces.len(), 1);
    assert_eq!(traces[0].0, "Kullanıcı eklendi: Ayşe Kaya (ayse.k)");
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_password_reset_unlocks_and_ends_open_sessions(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let id = user_id(&db, "calisan").await;
    sqlx::query("UPDATE users SET failed_logins = 5, locked_until = now() + interval '1 hour' WHERE id = $1")
        .bind(id)
        .execute(&db)
        .await
        .unwrap();
    let list: Vec<UserSummary> = admin.get("/api/v1/users").await.json();
    assert!(list.iter().any(|u| u.username == "calisan" && u.locked));

    let input = UserInput {
        username: "calisan".to_owned(),
        display_name: "calisan".to_owned(),
        role_id: role_id(&db, "Çalışan").await,
        is_active: true,
        new_password: Some("yeni-parola-456".to_owned()),
    };
    assert_eq!(
        admin
            .put(&format!("/api/v1/users/{id}"), &input)
            .await
            .status,
        StatusCode::OK
    );
    assert_eq!(
        employee.get("/api/v1/auth/me").await.status,
        StatusCode::UNAUTHORIZED,
        "eski oturum kapanmalı"
    );
    assert!(
        Client::log_in(&db, "calisan", "yeni-parola-456")
            .await
            .is_some()
    );
    let summaries: Vec<String> =
        sqlx::query_scalar("SELECT summary FROM audit_log WHERE entity_type = 'user' ORDER BY id")
            .fetch_all(&db)
            .await
            .unwrap();
    // Ad, rol ve durum değişmediği için yalnızca parola izi düşer.
    assert_eq!(summaries, ["Parola sıfırlandı: calisan (calisan)"]);
}

#[sqlx::test(migrations = "../../migrations")]
async fn user_input_is_checked(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let input = UserInput {
        username: "çalışan".to_owned(),
        display_name: " ".to_owned(),
        role_id: Uuid::now_v7(),
        is_active: true,
        new_password: Some("kısa".to_owned()),
    };
    let problem = admin
        .put(&format!("/api/v1/users/{}", Uuid::now_v7()), &input)
        .await
        .problem();
    let fields: Vec<_> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(
        fields,
        ["username", "display_name", "role_id", "new_password"]
    );

    let mut input = new_user(role_id(&db, "Çalışan").await);
    input.new_password = None;
    let problem = admin
        .put(&format!("/api/v1/users/{}", Uuid::now_v7()), &input)
        .await
        .problem();
    assert_eq!(problem.errors[0].field, "new_password");

    let mut input = new_user(role_id(&db, "Çalışan").await);
    input.username = "ALI".to_owned();
    let reply = admin
        .put(&format!("/api/v1/users/{}", Uuid::now_v7()), &input)
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_last_admin_cannot_lock_everyone_out(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let me = user_id(&db, "ali").await;
    let admin_role = role_id(&db, "Yönetici").await;

    let mut input = UserInput {
        username: "ali".to_owned(),
        display_name: "ali".to_owned(),
        role_id: admin_role,
        is_active: false,
        new_password: None,
    };
    let problem = admin
        .put(&format!("/api/v1/users/{me}"), &input)
        .await
        .problem();
    assert_eq!(problem.errors[0].field, "is_active");

    input.is_active = true;
    input.role_id = role_id(&db, "Çalışan").await;
    let reply = admin.put(&format!("/api/v1/users/{me}"), &input).await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    assert_eq!(reply.problem().code, ProblemCode::Conflict);
    // Sözlük: kullanımda olan kart "aktif"tir.
    assert_eq!(
        reply.problem().title,
        "Kullanıcıları yönetebilen en az bir aktif kullanıcı kalmalı."
    );

    // Yönetici rolünden kullanıcı yönetimi izni de alınamaz (başka yönetici yokken).
    let reply = admin
        .put(
            &format!("/api/v1/roles/{admin_role}"),
            &RoleInput {
                name: "Yönetici".to_owned(),
                permissions: vec![Permission::CardWrite],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CONFLICT);
    let roles: Vec<Role> = admin.get("/api/v1/roles").await.json();
    let admins = roles.iter().find(|r| r.name == "Yönetici").unwrap();
    assert_eq!(admins.permissions, Permission::ALL);
}

#[sqlx::test(migrations = "../../migrations")]
async fn roles_are_edited_and_take_effect_at_once(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    assert_eq!(
        employee.get("/api/v1/audit").await.status,
        StatusCode::FORBIDDEN
    );
    let employee_role = role_id(&db, "Çalışan").await;
    let reply = admin
        .put(
            &format!("/api/v1/roles/{employee_role}"),
            &RoleInput {
                name: "Çalışan".to_owned(),
                permissions: vec![
                    Permission::AuditView,
                    Permission::CardWrite,
                    Permission::AuditView,
                ],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let role: Role = reply.json();
    assert_eq!(
        role.permissions,
        [Permission::CardWrite, Permission::AuditView]
    );
    assert_eq!(role.user_count, 1);
    // İzinler her istekte okunur; yeniden giriş gerekmez.
    assert_eq!(employee.get("/api/v1/audit").await.status, StatusCode::OK);

    // Hazır rolün adı değişmez; yeni rol eklenir.
    let problem = admin
        .put(
            &format!("/api/v1/roles/{employee_role}"),
            &RoleInput {
                name: "Personel".to_owned(),
                permissions: vec![],
            },
        )
        .await
        .problem();
    assert_eq!(problem.errors[0].field, "name");
    let reply = admin
        .put(
            &format!("/api/v1/roles/{}", Uuid::now_v7()),
            &RoleInput {
                name: "Muhasebe".to_owned(),
                permissions: vec![Permission::CostView],
            },
        )
        .await;
    assert_eq!(reply.status, StatusCode::CREATED);
    let changes: Vec<serde_json::Value> = sqlx::query_scalar(
        "SELECT changes FROM audit_log WHERE entity_type = 'role' AND action = 'update'",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(
        changes,
        [serde_json::json!({"permissions": [["card.write"], ["card.write", "audit.view"]]})]
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn only_user_managers_reach_these_endpoints(db: PgPool) {
    let employee = Client::signed_in(&db, "calisan", "Çalışan").await;
    let role = role_id(&db, "Çalışan").await;
    for reply in [
        employee.get("/api/v1/users").await,
        employee.get("/api/v1/roles").await,
        employee
            .put(
                &format!("/api/v1/users/{}", Uuid::now_v7()),
                &new_user(role),
            )
            .await,
        employee
            .put(
                &format!("/api/v1/roles/{role}"),
                &RoleInput {
                    name: "Çalışan".to_owned(),
                    permissions: Permission::ALL.to_vec(),
                },
            )
            .await,
    ] {
        assert_eq!(reply.status, StatusCode::FORBIDDEN);
    }
}
