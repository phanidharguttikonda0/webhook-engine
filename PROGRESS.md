# Webhook Delivery Engine — Progress Tracker

> Master plan approved on 2026-12-20. Executed strictly linearly, one phase at a time.
>
> Phase types:
> - `[EXPLAIN]` — Plain-English explanation of concepts/decisions before coding
> - `[DOCS]` — Updates to `ARCHITECTURE.md`, `README.md`, or `docs/API.md`
> - `[BUILD]` — Code implementation, tests, and quality checks

---

## Project Summary & Current Ground-Truth State

- **What we are building:** A production-style, learning-focused **Webhook Delivery Engine** in Rust (Edition 2024, Axum + Tokio, PostgreSQL via SQLx, RabbitMQ via Lapin, Reqwest) that ingests tenant events, matches subscribed endpoints, dispatches HMAC-SHA256-signed HTTP POST webhooks with 5s timeouts, retries transient failures using exponential backoff + ±15% jitter via 6 tiered RabbitMQ retry queues, logs every attempt, and supports inspecting and manually replaying `DEAD` deliveries.
- **Completed code so far:** **None yet.** `src/main.rs` is still the default `Hello, world!` stub, `src/config.rs` is empty, `Cargo.toml` has zero dependencies, and no migrations, `Dockerfile`, `docker-compose.yml`, `README.md`, or `docs/API.md` exist yet.
- **Current repo folders under `src/`:** `controller/`, `service/`, `worker/` (to be renamed to `controllers/`, `services/`, `queue/worker/` in Phase `0.2`), plus `db/`, `domain/`, `errors/`, `middlewares/`, `models/`, `queue/`, `routes/` (all currently empty).
- **Exact current step:** Completed **Phase `0.1 [EXPLAIN]`** (layout, naming, and `src/lib.rs`). Next step is **Phase `0.2 [BUILD]`**.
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
- **Tenant seeding:** `src/bin/seed_tenant.rs` CLI helper (prints raw API key once).
- **`signing_secret`:** `whsec_<hex>`, returned once on `POST /v1/endpoints`, hidden/masked on `GET /v1/endpoints`. Plaintext in V1 (with AES-256-GCM trade-off documented).
- **Extra outbound header:** Include `X-Delivery-Id` alongside `X-Event-Id`, `X-Webhook-Signature`, `X-Webhook-Timestamp`, and `Content-Type`.
- **Living docs:** `docs/API.md` updated after every API phase; `README.md` includes plain-English dependency guide and architecture explanations; `ARCHITECTURE.md` updated explicitly in timelined `[DOCS]` phases.

---

## Feature 0 — Foundation, Naming, Docker & Dependencies

- [x] **0.1 `[EXPLAIN]`** Project Layout, Naming & `src/lib.rs`
- [ ] **0.2 `[BUILD]`** Align Folder Structure & Module Skeleton (`controllers/`, `services/`, `queue/worker/`, `src/lib.rs`)
- [ ] **0.3 `[DOCS]`** Update `ARCHITECTURE.md` (Conventions & Resolved Decisions)
- [ ] **0.4 `[BUILD]`** Docker Compose & `.env.example` *(requires user approval before creating infra files)*
- [ ] **0.5 `[BUILD]`** Add Latest Stable Dependencies to `Cargo.toml`
- [ ] **0.6 `[DOCS]`** Write `README.md` (Overview, Docker Commands & Plain-English Dependency Guide)
- [ ] **0.7 `[EXPLAIN]`** Consistent Client Response & Error Design
- [ ] **0.8 `[BUILD]`** Config (`src/config.rs`), Errors (`src/errors/`) & Structured JSON Logging

## Feature 1 — Database Schema, Migrations & Pool

