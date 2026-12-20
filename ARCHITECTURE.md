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

## 2. Tech Stack (V1)

- **Language:** Rust (stable)
- **Web Server & Async Runtime:** Axum + Tokio
- **Database:** PostgreSQL (using SQLx)
- **Message Queue:** RabbitMQ (using Lapin)
- **Outgoing HTTP Client:** Reqwest (strict 5-second timeout per request)
- **Caching (Redis):** Not used in V1. PostgreSQL handles API key lookups and duplicate checks first. Redis will only be added later if load testing shows a database bottleneck.

---

## 3. Database Schema (PostgreSQL — 5 Tables)

### Table 1: `tenants`
Stores each company using our service. We never store raw API keys—only their hash.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `name` | `TEXT` | Company name |
| `api_key_hash` | `TEXT` | Unique, hashed API key |
| `created_at` | `TIMESTAMPTZ` | When the tenant was created |

### Table 2: `endpoints`
Stores the destination URLs registered by a tenant and which events each URL wants to receive.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `tenant_id` | `UUID` | Foreign key -> `tenants(id)` |
| `url` | `TEXT` | Destination webhook URL (e.g., `https://client-a.com/hook`) |
| `signing_secret` | `TEXT` | Secret key used to sign outgoing requests for this URL |
| `subscribed_events` | `TEXT[]` | List of event names (e.g., `['order.paid', 'order.failed']`), indexed with GIN |
| `is_active` | `BOOLEAN` | Default `true`. Set to `false` to pause deliveries to this URL |
| `created_at` | `TIMESTAMPTZ` | When the URL was registered |
| `updated_at` | `TIMESTAMPTZ` | Updated when the URL or subscribed events change |

### Table 3: `events`
Permanent record of every event sent to our API. This table never stores delivery success or failure because one event can be sent to multiple URLs.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `tenant_id` | `UUID` | Foreign key -> `tenants(id)` |
| `idempotency_key` | `TEXT` | Unique key sent by the tenant to prevent duplicate sends |
| `event_type` | `TEXT` | Event name (e.g., `order.paid`) |
| `payload` | `JSONB` | Raw JSON data to send to the receiver |
| `created_at` | `TIMESTAMPTZ` | When the event was received |

- **Constraint:** `UNIQUE (tenant_id, idempotency_key)` blocks duplicate events from the same tenant.

### Table 4: `deliveries`
Tracks the status of sending **1 event** to **1 endpoint URL**. If an event matches 3 URLs, 3 separate rows are created here.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `event_id` | `UUID` | Foreign key -> `events(id)` |
| `endpoint_id` | `UUID` | Foreign key -> `endpoints(id)` |
| `status` | `TEXT` | One of: `PENDING`, `RETRYING`, `SUCCESS`, `DEAD` |
| `attempt_count` | `INT` | Number of attempts made so far (starts at `0`) |
| `next_attempt_at` | `TIMESTAMPTZ` | Nullable. When the next retry is scheduled |
| `created_at` | `TIMESTAMPTZ` | When the delivery task was created |
| `updated_at` | `TIMESTAMPTZ` | Updated after every attempt or replay |

### Table 5: `delivery_attempts`
Stores the exact result of every single HTTP call made by our worker so the tenant can see why something failed.

| Column | Type | Notes |
| :--- | :--- | :--- |
| `id` | `UUID` | Primary key |
| `delivery_id` | `UUID` | Foreign key -> `deliveries(id)` |
| `attempt_number` | `INT` | `1`, `2`, `3`, etc. |
| `http_status` | `INT` | Nullable. HTTP status returned by the receiver (e.g., `200`, `502`). Null if timed out |
| `latency_ms` | `INT` | How many milliseconds the HTTP call took |
| `response_body_snippet` | `TEXT` | Nullable. Short snippet of the receiver's response body (truncated to save space) |
| `error_message` | `TEXT` | Nullable. Error details if connection failed or timed out |
| `created_at` | `TIMESTAMPTZ` | Exact time the attempt ran |

---

## 4. End-to-End Flow (Start to Finish)

