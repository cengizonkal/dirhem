//! Giriş, çıkış ve oturum testleri. Her test göçleri uygulanmış boş bir veritabanıyla başlar.

use axum::body::Body;
use axum::http::{HeaderMap, Request, StatusCode, header};
use dirhem_api_types::{CurrentUser, Environment, LoginRequest, Problem, ProblemCode};
use dirhem_server::admin::{self, CreateAdminError};
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;

const PASSWORD: &str = "doğru at pil zımba";

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Vec<u8>,
}

impl Reply {
    fn json<T: serde::de::DeserializeOwned>(&self) -> T {
        serde_json::from_slice(&self.body)
            .unwrap_or_else(|e| panic!("{e}: {}", String::from_utf8_lossy(&self.body)))
    }

    fn problem(&self) -> Problem {
        assert_eq!(
            self.headers[header::CONTENT_TYPE],
            "application/problem+json"
        );
        let problem: Problem = self.json();
        assert_eq!(problem.status, self.status.as_u16());
        problem
    }

    fn set_cookie(&self) -> Option<&str> {
        self.headers
            .get(header::SET_COOKIE)
            .map(|v| v.to_str().unwrap())
    }

    /// `dirhem_session=<anahtar>` çifti; sonraki istekte `Cookie` başlığına konur.
    fn session_cookie(&self) -> String {
        let set_cookie = self.set_cookie().expect("Set-Cookie başlığı bekleniyordu");
        set_cookie.split(';').next().unwrap().to_owned()
    }
}

async fn send(db: &PgPool, request: Request<Body>) -> Reply {
    let response = app(AppState::new(db.clone()))
        .oneshot(request)
        .await
        .unwrap();
    Reply {
        status: response.status(),
        headers: response.headers().clone(),
        body: response
            .into_body()
            .collect()
            .await
            .unwrap()
            .to_bytes()
            .to_vec(),
    }
}

async fn login(db: &PgPool, username: &str, password: &str) -> Reply {
    let body = serde_json::to_vec(&LoginRequest {
        username: username.to_owned(),
        password: password.to_owned(),
    })
    .unwrap();
    let request = Request::post("/api/v1/auth/login")
        .header(header::CONTENT_TYPE, "application/json")
        .header(header::USER_AGENT, "deneme-tarayıcısı")
        .header("x-forwarded-for", "192.168.100.40")
        .body(Body::from(body))
        .unwrap();
    send(db, request).await
}

async fn me(db: &PgPool, cookie: &str) -> Reply {
    let request = Request::get("/api/v1/auth/me")
        .header(header::COOKIE, cookie)
        .body(Body::empty())
        .unwrap();
    send(db, request).await
}

async fn create_ali(db: &PgPool) {
    admin::create_admin(db, "ali", "Ali Veli", PASSWORD)
        .await
        .unwrap();
}

#[sqlx::test(migrations = "../../migrations")]
async fn correct_password_opens_a_session(db: PgPool) {
    create_ali(&db).await;

    let reply = login(&db, "ali", PASSWORD).await;

    assert_eq!(reply.status, StatusCode::OK);
    let user: CurrentUser = reply.json();
    assert_eq!(user.username, "ali");
    assert_eq!(user.display_name, "Ali Veli");
    assert_eq!(user.role, "Yönetici");

    let set_cookie = reply.set_cookie().unwrap();
    for attribute in ["HttpOnly", "Secure", "SameSite=Strict", "Path=/"] {
        assert!(
            set_cookie.contains(attribute),
            "{attribute} eksik: {set_cookie}"
        );
    }

    let who = me(&db, &reply.session_cookie()).await;
    assert_eq!(who.status, StatusCode::OK);
    assert_eq!(who.json::<CurrentUser>(), user);
}

#[sqlx::test(migrations = "../../migrations")]
async fn wrong_password_and_unknown_user_get_the_same_answer(db: PgPool) {
    create_ali(&db).await;

    let wrong_password = login(&db, "ali", "yanlış parola").await;
    let unknown_user = login(&db, "yok-böyle-biri", PASSWORD).await;

    for reply in [&wrong_password, &unknown_user] {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        assert_eq!(reply.problem().code, ProblemCode::InvalidCredentials);
        assert!(reply.set_cookie().is_none());
    }
    assert_eq!(wrong_password.body, unknown_user.body);
}