- [ ] **1.1 `[EXPLAIN]`** Schema Deep Dive & Replay Counter Math (`attempt_count` vs `total_attempt_count`)
- [ ] **1.2 `[BUILD]`** Migration `0001_create_tenants` (`.up.sql` & `.down.sql`)
- [ ] **1.3 `[BUILD]`** Migration `0002_create_endpoints` (with GIN index on `subscribed_events`)
- [ ] **1.4 `[BUILD]`** Migration `0003_create_events` (with `UNIQUE (tenant_id, idempotency_key)`)
- [ ] **1.5 `[BUILD]`** Migration `0004_create_deliveries` (with `CHECK`, `total_attempt_count`, `UNIQUE (event_id, endpoint_id)`)
- [ ] **1.6 `[BUILD]`** Migration `0005_create_delivery_attempts` (with `UNIQUE (delivery_id, attempt_number)`)
- [ ] **1.7 `[BUILD]`** PostgreSQL Pool (`src/db/pool.rs`), DB Models & `UP -> DOWN -> UP` Migration Test
- [ ] **1.8 `[EXPLAIN]`** Tenant Seeding & API Key Lifecycle
- [ ] **1.9 `[BUILD]`** Seed Tenant CLI (`src/bin/seed_tenant.rs`)
- [ ] **1.10 `[DOCS]`** Update `README.md` (Schema, Replay Counters & API Key Architecture)

## Feature 2 — Pure Domain Logic (`src/domain/` — Zero I/O)

- [ ] **2.1 `[BUILD]`** API Key Generation & Hashing (`src/domain/api_key.rs`)
- [ ] **2.2 `[EXPLAIN]`** `signing_secret` Handling & HMAC-SHA256 Signing
- [ ] **2.3 `[BUILD]`** Signing Secret & HMAC Module (`src/domain/signature.rs`)
- [ ] **2.4 `[EXPLAIN]`** Retry Policy, Backoff + Jitter & Extra Headers (`X-Delivery-Id`)
- [ ] **2.5 `[BUILD]`** Retry Math & Classification (`src/domain/retry.rs`)
- [ ] **2.6 `[EXPLAIN]`** SSRF Protection Explained
- [ ] **2.7 `[BUILD]`** URL/SSRF Guard (`src/domain/url_guard.rs`) & Delivery Helpers (`src/domain/delivery.rs`)
- [ ] **2.8 `[DOCS]`** Update `README.md` (Signing, Headers, Retries & SSRF)

## Feature 3 — RabbitMQ Fundamentals, Topology & Health API

- [ ] **3.1 `[EXPLAIN]`** RabbitMQ from Scratch (Beginner-Friendly Guide + Tiered Retry DLX)
- [ ] **3.2 `[BUILD]`** RabbitMQ Connection & Topology (`src/queue/connection.rs`, `src/queue/topology.rs`)
- [ ] **3.3 `[BUILD]`** Typed Queue Messages & Publisher (`src/queue/messages.rs`, `src/queue/publisher.rs`)
- [ ] **3.4 `[BUILD]`** HTTP Server Skeleton, Request-ID Trace Middleware & `GET /health`
- [ ] **3.5 `[DOCS]`** Create `docs/API.md` (`GET /health`) & Add RabbitMQ Diagram to `README.md`

## Feature 4 — Tenant Authentication Middleware

- [ ] **4.1 `[BUILD]`** Tenant Repository (`src/db/tenants.rs`) & Auth Service (`src/services/auth_service.rs`)
- [ ] **4.2 `[BUILD]`** Bearer Auth Middleware (`src/middlewares/auth.rs`) & Tests
- [ ] **4.3 `[DOCS]`** Update `docs/API.md` (Auth & `401` Errors)

## Feature 5 — Endpoint Management API (`/v1/endpoints`)

- [ ] **5.1 `[BUILD]`** Endpoint Models & DB Repository (`src/models/endpoint.rs`, `src/db/endpoints.rs`)
- [ ] **5.2 `[BUILD]`** Endpoint Service (`src/services/endpoint_service.rs`)
- [ ] **5.3 `[BUILD]`** Endpoint Controllers, Routes & Tests (`POST`, `GET`, `PATCH /v1/endpoints`)
- [ ] **5.4 `[DOCS]`** Update `docs/API.md` (`/v1/endpoints`)

