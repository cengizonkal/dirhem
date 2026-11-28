//! Veritabanı göçleri.
//!
//! Göçler sunucu açılırken kendiliğinden uygulanmaz. Dağıtım betiği önce yedek alır,
//! sonra `dirhem-server migrate` çalıştırır. `serve` komutu bekleyen göç varsa başlamaz.

use sqlx::PgPool;
use sqlx::migrate::Migrator;

pub static MIGRATOR: Migrator = sqlx::migrate!("../../migrations");

/// Henüz uygulanmamış göçlerin sürüm numaraları, küçükten büyüğe.
pub async fn pending(db: &PgPool) -> Result<Vec<i64>, sqlx::Error> {
    let table_exists: bool =
        sqlx::query_scalar("SELECT to_regclass('_sqlx_migrations') IS NOT NULL")
            .fetch_one(db)
            .await?;
    let applied: Vec<i64> = if table_exists {
        sqlx::query_scalar("SELECT version FROM _sqlx_migrations WHERE success")
            .fetch_all(db)
            .await?
    } else {
        Vec::new()
    };
    Ok(MIGRATOR
        .iter()
        .map(|migration| migration.version)
        .filter(|version| !applied.contains(version))
        .collect())
}
