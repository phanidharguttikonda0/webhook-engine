-- Description: Create the delivery_attempts table for per-request HTTP attempt audit logs.
-- Summary: Records the outcome of every outbound webhook HTTP call (status, latency, capped
--          response snippet, or error details) with monotonic attempt_number (>= 1) that
--          never resets across manual replays, UNIQUE (delivery_id, attempt_number) to
--          prevent duplicate attempt rows, and UTC TIMESTAMPTZ audit columns.

CREATE TABLE delivery_attempts (
    id UUID PRIMARY KEY DEFAULT gen_random_uuid(),
    delivery_id UUID NOT NULL REFERENCES deliveries (id),
    attempt_number INT NOT NULL,
    http_status INT,
    latency_ms INT NOT NULL,
    response_body_snippet TEXT,
    error_message TEXT,
    created_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    updated_at TIMESTAMPTZ NOT NULL DEFAULT NOW(),
    CONSTRAINT chk_delivery_attempts_number_positive
        CHECK (attempt_number >= 1),
    CONSTRAINT chk_delivery_attempts_latency_non_negative
        CHECK (latency_ms >= 0),
    CONSTRAINT uq_delivery_attempts_delivery_number
        UNIQUE (delivery_id, attempt_number)
);