## Feature 6 — Event Ingestion API (Stage 1: `POST /v1/events`)

- [ ] **6.1 `[EXPLAIN]`** Idempotency & Save-Before-Publish Pattern
- [ ] **6.2 `[BUILD]`** Event Models & DB Repository (`src/models/event.rs`, `src/db/events.rs`)
- [ ] **6.3 `[BUILD]`** Event Service, Controller, Route & Tests (`POST /v1/events`)
- [ ] **6.4 `[DOCS]`** Update `docs/API.md` (`POST /v1/events`)

## Feature 7 — Fan-Out Worker (Stage 2: `events.ingest` -> `deliveries.dispatch`)

- [ ] **7.1 `[BUILD]`** Delivery Repository (Batch Insert & Context Load)
- [ ] **7.2 `[BUILD]`** Fan-Out Service (`src/services/fanout_service.rs`)
- [ ] **7.3 `[BUILD]`** Fan-Out Worker (`src/queue/worker/fanout_worker.rs`) & Integration Tests

## Feature 8 — Delivery Worker (Stage 3: HTTP Dispatch, Retries & DLQ)

- [ ] **8.1 `[BUILD]`** Attempts Repository & Atomic Status Transitions (`src/db/delivery_attempts.rs`)
- [ ] **8.2 `[BUILD]`** Outbound HTTP Dispatcher (`src/queue/worker/http_client.rs`)
- [ ] **8.3 `[BUILD]`** Delivery Service (`src/services/delivery_service.rs`)
- [ ] **8.4 `[BUILD]`** Delivery Worker Consumer (`src/queue/worker/delivery_worker.rs`)
- [ ] **8.5 `[BUILD]`** Mock-Server Tests (`tests/delivery_worker_test.rs` with `wiremock`)

## Feature 9 — Inspection & Manual Replay API (`/v1/deliveries`)

- [ ] **9.1 `[BUILD]`** Delivery DTOs & Queries (`status` filter, pagination, atomic replay reset)
- [ ] **9.2 `[BUILD]`** Query/Replay Service, Controllers, Routes & Tests
- [ ] **9.3 `[DOCS]`** Update `docs/API.md` (`/v1/deliveries`)

## Feature 10 — Production Packaging, Hardening & End-to-End Verification

- [ ] **10.1 `[EXPLAIN]`** Graceful Shutdown & Docker Production Setup
- [ ] **10.2 `[BUILD]`** Unified `src/main.rs` & Production `Dockerfile` *(requires user approval before updating Docker files)*
- [ ] **10.3 `[BUILD]`** Invariant & Security Audit + Full End-to-End Test
- [ ] **10.4 `[DOCS]`** Final `README.md`, `ARCHITECTURE.md` & `PROGRESS.md` Wrap-Up

---

## Session Log

- **2026-12-20 — Plan Approved & Phase `0.1 [EXPLAIN]` Completed:**
  - Saved the full ordered master timeline (Features 0–10 across `[EXPLAIN]`, `[DOCS]`, and `[BUILD]` phases) and all resolved architecture decisions into `PROGRESS.md`.
  - **Phase `0.1` summary:** Explained why plural folders (`src/controllers/`, `src/services/`) and nested `src/queue/worker/` match the rest of `src/` and `ARCHITECTURE.md`/`AGENTS.md`, why adding a thin `src/lib.rs` alongside `src/main.rs` lets `tests/*.rs` import crate modules cleanly without duplication, and how one-way Rust Edition 2024 module boundaries keep `domain/` pure, `controllers/` free of SQL, and `queue/worker/` free of `routes/`/`controllers/` imports.
  - **Files modified:** `PROGRESS.md` only (no code or config changes yet).
  - **Next:** Phase `0.2 [BUILD]` — Align folder structure (`controllers/`, `services/`, `queue/worker/`), add `mod.rs` stubs, and create thin `src/lib.rs`.

