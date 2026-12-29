# Webhook Delivery Engine — Architecture

## 1. What This Project Does

This service helps companies send webhook notifications reliably to their customers' URLs.

Instead of building and maintaining their own retry loops, queues, and logs, a company (called a **Tenant**) sends events to our API (for example, `order.paid`). Our engine:

1. Checks which of that tenant's registered URLs want that event.
2. Sends an HTTP POST request with a security signature to each matching URL.
3. Retries automatically with growing wait times if the receiving server is down or slow.
4. Saves a full log of every attempt.
5. Parks permanently failed deliveries so the tenant can inspect the error and replay them manually later.

---

## 2. Tech Stack & Deployment (V1)

- **Language:** Rust (latest stable, **Edition 2024**)
- **Web Server & Async Runtime:** Axum + Tokio
- **Database:** PostgreSQL (using SQLx)
- **Message Queue:** RabbitMQ (using Lapin)
- **Outgoing HTTP Client:** Reqwest with `rustls` (explicit `2s` connect timeout, strict `5s` total timeout per request, redirects disabled)
- **Caching (Redis):** Not used in V1. PostgreSQL handles API key lookups and duplicate checks first. Redis will only be added later if load testing shows a database bottleneck.
- **Deployment & Packaging:** Production-ready `docker-compose.yml` (used for both local dev and production) + multi-stage `Dockerfile` + `.env.example`, using the latest stable compatible container images.

---

## 3. Database Schema (PostgreSQL — 5 Tables)

> **Conventions:** All 5 tables use UTC `TIMESTAMPTZ NOT NULL DEFAULT NOW()` for both `created_at` and `updated_at`.

### Table 1: `tenants`
Stores each company using our service. We never store raw API keys—only their SHA-256 hash. Payment/billing records (customer IDs, plans, invoices) belong in separate future tables rather than bloating `tenants`.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `name` | `TEXT` | Company name |
| `contact_email` | `TEXT` | `NOT NULL`. Primary company contact email for ops alerts, key rotation, and future billing/payment integration (never logged in routine request logs) |
| `contact_phone` | `TEXT` | `NOT NULL`. Primary company contact phone number for urgent ops/security/billing outreach (never logged in routine request logs) |
| `api_key_hash` | `TEXT` | Unique, SHA-256 hash of `whk_<hex>` API key |
| `created_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the tenant was created |
| `updated_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the tenant was last updated |

### Table 2: `endpoints`
Stores the destination URLs registered by a tenant and which events each URL wants to receive.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `tenant_id` | `UUID` | Foreign key -> `tenants(id)` |
| `url` | `TEXT` | Destination webhook URL (e.g., `https://client-a.com/hook`) |
| `signing_secret` | `TEXT` | `whsec_<hex>` secret used to sign outgoing requests (plaintext in V1; AES-256-GCM envelope encryption documented as a future hardening trade-off) |
| `subscribed_events` | `TEXT[]` | List of event names (e.g., `['order.paid', 'order.failed']`), indexed with GIN |
| `is_active` | `BOOLEAN` | Default `true`. Set to `false` to pause deliveries to this URL |
| `created_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the URL was registered |
| `updated_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. Updated when the URL or subscribed events change |

### Table 3: `events`
Permanent record of every event sent to our API. This table never stores delivery success or failure because one event can be sent to multiple URLs.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `tenant_id` | `UUID` | Foreign key -> `tenants(id)` |
| `idempotency_key` | `TEXT` | Unique key sent by the tenant to prevent duplicate sends |
| `event_type` | `TEXT` | Event name (e.g., `order.paid`) |
| `payload` | `JSONB` | Raw JSON data to send to the receiver |
| `created_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the event was received |
| `updated_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the row was last updated |

- **Constraint:** `UNIQUE (tenant_id, idempotency_key)` blocks duplicate events from the same tenant.

### Table 4: `deliveries`
Tracks the status of sending **1 event** to **1 endpoint URL**. If an event matches 3 URLs, 3 separate rows are created here.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `event_id` | `UUID` | Foreign key -> `events(id)` |
| `endpoint_id` | `UUID` | Foreign key -> `endpoints(id)` |
| `status` | `TEXT` | `CHECK (status IN ('PENDING', 'RETRYING', 'SUCCESS', 'DEAD'))` |
| `attempt_count` | `INT` | Attempts in the **current cycle** (`>= 0`, starts at `0`). Reset to `0` on manual replay to refill the 6-retry budget |
| `total_attempt_count` | `INT` | **Lifetime total** attempts (`>= 0`, starts at `0`). Never reset on replay |
| `next_attempt_at` | `TIMESTAMPTZ` | Nullable. When the next retry is scheduled |
| `created_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the delivery task was created |
| `updated_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. Updated after every attempt or replay |

