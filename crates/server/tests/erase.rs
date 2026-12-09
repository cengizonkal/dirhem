//! "Verileri sil" (`server/src/erase.rs`): yedek, silme, kalanlar ve yeniden aktarım. Silme
//! gerçek `pg_dump`'ı çalıştırır (geliştirme makinesinde kurulu).

use crate::common;

use std::collections::BTreeSet;
use std::os::unix::fs::PermissionsExt;
use std::path::{Path, PathBuf};

use axum::body::Body;
use axum::http::{Request, StatusCode, header};
use common::{Client, PASSWORD};
use dirhem_api_types::{EraseInput, EraseResult, EraseSummary, ProblemCode, TransferReport};
use dirhem_server::erase::{BACKUP_SUBDIR, ERASE, KEEP};
use dirhem_server::old_program::archive;
use dirhem_server::transfer::{sample::sample, template};
use dirhem_server::{AppState, app};
use http_body_util::BodyExt;
use sqlx::PgPool;
use tower::ServiceExt;
use uuid::Uuid;

/// Testin geçici veritabanının adresi (`tests/backup.rs` ile aynı).
fn test_url(db: &PgPool) -> String {
    let base = std::env::var("DATABASE_URL").expect("DATABASE_URL");
    let (server, _) = base.rsplit_once('/').expect("adreste veritabanı adı yok");
    let name = db
        .connect_options()
        .get_database()
        .expect("veritabanı adı")
        .to_owned();
    format!("{server}/{name}")
}

fn files_dir() -> PathBuf {
    std::env::temp_dir().join(format!("dirhem-test-erase-{}", Uuid::now_v7()))
}

async fn count(db: &PgPool, table: &str) -> i64 {
    sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT count(*) FROM {table}")))
        .fetch_one(db)
        .await
        .unwrap()
}

/// Silme isteği; `url` yoksa kurulum yedek alamaz.
async fn erase(
    db: &PgPool,
    url: Option<String>,
    files: &Path,
    cookie: &str,
    confirm: &str,
    password: &str,
) -> (StatusCode, Vec<u8>) {
    let state = AppState::new(db.clone())
        .with_database_url(url)
        .with_files_dir(files.to_owned());
    let body = serde_json::to_vec(&EraseInput {
        confirm: confirm.to_owned(),
        password: password.to_owned(),
    })
    .unwrap();
    let response = app(state)
        .oneshot(
            Request::post("/api/v1/system/erase")
                .header(header::COOKIE, cookie)
                .header(header::CONTENT_TYPE, "application/json")
                .body(Body::from(body))
                .unwrap(),
        )
        .await
        .unwrap();
    let status = response.status();
    let body = response.into_body().collect().await.unwrap().to_bytes();
    (status, body.to_vec())
}

/// Örnek aktarım dosyası: kartlar, açılış, geçmiş satış ve giderler, kurlar.
async fn fill(db: &PgPool, admin: &Client) {
    sqlx::query(
        "INSERT INTO exchange_rates (rate_date, currency, rate_kind, rate, source)
         SELECT d, c, k, CASE c WHEN 'EUR' THEN 40 ELSE 35 END, 'tcmb'
           FROM generate_series('2025-01-01'::date, '2026-12-31'::date, '1 day') d,
                unnest(ARRAY['EUR', 'USD']) c, unnest(ARRAY['buying', 'selling']) k
         ON CONFLICT DO NOTHING",
    )
    .execute(db)
    .await
    .unwrap();
    let bytes = template::workbook(&sample()).unwrap();
    let reply = admin.post_bytes("/api/v1/transfer/import", bytes).await;
    assert_eq!(
        reply.status,
        StatusCode::OK,
        "{}",
        String::from_utf8_lossy(&reply.body)
    );
    let report: TransferReport = reply.json();
    assert!(report.applied);
}

#[sqlx::test(migrations = "../../migrations")]
async fn every_table_is_either_kept_or_erased(db: PgPool) {
    let tables: BTreeSet<String> = sqlx::query_scalar(
        "SELECT tablename::text FROM pg_tables WHERE schemaname = current_schema()",
    )
    .fetch_all(&db)
    .await
    .unwrap()
    .into_iter()
    .collect();
    let keep: BTreeSet<String> = KEEP.iter().map(|t| (*t).to_owned()).collect();
    let erase: BTreeSet<String> = ERASE.iter().map(|t| (*t).to_owned()).collect();
    assert!(
        keep.is_disjoint(&erase),
        "iki listede birden: {:?}",
        keep.intersection(&erase).collect::<Vec<_>>()
    );
    let listed: BTreeSet<String> = keep.union(&erase).cloned().collect();
    assert_eq!(
        tables.difference(&listed).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "yeni tablo: erase.rs'te KEEP ya da ERASE listesine ekleyin"
    );
    assert_eq!(
        listed.difference(&tables).collect::<Vec<_>>(),
        Vec::<&String>::new(),
        "artık olmayan tablo"
    );
}

