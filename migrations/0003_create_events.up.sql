-- Description: Create the events table for immutable tenant-submitted webhook events.
-- Summary: Stores ingested event metadata and JSONB payloads independently of per-endpoint
--          delivery outcomes, enforces UNIQUE (tenant_id, idempotency_key) for atomic
--          duplicate prevention, adds UTC TIMESTAMPTZ audit columns, and indexes
--          (tenant_id, created_at DESC) for recent-event queries.

CREATE TABLE events (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants (id),
    idempotency_key TEXT NOT NULL,
    event_type TEXT NOT NULL,
    payload JSONB NOT NULL,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT uq_events_tenant_idempotency_key UNIQUE (tenant_id, idempotency_key)
);

CREATE INDEX idx_events_tenant_created_at ON events (tenant_id, created_at DESC);

