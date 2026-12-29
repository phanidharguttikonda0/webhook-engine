-- Description: Roll back the tenants table migration.
-- Summary: Drops the tenants table if it exists. Safe only before dependent tables reference it
--          (reverse migration order handles dropping child tables first).

DROP TABLE IF EXISTS tenants;