#[sqlx::test(migrations = "../../migrations")]
async fn username_ignores_case_and_surrounding_spaces(db: PgPool) {
    create_ali(&db).await;
    assert_eq!(login(&db, "  ALI ", PASSWORD).await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn requests_without_a_valid_session_are_rejected(db: PgPool) {
    let no_cookie = send(
        &db,
        Request::get("/api/v1/auth/me").body(Body::empty()).unwrap(),
    )
    .await;
    let made_up = me(&db, &format!("dirhem_session={}", "ab".repeat(32))).await;
    let logout = send(
        &db,
        Request::post("/api/v1/auth/logout")
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    for reply in [no_cookie, made_up, logout] {
        assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
        assert_eq!(reply.problem().code, ProblemCode::Unauthenticated);
    }
}

#[sqlx::test(migrations = "../../migrations")]
async fn logout_ends_the_session(db: PgPool) {
    create_ali(&db).await;
    let cookie = login(&db, "ali", PASSWORD).await.session_cookie();

    let reply = send(
        &db,
        Request::post("/api/v1/auth/logout")
            .header(header::COOKIE, &cookie)
            .body(Body::empty())
            .unwrap(),
    )
    .await;

    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(reply.set_cookie().unwrap().contains("Max-Age=0"));
    assert_eq!(me(&db, &cookie).await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn five_wrong_passwords_lock_the_account(db: PgPool) {
    create_ali(&db).await;

    for _ in 0..5 {
        let reply = login(&db, "ali", "yanlış parola").await;
        assert_eq!(reply.problem().code, ProblemCode::InvalidCredentials);
    }

    // Kilitliyken doğru parola da kabul edilmez.
    let locked = login(&db, "ali", PASSWORD).await;
    assert_eq!(locked.status, StatusCode::TOO_MANY_REQUESTS);
    assert_eq!(locked.problem().code, ProblemCode::AccountLocked);
    assert!(locked.set_cookie().is_none());

    // Kilit süresi dolunca giriş yeniden açılır.
    sqlx::query("UPDATE users SET locked_until = now() - interval '1 second'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(login(&db, "ali", PASSWORD).await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_successful_login_resets_the_failure_count(db: PgPool) {
    create_ali(&db).await;

    for _ in 0..4 {
        login(&db, "ali", "yanlış parola").await;
    }
    assert_eq!(login(&db, "ali", PASSWORD).await.status, StatusCode::OK);
    for _ in 0..4 {
        login(&db, "ali", "yanlış parola").await;
    }

    // Toplam sekiz hatalı deneme var ama art arda beşi bulmadı.
    assert_eq!(login(&db, "ali", PASSWORD).await.status, StatusCode::OK);
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_idle_session_expires(db: PgPool) {
    create_ali(&db).await;
    let cookie = login(&db, "ali", PASSWORD).await.session_cookie();

    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '11 hours 59 minutes'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(me(&db, &cookie).await.status, StatusCode::OK);

    sqlx::query("UPDATE sessions SET last_seen_at = now() - interval '12 hours 1 minute'")
        .execute(&db)
        .await
        .unwrap();
    assert_eq!(me(&db, &cookie).await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_session_ends_at_its_maximum_lifetime_even_if_used(db: PgPool) {
    create_ali(&db).await;
    let cookie = login(&db, "ali", PASSWORD).await.session_cookie();

    let days_left: i32 =
        sqlx::query_scalar("SELECT extract(day FROM expires_at - now())::int FROM sessions")
            .fetch_one(&db)
            .await
            .unwrap();
    assert!(
        (29..=30).contains(&days_left),
        "oturum 30 gün sürmeli: {days_left}"
    );

    sqlx::query(
        "UPDATE sessions SET created_at = now() - interval '31 days', expires_at = now() - interval '1 minute'",
    )
    .execute(&db)
    .await
    .unwrap();
    assert_eq!(me(&db, &cookie).await.status, StatusCode::UNAUTHORIZED);
}

#[sqlx::test(migrations = "../../migrations")]
async fn a_deactivated_user_loses_access_at_once(db: PgPool) {
    create_ali(&db).await;
    let cookie = login(&db, "ali", PASSWORD).await.session_cookie();

    sqlx::query("UPDATE users SET is_active = false")
        .execute(&db)
        .await
        .unwrap();

    assert_eq!(me(&db, &cookie).await.status, StatusCode::UNAUTHORIZED);
    let reply = login(&db, "ali", PASSWORD).await;
    assert_eq!(reply.problem().code, ProblemCode::InvalidCredentials);
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_database_stores_a_hash_of_the_token_and_the_device(db: PgPool) {
    create_ali(&db).await;
    let cookie = login(&db, "ali", PASSWORD).await.session_cookie();
    let token = cookie.strip_prefix("dirhem_session=").unwrap();

    let (stored, ip, user_agent): (String, String, String) =
        sqlx::query_as("SELECT encode(token_hash, 'hex'), host(ip), user_agent FROM sessions")
            .fetch_one(&db)
            .await
            .unwrap();

    assert_eq!(token.len(), 64);
    assert_ne!(stored, token, "anahtar veritabanında açık durmamalı");
    assert_eq!(ip, "192.168.100.40");
    assert_eq!(user_agent, "deneme-tarayıcısı");
}

#[sqlx::test(migrations = "../../migrations")]
async fn an_unreadable_body_is_reported_as_a_problem(db: PgPool) {
    let reply = send(
        &db,
        Request::post("/api/v1/auth/login")
            .header(header::CONTENT_TYPE, "application/json")
            .body(Body::from("{"))
            .unwrap(),
    )
    .await;

    assert_eq!(reply.status, StatusCode::BAD_REQUEST);
    assert_eq!(reply.problem().code, ProblemCode::BadRequest);
}

#[sqlx::test(migrations = "../../migrations")]
async fn create_admin_checks_its_input(db: PgPool) {
    create_ali(&db).await;

    assert!(matches!(
        admin::create_admin(&db, "ali", "İkinci Ali", PASSWORD).await,
        Err(CreateAdminError::UsernameTaken)
    ));
    assert!(matches!(
        admin::create_admin(&db, "Büyük Harf", "x", PASSWORD).await,
        Err(CreateAdminError::InvalidUsername)
    ));
    assert!(matches!(
        admin::create_admin(&db, "kisa", "x", "dokuz-krk").await,
        Err(CreateAdminError::PasswordTooShort)
    ));
    assert!(matches!(
        admin::create_admin(&db, "adsiz", "  ", PASSWORD).await,
        Err(CreateAdminError::EmptyDisplayName)
    ));

    let stored: String = sqlx::query_scalar("SELECT password_hash FROM users")
        .fetch_one(&db)
        .await
        .unwrap();
    assert!(stored.starts_with("$argon2id$"), "parola açık saklanmamalı");
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_test_environment_uses_its_own_cookie(db: PgPool) {
    create_ali(&db).await;
    let test_app = || app(AppState::new(db.clone()).with_environment(Environment::Test));

    let body = serde_json::to_vec(&LoginRequest {
        username: "ali".to_owned(),
        password: PASSWORD.to_owned(),
    })
    .unwrap();
    let response = test_app()
        .oneshot(
            Request::post("/api/v1/auth/login")
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let set_cookie = response.headers()[header::SET_COOKIE].to_str().unwrap();
    assert!(
        set_cookie.starts_with("dirhem_test_session="),
        "{set_cookie}"
    );
    let token = set_cookie
        .split(';')
        .next()
        .unwrap()
        .strip_prefix("dirhem_test_session=")
        .unwrap();

    // Canlı ortamın çerez adıyla gelen aynı anahtar test ortamında oturum açmaz.
    let with_cookie = |cookie: String| {
        test_app().oneshot(
            Request::get("/api/v1/auth/me")
                .header(header::COOKIE, cookie)
                .body(Body::empty())
                .unwrap(),
        )
    };
    let wrong_name = with_cookie(format!("dirhem_session={token}"))
        .await
        .unwrap();
    assert_eq!(wrong_name.status(), StatusCode::UNAUTHORIZED);
    let right_name = with_cookie(format!("dirhem_test_session={token}"))
        .await
        .unwrap();
    assert_eq!(right_name.status(), StatusCode::OK);
}
