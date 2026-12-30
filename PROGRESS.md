# Webhook Delivery Engine — Progress Tracker

> Master plan approved on 2026-12-20. Executed strictly linearly, one phase at a time.
>
> Phase types:
> - `[EXPLAIN]` — Plain-English explanation of concepts/decisions before coding
> - `[DOCS]` — Updates to `ARCHITECTURE.md`, `README.md`, or `docs/API.md`
> - `[BUILD]` — Code implementation, tests, and quality checks

---

## Resume Here (For New Chats)

- **Last completed phase:** `2.6 [EXPLAIN]` — SSRF Protection Explained
- **Next phase to start:** `2.7 [BUILD]` — URL/SSRF Guard & Delivery Helpers
- **How to update after every phase:**
  1. Mark the finished phase `[x]` in its feature table.
  2. Update **Last completed phase** and **Next phase to start** right above.
  3. Update **Project Summary & Current Ground-Truth State** if code, folders, migrations, or docs changed.
  4. Append a short entry under **Session Log** summarizing what was explained, changed, and verified.

---

## Project Summary & Current Ground-Truth State

- **What we are building:** A production-style, learning-focused **Webhook Delivery Engine** in Rust (Edition 2024, Axum + Tokio, PostgreSQL via SQLx, RabbitMQ via Lapin, Reqwest) that ingests tenant events, matches subscribed endpoints, dispatches HMAC-SHA256-signed HTTP POST webhooks with 5s timeouts, retries transient failures using exponential backoff + ±15% jitter via 6 tiered RabbitMQ retry queues, logs every attempt, and supports inspecting and manually replaying `DEAD` deliveries.
- **Completed code so far:** Module skeleton (`src/lib.rs` and `mod.rs` stubs under every layer folder), typed validated `src/config.rs` (with redacted `Debug` for `DATABASE_URL`/`RABBITMQ_URL` and `tracing-subscriber` JSON/pretty init), `src/errors/app_error.rs` (typed `AppError`, `ApiErrorBody`, `IntoResponse` status mapping, `X-Request-Id` helper, zero internal error leaks), `src/db/pool.rs` (`create_pool`, embedded `MIGRATOR`, `run_migrations`, `revert_migrations`), `src/db/tenants.rs` (`insert_tenant`), `src/domain/api_key.rs` (OS CSPRNG `whk_<64-hex>` generator, SHA-256 hex hashing, strict format validator, constant-time equality + 5 unit tests), `src/domain/signature.rs` (`SigningSecret` newtype with redacted `Debug` & constant-time `PartialEq`/`Eq`, `whsec_<64-hex>` generator/parser, HMAC-SHA256 signer over `<unix_seconds>.<raw_payload>`, constant-time verifier with overflow-safe timestamp tolerance window + 8 unit tests), `src/domain/retry.rs` (`is_retryable_status`, `classify_http_status`, `next_retry_tier`, `base_retry_delay`, `compute_retry_delay` with injectable ±15% jitter + 7 unit tests), `src/bin/seed_tenant.rs` (zero-new-crate CLI with `--name`, `--email`, `--phone` + 4 unit tests), `src/models/db.rs` (5 `FromRow` structs with redacted `Debug` on sensitive fields + 3 unit tests), `tests/migrations_test.rs` (isolated-schema `UP -> DOWN -> UP` + index/constraint test verified live against Docker PostgreSQL 18), all 5 paired SQL migrations `migrations/0001_create_tenants.{up,down}.sql` through `migrations/0005_create_delivery_attempts.{up,down}.sql` (verified via `sqlx::migrate!` and live `UP -> DOWN -> UP`), aligned `ARCHITECTURE.md`, `README.md` (overview, Docker commands, Cargo quality-check guide, 5-table schema & replay counter invariant, API key & `seed_tenant` guide, plain-English table of all 24 crates, and project layout), production-ready `docker-compose.yml` (`postgres:18-alpine` + `rabbitmq:4-management-alpine` with healthchecks, named volumes, localhost-bound ports, and env-driven credentials), `.env.example`, and `Cargo.toml`/`Cargo.lock` with all 23 runtime dependencies + `wiremock` dev-dependency pinned and verified (`sqlx` pinned at `0.8.6` for installed `rustc 1.92.0` since `0.9.1` requires Rust `1.94.0`). `src/main.rs` is still the default `Hello, world!` stub, and no `Dockerfile` or `docs/API.md` exist yet.
- **Current repo folders under `src/`:** `config.rs`, `lib.rs`, `main.rs`, `bin/` (`seed_tenant.rs`), plus `controllers/`, `db/` (`pool.rs`, `tenants.rs`), `domain/` (`api_key.rs`, `retry.rs`, `signature.rs`), `errors/` (`app_error.rs`), `middlewares/`, `models/` (`db.rs`), `queue/` (with nested `queue/worker/`), `routes/`, `services/` (each with a `mod.rs` stub).
- **Exact current step:** Completed **Phase `2.6 [EXPLAIN]`** (SSRF Protection Explained). Next step is **Phase `2.7 [BUILD]`** (`src/domain/url_guard.rs` and `src/domain/delivery.rs`).
- **Rule for future sessions:** Never assume a file, migration, crate, or endpoint exists unless its `[BUILD]` or `[DOCS]` checkbox below is checked `[x]`.

---

## Resolved Architecture Decisions

- **Versions:** Latest stable Rust toolchain + latest stable compatible crate and Docker image versions (Edition 2024).
- **Folder naming:** Plural `src/controllers/`, `src/services/`, and nested `src/queue/worker/` (aligned with `routes/`, `middlewares/`, `models/`, `errors/`).
- **Library crate:** Thin `src/lib.rs` alongside `src/main.rs` for clean integration tests under `tests/`.
- **Deployment:** Production-ready `docker-compose.yml` (used for both local dev and production) + multi-stage `Dockerfile` + `.env.example`.
- **Response contract:** Consistent JSON success/error envelope across all HTTP endpoints, `X-Request-Id` header, zero leaked internal errors.
- **Retry policy:** Retry network errors, timeouts, `408`, `429`, and `5xx`. Non-transient `4xx` goes straight to `DEAD`. `attempt_count <= 6` = 1 initial + 6 retries (7 total attempts per cycle).
- **Schema timestamps:** `created_at` and `updated_at` (`TIMESTAMPTZ NOT NULL DEFAULT NOW()`) on all 5 tables.
- **Schema status:** `TEXT` + `CHECK (status IN ('PENDING', 'RETRYING', 'SUCCESS', 'DEAD'))`.
- **Schema fan-out safety:** `UNIQUE (event_id, endpoint_id)` on `deliveries`.
- **Schema replay counters:** `deliveries.attempt_count` (reset to `0` on manual replay to refill the 6-retry budget) + `deliveries.total_attempt_count` (lifetime total, never reset). Monotonic `delivery_attempts.attempt_number` with `UNIQUE (delivery_id, attempt_number)`.
- **RabbitMQ retry design:** 6 tiered durable queues (`deliveries.retry.1` … `deliveries.retry.6`) with per-message TTL + DLX back to `deliveries.dispatch`.
- **Tenant seeding:** `src/bin/seed_tenant.rs` CLI helper (prints raw API key once). Requires `tenants.contact_email` and `tenants.contact_phone` (`NOT NULL`, not `UNIQUE`) for ops alerts, key rotation, and future billing integration (billing/payment tables stay separate).
- **`signing_secret`:** `whsec_<hex>`, returned once on `POST /v1/endpoints`, hidden/masked on `GET /v1/endpoints`. Plaintext in V1 (with AES-256-GCM trade-off documented).
- **Extra outbound header:** Include `X-Delivery-Id` alongside `X-Event-Id`, `X-Webhook-Signature`, `X-Webhook-Timestamp`, and `Content-Type`.
- **Living docs:** `docs/API.md` updated after every API phase; `README.md` includes plain-English dependency guide and architecture explanations; `ARCHITECTURE.md` updated explicitly in timelined `[DOCS]` phases.

