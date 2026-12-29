-- Description: Create the deliveries table tracking each (event, endpoint) dispatch task.
-- Summary: Links one event to one subscribed endpoint with CHECK-constrained status,
--          per-cycle attempt_count (reset on manual replay), lifetime total_attempt_count
--          (never reset), nullable next_attempt_at, UNIQUE (event_id, endpoint_id) for
--          idempotent fan-out, UTC TIMESTAMPTZ audit columns, and lookup/status indexes.

CREATE TABLE deliveries (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    event_id UUID NOT NULL REFERENCES events (id),
    endpoint_id UUID NOT NULL REFERENCES endpoints (id),
    status TEXT NOT NULL DEFAULT 'PENDING',
    attempt_count INT NOT NULL DEFAULT 0,
    total_attempt_count INT NOT NULL DEFAULT 0,
    next_attempt_at TIMESTAMPTZ,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_deliveries_status
        CHECK (status IN ('PENDING', 'RETRYING', 'SUCCESS', 'DEAD')),
    CONSTRAINT chk_deliveries_attempt_count_non_negative
        CHECK (attempt_count >= 0),
    CONSTRAINT chk_deliveries_total_attempt_count_non_negative
        CHECK (total_attempt_count >= 0),
    CONSTRAINT chk_deliveries_total_gte_attempt
        CHECK (total_attempt_count >= attempt_count),
    CONSTRAINT uq_deliveries_event_endpoint
        UNIQUE (event_id, endpoint_id)
);

CREATE INDEX idx_deliveries_event_id ON deliveries (event_id);
CREATE INDEX idx_deliveries_endpoint_id ON deliveries (endpoint_id);
CREATE INDEX idx_deliveries_status_next_attempt_at ON deliveries (status, next_attempt_at);
CREATE INDEX idx_deliveries_created_at ON deliveries (created_at DESC);

