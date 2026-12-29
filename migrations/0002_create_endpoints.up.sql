-- Description: Create the endpoints table for tenant-registered webhook destinations.
-- Summary: Stores destination URLs, per-endpoint whsec_<hex> signing secrets (plaintext in V1;
--          AES-256-GCM envelope encryption documented as a future hardening option), subscribed
--          event arrays, active flags, UTC TIMESTAMPTZ audit columns, a B-tree index on
--          tenant_id, and a GIN index on subscribed_events for fan-out matching.

CREATE TABLE endpoints (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    tenant_id UUID NOT NULL REFERENCES tenants (id),
    url TEXT NOT NULL,
    signing_secret TEXT NOT NULL,
    subscribed_events TEXT[] NOT NULL,
    is_active BOOLEAN NOT NULL DEFAULT TRUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

CREATE INDEX idx_endpoints_tenant_id ON endpoints (tenant_id);
CREATE INDEX idx_endpoints_subscribed_events ON endpoints USING GIN (subscribed_events);

