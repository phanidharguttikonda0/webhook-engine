-- Description: Roll back the deliveries table migration.
-- Summary: Drops the deliveries table along with its CHECK constraints, UNIQUE constraint,
--          and dependent indexes if it exists. Safe in reverse migration order after
--          delivery_attempts has been dropped.

DROP TABLE IF EXISTS deliveries;