---

## Feature 0 — Foundation, Naming, Docker & Dependencies

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **0.1** | [x] | `[EXPLAIN]` | **Project Layout, Naming & `src/lib.rs`** | Explain why plural `controllers/` + `services/` + nested `queue/worker/` matches Rust module & REST conventions, why `src/lib.rs` helps integration tests in `tests/`, and how Edition 2024 one-way layer boundaries work. |
| **0.2** | [x] | `[BUILD]` | **Align Folder Structure & Skeleton** | Rename `src/controller/` → `src/controllers/`, `src/service/` → `src/services/`, `src/worker/` → `src/queue/worker/`. Add `mod.rs` stubs and thin `src/lib.rs`. |
| **0.3** | [x] | `[DOCS]` | **Update `ARCHITECTURE.md` (Conventions & Decisions)** | Timeline update aligning `ARCHITECTURE.md` with: `updated_at` on all 5 tables, `CHECK` status constraint, `UNIQUE (event_id, endpoint_id)`, `total_attempt_count` + monotonic `attempt_number`, retry policy (`408`/`429`/`5xx`), `X-Delivery-Id`, 6 tiered RabbitMQ retry queues, `src/lib.rs`, `src/bin/seed_tenant.rs`, and Docker Compose prod model. |
| **0.4** | [x] | `[BUILD]` | **Docker Compose & Env Template** | Add production-ready `docker-compose.yml` (latest stable PostgreSQL + RabbitMQ with management UI, healthchecks, named volumes, restart policies, env-driven credentials) and `.env.example`. *(Ask approval before writing infra files per global rule #4.)* |
| **0.5** | [x] | `[BUILD]` | **Add Latest Stable Dependencies to `Cargo.toml`** | Pin latest stable compatible versions of: `axum`, `tokio`, `tower`, `tower-http`, `sqlx`, `lapin`, `futures-util`, `reqwest` (rustls), `serde`, `serde_json`, `uuid`, `chrono`, `sha2`, `hmac`, `hex`, `rand`, `subtle`, `thiserror`, `dotenvy`, `url`, `tracing`, `tracing-subscriber`, `tokio-util`, and dev-dep `wiremock`. Verify `cargo check --all-targets`. |
| **0.6** | [x] | `[DOCS]` | **Write `README.md` Dependency Guide** | Create `README.md` explaining the project overview, local/prod Docker commands, and a **simple-English table covering every single crate** in `Cargo.toml` (what it does and why we picked it over alternatives). |
| **0.7** | [x] | `[EXPLAIN]` | **Consistent Client Response & Error Design** | Explain the standardized JSON success/error envelope, HTTP status code mapping (`200`, `201`, `202`, `400`, `401`, `404`, `409`, `413`, `422`, `500`, `503`), `X-Request-Id` tracing, and why raw SQL/broker errors must never leak to clients. |
| **0.8** | [x] | `[BUILD]` | **Config, Errors & Structured JSON Logging** | Implement `src/config.rs` (typed validation + redacted `Debug`), `src/errors/app_error.rs` (standard JSON error envelope via `IntoResponse`), and `tracing_subscriber` JSON setup. Add unit tests for validation, redaction, and HTTP status mapping. |

## Feature 1 — Database Schema, Migrations & Pool

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **1.1** | [x] | `[EXPLAIN]` | **Schema Deep Dive & Replay Counter Math** | Explain why `TIMESTAMPTZ` UTC everywhere, `TEXT` + `CHECK` vs Postgres `ENUM`, GIN index for `TEXT[]` event matching, `UNIQUE (event_id, endpoint_id)` for idempotent fan-out, and how `attempt_count` (reset on replay) works alongside `total_attempt_count` (lifetime total never lost). |
| **1.2** | [x] | `[BUILD]` | **Migration `0001_create_tenants`** | Paired `.up.sql` & `.down.sql` with header Description/Summary, `id UUID PK`, `name`, `contact_email NOT NULL`, `contact_phone NOT NULL`, `api_key_hash TEXT UNIQUE`, `created_at`, `updated_at`. |
| **1.3** | [x] | `[BUILD]` | **Migration `0002_create_endpoints`** | Paired up/down SQL: `tenant_id FK`, `url`, `signing_secret`, `subscribed_events TEXT[]`, `is_active`, `created_at`, `updated_at`, B-tree index on `tenant_id`, **GIN index** on `subscribed_events`. |
| **1.4** | [x] | `[BUILD]` | **Migration `0003_create_events`** | Paired up/down SQL: `tenant_id FK`, `idempotency_key`, `event_type`, `payload JSONB`, `created_at`, `updated_at`, `UNIQUE (tenant_id, idempotency_key)`, index on `(tenant_id, created_at DESC)`. |
| **1.5** | [x] | `[BUILD]` | **Migration `0004_create_deliveries`** | Paired up/down SQL: `event_id FK`, `endpoint_id FK`, `status TEXT` with `CHECK`, `attempt_count INT >= 0`, **`total_attempt_count INT >= 0`**, `next_attempt_at TIMESTAMPTZ`, `created_at`, `updated_at`, `UNIQUE (event_id, endpoint_id)`, indexes on `event_id`, `endpoint_id`, `(status, next_attempt_at)`, `created_at DESC`. |
| **1.6** | [x] | `[BUILD]` | **Migration `0005_create_delivery_attempts`** | Paired up/down SQL: `delivery_id FK`, `attempt_number INT >= 1`, `http_status INT`, `latency_ms INT >= 0`, `response_body_snippet TEXT`, `error_message TEXT`, `created_at`, `updated_at`, `UNIQUE (delivery_id, attempt_number)` (safe because `attempt_number` is monotonic across replays). |
| **1.7** | [x] | `[BUILD]` | **PostgreSQL Pool, DB Models & Migration Test** | Implement `src/db/pool.rs`, `src/models/db.rs`, migration runner helper, and test verifying `UP -> DOWN -> UP` cleanly against Docker PostgreSQL. |
| **1.8** | [x] | `[EXPLAIN]` | **Tenant Seeding & API Key Lifecycle** | Explain why there is no public `POST /v1/tenants` endpoint in V1, how `seed_tenant` works securely, why API keys use random `whk_<hex>` tokens + one-way SHA-256 hashing (vs bcrypt/Argon2 for human passwords), and why the raw key is printed **only once**. |
| **1.9** | [x] | `[BUILD]` | **Seed Tenant CLI (`src/bin/seed_tenant.rs`)** | Implement `cargo run --bin seed_tenant -- --name "Acme" --email "ops@acme.com" --phone "+15550100"` using pure domain key generation/hashing and `db::tenants` insert. |
| **1.10** | [x] | `[DOCS]` | **Update `README.md` (Schema & API Key Architecture)** | Document the 5-table schema, replay counter invariant (`attempt_count` vs `total_attempt_count`), API key generation/hashing design, and how to run migrations + seed a tenant. |

## Feature 2 — Pure Domain Logic (`src/domain/` — Zero I/O)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **2.1** | [x] | `[BUILD]` | **API Key Generation & Hashing (`src/domain/api_key.rs`)** | CSPRNG `whk_<64-hex>` generator, SHA-256 hex hashing, constant-time equality (`subtle`), format validation, and unit tests. *(Pulled forward cleanly into Phase `1.9` to avoid duplication.)* |
| **2.2** | [x] | `[EXPLAIN]` | **`signing_secret` Handling & HMAC-SHA256 Signing** | Explain clearly: why `signing_secret` (`whsec_...`) **cannot** be one-way hashed like an API key (the worker needs it to sign), why it is returned **once** on `POST /v1/endpoints` and hidden on `GET`, plaintext V1 vs AES-256-GCM envelope encryption at rest trade-off, and how `timestamp + "." + raw_payload` prevents replay attacks. |
| **2.3** | [x] | `[BUILD]` | **Signing Secret & HMAC Module (`src/domain/signature.rs`)** | `SigningSecret` newtype with redacted `Debug`, `whsec_<64-hex>` generator, HMAC-SHA256 signer, constant-time verifier with timestamp window check, and unit tests (known vectors, tamper rejection, expiry). |
| **2.4** | [x] | `[EXPLAIN]` | **Retry Policy, Backoff + Jitter & Extra Headers** | Explain why `attempt_count <= 6` = 1 initial + 6 retries (7 total attempts), exact schedule (`2m -> 4m -> 8m -> 16m -> 32m -> 64m` in prod; `1s..32s` in tests), why ±15% jitter stops thundering herds, why non-transient `4xx` goes straight to `DEAD`, and why sending both `X-Event-Id` and `X-Delivery-Id` helps consumers deduplicate retries. |
| **2.5** | [x] | `[BUILD]` | **Retry Math & Classification (`src/domain/retry.rs`)** | Pure `is_retryable_status`, exponential backoff + injectable jitter helper, tier queue index (`1..=6`), and exhaustive unit tests. |
| **2.6** | [x] | `[EXPLAIN]` | **SSRF Protection Explained** | Explain Server-Side Request Forgery with real examples (`127.0.0.1`, `169.254.169.254` cloud metadata, `10.0.0.0/8`, IPv4-mapped IPv6 `::ffff:127.0.0.1`, redirects, DNS rebinding) and why we validate both at registration AND right before sending (with `ALLOW_PRIVATE_URLS` only for local dev/tests). |
| **2.7** | [ ] | `[BUILD]` | **URL/SSRF Guard & Delivery Helpers** | Implement `src/domain/url_guard.rs` (scheme, credentials, CIDR + IPv6 unmapping checks) and `src/domain/delivery.rs` (UTF-8-safe snippet truncation, `DeliveryStatus` enum, `can_replay`), with unit tests covering bypass attempts and multi-byte truncation. |
| **2.8** | [ ] | `[DOCS]` | **Update `README.md` (Signing, Headers, Retries & SSRF)** | Add clear architecture sections covering `signing_secret`, HMAC verification example for webhook receivers, `X-Event-Id` / `X-Delivery-Id`, retry schedule, and SSRF protection. |

## Feature 3 — RabbitMQ Fundamentals, Topology & Health API

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **3.1** | [ ] | `[EXPLAIN]` | **RabbitMQ from Scratch (Beginner-Friendly Guide)** | Plain-English explanation with analogies & diagrams covering: Connection vs Channel, Producer vs Consumer, Exchange, Queue, Binding & Routing Key, Durable queues & Persistent messages, Publisher Confirms, Manual ACK vs NACK/requeue, Prefetch (QoS), TTL, Dead Letter Exchange (DLX), and **why 6 tiered retry queues prevent head-of-line blocking**. |
| **3.2** | [ ] | `[BUILD]` | **RabbitMQ Connection & Topology** | Implement `src/queue/connection.rs` (safe error mapping, no credential logging) and `src/queue/topology.rs` (idempotently declares `deliveries.exchange`, `events.ingest`, `deliveries.dispatch`, and `deliveries.retry.1..6` with DLX routing back to `dispatch`). |
| **3.3** | [ ] | `[BUILD]` | **Typed Queue Messages & Publisher** | Implement `src/queue/messages.rs` (ID-only payloads `{ "event_id" }` / `{ "delivery_id" }`) and `src/queue/publisher.rs` (persistent mode, per-message `expiration` ms, publisher confirms). Integration test verifies message publish → retry TTL → bounce back to `deliveries.dispatch`. |
| **3.4** | [ ] | `[BUILD]` | **HTTP Server Skeleton, Trace Middleware & `GET /health`** | Implement `src/middlewares/request_id.rs`, `src/controllers/health_controller.rs`, `src/routes/health_routes.rs`. Returns standard JSON envelope (`200` healthy / `503` degraded) checking PostgreSQL + RabbitMQ. |
| **3.5** | [ ] | `[DOCS]` | **Create `docs/API.md` & Document `GET /health`** | Initialize `docs/API.md` with global auth/header/error envelope conventions and full request/response documentation for `GET /health`. Also add the RabbitMQ topology diagram & explanation to `README.md`. |

## Feature 4 — Tenant Authentication Middleware

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **4.1** | [ ] | `[BUILD]` | **Tenant Repository & Auth Service** | Implement `find_by_api_key_hash` in `src/db/tenants.rs` (`insert_tenant` already added in `1.9`) and `src/services/auth_service.rs` (hash incoming key, lookup, return `AuthenticatedTenant` without logging tokens or hashes). |
| **4.2** | [ ] | `[BUILD]` | **Bearer Auth Middleware & Tests** | Implement `src/middlewares/auth.rs` protecting `/v1/*`. Immediate `401 Unauthorized` with standard JSON error envelope on missing/malformed/invalid keys. Integration tests cover every rejection case + valid key pass-through. |
| **4.3** | [ ] | `[DOCS]` | **Update `docs/API.md` (Auth & `401` Errors)** | Document `Authorization: Bearer <API_KEY>` format and exact `401 Unauthorized` JSON response body. |

## Feature 5 — Endpoint Management API (`/v1/endpoints`)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **5.1** | [ ] | `[BUILD]` | **Endpoint Models & DB Repository** | Implement `src/models/endpoint.rs` (`Create`, `Update`, `CreatedResponse` with secret once, `Response` hiding secret) and `src/db/endpoints.rs` (strict `tenant_id` scoping + GIN-indexed active subscriber lookup query). |
| **5.2** | [ ] | `[BUILD]` | **Endpoint Service** | Implement `src/services/endpoint_service.rs` (URL + DNS SSRF validation, `signing_secret` generation, deduplicated event list validation, partial `PATCH` logic). |
| **5.3** | [ ] | `[BUILD]` | **Endpoint Controllers, Routes & Tests** | Implement `POST /v1/endpoints` (`201`), `GET /v1/endpoints` (`200`), `PATCH /v1/endpoints/:id` (`200`/`404`). Integration tests cover happy paths, secret-once rule, cross-tenant IDOR protection, SSRF rejection, and invalid inputs. |
| **5.4** | [ ] | `[DOCS]` | **Update `docs/API.md` (`/v1/endpoints`)** | Document exact headers, request bodies, response bodies, status codes, and error examples for `POST`, `GET`, and `PATCH /v1/endpoints`. |

## Feature 6 — Event Ingestion API (Stage 1: `POST /v1/events`)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **6.1** | [ ] | `[EXPLAIN]` | **Idempotency & Save-Before-Publish Pattern** | Explain race conditions with check-then-insert vs atomic `INSERT ... ON CONFLICT DO NOTHING`, why DB commit happens **before** RabbitMQ publish, and the brief dual-write failure window (plus how transactional outbox solves it in V2). |
| **6.2** | [ ] | `[BUILD]` | **Event Models & DB Repository** | Implement `src/models/event.rs` (validation + body size cap) and `src/db/events.rs` (atomic `INSERT ... ON CONFLICT (tenant_id, idempotency_key) DO NOTHING RETURNING id`). |
| **6.3** | [ ] | `[BUILD]` | **Event Service, Controller, Route & Tests** | Implement `POST /v1/events` → `202 Accepted` (duplicate returns `202` with zero enqueue; new event commits then publishes `{ "event_id" }` to `events.ingest`). Tests cover normal ingest, duplicate key, cross-tenant same key, concurrent duplicate race, missing `Idempotency-Key` (`400`), oversized body (`413`), and auth failure (`401`). |
| **6.4** | [ ] | `[DOCS]` | **Update `docs/API.md` (`POST /v1/events`)** | Document `Idempotency-Key` header, request body, `202 Accepted` response (fresh & duplicate), and `400`/`401`/`413`/`503` error responses. |

## Feature 7 — Fan-Out Worker (Stage 2: `events.ingest` → `deliveries.dispatch`)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **7.1** | [ ] | `[BUILD]` | **Delivery Repository (Batch Insert & Context Load)** | Implement `src/db/deliveries.rs` (`create_deliveries_batch` with `ON CONFLICT DO NOTHING` + fetch unattempted `PENDING` IDs so partial-publish retries recover cleanly, plus `load_delivery_context`). |
| **7.2** | [ ] | `[BUILD]` | **Fan-Out Service** | Implement `src/services/fanout_service.rs`: missing event → ACK & log; 0 matches → normal ACK; N matches → DB commit first, then publish 1 `{ "delivery_id" }` per row to `deliveries.exchange` (`dispatch`). |
| **7.3** | [ ] | `[BUILD]` | **Fan-Out Worker & Integration Tests** | Implement `src/queue/worker/fanout_worker.rs` (manual ACK, prefetch QoS, malformed JSON discard, `CancellationToken` drain, structured logs with `event_id`). Tests cover 0 matches, N active matches, inactive excluded, and duplicate message redelivery idempotency. |

## Feature 8 — Delivery Worker (Stage 3: HTTP Dispatch, Retries & DLQ)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **8.1** | [ ] | `[BUILD]` | **Attempts Repository & Atomic Status Transitions** | Implement `src/db/delivery_attempts.rs` and transaction-scoped status updates in `src/db/deliveries.rs` (`attempt_count`, **`total_attempt_count`**, monotonic `attempt_number`, `next_attempt_at`). |
| **8.2** | [ ] | `[BUILD]` | **Outbound HTTP Dispatcher (`src/queue/worker/http_client.rs`)** | `reqwest::Client` with explicit connect (`2s`) + total (`5s`) timeout, `redirect::Policy::none()`, DNS-level SSRF check + IP pinning, HMAC-SHA256 headers (`Content-Type`, `X-Webhook-Signature`, `X-Webhook-Timestamp`, `X-Event-Id`, `X-Delivery-Id`), streaming capped body read (1 KB snippet). |
| **8.3** | [ ] | `[BUILD]` | **Delivery Service (`src/services/delivery_service.rs`)** | Fresh DB read, skip already-finished or `is_active = false` endpoints cleanly, single JSON serialization for exact signed bytes, transactional attempt log + status update (`SUCCESS` / `RETRYING` / `DEAD`), publish to `deliveries.retry.{tier}` with TTL. |
| **8.4** | [ ] | `[BUILD]` | **Delivery Worker Consumer** | Implement `src/queue/worker/delivery_worker.rs` with prefetch QoS, bounded concurrency, manual ACK/NACK, structured JSON logs (`event_id`, `delivery_id`, `attempt_number`, `total_attempt_count`, `http_status`, `latency_ms`, `outcome`), and `CancellationToken` drain. |
| **8.5** | [ ] | `[BUILD]` | **Mock-Server Tests (`tests/delivery_worker_test.rs`)** | `wiremock` tests covering: `200`/`204`, HMAC verification, `500`/`429`/`408` retry + DLX return, `400`/`404` immediate `DEAD`, >5s timeout, connection refused, oversized response truncation, `302` redirect not followed, endpoint disabled mid-retry, URL updated mid-retry, full exhaustion (7 total attempts → `DEAD`), malformed queue payload. |

## Feature 9 — Inspection & Manual Replay API (`/v1/deliveries`)

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **9.1** | [ ] | `[BUILD]` | **Delivery DTOs & Queries** | Implement `src/models/delivery.rs` (responses exposing **both** `attempt_count` and `total_attempt_count`, bounded pagination `limit`/`offset`, `status` filter) + tenant-scoped read queries and atomic replay reset (`WHERE status = 'DEAD'` resets `attempt_count = 0`, `next_attempt_at = NULL`, `status = 'PENDING'`, while keeping `total_attempt_count` intact). |
| **9.2** | [ ] | `[BUILD]` | **Query/Replay Service, Controllers, Routes & Tests** | Implement `GET /v1/deliveries`, `GET /v1/deliveries/:id/attempts`, and `POST /v1/deliveries/:id/replay` (`202` on `DEAD`, `409` on non-`DEAD`, `404` on missing/cross-tenant). Tests verify filtering, pagination, cross-tenant isolation, `409` conflict, `total_attempt_count` preservation across replay, and fresh 6-retry budget after replay. |
| **9.3** | [ ] | `[DOCS]` | **Update `docs/API.md` (`/v1/deliveries`)** | Document exact query params, request/response JSON (showing `attempt_count` & `total_attempt_count`), status codes, and `404`/`409` error bodies for all 3 endpoints. |

## Feature 10 — Production Packaging, Hardening & End-to-End Verification

| Phase | Done | Type | Title | Summary |
| :--- | :---: | :--- | :--- | :--- |
| **10.1** | [ ] | `[EXPLAIN]` | **Graceful Shutdown & Docker Production Setup** | Explain how `SIGINT`/`SIGTERM` triggers `CancellationToken`, stops new requests/consumes, drains in-flight webhook calls within the timeout, and how multi-stage Docker build keeps the runtime image minimal and non-root. |
| **10.2** | [ ] | `[BUILD]` | **Unified `src/main.rs` & Production `Dockerfile`** | Wire config, tracing, Postgres pool + migrations, RabbitMQ connection + topology, shared `reqwest::Client`, Axum server, Fan-Out Worker, and Delivery Worker with bounded graceful drain. Add multi-stage `Dockerfile` and wire app service into `docker-compose.yml`. *(Ask approval before updating Docker files.)* |
| **10.3** | [ ] | `[BUILD]` | **Invariant & Security Audit + Full End-to-End Test** | Verify zero `.unwrap()`/`.expect()` in non-test `src/`, zero secret/payload logging, strict layer import boundaries, and run full E2E test: seed tenant → register endpoint (500) → ingest event → fan-out → exhaust 7 attempts (`DEAD`) → inspect attempts → switch to 200 → replay (`attempt_count` resets to `0`, `total_attempt_count` stays `7`) → delivers `SUCCESS` with `total_attempt_count = 8`, attempt `#8`, and verified HMAC signature. |
| **10.4** | [ ] | `[DOCS]` | **Final `README.md`, `ARCHITECTURE.md` & `PROGRESS.md` Wrap-Up** | Ensure `README.md` has complete quickstart (local + production Docker Compose), troubleshooting guide, and links to `docs/API.md` and `ARCHITECTURE.md`. Run final `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`, and record completion in `PROGRESS.md`. |

---

## Session Log

- **2026-12-20 — Plan Approved & Phase `0.1 [EXPLAIN]` Completed:**
  - Saved the full ordered master timeline (Features 0–10 across `[EXPLAIN]`, `[DOCS]`, and `[BUILD]` phases) and all resolved architecture decisions into `PROGRESS.md`.
  - **Phase `0.1` summary:** Explained why plural folders (`src/controllers/`, `src/services/`) and nested `src/queue/worker/` match the rest of `src/` and `ARCHITECTURE.md`/`AGENTS.md`, why adding a thin `src/lib.rs` alongside `src/main.rs` lets `tests/*.rs` import crate modules cleanly without duplication, and how one-way Rust Edition 2024 module boundaries keep `domain/` pure, `controllers/` free of SQL, and `queue/worker/` free of `routes/`/`controllers/` imports.
  - **Files modified:** `PROGRESS.md` only (no code or config changes yet).
  - **Next:** Phase `0.2 [BUILD]` — Align folder structure (`controllers/`, `services/`, `queue/worker/`), add `mod.rs` stubs, and create thin `src/lib.rs`.
- **2026-12-20 — Phase `0.2 [BUILD]` Completed:**
  - Renamed `src/controller/` → `src/controllers/`, `src/service/` → `src/services/`, and `src/worker/` → `src/queue/worker/`.
  - Added thin `src/lib.rs` declaring all 10 top-level modules, `mod.rs` stubs in each layer directory (with `pub mod worker;` inside `src/queue/mod.rs`), and a module doc comment in the previously empty `src/config.rs` so `rustfmt` passes.
  - Verified `cargo fmt --check`, `cargo clippy --all-targets -- -D warnings`, and `cargo test` all pass (0 tests run, 0 warnings).
  - **Next:** Phase `0.3 [DOCS]` — Update `ARCHITECTURE.md` with resolved conventions and decisions.
- **2026-12-27 — Phase `0.3 [DOCS]` Completed:**
  - Updated `ARCHITECTURE.md` to match all resolved architecture decisions: Edition 2024 + Docker Compose/multi-stage `Dockerfile` model, `updated_at` (`TIMESTAMPTZ NOT NULL DEFAULT NOW()`) on all 5 tables, `CHECK` constraint on `deliveries.status`, `UNIQUE (event_id, endpoint_id)`, `total_attempt_count` + monotonic `delivery_attempts.attempt_number` with `UNIQUE (delivery_id, attempt_number)`, `src/bin/seed_tenant.rs`, `signing_secret` (`whsec_<hex>`) secret-once rule, atomic `INSERT ... ON CONFLICT DO NOTHING` event idempotency, `X-Delivery-Id` header, explicit `2s` connect / `5s` total timeout + SSRF protection, retry policy (`408`/`429`/`5xx` + non-transient `4xx` → `DEAD`, 1 initial + 6 retries = 7 total attempts per cycle), consistent JSON envelope + `X-Request-Id` + status codes, 6 tiered durable RabbitMQ retry queues (`deliveries.retry.1` … `deliveries.retry.6`), and `src/lib.rs` / `tests/` / `docs/API.md` / `README.md` entries.
  - Updated `PROGRESS.md` to mark Phase `0.3` done. Docs-only change; no Rust code modified and no Cargo checks needed.
  - **Next:** Phase `0.4 [BUILD]` — Docker Compose & Env Template (stop and ask user approval before creating `docker-compose.yml` and `.env.example` per global rule #4).
- **2026-12-27 — Phase `0.4 [BUILD]` Completed:**
  - Created `docker-compose.yml` with `postgres:18-alpine` (mount target `/var/lib/postgresql` per PostgreSQL 18 container layout, `TZ: UTC`, `pg_isready` healthcheck) and `rabbitmq:4-management-alpine` (`check_running && check_local_alarms` healthcheck), both with `restart: unless-stopped`, named volumes, isolated bridge network (`webhook_net`), localhost-bound ports by default, and required password interpolation (`:?`).
  - Created `.env.example` covering app, PostgreSQL, RabbitMQ (noting `%2F` encoding for `/`), and retry/delivery/timeout/SSRF settings with placeholders only.
  - Updated `PROGRESS.md` to mark Phase `0.4` complete.
  - **Next:** Phase `0.5 [BUILD]` — Add latest stable dependencies to `Cargo.toml` (ask approval before adding packages per global rule #4).
- **2026-12-27 — Phase `0.5 [BUILD]` Completed:**
  - Added all 23 runtime dependencies and dev-dependency `wiremock` (`0.6.5`) to `Cargo.toml` using `cargo add`, with explicit feature flags (`reqwest` with `rustls` / no default native-tls, `sqlx` with `tls-rustls-ring-webpki`, `postgres`, `uuid`, `chrono`, `json`, `migrate`, `derive`, `macros`; minimal `tokio` features; `tower-http` `trace`/`request-id`/`limit`/`timeout`/`util`; `tracing-subscriber` `env-filter`/`json`/`fmt`; `tokio-util` `rt`).
  - Pinned `sqlx` at `0.8.6` because `sqlx 0.9.1` requires Rust `1.94.0+` and the installed toolchain is `rustc 1.92.0`.
  - Verified `cargo check --all-targets` (pass, 0 warnings), `cargo clippy --all-targets -- -D warnings` (pass, 0 warnings), and `cargo test` (pass, 0 tests). Noted pre-existing trailing blank lines in Phase `0.2` stub `.rs` files flagged by `cargo fmt --check` (left untouched as unrelated to `Cargo.toml`).
  - **Next:** Phase `0.6 [DOCS]` — Write `README.md` with project overview, Docker commands, and a plain-English table covering every crate in `Cargo.toml`.
- **2026-12-27 — Phase `0.6 [DOCS]` Completed:**
  - Created `README.md` covering the project overview, documentation links, prerequisites, Docker Compose quickstart & lifecycle commands, a Cargo commands & quality-checks guide (`cargo fetch`, `cargo check --all-targets`, `cargo fmt --check`, `cargo fmt`, `cargo clippy --all-targets -- -D warnings`, `cargo test`, plus extra helpful commands), a plain-English dependency table for all 24 crates in `Cargo.toml` (23 runtime + `wiremock` dev-dep), and the one-way project layout.
  - Updated `PROGRESS.md` to mark Phase `0.6` complete. Docs-only phase; no Rust code modified.
  - **Next:** Phase `0.7 [EXPLAIN]` — Consistent Client Response & Error Design.
- **2026-12-29 — Phase `0.7 [EXPLAIN]` Completed:**
  - Explained the standardized JSON success/error response envelope (with `request_id` and machine-readable `error.code`), the exact HTTP status code mapping (`200`, `201`, `202`, `400`, `401`, `404`, `409`, `413`, `422`, `500`, `503`), end-to-end `X-Request-Id` correlation tracing, and why raw SQL/RabbitMQ/internal errors must never leak to clients.
  - **Files modified:** `PROGRESS.md` only (no code or config changes).
  - **Next:** Phase `0.8 [BUILD]` — Config, Errors & Structured JSON Logging.
- **2026-12-29 — Phase `0.8 [BUILD]` Completed:**
  - Implemented `src/config.rs` with typed `Config` + `ConfigError`, injectable `Config::from_lookup` (parallel-safe tests without mutating env vars), URL scheme/host validation without leaking credentials, timeout consistency check (`HTTP_TOTAL_TIMEOUT_SECS >= HTTP_CONNECT_TIMEOUT_SECS`), redacted `Debug` impl (`[REDACTED]` for `database_url` and `rabbitmq_url`), and `init_tracing` (`tracing-subscriber` JSON default with flattened fields and current span, plus `pretty` option).
  - Implemented `src/errors/app_error.rs` and re-exports in `src/errors/mod.rs` with `AppError`, `AppResult`, `ApiErrorBody`, `ApiErrorDetail`, `REQUEST_ID_HEADER`, safe `IntoResponse` status mapping (`400`, `401`, `404`, `409`, `413`, `422`, `500`, `503`), `into_response_with_request_id`, and internal-only `tracing::error!` logging so SQL/broker/internal details never leak to clients.
  - Verified 11 unit tests pass (`cargo clippy --all-targets -- -D warnings` pass with 0 warnings, `cargo test` pass 11/11). Note: `cargo fmt --check` passes on all files touched in Phase `0.8`, while pre-existing Phase `0.2` stub files still have trailing blank lines.
  - **Next:** Phase `1.1 [EXPLAIN]` — Schema Deep Dive & Replay Counter Math.
- **2026-12-29 — Phase `1.1 [EXPLAIN]` Completed:**
  - Explained the 5-table PostgreSQL schema design choices: UTC `TIMESTAMPTZ` everywhere, `TEXT` + `CHECK` vs PostgreSQL `ENUM` for `deliveries.status`, GIN index on `endpoints.subscribed_events` (`TEXT[]`), `UNIQUE (event_id, endpoint_id)` for idempotent fan-out (alongside `UNIQUE (tenant_id, idempotency_key)` on `events`), and exact replay counter math separating `attempt_count` (per-cycle retry budget, reset to `0` on replay) from `total_attempt_count` (lifetime total, never reset) and monotonic `delivery_attempts.attempt_number`.
  - **Files modified:** `PROGRESS.md` only (no code, migrations, or config changes).
  - **Next:** Phase `1.2 [BUILD]` — Migration `0001_create_tenants` (ask approval before creating/running database migrations per global rule #4).
- **2026-12-29 — Phase `1.2 [BUILD]` Completed:**
  - Created paired SQLx reversible migration files `migrations/0001_create_tenants.up.sql` and `migrations/0001_create_tenants.down.sql` with Description/Summary headers, `id UUID PRIMARY KEY DEFAULT gen_random_uuid()`, `name TEXT NOT NULL`, `api_key_hash TEXT NOT NULL UNIQUE`, and UTC `TIMESTAMPTZ NOT NULL DEFAULT NOW()` `created_at`/`updated_at` columns.
  - Follow-up: added required `contact_email TEXT NOT NULL` and `contact_phone TEXT NOT NULL` to `tenants` (and aligned `ARCHITECTURE.md` and `PROGRESS.md`, making `--email` and `--phone` required on Phase `1.9` `seed_tenant`) for ops alerts, key rotation, and future payment/billing integration.
  - Not executed against PostgreSQL yet (execution & `UP -> DOWN -> UP` verification happens in Phase `1.7`).
  - **Next:** Phase `1.3 [BUILD]` — Migration `0002_create_endpoints` (ask approval before creating database migrations per global rule #4).
- **2026-12-29 — Phase `1.3 [BUILD]` Completed:**
  - Created paired SQLx reversible migration files `migrations/0002_create_endpoints.up.sql` and `migrations/0002_create_endpoints.down.sql` with Description/Summary headers, `id UUID PRIMARY KEY DEFAULT gen_random_uuid()`, `tenant_id UUID NOT NULL REFERENCES tenants (id)` (no cascade delete to protect audit data), `url`, `signing_secret`, `subscribed_events TEXT[]`, `is_active BOOLEAN NOT NULL DEFAULT TRUE`, UTC `TIMESTAMPTZ` `created_at`/`updated_at`, B-tree index `idx_endpoints_tenant_id`, and GIN index `idx_endpoints_subscribed_events`.
  - Not executed against PostgreSQL yet (execution & `UP -> DOWN -> UP` verification happens in Phase `1.7`).
  - **Next:** Phase `1.4 [BUILD]` — Migration `0003_create_events` (ask approval before creating database migrations per global rule #4).
- **2026-12-29 — Phase `1.4 [BUILD]` Completed:**
  - Created paired SQLx reversible migration files `migrations/0003_create_events.up.sql` and `migrations/0003_create_events.down.sql` with Description/Summary headers, `id UUID PRIMARY KEY DEFAULT gen_random_uuid()`, `tenant_id UUID NOT NULL REFERENCES tenants (id)` (no cascade delete), `idempotency_key`, `event_type`, `payload JSONB`, UTC `TIMESTAMPTZ` `created_at`/`updated_at`, `CONSTRAINT uq_events_tenant_idempotency_key UNIQUE (tenant_id, idempotency_key)`, and `idx_events_tenant_created_at` on `(tenant_id, created_at DESC)`.
  - Not executed against PostgreSQL yet (execution & `UP -> DOWN -> UP` verification happens in Phase `1.7`).
  - **Next:** Phase `1.5 [BUILD]` — Migration `0004_create_deliveries` (ask approval before creating database migrations per global rule #4).
- **2026-12-29 — Phase `1.5 [BUILD]` Completed:**
  - Created paired SQLx reversible migration files `migrations/0004_create_deliveries.up.sql` and `migrations/0004_create_deliveries.down.sql` with Description/Summary headers, `event_id`/`endpoint_id` FKs (no cascade delete), `status TEXT NOT NULL DEFAULT 'PENDING'` with `CHECK` constraint, `attempt_count >= 0`, `total_attempt_count >= 0`, extra invariant `total_attempt_count >= attempt_count`, nullable `next_attempt_at TIMESTAMPTZ`, UTC `TIMESTAMPTZ` `created_at`/`updated_at`, `UNIQUE (event_id, endpoint_id)`, and the 4 indexes (`event_id`, `endpoint_id`, `(status, next_attempt_at)`, `created_at DESC`).
  - Not executed against PostgreSQL yet (execution & `UP -> DOWN -> UP` verification happens in Phase `1.7`).
  - **Next:** Phase `1.6 [BUILD]` — Migration `0005_create_delivery_attempts` (ask approval before creating database migrations per global rule #4).
- **2026-12-29 — Phase `1.6 [BUILD]` Completed:**
  - Created paired SQLx reversible migration files `migrations/0005_create_delivery_attempts.up.sql` and `migrations/0005_create_delivery_attempts.down.sql` with Description/Summary headers, `delivery_id UUID NOT NULL REFERENCES deliveries (id)` (no cascade delete), monotonic `attempt_number INT NOT NULL CHECK (attempt_number >= 1)`, nullable `http_status INT`, `latency_ms INT NOT NULL CHECK (latency_ms >= 0)`, nullable `response_body_snippet TEXT` and `error_message TEXT`, UTC `TIMESTAMPTZ` `created_at`/`updated_at`, and `CONSTRAINT uq_delivery_attempts_delivery_number UNIQUE (delivery_id, attempt_number)`.
  - All 5 table migrations (`0001`–`0005`) are now authored; none have been executed against PostgreSQL yet.
  - **Next:** Phase `1.7 [BUILD]` — PostgreSQL Pool, DB Models & Migration Test (ask approval before running migrations against Docker PostgreSQL per global rule #4).
- **2026-12-29 — Phase `1.7 [BUILD]` Completed:**
  - Implemented `src/db/pool.rs` (`create_pool` with bounded `max_connections` and `5s` acquire timeout, embedded `MIGRATOR = sqlx::migrate!("./migrations")`, `run_migrations`, `revert_migrations`) and exported `pub mod pool;` in `src/db/mod.rs`.
  - Implemented `src/models/db.rs` (`TenantRow`, `EndpointRow`, `EventRow`, `DeliveryRow`, `DeliveryAttemptRow`) with `sqlx::FromRow` and redacted `Debug` impls (`TenantRow`: `contact_email`/`contact_phone`/`api_key_hash`; `EndpointRow`: `signing_secret`; `EventRow`: `payload`) plus 3 unit tests, exported via `src/models/mod.rs`.
  - Added `tests/migrations_test.rs` (reads `TEST_DATABASE_URL`, falling back to `DATABASE_URL` via `dotenvy::dotenv()`), testing `UP -> DOWN -> UP`, all 7 indexes (including GIN on `subscribed_events`), and all key `NOT NULL`/`UNIQUE`/`CHECK` constraints inside an isolated temporary Postgres schema (`test_migrations_<uuid>`, dropped on exit).
  - Stopped `paatam-postgres` (per user instruction) to free port `5432`, started `webhook-engine-postgres` (`postgres:18-alpine`, healthy), and ran `cargo test --test migrations_test -- --ignored --nocapture` — **passed** (`1 passed` in `0.45s`).
  - Verified `rustfmt --check --edition 2024` (pass on all Phase `1.7` files; pre-existing Phase `0.2` stub trailing blank lines remain untouched), `cargo clippy --all-targets -- -D warnings` (pass, 0 warnings), and `cargo test` (`14 passed, 0 failed, 1 ignored`).
  - **Next:** Phase `1.8 [EXPLAIN]` — Tenant Seeding & API Key Lifecycle.
- **2026-12-29 — Phase `1.8 [EXPLAIN]` Completed:**
  - Explained why V1 has no public `POST /v1/tenants` endpoint (prevents unauthenticated spam/abuse without signup verification, rate limits, or billing), how `src/bin/seed_tenant.rs` operates securely (operator-only CLI, CSPRNG `whk_<64-hex>` key, SHA-256 hash stored, required `--name`/`--email`/`--phone`, no PII/hash logging), why high-entropy API keys use fast deterministic SHA-256 instead of slow salted bcrypt/Argon2 (built for low-entropy human passwords), and why the raw key is printed only once (one-way hash means lost keys are rotated, not recovered).
  - Noted the dependency overlap for Phase `1.9`: it needs `api_key` generation/hashing (scheduled in `2.1`) and `db::tenants::insert_tenant` (scheduled in `4.1`).
  - **Files modified:** `PROGRESS.md` only (no code or config changes).
  - **Next:** Phase `1.9 [BUILD]` — Seed Tenant CLI (`src/bin/seed_tenant.rs`).
- **2026-12-29 — Phase `1.9 [BUILD]` Completed (plus `2.1 [BUILD]`):**
  - Implemented `src/domain/api_key.rs` (pure zero-I/O module exported in `src/domain/mod.rs`): OS CSPRNG (`rand::rngs::SysRng` + `TryRng`) `whk_<64 lowercase hex>` key generation, deterministic formatter, SHA-256 hex hashing (`sha2`), strict format validation, constant-time comparison (`subtle`), and 5 unit tests (including NIST SHA-256 vector for `"abc"`). Marked Phase `2.1 [BUILD]` `[x]` as completed cleanly here without duplication.
  - Implemented `src/db/tenants.rs` (`insert_tenant`, exported in `src/db/mod.rs`); `find_by_api_key_hash` remains for Phase `4.1`.
  - Implemented `src/bin/seed_tenant.rs` (zero new crates; supports `--name`, `--email`, `--phone` in space or `=` form plus `--help`/`-h`, validates email/phone and `DATABASE_URL` scheme/host without leaking secrets, prints tenant ID + raw key once, never echoes email/phone/hash/DB URL) plus 4 unit tests.
  - Verified `rustfmt --check --edition 2024` (pass on all 5 Phase `1.9` files; pre-existing Phase `0.2` stub trailing blank lines untouched), `cargo clippy --all-targets -- -D warnings` (pass, 0 warnings), and `cargo test` (`19 passed` lib + `4 passed` `seed_tenant` bin, `0 failed`, `1 ignored`).
  - Note: Did not apply migrations to the `public` schema or seed a live row yet (only verified against the temporary schema in Phase `1.7`).
  - **Next:** Phase `1.10 [DOCS]` — Update `README.md` (Schema & API Key Architecture).
- **2026-12-29 — Phase `1.10 [DOCS]` Completed (Feature 1 Complete):**
  - Updated `README.md` status banner, added **Database Schema & Replay Counter Invariant** (5-table summary, `TEXT`+`CHECK`, GIN index, `UNIQUE (event_id, endpoint_id)`, `Debug` redaction, and the 7-attempt → replay → attempt `#8` counter table), added **API Key Architecture & Tenant Seeding** (no public `POST /v1/tenants` in V1, CSPRNG generation vs SHA-256 storage, why SHA-256 over bcrypt/Argon2, shown-once rotation, constant-time compare, `migrations_test` and `seed_tenant` commands), and updated the Project Layout table (`src/bin/seed_tenant.rs`, `migrations/`, `tests/`).
  - Docs-only phase; no Rust code or migrations modified.
  - **Next:** Phase `2.2 [EXPLAIN]` — `signing_secret` Handling & HMAC-SHA256 Signing (`2.1` already completed in `1.9`).
- **2026-12-29 — Phase `2.2 [EXPLAIN]` Completed:**
  - Explained why `signing_secret` (`whsec_<64-hex>`) cannot be one-way hashed like `whk_<64-hex>` API keys (the Delivery Worker needs the raw secret to compute HMAC-SHA256 signatures), why it is returned once on `POST /v1/endpoints` and hidden/masked on `GET /v1/endpoints`, the plaintext V1 vs AES-256-GCM envelope encryption at rest trade-off, and how signing `timestamp + "." + raw_payload` with exact wire bytes, a timestamp tolerance window, and constant-time comparison prevents tampering, replay attacks, and timing side channels.
  - **Files modified:** `PROGRESS.md` only (no code, migrations, or config changes).
  - **Next:** Phase `2.3 [BUILD]` — Signing Secret & HMAC Module (`src/domain/signature.rs`).
- **2026-12-30 — Phase `2.3 [BUILD]` Completed:**
  - Clarified why a 5-minute timestamp window never blocks retries or manual replays (the Delivery Worker stamps a fresh `X-Webhook-Timestamp` and computes a fresh HMAC signature on every attempt while keeping `X-Event-Id`/`X-Delivery-Id` stable for consumer deduplication).
  - Implemented `src/domain/signature.rs` (pure zero-I/O, exported via `src/domain/mod.rs`): `SigningSecret` newtype (`SigningSecret([REDACTED])` `Debug`, no `Display`, constant-time `PartialEq`/`Eq`, CSPRNG `generate()`, `from_bytes()`, strict `parse()`, explicit `expose_secret()`), `SignatureError`, `compute_hmac_sha256_hex()`, `build_signed_payload()`, `sign_payload()`, and `verify_signature()` (overflow-safe `abs_diff` timestamp window defaulting to `300s`, strict 64-char lowercase hex check, constant-time comparison reusing `api_key::constant_time_eq`).
  - Added 8 unit tests (secret generation/redaction, strict format parsing, RFC 4231 Test Case 2 vector, `timestamp.payload` vector, fresh-timestamp retry acceptance, payload/timestamp/secret tamper rejection, past/future/`i64::MIN`/`i64::MAX` tolerance boundaries, and malformed hex rejection).
  - Verified `rustfmt --check --edition 2024 src/domain/signature.rs src/domain/mod.rs` (pass), `cargo clippy --all-targets -- -D warnings` (pass, 0 warnings), and `cargo test` (`27 passed` lib + `4 passed` `seed_tenant` bin, `0 failed`, `1 ignored`). Note: `cargo fmt --check` still reports pre-existing trailing blank lines in earlier files (`src/domain/api_key.rs`, `src/db/tenants.rs`, `src/lib.rs`, and Phase `0.2` `mod.rs` stubs), left untouched.
  - **Next:** Phase `2.4 [EXPLAIN]` — Retry Policy, Backoff + Jitter & Extra Headers.
- **2026-12-30 — Phase `2.4 [EXPLAIN]` Completed:**
  - Explained why `attempt_count <= 6` after incrementing on failure equals 1 initial attempt + 6 retries (7 total attempts per cycle), the exact exponential backoff schedule (`2m -> 4m -> 8m -> 16m -> 32m -> 64m` in prod with `120s` base; `1s -> 2s -> 4s -> 8s -> 16s -> 32s` in tests with `1s` base), why ±15% jitter prevents thundering herds, why non-transient `4xx` goes straight to `DEAD` (while network/timeout/`408`/`429`/`5xx` retry), and why both `X-Event-Id` and `X-Delivery-Id` are sent for deduplication and tracing.
  - **Files modified:** `PROGRESS.md` only (no code, migrations, or config changes).
  - **Next:** Phase `2.5 [BUILD]` — Retry Math & Classification (`src/domain/retry.rs`).
- **2026-12-30 — Phase `2.5 [BUILD]` Completed:**
  - Implemented `src/domain/retry.rs` (pure zero-I/O, exported via `src/domain/mod.rs`): constants (`MAX_RETRIES = 6`, `MAX_ATTEMPTS_PER_CYCLE = 7`, `DEFAULT_RETRY_BASE_SECONDS = 120`, `JITTER_FRACTION = 0.15`), `DeliveryOutcome`, `RetryError`, `is_retryable_status()`, `classify_http_status()`, `next_retry_tier()` (`1..=6`), `base_retry_delay()`, and `compute_retry_delay()` (injectable `jitter_ratio` in `-1.0..=1.0`, millisecond precision, checked overflow math).
  - Added 7 exhaustive unit tests covering constants, HTTP status classification (`2xx`/`3xx`/`408`/`429`/non-transient `4xx`/`5xx`), tier mapping (`0`, `1..=6`, `7`, `100`), prod (`120s`..`3840s`, `7560s` total) and test (`1s`..`32s`) schedules, ±15% jitter boundaries (including sub-second test precision), and invalid/overflow inputs.
  - Verified `rustfmt --check --edition 2024 src/domain/retry.rs src/domain/mod.rs` (pass, 0 diffs), `cargo clippy --all-targets -- -D warnings` (pass, 0 warnings), and `cargo test` (`34 passed` lib + `4 passed` `seed_tenant` bin, `0 failed`, `1 ignored`). Note: `cargo fmt --check` still reports only the pre-existing trailing blank lines in earlier untouched files.
  - **Next:** Phase `2.6 [EXPLAIN]` — SSRF Protection Explained.
- **2026-12-30 — Phase `2.6 [EXPLAIN]` Completed:**
  - Explained SSRF with concrete examples (`127.0.0.1`/`::1`, `169.254.169.254` cloud metadata, RFC 1918 private ranges `10.0.0.0/8`/`172.16.0.0/12`/`192.168.0.0/16`, IPv4-mapped IPv6 `::ffff:127.0.0.1`, non-HTTP schemes/credentials, `302` redirects, and DNS rebinding), why validation runs both at registration and right before dispatch (with IP pinning in Phase `8.2`), and why `ALLOW_PRIVATE_URLS` stays `false` in production and is only for local dev/tests.
  - **Files modified:** `PROGRESS.md` only (no code, migrations, or config changes).
  - **Next:** Phase `2.7 [BUILD]` — URL/SSRF Guard & Delivery Helpers (`src/domain/url_guard.rs` and `src/domain/delivery.rs`).