- **Constraint:** `UNIQUE (event_id, endpoint_id)` keeps fan-out idempotent if an `events.ingest` message is redelivered.

### Table 5: `delivery_attempts`
Stores the exact result of every single HTTP call made by our worker so the tenant can see why something failed.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `delivery_id` | `UUID` | Foreign key -> `deliveries(id)` |
| `attempt_number` | `INT` | **Monotonic** per delivery (`>= 1`: `1`, `2`, `3`, ...). Never resets across manual replays |
| `http_status` | `INT` | Nullable. HTTP status returned by the receiver (e.g., `200`, `502`). Null if timed out |
| `latency_ms` | `INT` | How many milliseconds the HTTP call took (`>= 0`) |
| `response_body_snippet` | `TEXT` | Nullable. Short UTF-8-safe snippet of the receiver's response body (truncated to 1 KB) |
| `error_message` | `TEXT` | Nullable. Error details if connection failed or timed out |
| `created_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. Exact time the attempt ran |
| `updated_at` | `TIMESTAMPTZ` | `NOT NULL DEFAULT NOW()`. When the row was last updated |

- **Constraint:** `UNIQUE (delivery_id, attempt_number)` (safe across replays because `attempt_number` is monotonic).

---

## 4. End-to-End Flow (Start to Finish)

### Step 1: Tenant Provisioning & Endpoint Registration
0. **Tenant Seeding:** There is no public `POST /v1/tenants` endpoint in V1. Tenants are created with the CLI helper (`src/bin/seed_tenant.rs`), which generates a `whk_<hex>` API key, saves its SHA-256 hash in `tenants`, and prints the raw key **once**.
1. A tenant authenticates using their API key in the `Authorization: Bearer <API_KEY>` header.
2. They call `POST /v1/endpoints` with a destination `url` and a list of `subscribed_events` (for example, `["order.paid", "order.failed"]`). The URL is validated against SSRF rules (blocking private/loopback ranges in non-test environments).
3. Our system generates a unique `signing_secret` (`whsec_<hex>`), saves the row in `endpoints`, and returns it **once** in the `201 Created` response. Subsequent `GET /v1/endpoints` calls hide/mask `signing_secret`.
4. Tenants can later update the URL, change subscribed events, or disable the endpoint using `PATCH /v1/endpoints/:id`.

### Step 2: Receiving an Event (API — Stage 1)
When something happens in the tenant's app, they call `POST /v1/events` with:
- Header: `Authorization: Bearer <API_KEY>`
- Header: `Idempotency-Key: <unique-id>`
- Body: `{ "event_type": "order.paid", "payload": { ... } }`

Our API does these steps in order:
1. **Check API Key:** Hash the key and look up the tenant in `tenants`. If not found, return `401 Unauthorized` immediately with the standard JSON error envelope. Do not write to the database or queue.
2. **Atomic Save & Duplicate Check:** Run `INSERT INTO events ... ON CONFLICT (tenant_id, idempotency_key) DO NOTHING`. If no row was inserted (duplicate key), return `202 Accepted` right away and do not enqueue anything.
3. **Commit Event First:** Commit the newly inserted event row to PostgreSQL before publishing.
4. **Push to Queue 1:** Publish a small message `{ "event_id": "<uuid>" }` to the RabbitMQ queue **`events.ingest`**.
5. **Respond Fast:** Immediately return `202 Accepted` to the tenant. The tenant never waits for external servers.

### Step 3: Matching URLs & Fan-Out (Worker 1 — Stage 2)
The **Fan-Out Worker** listens to **`events.ingest`**:
1. Reads `{ "event_id": "<uuid>" }` and loads the event from `events`.
2. Searches `endpoints` for all rows where:
   - `tenant_id` matches the event's tenant,
   - `is_active = true`, and
   - `subscribed_events` contains `event_type`.
3. **If 0 URLs match:** Acknowledge (ACK) the RabbitMQ message and stop. This is normal filtering, not an error—nothing goes to the DLQ.
4. **If 1 or more URLs match:**
   - Insert 1 row per matching URL into `deliveries` (`status = PENDING`, `attempt_count = 0`, `total_attempt_count = 0`) using `ON CONFLICT (event_id, endpoint_id) DO NOTHING` and commit to PostgreSQL **first**.
   - Publish 1 separate message `{ "delivery_id": "<uuid>" }` per row to the RabbitMQ queue **`deliveries.dispatch`**.
   - ACK the message from `events.ingest`.

### Step 4: Sending the Webhook (Worker 2 — Stage 3)
The **Delivery Worker** listens to **`deliveries.dispatch`**:
1. Reads `{ "delivery_id": "<uuid>" }`.
2. Loads the latest `delivery`, `event`, and `endpoint` rows from PostgreSQL.
   - *Why we send only IDs in RabbitMQ:* If the tenant fixes a broken URL or disables an endpoint while retries are waiting, the worker automatically fetches the latest URL and status from PostgreSQL instead of using old data.
3. If the endpoint was disabled (`is_active = false`), stop and ACK the message.
4. Re-validates the resolved target URL against SSRF rules (redirects disabled so the target cannot bounce to an internal IP).
5. Creates an **HMAC-SHA256** signature using the endpoint's `signing_secret` over `timestamp + "." + raw_payload`.
6. Sends an `HTTP POST` to `endpoint.url` with:
   - `Content-Type: application/json`
   - `X-Webhook-Signature: <hex-signature>`
   - `X-Webhook-Timestamp: <unix-seconds>`
   - `X-Event-Id: <event-uuid>`
   - `X-Delivery-Id: <delivery-uuid>`
   - **Timeouts:** explicit `2s` connect timeout and hard `5s` total timeout (so a slow server never blocks our worker).
7. Saves the result into `delivery_attempts` with a monotonic `attempt_number`, HTTP status, time taken in ms, response snippet (truncated to 1 KB), or error message.

### Step 5: Handling Success, Retries, and DLQ
Based on the HTTP response:
- **2xx Status Code (200–299):**
  - Increment `attempt_count` and `total_attempt_count`, update `deliveries.status = SUCCESS`.
  - ACK the RabbitMQ message. Done.
- **Non-Transient 4xx Status Code (any 4xx except `408` and `429`):**
  - Increment `attempt_count` and `total_attempt_count`.
  - Update `deliveries.status = DEAD` immediately (client errors won't self-heal with retries).
  - Stop retrying and ACK the message.
- **Transient Failure (network error, timeout, `408`, `429`, or `5xx`):**
  - Increment `attempt_count` and `total_attempt_count`.
  - **If `attempt_count <= 6` (Retries remaining — 1 initial attempt + 6 retries = 7 total attempts per cycle):**
    - Calculate the next wait time using exponential backoff:
      `delay = RETRY_BASE_SECONDS * 2^(attempt_count - 1)` plus random **±15% jitter**.
    - With `RETRY_BASE_SECONDS = 120` (production): **2m -> 4m -> 8m -> 16m -> 32m -> 64m**.
    - With `RETRY_BASE_SECONDS = 1` (tests): **1s -> 2s -> 4s -> 8s -> 16s -> 32s**.
    - Update `deliveries.status = RETRYING` and set `next_attempt_at`.
    - Push `{ "delivery_id": "<uuid>" }` to the tiered retry queue **`deliveries.retry.{attempt_count}`** (`deliveries.retry.1` … `deliveries.retry.6`) with a per-message TTL so it returns to `deliveries.dispatch` after the wait time.
    - ACK the current message.
  - **If all 6 retries fail (7th attempt fails):**
    - Update `deliveries.status = DEAD` (Dead Letter state).
    - Stop retrying and ACK the message. No worker automatically reads dead deliveries.

### Step 6: Debugging & Manual Replay
1. The tenant calls `GET /v1/deliveries?status=DEAD` to find failed deliveries.
2. They call `GET /v1/deliveries/:id/attempts` to see the exact HTTP errors or timeouts from all attempts (ordered by monotonic `attempt_number`).
3. Once the receiving server is fixed, the tenant calls `POST /v1/deliveries/:id/replay` (returns `409 Conflict` if the delivery is not `DEAD`).
4. Our API resets the delivery (`status = PENDING`, `attempt_count = 0`, `next_attempt_at = NULL`) in PostgreSQL **without resetting `total_attempt_count`**, publishes `{ "delivery_id": "<uuid>" }` back to `deliveries.dispatch`, and returns `202 Accepted`.

---

## 5. API Endpoints & Response Contract

All endpoints return a consistent JSON success/error envelope, attach an `X-Request-Id` response header for tracing, and never expose raw SQL, broker, or internal error messages to clients. The full endpoint contract lives in `docs/API.md` (updated after each API phase).

| Method & Path | Status | What It Does |
| :--- | :--- | :--- |
| `GET /health` | `200` / `503` | Checks if the API, PostgreSQL, and RabbitMQ are up |
| `POST /v1/endpoints` | `201` | Register a new destination URL + subscribed events (returns `signing_secret` once) |
| `GET /v1/endpoints` | `200` | List all endpoints for the authenticated tenant (`signing_secret` hidden/masked) |
| `PATCH /v1/endpoints/:id` | `200` / `404` | Update a URL, its subscribed events, or `is_active` flag |
| `POST /v1/events` | `202` | Receive an event (requires `Idempotency-Key`), save it, and queue it |
| `GET /v1/deliveries` | `200` | List deliveries (can filter by `status`, paginated; returns `attempt_count` & `total_attempt_count`) |
| `GET /v1/deliveries/:id/attempts` | `200` / `404` | View all HTTP attempt logs for one delivery |
| `POST /v1/deliveries/:id/replay` | `202` / `404` / `409` | Re-queue a `DEAD` delivery manually |

---

## 6. RabbitMQ Queue Design

1. **`events.ingest`** — Receives `{ "event_id" }` from the API. Consumed by the Fan-Out Worker.
2. **`deliveries.dispatch`** — Receives `{ "delivery_id" }` from the Fan-Out Worker (and from Replay API). Consumed by the Delivery Worker.
3. **6 Tiered Durable Retry Queues (`deliveries.retry.1` … `deliveries.retry.6`)** — Each retry tier gets its own durable queue so short retries are never blocked behind longer retries (no head-of-line blocking). Messages carry a per-message TTL (wait time) and use a Dead Letter Exchange (DLX) pointing back to `deliveries.dispatch`. When the timer expires, RabbitMQ automatically moves the message back to `deliveries.dispatch` for the next attempt.

**Rule for Queue Safety:** Always save to PostgreSQL **before** publishing a message to RabbitMQ.

---

## 7. Folder Structure & How Code Connects

Code flows strictly in one direction so modules stay clean and easy to test:

- **HTTP requests:** `routes` -> `middlewares` -> `controllers` -> `services` -> `db` / `queue` / `domain`
- **Background jobs:** `queue/worker` -> `services` -> `db` / `queue` / `domain`

| Path | Responsibility |
| :--- | :--- |
| `src/lib.rs` | Thin library crate exposing all internal modules so integration tests in `tests/` can import them cleanly |
| `src/main.rs` | Starts the app, connects to Postgres & RabbitMQ, spawns the Axum server and background workers |
| `src/bin/seed_tenant.rs` | CLI helper to create a tenant and print its raw `whk_<hex>` API key once |
| `src/config.rs` | Loads and validates environment variables (`DATABASE_URL`, `RABBITMQ_URL`, `RETRY_BASE_SECONDS`, `ALLOW_PRIVATE_URLS`, etc.) |
| `src/routes/` | Maps URLs (like `/v1/events`) to controllers and attaches middlewares |
| `src/middlewares/` | Runs before controllers (API key auth, `X-Request-Id` trace logging) |
| `src/controllers/` | Parses HTTP requests, calls `services`, and formats HTTP JSON envelope responses. Never writes SQL directly |
| `src/services/` | Core app workflows and database transactions (endpoint CRUD, event intake, fan-out, replay) |
| `src/db/` | PostgreSQL connection pool and all SQLx queries |
| `src/models/` | Shared structs for database rows, API request bodies, and API response bodies |
| `src/domain/` | Pure Rust logic with zero database or network calls (HMAC signing, retry delay + jitter math, API key hashing, SSRF guards) |
| `src/errors/` | Custom `AppError` types and how they map to HTTP status codes + standard JSON error envelope |
| `src/queue/` | RabbitMQ connection, queue/exchange setup, and publishing messages |
| `src/queue/worker/` | Background workers (Fan-Out Worker and Delivery Worker); never imports from `routes/` or `controllers/` |
| `tests/` | Integration and end-to-end tests importing from the `webhook_engine` library crate |
| `docs/API.md` | Living API specification updated after every API phase |
| `README.md` | Project overview, Docker quickstart, plain-English dependency guide, and architecture explanations |

---

## 8. Key Production Rules

- **No panics in production code:** Never use `.unwrap()` or `.expect()` outside tests.
- **No leaked secrets or internal errors:** Never print API keys, `signing_secret`, or raw `.env` values in logs, and never expose raw SQL/broker errors in API responses.
- **Signing secret handling:** `signing_secret` (`whsec_<hex>`) is returned once on `POST /v1/endpoints` and hidden/masked on `GET /v1/endpoints`. It is stored plaintext in V1 because the worker must sign outbound payloads (AES-256-GCM envelope encryption at rest is documented as a future hardening option).
- **SSRF protection:** Block private, loopback, and cloud-metadata IP ranges both at registration and right before dispatch (with redirects disabled). `ALLOW_PRIVATE_URLS` is permitted only for local dev and tests.
- **Strict timeouts:** Every outgoing webhook call enforces an explicit `2s` connect timeout and a `5s` total timeout.
- **Clean logs:** Log structured JSON including `request_id`, `event_id`, and `delivery_id` so any webhook can be traced from start to finish.
- **Graceful shutdown:** When the server receives a stop signal, stop accepting new jobs and finish in-flight webhook requests before exiting.