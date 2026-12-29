//! SQLx row models matching the 5 PostgreSQL tables.

use std::fmt;

use chrono::{DateTime, Utc};
use serde_json::Value;
use sqlx::FromRow;
use uuid::Uuid;

/// Row model for the `tenants` table.
///
/// Sensitive fields (`contact_email`, `contact_phone`, `api_key_hash`) are redacted
/// in `Debug` output so routine logs cannot accidentally leak hashes or contact PII.
#[derive(Clone, PartialEq, Eq, FromRow)]
pub struct TenantRow {
    pub id: Uuid,
    pub name: String,
    pub contact_email: String,
    pub contact_phone: String,
    pub api_key_hash: String,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl fmt::Debug for TenantRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("TenantRow")
            .field("id", &self.id)
            .field("name", &self.name)
            .field("contact_email", &"[REDACTED]")
            .field("contact_phone", &"[REDACTED]")
            .field("api_key_hash", &"[REDACTED]")
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Row model for the `endpoints` table.
///
/// `signing_secret` is redacted in `Debug` output so HMAC keys are never logged.
#[derive(Clone, PartialEq, Eq, FromRow)]
pub struct EndpointRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub url: String,
    pub signing_secret: String,
    pub subscribed_events: Vec<String>,
    pub is_active: bool,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl fmt::Debug for EndpointRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EndpointRow")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("url", &self.url)
            .field("signing_secret", &"[REDACTED]")
            .field("subscribed_events", &self.subscribed_events)
            .field("is_active", &self.is_active)
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Row model for the `events` table.
///
/// `payload` is redacted in `Debug` output to avoid dumping arbitrary tenant webhook
/// bodies into structured logs.
#[derive(Clone, PartialEq, Eq, FromRow)]
pub struct EventRow {
    pub id: Uuid,
    pub tenant_id: Uuid,
    pub idempotency_key: String,
    pub event_type: String,
    pub payload: Value,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

impl fmt::Debug for EventRow {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("EventRow")
            .field("id", &self.id)
            .field("tenant_id", &self.tenant_id)
            .field("idempotency_key", &self.idempotency_key)
            .field("event_type", &self.event_type)
            .field("payload", &"[REDACTED]")
            .field("created_at", &self.created_at)
            .field("updated_at", &self.updated_at)
            .finish()
    }
}

/// Row model for the `deliveries` table.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct DeliveryRow {
    pub id: Uuid,
    pub event_id: Uuid,
    pub endpoint_id: Uuid,
    pub status: String,
    pub attempt_count: i32,
    pub total_attempt_count: i32,
    pub next_attempt_at: Option<DateTime<Utc>>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

/// Row model for the `delivery_attempts` table.
#[derive(Debug, Clone, PartialEq, Eq, FromRow)]
pub struct DeliveryAttemptRow {
    pub id: Uuid,
    pub delivery_id: Uuid,
    pub attempt_number: i32,
    pub http_status: Option<i32>,
    pub latency_ms: i32,
    pub response_body_snippet: Option<String>,
    pub error_message: Option<String>,
    pub created_at: DateTime<Utc>,
    pub updated_at: DateTime<Utc>,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    #[test]
    fn tenant_row_debug_redacts_contact_info_and_api_key_hash() {
        let now = Utc::now();
        let row = TenantRow {
            id: Uuid::new_v4(),
            name: "Acme".to_owned(),
            contact_email: "ops@acme.example".to_owned(),
            contact_phone: "+15550199".to_owned(),
            api_key_hash: "deadbeef_hash_secret".to_owned(),
            created_at: now,
            updated_at: now,
        };

        let dbg = format!("{row:?}");
        assert!(dbg.contains("Acme"));
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("ops@acme.example"));
        assert!(!dbg.contains("+15550199"));
        assert!(!dbg.contains("deadbeef_hash_secret"));
    }

    #[test]
    fn endpoint_row_debug_redacts_signing_secret() {
        let now = Utc::now();
        let row = EndpointRow {
            id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            url: "https://example.com/hook".to_owned(),
            signing_secret: "whsec_super_secret_key".to_owned(),
            subscribed_events: vec!["order.paid".to_owned()],
            is_active: true,
            created_at: now,
            updated_at: now,
        };

        let dbg = format!("{row:?}");
        assert!(dbg.contains("https://example.com/hook"));
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("whsec_super_secret_key"));
    }

    #[test]
    fn event_row_debug_redacts_payload() {
        let now = Utc::now();
        let row = EventRow {
            id: Uuid::new_v4(),
            tenant_id: Uuid::new_v4(),
            idempotency_key: "evt-1".to_owned(),
            event_type: "order.paid".to_owned(),
            payload: json!({ "customer_ssn": "sensitive-value" }),
            created_at: now,
            updated_at: now,
        };

        let dbg = format!("{row:?}");
        assert!(dbg.contains("order.paid"));
        assert!(dbg.contains("[REDACTED]"));
        assert!(!dbg.contains("sensitive-value"));
    }
}
