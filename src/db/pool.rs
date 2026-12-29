//! PostgreSQL connection pool initialization and embedded SQLx migration helpers.

use std::time::Duration;

use sqlx::PgPool;
use sqlx::migrate::{MigrateError, Migrator};
use sqlx::postgres::PgPoolOptions;

const DEFAULT_ACQUIRE_TIMEOUT: Duration = Duration::from_secs(5);

/// Embedded SQLx migrator compiled from `./migrations`.
pub static MIGRATOR: Migrator = sqlx::migrate!("./migrations");

/// Creates a PostgreSQL connection pool with bounded concurrency and acquire timeout.
///
/// The caller owns error logging so `database_url` is never leaked by this helper.
pub async fn create_pool(database_url: &str, max_connections: u32) -> Result<PgPool, sqlx::Error> {
    PgPoolOptions::new()
        .max_connections(max_connections)
        .acquire_timeout(DEFAULT_ACQUIRE_TIMEOUT)
        .connect(database_url)
        .await
}

/// Applies all pending forward migrations from `./migrations`.
pub async fn run_migrations(pool: &PgPool) -> Result<(), MigrateError> {
    MIGRATOR.run(pool).await
}

/// Reverts migrations down to (but not including) `target_version`.
///
/// Pass `0` to revert every migration in reverse order.
pub async fn revert_migrations(pool: &PgPool, target_version: i64) -> Result<(), MigrateError> {
    MIGRATOR.undo(pool, target_version).await
}
