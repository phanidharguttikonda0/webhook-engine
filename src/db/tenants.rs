//! PostgreSQL queries for the `tenants` table.

use sqlx::PgPool;

use crate::models::db::TenantRow;

/// Inserts a new tenant row storing only the SHA-256 hash of its API key.
pub async fn insert_tenant(
    pool: &PgPool,
    name: &str,
    contact_email: &str,
    contact_phone: &str,
    api_key_hash: &str,
) -> Result<TenantRow, sqlx::Error> {
    sqlx::query_as::<_, TenantRow>(
        "INSERT INTO tenants (name, contact_email, contact_phone, api_key_hash)
         VALUES ($1, $2, $3, $4)
         RETURNING id, name, contact_email, contact_phone, api_key_hash, created_at, updated_at",
    )
    .bind(name)
    .bind(contact_email)
    .bind(contact_phone)
    .bind(api_key_hash)
    .fetch_one(pool)
    .await
}

