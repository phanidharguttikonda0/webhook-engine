//! Integration test verifying `UP -> DOWN -> UP` migrations and key schema constraints
//! against a real PostgreSQL instance using an isolated temporary schema.
//!
//! Run with:
//! `cargo test --test migrations_test -- --ignored --nocapture`
//! (Reads `TEST_DATABASE_URL`, or falls back to `DATABASE_URL` from the environment / `.env`.)

use std::time::Duration;

use serde_json::json;
use sqlx::postgres::PgPoolOptions;
use sqlx::{Executor, PgPool};
use uuid::Uuid;
use webhook_engine::db::pool::{revert_migrations, run_migrations};
use webhook_engine::models::db::{
    DeliveryAttemptRow, DeliveryRow, EndpointRow, EventRow, TenantRow,
};

const EXPECTED_TABLES: [&str; 5] = [
    "tenants",
    "endpoints",
    "events",
    "deliveries",
    "delivery_attempts",
];

async fn isolated_pool(database_url: &str, schema: &str) -> (PgPool, PgPool) {
    let admin_pool = PgPoolOptions::new()
        .max_connections(1)
        .acquire_timeout(Duration::from_secs(5))
        .connect(database_url)
        .await
        .expect("connect admin pool to TEST_DATABASE_URL");

    let create_sql = format!(r#"CREATE SCHEMA "{schema}""#);
    sqlx::query(&create_sql)
        .execute(&admin_pool)
        .await
        .expect("create isolated test schema");

    let schema_name = schema.to_owned();
    let test_pool = PgPoolOptions::new()
        .max_connections(2)
        .acquire_timeout(Duration::from_secs(5))
        .after_connect(move |conn, _meta| {
            let set_path = format!(r#"SET search_path TO "{schema_name}""#);
            Box::pin(async move {
                conn.execute(set_path.as_str()).await?;
                Ok(())
            })
        })
        .connect(database_url)
        .await
        .expect("connect schema-scoped test pool");

    (admin_pool, test_pool)
}

async fn existing_tables(pool: &PgPool) -> Vec<String> {
    sqlx::query_scalar(
        "SELECT table_name
         FROM information_schema.tables
         WHERE table_schema = current_schema()
           AND table_type = 'BASE TABLE'
           AND table_name = ANY($1)
         ORDER BY table_name",
    )
    .bind(EXPECTED_TABLES.as_slice())
    .fetch_all(pool)
    .await
    .expect("query tables in current schema")
}

async fn verify_indexes(pool: &PgPool) {
    let expected_indexes = [
        ("idx_endpoints_tenant_id", "btree"),
        ("idx_endpoints_subscribed_events", "gin"),
        ("idx_events_tenant_created_at", "btree"),
        ("idx_deliveries_event_id", "btree"),
        ("idx_deliveries_endpoint_id", "btree"),
        ("idx_deliveries_status_next_attempt_at", "btree"),
        ("idx_deliveries_created_at", "btree"),
    ];

    for (index_name, expected_am) in expected_indexes {
        let access_method: Option<String> = sqlx::query_scalar(
            "SELECT am.amname
             FROM pg_class idx
             JOIN pg_namespace ns ON ns.oid = idx.relnamespace
             JOIN pg_am am ON am.oid = idx.relam
             WHERE ns.nspname = current_schema()
               AND idx.relname = $1",
        )
        .bind(index_name)
        .fetch_optional(pool)
        .await
        .expect("query index access method");

        assert_eq!(
            access_method.as_deref(),
            Some(expected_am),
            "expected index {index_name} to use {expected_am}"
        );
    }
}

async fn verify_rows_and_constraints(pool: &PgPool) {
    let tenant: TenantRow = sqlx::query_as(
        "INSERT INTO tenants (name, contact_email, contact_phone, api_key_hash)
         VALUES ($1, $2, $3, $4)
         RETURNING id, name, contact_email, contact_phone, api_key_hash, created_at, updated_at",
    )
    .bind("Acme")
    .bind("ops@acme.example")
    .bind("+15550100")
    .bind("hash_1")
    .fetch_one(pool)
    .await
    .expect("insert valid tenant");

    // Duplicate api_key_hash must fail.
    let dup_hash = sqlx::query(
        "INSERT INTO tenants (name, contact_email, contact_phone, api_key_hash)
         VALUES ($1, $2, $3, $4)",
    )
    .bind("Other")
    .bind("other@example.com")
    .bind("+15550101")
    .bind("hash_1")
    .execute(pool)
    .await;
    assert!(dup_hash.is_err(), "duplicate api_key_hash must fail");

    // Missing contact_email / contact_phone must fail NOT NULL.
    let missing_email = sqlx::query(
        "INSERT INTO tenants (name, contact_email, contact_phone, api_key_hash)
         VALUES ($1, NULL, $2, $3)",
    )
    .bind("NoEmail")
    .bind("+15550102")
    .bind("hash_2")
    .execute(pool)
    .await;
    assert!(
        missing_email.is_err(),
        "contact_email NOT NULL must reject NULL"
    );

    let missing_phone = sqlx::query(
        "INSERT INTO tenants (name, contact_email, contact_phone, api_key_hash)
         VALUES ($1, $2, NULL, $3)",
    )
    .bind("NoPhone")
    .bind("nophone@example.com")
    .bind("hash_3")
    .execute(pool)
    .await;
    assert!(
        missing_phone.is_err(),
        "contact_phone NOT NULL must reject NULL"
    );

    let endpoint: EndpointRow = sqlx::query_as(
        "INSERT INTO endpoints (tenant_id, url, signing_secret, subscribed_events)
         VALUES ($1, $2, $3, $4)
         RETURNING id, tenant_id, url, signing_secret, subscribed_events, is_active, created_at, updated_at",
    )
    .bind(tenant.id)
    .bind("https://example.com/webhook")
    .bind("whsec_test_secret")
    .bind(vec!["order.paid".to_owned(), "order.failed".to_owned()])
    .fetch_one(pool)
    .await
    .expect("insert valid endpoint");
    assert!(endpoint.is_active);

    let event: EventRow = sqlx::query_as(
        "INSERT INTO events (tenant_id, idempotency_key, event_type, payload)
         VALUES ($1, $2, $3, $4)
         RETURNING id, tenant_id, idempotency_key, event_type, payload, created_at, updated_at",
    )
    .bind(tenant.id)
    .bind("idem-1")
    .bind("order.paid")
    .bind(json!({ "order_id": 42 }))
    .fetch_one(pool)
    .await
    .expect("insert valid event");

    // Duplicate (tenant_id, idempotency_key) must fail.
    let dup_event = sqlx::query(
        "INSERT INTO events (tenant_id, idempotency_key, event_type, payload)
         VALUES ($1, $2, $3, $4)",
    )
    .bind(tenant.id)
    .bind("idem-1")
    .bind("order.paid")
    .bind(json!({ "order_id": 42 }))
    .execute(pool)
    .await;
    assert!(
        dup_event.is_err(),
        "duplicate (tenant_id, idempotency_key) must fail"
    );

    let delivery: DeliveryRow = sqlx::query_as(
        "INSERT INTO deliveries (event_id, endpoint_id)
         VALUES ($1, $2)
         RETURNING id, event_id, endpoint_id, status, attempt_count, total_attempt_count, next_attempt_at, created_at, updated_at",
    )
    .bind(event.id)
    .bind(endpoint.id)
    .fetch_one(pool)
    .await
    .expect("insert valid delivery");
    assert_eq!(delivery.status, "PENDING");
    assert_eq!(delivery.attempt_count, 0);
    assert_eq!(delivery.total_attempt_count, 0);

    // Duplicate (event_id, endpoint_id) must fail.
    let dup_delivery =
        sqlx::query("INSERT INTO deliveries (event_id, endpoint_id) VALUES ($1, $2)")
            .bind(event.id)
            .bind(endpoint.id)
            .execute(pool)
            .await;
    assert!(
        dup_delivery.is_err(),
        "duplicate (event_id, endpoint_id) must fail"
    );

    // Invalid status must fail CHECK constraint.
    let bad_status = sqlx::query("UPDATE deliveries SET status = 'UNKNOWN' WHERE id = $1")
        .bind(delivery.id)
        .execute(pool)
        .await;
    assert!(bad_status.is_err(), "invalid status must fail CHECK");

    // total_attempt_count < attempt_count must fail CHECK constraint.
    let bad_counters = sqlx::query(
        "UPDATE deliveries SET attempt_count = 3, total_attempt_count = 2 WHERE id = $1",
    )
    .bind(delivery.id)
    .execute(pool)
    .await;
    assert!(
        bad_counters.is_err(),
        "total_attempt_count < attempt_count must fail CHECK"
    );

    // Negative attempt_count must fail CHECK constraint.
    let neg_attempt = sqlx::query("UPDATE deliveries SET attempt_count = -1 WHERE id = $1")
        .bind(delivery.id)
        .execute(pool)
        .await;
    assert!(
        neg_attempt.is_err(),
        "negative attempt_count must fail CHECK"
    );

    let attempt: DeliveryAttemptRow = sqlx::query_as(
        "INSERT INTO delivery_attempts (delivery_id, attempt_number, http_status, latency_ms, response_body_snippet, error_message)
         VALUES ($1, $2, $3, $4, $5, $6)
         RETURNING id, delivery_id, attempt_number, http_status, latency_ms, response_body_snippet, error_message, created_at, updated_at",
    )
    .bind(delivery.id)
    .bind(1_i32)
    .bind(500_i32)
    .bind(120_i32)
    .bind(Some("internal error"))
    .bind(None::<&str>)
    .fetch_one(pool)
    .await
    .expect("insert valid delivery attempt");
    assert_eq!(attempt.attempt_number, 1);

    // Duplicate (delivery_id, attempt_number) must fail.
    let dup_attempt = sqlx::query(
        "INSERT INTO delivery_attempts (delivery_id, attempt_number, latency_ms)
         VALUES ($1, 1, 10)",
    )
    .bind(delivery.id)
    .execute(pool)
    .await;
    assert!(
        dup_attempt.is_err(),
        "duplicate (delivery_id, attempt_number) must fail"
    );

    // attempt_number < 1 and latency_ms < 0 must fail CHECK constraints.
    let zero_attempt_num = sqlx::query(
        "INSERT INTO delivery_attempts (delivery_id, attempt_number, latency_ms)
         VALUES ($1, 0, 10)",
    )
    .bind(delivery.id)
    .execute(pool)
    .await;
    assert!(
        zero_attempt_num.is_err(),
        "attempt_number < 1 must fail CHECK"
    );

    let neg_latency = sqlx::query(
        "INSERT INTO delivery_attempts (delivery_id, attempt_number, latency_ms)
         VALUES ($1, 2, -5)",
    )
    .bind(delivery.id)
    .execute(pool)
    .await;
    assert!(neg_latency.is_err(), "latency_ms < 0 must fail CHECK");
}

#[tokio::test]
#[ignore = "requires live PostgreSQL via TEST_DATABASE_URL or DATABASE_URL (run with -- --ignored)"]
async fn migrations_up_down_up_and_constraints_succeed() {
    let _ = dotenvy::dotenv();
    let database_url = std::env::var("TEST_DATABASE_URL")
        .or_else(|_| std::env::var("DATABASE_URL"))
        .expect("TEST_DATABASE_URL or DATABASE_URL must be set for DB test");
    let schema = format!("test_migrations_{}", Uuid::new_v4().simple());
    let (admin_pool, test_pool) = isolated_pool(&database_url, &schema).await;

    let result = async {
        let mut expected_sorted = EXPECTED_TABLES.map(str::to_owned);
        expected_sorted.sort();

        // First UP
        run_migrations(&test_pool)
            .await
            .expect("first migrate UP succeeds");
        assert_eq!(existing_tables(&test_pool).await, expected_sorted);
        verify_indexes(&test_pool).await;
        verify_rows_and_constraints(&test_pool).await;

        // Full DOWN
        revert_migrations(&test_pool, 0)
            .await
            .expect("migrate DOWN to 0 succeeds");
        assert!(
            existing_tables(&test_pool).await.is_empty(),
            "all 5 tables should be dropped after DOWN"
        );

        // Second UP (verifies clean repeatability)
        run_migrations(&test_pool)
            .await
            .expect("second migrate UP succeeds");
        assert_eq!(existing_tables(&test_pool).await, expected_sorted);
        verify_indexes(&test_pool).await;
    };

    let outcome = tokio::time::timeout(Duration::from_secs(30), result).await;

    test_pool.close().await;
    let drop_sql = format!(r#"DROP SCHEMA IF EXISTS "{schema}" CASCADE"#);
    let _ = sqlx::query(&drop_sql).execute(&admin_pool).await;
    admin_pool.close().await;

    outcome.expect("migration test completed within timeout");
}
