//! Veritabanı şemasının testleri.

use dirhem_server::migrations::{self, MIGRATOR};
use sqlx::PgPool;

/// Veritabanının zorladığı kurallar: değişmezlik, fiş dengesi, eksi stok, dönem kilidi…
///
/// Kontroller `schema_rules.sql` içinde durur. Her biri yasak bir işlemi dener ve
/// beklenen hata kodu gelmezse betik hata verir; test de o hatayla düşer.
#[sqlx::test(migrations = "../../migrations")]
async fn database_enforces_its_rules(db: PgPool) {
    sqlx::raw_sql(include_str!("schema_rules.sql"))
        .execute(&db)
        .await
        .unwrap();
}

#[sqlx::test(migrations = false)]
async fn every_migration_is_pending_on_an_empty_database(db: PgPool) {
    let all: Vec<i64> = MIGRATOR.iter().map(|m| m.version).collect();
    assert!(!all.is_empty());
    assert_eq!(migrations::pending(&db).await.unwrap(), all);
}

#[sqlx::test(migrations = false)]
async fn nothing_is_pending_after_migrating(db: PgPool) {
    MIGRATOR.run(&db).await.unwrap();
    assert_eq!(migrations::pending(&db).await.unwrap(), Vec::<i64>::new());
}

#[sqlx::test(migrations = "../../migrations")]
async fn seed_provides_currencies_tax_rates_roles_and_accounts(db: PgPool) {
    let currencies: Vec<String> = sqlx::query_scalar("SELECT code FROM currencies ORDER BY code")
        .fetch_all(&db)
        .await
        .unwrap();
    assert_eq!(currencies, ["EUR", "TRY", "USD"]);

    let tax_rates: Vec<String> =
        sqlx::query_scalar("SELECT percent::text FROM tax_rates ORDER BY tax_rates.percent")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(tax_rates, ["0.00", "5.00", "16.00"]);

    // Sıralama veritabanının yerel ayarına bağlı olmasın diye bayt sırası kullanılır.
    let roles: Vec<String> =
        sqlx::query_scalar(r#"SELECT name FROM roles ORDER BY name COLLATE "C""#)
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(roles, ["Yönetici", "Çalışan"]);

    // Cari hesaplar: bu hesaplarda yevmiye satırı carisiz yazılamaz.
    let party_accounts: Vec<String> =
        sqlx::query_scalar("SELECT code FROM accounts WHERE requires_party ORDER BY code")
            .fetch_all(&db)
            .await
            .unwrap();
    assert_eq!(party_accounts, ["120", "159", "320", "335"]);
}