#[sqlx::test(migrations = "../../migrations")]
async fn the_manager_erases_every_record_and_can_transfer_again(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    fill(&db, &admin).await;
    sqlx::query(
        "INSERT INTO company_settings (legal_name, period_lock_date)
         VALUES ('Örnek Ticaret Ltd.', '2026-10-31')
         ON CONFLICT (id) DO UPDATE SET legal_name = excluded.legal_name,
                                        period_lock_date = excluded.period_lock_date",
    )
    .execute(&db)
    .await
    .unwrap();
    let codes: Vec<String> = sqlx::query_scalar(
        "SELECT a.code FROM money_accounts m JOIN accounts a ON a.id = m.account_id ORDER BY 1",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(codes.len(), 4);
    let accounts_before = count(&db, "accounts").await - 4;

    // Bir belge eki ve dosyası.
    let files = files_dir();
    let sha256 = "ab".repeat(32);
    let attachment = files.join(&sha256[..2]).join(&sha256);
    std::fs::create_dir_all(attachment.parent().unwrap()).unwrap();
    std::fs::write(&attachment, b"%PDF-1.4").unwrap();
    sqlx::query(
        "INSERT INTO attachments (id, entity_type, entity_id, file_name, content_type,
                                  size_bytes, sha256, uploaded_by)
         SELECT $1, 'product', id, 'fatura.pdf', 'application/pdf', 8, $2,
                (SELECT id FROM users)
           FROM products LIMIT 1",
    )
    .bind(Uuid::now_v7())
    .bind(&sha256)
    .execute(&db)
    .await
    .unwrap();

    // Sayfa silinecekleri sayar.
    let summary: EraseSummary = admin.get("/api/v1/system/erase").await.json();
    let products = summary
        .counts
        .iter()
        .find(|c| c.label == "Ürünler")
        .expect("ürünler sayılır");
    assert_eq!(products.count, 5);
    // Testin istemcisi veritabanı adresini bilmez.
    assert!(!summary.can_back_up);

    let (status, body) = erase(
        &db,
        Some(test_url(&db)),
        &files,
        admin.cookie(),
        "SİL",
        PASSWORD,
    )
    .await;
    assert_eq!(status, StatusCode::OK, "{}", String::from_utf8_lossy(&body));
    let result: EraseResult = serde_json::from_slice(&body).unwrap();
    assert!(
        result.backup_file.starts_with("dirhem-silmeden-once-")
            && result.backup_file.ends_with(".dump"),
        "{}",
        result.backup_file
    );

    // Yedek silmeden önceki hâldir ve yalnızca sahibine açıktır.
    let backup = files.join(BACKUP_SUBDIR).join(&result.backup_file);
    let mode = std::fs::metadata(&backup).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
    let dump = archive::read(&std::fs::read(&backup).unwrap()).unwrap();
    assert_eq!(dump.tables["products"].rows.len(), 5);

    // Kayıtlar gitti; değişiklik geçmişinde yalnızca silme var.
    for table in ERASE {
        let expected = i64::from(*table == "audit_log");
        assert_eq!(count(&db, table).await, expected, "{table}");
    }
    let (action, summary): (String, String) =
        sqlx::query_as("SELECT action, summary FROM audit_log")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(action, "erase");
    assert!(summary.contains(&result.backup_file), "{summary}");
    assert!(!attachment.exists());

    // Kalanlar: kullanıcı, firma ayarları, hesap planı (kasa ve banka alt hesapları hariç),
    // kurlar. Dönem kilidi kalkar.
    assert_eq!(count(&db, "users").await, 1);
    let (name, lock): (String, Option<time::Date>) =
        sqlx::query_as("SELECT legal_name, period_lock_date FROM company_settings")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!((name.as_str(), lock), ("Örnek Ticaret Ltd.", None));
    assert_eq!(count(&db, "accounts").await, accounts_before);
    assert!(count(&db, "exchange_rates").await > 0);
    // Oturum açık kalır.
    assert_eq!(admin.get("/api/v1/auth/me").await.status, StatusCode::OK);

    // Defter yine yalnızca ekleme kabul eder.
    assert!(
        sqlx::query("TRUNCATE audit_log")
            .execute(&db)
            .await
            .is_err()
    );
    assert!(
        sqlx::query("DELETE FROM audit_log")
            .execute(&db)
            .await
            .is_err()
    );

    // Aynı dosya boş kuruluma yeniden yüklenir; hesaplar aynı numaraları alır.
    fill(&db, &admin).await;
    assert_eq!(count(&db, "products").await, 5);
    let again: Vec<String> = sqlx::query_scalar(
        "SELECT a.code FROM money_accounts m JOIN accounts a ON a.id = m.account_id ORDER BY 1",
    )
    .fetch_all(&db)
    .await
    .unwrap();
    assert_eq!(again, codes);
    let _ = std::fs::remove_dir_all(&files);
}

#[sqlx::test(migrations = "../../migrations")]
async fn erasing_needs_the_word_the_password_a_backup_and_the_manager(db: PgPool) {
    let admin = Client::signed_in(&db, "ali", "Yönetici").await;
    fill(&db, &admin).await;
    let files = files_dir();
    let url = Some(test_url(&db));

    let (status, body) = erase(&db, url.clone(), &files, admin.cookie(), "evet", "").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem: dirhem_api_types::Problem = serde_json::from_slice(&body).unwrap();
    assert_eq!(problem.code, ProblemCode::Validation);
    let fields: Vec<&str> = problem.errors.iter().map(|e| e.field.as_str()).collect();
    assert_eq!(fields, ["confirm", "password"]);

    let (status, body) = erase(&db, url.clone(), &files, admin.cookie(), "sil", "yanlış").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    let problem: dirhem_api_types::Problem = serde_json::from_slice(&body).unwrap();
    assert_eq!(problem.errors[0].field, "password");

    // Yedek alınamayan kurulumda silinmez.
    let (status, _) = erase(&db, None, &files, admin.cookie(), "sil", PASSWORD).await;
    assert_eq!(status, StatusCode::CONFLICT);

    let clerk = Client::signed_in(&db, "ayse", "Çalışan").await;
    let (status, _) = erase(&db, url, &files, clerk.cookie(), "sil", PASSWORD).await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert_eq!(
        clerk.get("/api/v1/system/erase").await.status,
        StatusCode::FORBIDDEN
    );

    assert_eq!(count(&db, "products").await, 5);
    assert!(!files.join(BACKUP_SUBDIR).exists());
}
