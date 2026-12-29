-- Description: Roll back the endpoints table migration.
-- Summary: Drops the endpoints table and its dependent indexes (tenant_id B-tree and
--          subscribed_events GIN) if it exists. Safe in reverse migration order after
--          deliveries has been dropped.

DROP TABLE IF EXISTS endpoints;

