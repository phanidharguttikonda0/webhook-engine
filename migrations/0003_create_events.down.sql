-- Description: Roll back the events table migration.
-- Summary: Drops the events table along with its unique constraint and tenant_id/created_at
--          index if it exists. Safe in reverse migration order after deliveries has been
--          dropped.

DROP TABLE IF EXISTS events;

