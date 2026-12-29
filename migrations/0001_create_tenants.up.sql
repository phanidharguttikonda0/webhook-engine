-- Description: Create the tenants table for API key authentication and multi-tenant isolation.
-- Summary: Stores tenant metadata, required contact_email and contact_phone for ops,
--          security, and future billing communication, a unique SHA-256 hash of the raw
--          whk_<hex> API key (raw keys are never persisted), and UTC TIMESTAMPTZ audit columns.

CREATE TABLE tenants (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    name TEXT NOT NULL,
    contact_email TEXT NOT NULL,
    contact_phone TEXT NOT NULL,
    api_key_hash TEXT NOT NULL UNIQUE,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
);

