-- Description: Roll back the delivery_attempts table migration.
-- Summary: Drops the delivery_attempts table along with its CHECK constraints and UNIQUE
--          constraint/index if it exists. Runs first when rolling back migrations in
--          reverse order.

DROP TABLE IF EXISTS delivery_attempts;

