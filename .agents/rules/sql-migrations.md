---
trigger: glob
globs: "*.sql, migrations/**/*.sql"
description: "Apply when creating or editing SQL schemas and database migrations."
---
# SQL & Migration Rules

1. Every table must have an explicit primary key and `created_at` / `updated_at` timestamps in UTC (`TIMESTAMPTZ`).
2. Never drop or rename columns destructively in a single migration step.
3. Add explicit indexes for foreign keys and high-frequency worker queries (such as `status` + `next_retry_at`).
4. Keep migrations idempotent or strictly ordered and reversible where practical.
5. Every migration should have a "UP" and "DOWN" script.
6. Every migration should have a "Description" and "Summary" of the changes.

# SQL Migration Rules

## 1. Table Creation / Schema Changes

When creating or altering tables, follow these rules:

- **Primary Key:** Every table must have an explicit `id` (UUID or BIGSERIAL) as the primary key.
- **Timestamps:** Every table must include `created_at` and `updated_at` columns of type `TIMESTAMPTZ` (timestamp with time zone).
- **Column Types:** Use appropriate data types (e.g., `TEXT` instead of `VARCHAR(255)` unless length matters, `BOOLEAN` instead of `INTEGER` for flags).
- **Indexes:** Create indexes for foreign keys and columns frequently used in `WHERE`, `ORDER BY`, or `JOIN` clauses.

## 2. Destructive Changes

Avoid or carefully handle destructive operations:

- **Never** drop or rename columns in a single migration step if the data needs to be preserved.
- **Safe Rename Pattern:**
  1. Create new column: `ALTER TABLE users ADD COLUMN new_name TEXT;`
  2. Backfill data: `UPDATE users SET new_name = old_name;`
  3. Add index (if needed): `CREATE INDEX ... ON users(new_name);`
  4. Migrate logic to use new column.
  5. Remove old column: `ALTER TABLE users DROP COLUMN old_name;`
- **Safe Drop Pattern:**
  1. Remove foreign key references first.
  2. Remove the column.
  3. Remove dependent code and indexes.

## 3. Idempotency & Reversibility

Migrations should be safe to run multiple times or be easily reversible:

- **Idempotent:** Use `CREATE TABLE IF NOT EXISTS`, `CREATE INDEX IF NOT EXISTS`, `DROP COLUMN IF EXISTS` to make scripts safe to re-run.
- **Reversible:** Ensure `DOWN` scripts undo `UP` scripts exactly.
- **No Data Loss:** Avoid dropping data unless explicitly requested and backed up.

## 4. Performance & Locking

Consider database performance during migrations:

- **Large Tables:** For large tables, migrate in batches to avoid locking the table for long periods:
  ```sql
  -- Add batch processing loop in your migration runner
  ```
- **Default Values:** When adding columns with defaults to large tables, use the non-blocking method:
  1. Add column with `NULL` allowed.
  2. Update rows in batches to set the default value.
  3. Make the column `NOT NULL` with the default.

## 5. File Organization

- Place migration files in a structured directory (e.g., `migrations/`).
- Use descriptive filenames: `001_create_users_table.sql`, `002_add_indexes.sql`, etc.
- Include a header comment in each file:
  ```sql
  -- Migration: 001_create_users_table.sql
  -- Description: Creates the users table with primary key and timestamps.
  -- UP:
  CREATE TABLE users (
      id BIGSERIAL PRIMARY KEY,
      email TEXT NOT NULL,
      created_at TIMESTAMPTZ NOT NULL DEFAULT NOW()
  );
  -- DOWN:
  DROP TABLE users;
  ```

## 6. Testing

- Test migrations in a development database before deploying.
- Verify both `UP` and `DOWN` scripts work correctly.
- Check that indexes improve query performance as expected.