### Step 1: Tenant Registers URLs and Events
1. A tenant authenticates using their API key in the `Authorization: Bearer <API_KEY>` header.
2. They call `POST /v1/endpoints` with a destination `url` and a list of `subscribed_events` (for example, `["order.paid", "order.failed"]`).
3. Our system generates a unique `signing_secret`, saves the row in `endpoints`, and returns the endpoint details.
4. Tenants can later update the URL, change subscribed events, or disable the endpoint using `PATCH /v1/endpoints/:id`.

### Step 2: Receiving an Event (API — Stage 1)
When something happens in the tenant's app, they call `POST /v1/events` with:
- Header: `Authorization: Bearer <API_KEY>`
- Header: `Idempotency-Key: <unique-id>`
- Body: `{ "event_type": "order.paid", "payload": { ... } }`

Our API does these steps in order:
1. **Check API Key:** Hash the key and look up the tenant in `tenants`. If not found, return `401 Unauthorized` immediately. Do not write to the database or queue.
2. **Check for Duplicates:** Check if `(tenant_id, idempotency_key)` already exists in `events`. If it exists, return `202 Accepted` right away and do nothing else.
3. **Save Event First:** Insert the event into `events` and commit to PostgreSQL.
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
   - Insert 1 row per matching URL into `deliveries` (`status = PENDING`, `attempt_count = 0`) and commit to PostgreSQL **first**.
   - Publish 1 separate message `{ "delivery_id": "<uuid>" }` per row to the RabbitMQ queue **`deliveries.dispatch`**.
   - ACK the message from `events.ingest`.

### Step 4: Sending the Webhook (Worker 2 — Stage 3)
The **Delivery Worker** listens to **`deliveries.dispatch`**:
1. Reads `{ "delivery_id": "<uuid>" }`.
2. Loads the latest `delivery`, `event`, and `endpoint` rows from PostgreSQL.
   - *Why we send only IDs in RabbitMQ:* If the tenant fixes a broken URL or disables an endpoint while retries are waiting, the worker automatically fetches the latest URL and status from PostgreSQL instead of using old data.
3. If the endpoint was disabled (`is_active = false`), stop and ACK the message.
4. Creates an **HMAC-SHA256** signature using the endpoint's `signing_secret` over `timestamp + "." + raw_payload`.
5. Sends an `HTTP POST` to `endpoint.url` with:
   - `Content-Type: application/json`
   - `X-Webhook-Signature: <hex-signature>`
   - `X-Webhook-Timestamp: <unix-seconds>`
   - `X-Event-Id: <event-uuid>`
   - **Hard timeout: 5 seconds** (so a slow server never blocks our worker).
6. Saves the result into `delivery_attempts` (attempt number, HTTP status, time taken in ms, response snippet, or error message).

### Step 5: Handling Success, Retries, and DLQ
Based on the HTTP response:
- **2xx Status Code (200–299):**
  - Update `deliveries.status = SUCCESS`.
  - ACK the RabbitMQ message. Done.
- **Non-2xx Status Code (4xx/5xx), Connection Error, or Timeout:**
  - Increment `attempt_count`.
  - **If `attempt_count <= 6` (Retries remaining):**
    - Calculate the next wait time using exponential backoff:
      `delay = RETRY_BASE_SECONDS * 2^(attempt_count - 1)` plus random **±15% jitter**.
    - With `RETRY_BASE_SECONDS = 120` (production): **2m -> 4m -> 8m -> 16m -> 32m -> 64m**.
    - With `RETRY_BASE_SECONDS = 1` (tests): **1s -> 2s -> 4s -> 8s -> 16s -> 32s**.
    - Update `deliveries.status = RETRYING` and set `next_attempt_at`.
    - Push `{ "delivery_id": "<uuid>" }` to the RabbitMQ delayed retry queue so it returns to `deliveries.dispatch` after the wait time.
    - ACK the current message.
  - **If all 6 retries fail:**
    - Update `deliveries.status = DEAD` (Dead Letter state).
    - Stop retrying and ACK the message. No worker automatically reads dead deliveries.

### Step 6: Debugging & Manual Replay
1. The tenant calls `GET /v1/deliveries?status=DEAD` to find failed deliveries.
2. They call `GET /v1/deliveries/:id/attempts` to see the exact HTTP errors or timeouts from all attempts.
3. Once the receiving server is fixed, the tenant calls `POST /v1/deliveries/:id/replay`.
4. Our API resets the delivery (`status = PENDING`, `attempt_count = 0`, `next_attempt_at = NULL`) in PostgreSQL and publishes `{ "delivery_id": "<uuid>" }` back to `deliveries.dispatch`.

---

## 5. API Endpoints

| Method & Path | What It Does |
| :--- | :--- |
| `GET /health` | Checks if the API, PostgreSQL, and RabbitMQ are up |
| `POST /v1/endpoints` | Register a new destination URL + subscribed events |
| `GET /v1/endpoints` | List all endpoints for the authenticated tenant |
| `PATCH /v1/endpoints/:id` | Update a URL, its subscribed events, or `is_active` flag |
| `POST /v1/events` | Receive an event (requires `Idempotency-Key`), save it, and queue it (`202 Accepted`) |
| `GET /v1/deliveries` | List deliveries (can filter by `status`) |
| `GET /v1/deliveries/:id/attempts` | View all HTTP attempt logs for one delivery |
| `POST /v1/deliveries/:id/replay` | Re-queue a `DEAD` delivery manually |

---

## 6. RabbitMQ Queue Design

1. **`events.ingest`** — Receives `{ "event_id" }` from the API. Consumed by the Fan-Out Worker.
2. **`deliveries.dispatch`** — Receives `{ "delivery_id" }` from the Fan-Out Worker (and from Replay API). Consumed by the Delivery Worker.
3. **Delayed Retry Queue(s)** — Holds failed `{ "delivery_id" }` messages with a per-message TTL (wait time) and a Dead Letter Exchange (DLX) pointing back to `deliveries.dispatch`. When the timer expires, RabbitMQ automatically moves the message back to `deliveries.dispatch` for the next attempt.

**Rule for Queue Safety:** Always save to PostgreSQL **before** publishing a message to RabbitMQ.

---

## 7. Folder Structure & How Code Connects

Code flows strictly in one direction so modules stay clean and easy to test:

- **HTTP requests:** `routes` -> `middlewares` -> `controllers` -> `services` -> `db` / `queue` / `domain`
- **Background jobs:** `queue/worker` -> `services` -> `db` / `queue` / `domain`

| Path | Responsibility |
| :--- | :--- |
| `src/main.rs` | Starts the app, connects to Postgres & RabbitMQ, spawns the Axum server and background workers |
| `src/config.rs` | Loads and validates environment variables (`DATABASE_URL`, `RABBITMQ_URL`, `RETRY_BASE_SECONDS`, etc.) |
| `src/routes/` | Maps URLs (like `/v1/events`) to controllers and attaches middlewares |
| `src/middlewares/` | Runs before controllers (API key auth, request trace ID logging) |
| `src/controllers/` | Parses HTTP requests, calls `services`, and formats HTTP JSON responses. Never writes SQL directly |
| `src/services/` | Core app workflows and database transactions (endpoint CRUD, event intake, fan-out, replay) |
| `src/db/` | PostgreSQL connection pool and all SQLx queries |
| `src/models/` | Shared structs for database rows, API request bodies, and API response bodies |
| `src/domain/` | Pure Rust logic with zero database or network calls (HMAC signing, retry delay + jitter math, API key hashing) |
| `src/errors/` | Custom `AppError` types and how they map to HTTP status codes |
| `src/queue/` | RabbitMQ connection, queue/exchange setup, and publishing messages |
| `src/queue/worker/` | Background workers (Fan-Out Worker and Delivery Worker) |

---

## 8. Key Production Rules

- **No panics in production code:** Never use `.unwrap()` or `.expect()` outside tests.
- **No leaked secrets:** Never print API keys, `signing_secret`, or raw `.env` values in logs.
- **Strict timeouts:** Every outgoing webhook call times out after 5 seconds.
- **Clean logs:** Log structured JSON including `event_id` and `delivery_id` so any webhook can be traced from start to finish.
- **Graceful shutdown:** When the server receives a stop signal, stop accepting new jobs and finish in-flight webhook requests before exiting.