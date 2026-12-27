# Webhook Delivery Engine

A learning-focused, production-style **Webhook Delivery Engine** written in **Rust (Edition 2024)**.

Companies (**tenants**) send events (like `order.paid`) to our API. The engine finds matching subscribed URLs, sends **HMAC-SHA256-signed** HTTP `POST` webhooks with strict timeouts, automatically retries transient failures with **exponential backoff + ±15% jitter** using **6 tiered RabbitMQ retry queues**, records every HTTP attempt in PostgreSQL, and lets tenants inspect and manually replay permanently failed (`DEAD`) deliveries.

> **Current Status:** Foundation phase (`0.6`). The module skeleton, Docker Compose stack (`postgres` + `rabbitmq`), `.env.example`, and `Cargo.toml` dependencies are ready. Migrations, API routes, background workers, and the `Dockerfile` are built in upcoming phases tracked in [PROGRESS.md](PROGRESS.md).

---

## Key Documentation

- **[ARCHITECTURE.md](ARCHITECTURE.md)** — Full 5-table schema, end-to-end flow, RabbitMQ queue design, API contract, and production rules.
- **[PROGRESS.md](PROGRESS.md)** — Linear, phase-by-phase roadmap and current project state.
- **`docs/API.md`** — Will be created in Phase `3.5` and updated after each API phase.

---

## Prerequisites

- **Rust** stable toolchain supporting **Edition 2024** (currently verified with `rustc 1.92.0` / `cargo 1.92.0`)
- **Docker** with **Docker Compose v2** (`docker compose`)

Check your installed versions:

```bash
rustc --version
cargo --version
docker compose version
```

---

## Quickstart: Docker Infrastructure (PostgreSQL & RabbitMQ)

1. **Create your local `.env` file** from the template and replace the placeholder passwords with strong random values (`.env` is git-ignored):

   ```bash
   cp .env.example .env
   ```

2. **Validate the Compose file** before starting anything (optional but recommended):

   ```bash
   docker compose --env-file .env.example config -q
   ```

   - Parses `docker-compose.yml` and checks that all variables expand properly without starting any containers. Exits `0` silently when valid.

3. **Start PostgreSQL 18 and RabbitMQ 4** in the background:

   ```bash
   docker compose up -d
   ```

4. **Check container health:**

   ```bash
   docker compose ps
   ```

   Wait until both `webhook-engine-postgres` and `webhook-engine-rabbitmq` report `(healthy)`.

5. **Inspect services locally** (ports bind to `127.0.0.1` by default so they are not exposed publicly):
   - **PostgreSQL:** `127.0.0.1:5432`
   - **RabbitMQ AMQP:** `127.0.0.1:5672`
   - **RabbitMQ Management UI:** `http://127.0.0.1:15672` (login with `RABBITMQ_USER` / `RABBITMQ_PASSWORD` from `.env`)

6. **View logs:**

   ```bash
   docker compose logs -f postgres
   docker compose logs -f rabbitmq
   ```

7. **Stop services:**

   ```bash
   docker compose down        # Stops containers and keeps database/queue data volumes
   docker compose down -v     # Stops containers AND DELETES all persisted data volumes
   ```

> **Note:** In `docker-compose.yml`, PostgreSQL 18 mounts its named volume to `/var/lib/postgresql` (not `/var/lib/postgresql/data`), matching the official PostgreSQL 18+ Docker image layout. The Rust app service and multi-stage `Dockerfile` will be added in Phase `10.2`.

---

## Rust Commands & Quality Checks

These are the core Cargo commands used throughout development and before finishing any build phase (configured in `AGENTS.md`).

| Command | What It Does | When to Run It |
| :--- | :--- | :--- |
| `cargo fetch` | Downloads all locked dependency crates from `crates.io` into your local Cargo cache (`~/.cargo`) without compiling them. | Right after updating `Cargo.toml` (or before working offline). |
| `cargo check --all-targets` | Type-checks and compiles the library, binary, and test targets **without** linking final executable binaries. Much faster than `cargo build`. | Frequently while writing code or after adding dependencies to verify everything compiles cleanly. |
| `cargo fmt --check` | Runs `rustfmt` in **check-only** mode to verify every `.rs` file follows standard Rust formatting. Exits with code `1` and prints a diff if anything is off (changes no files). | Before finishing any task or opening a PR. |
| `cargo fmt` | Automatically reformats your `.rs` files in place to match standard Rust style. | Whenever `cargo fmt --check` reports formatting differences. |
| `cargo clippy --all-targets -- -D warnings` | Runs Rust's official linter (**Clippy**) across lib, bin, and tests to catch bugs, anti-patterns, unnecessary clones, and style issues. `-D warnings` **turns every warning into a hard error** so nothing slips through. | Before finishing any code phase. |
| `cargo test` | Compiles and runs all unit tests, integration tests (in `tests/`), and documentation tests (`doc-tests`). | Before finishing any code phase and after any bug fix. |

### Run All Required Checks in One Shot

```bash
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

If any step fails, the `&&` chain stops immediately so you can fix that step first.

### Helpful Extra Commands

| Command | What It Does |
| :--- | :--- |
| `cargo build` | Compiles debug binaries (slower than `cargo check`, produces runnable files in `target/debug/`). |
| `cargo build --release` | Compiles optimized production binaries in `target/release/`. |
| `cargo test -- --nocapture` | Runs tests and shows `println!`/`tracing` output even for passing tests. |
| `cargo tree` | Prints the full dependency tree to inspect transitive crates or duplicate versions. |
| `cargo add <crate>` | Adds the latest compatible version of a crate from `crates.io` to `Cargo.toml` (use `--dev` for `[dev-dependencies]`). |

---

## Dependency Guide (Plain-English)

Every crate listed in [Cargo.toml](Cargo.toml), what it does in this project, and why we chose it over alternatives.

### Runtime Dependencies (`[dependencies]`)

| Crate | Version & Key Features | What It Does in This Project | Why We Chose It Over Alternatives |
| :--- | :--- | :--- | :--- |
| **`axum`** | `0.8.9` (defaults: `json`, `tokio`, `http1`, `query`, `tracing`, etc.) | Web framework powering our HTTP API (`/health`, `/v1/endpoints`, `/v1/events`, `/v1/deliveries`). | Clean ergonomics built directly on `tokio` + `tower`, strong type-safe extractors, great performance, and minimal boilerplate compared to `actix-web` or `rocket`. |
| **`tokio`** | `1.55.0` (`rt-multi-thread`, `macros`, `signal`, `time`, `net`, `sync`, `io-util`) | Async runtime executing HTTP requests, database calls, timers, OS shutdown signals (`SIGINT`/`SIGTERM`), and background workers. | The de facto standard async runtime in Rust; required by `axum`, `reqwest`, `sqlx`, and `lapin`. Minimal features keep compile times lean vs `full`. |
| **`tower`** | `0.5.3` (`util`) | Core middleware/service trait abstraction (`Service`, `ServiceExt`) shared across Axum layers and in-memory router tests. | Native ecosystem companion to `axum`; lets us test routes directly without opening a real TCP port. |
| **`tower-http`** | `0.7.1` (`trace`, `request-id`, `limit`, `timeout`, `util`) | Ready-made HTTP middlewares: request tracing, `X-Request-Id` generation, request body size caps (`413`), and HTTP timeouts. | Battle-tested and zero-glue with `axum` (avoids hand-rolling fragile middleware). |
| **`sqlx`** | `0.8.6` (`runtime-tokio`, `tls-rustls-ring-webpki`, `postgres`, `uuid`, `chrono`, `json`, `migrate`, `derive`, `macros`) | Async PostgreSQL driver, connection pool, parameter-bound SQL queries, row mapping, and embedded SQL migrations. *(Pinned to `0.8.6` because `0.9.1` requires Rust `1.94.0+`, and current toolchain is `1.92.0`.)* | Pure async SQL with real SQL control (great for `ON CONFLICT`, `GIN` indexes, transactions) without heavy ORM magic like `diesel` or `sea-orm`. `tls-rustls-ring-webpki` avoids OpenSSL dependencies and works in minimal containers. |
| **`lapin`** | `4.13.1` (defaults: `tokio`, `rustls`) | Async RabbitMQ (AMQP 0-9-1) client used to declare exchanges/queues, publish messages with TTL + confirms, and consume jobs with manual ACKs. | Mature, Tokio-compatible AMQP client with explicit control over confirms, QoS prefetch, DLX, and manual ACKs. |
| **`futures-util`** | `0.3.34` | Helper utilities (like `StreamExt::next`) for consuming async streams from `lapin` and combining futures. | Lightweight standard utility crate in Rust async code (smaller than pulling the full `futures` umbrella crate). |
| **`reqwest`** | `0.13.5` (`default-features = false`, `json`, `rustls`, `http2`, `charset`) | Outgoing HTTP client used by the Delivery Worker to send webhook `POST` requests with strict connect/total timeouts and disabled redirects. | Ergonomic, production-proven async HTTP client built on `hyper` + `tokio`. Disabling default features and picking `rustls` avoids system OpenSSL issues in Docker. |
| **`serde`** | `1.0.230` (`derive`) | Converts Rust structs to/from structured formats via `#[derive(Serialize, Deserialize)]`. | Universal Rust standard; compile-time code generation with zero reflection overhead. |
| **`serde_json`** | `1.0.157` | Parses and serializes JSON request bodies, webhook `JSONB` payloads, queue messages, and API response envelopes. | Fast, reliable companion to `serde`. |
| **`uuid`** | `1.30.0` (`v4`, `serde`) | Generates and serializes random UUIDv4 identifiers for tenants, endpoints, events, deliveries, attempts, and request IDs. | Matches PostgreSQL's native `UUID` type directly and avoids sequential ID guessing (IDOR). |
| **`chrono`** | `0.4.46` (`serde`) | Represents UTC timestamps (`DateTime<Utc>`) for `created_at`, `updated_at`, `next_attempt_at`, and JSON serialization. | Well-integrated with `sqlx` `0.8` (`TIMESTAMPTZ`). *(Note: for future upgrades, consider evaluating `jiff` or `time`.)* |
| **`sha2`** | `0.11.3` | Pure-Rust SHA-256 hashing used to hash tenant API keys (`whk_<hex>`) before storing/looking them up in PostgreSQL. | Maintained RustCrypto standard; fast, audited, and pure Rust (no C/OpenSSL build step). |
| **`hmac`** | `0.13.0` | Computes HMAC-SHA256 signatures over `timestamp + "." + raw_payload` using each endpoint's `signing_secret`. | Official RustCrypto crate matching `sha2` cleanly with constant-time verification hooks. |
| **`hex`** | `0.4.3` | Encodes/decodes binary bytes (hashes, keys, signatures) as lowercase hexadecimal strings. | Tiny, single-purpose, zero-bloat crate. |
| **`rand`** | `0.10.5` | Cryptographically secure random generation for API keys (`whk_...`), signing secrets (`whsec_...`), and retry jitter (±15%). | Standard Rust randomness toolkit with OS CSPRNG support. |
| **`subtle`** | `2.6.1` | Constant-time equality comparisons (`ConstantTimeEq`) for verifying API key hashes and HMAC signatures without timing side-channel leaks. | Standard RustCrypto security crate—prevents attackers from guessing bytes based on comparison speed. |
| **`thiserror`** | `2.0.24` | Derive macro (`#[derive(Error)]`) for clean, typed `AppError` and domain errors that map cleanly to HTTP status codes. | Ideal for structured application/library errors where callers match on variants, unlike untyped `anyhow` (better suited for quick scripts/CLIs). |
| **`dotenvy`** | `0.15.7` | Loads local `.env` variables into the process environment during development without overwriting already-set production env vars. | Actively maintained fork of the archived `dotenv` crate. |
| **`url`** | `2.5.9` | Parses and validates webhook destination URLs (scheme, host, credentials, port) as part of SSRF protection. | WHATWG-compliant standard URL parser in Rust (avoids fragile regex checks). |
| **`tracing`** | `0.1.45` | Structured, span-aware logging macros (`info!`, `warn!`, `error!`) carrying fields like `request_id`, `event_id`, and `delivery_id`. | Far better than `log` for async services because spans track requests/jobs across `.await` points cleanly. |
| **`tracing-subscriber`** | `0.3.24` (`env-filter`, `json`, `fmt`) | Formats and filters `tracing` events into structured JSON logs controlled by `RUST_LOG`. | Official companion to `tracing`; enables machine-readable logs ready for production log aggregators. |
| **`tokio-util`** | `0.7.20` (`rt`) | Provides `CancellationToken` for coordinating clean, graceful shutdown across the Axum server and background workers. | Lightweight official Tokio utility without re-implementing shutdown channels by hand. |

### Development Dependencies (`[dev-dependencies]`)

| Crate | Version | What It Does in This Project | Why We Chose It Over Alternatives |
| :--- | :--- | :--- | :--- |
| **`wiremock`** | `0.6.5` | Spins up fast, isolated fake HTTP servers inside tests to simulate `200`, `429`, `500`, `302` redirects, slow timeouts (>5s), and verify HMAC headers. | Cleaner, faster, and safer than hitting external sites or hand-writing mock Axum servers in every test. |

---

## Project Layout

Code flows strictly in one direction:
- **HTTP requests:** `routes` → `middlewares` → `controllers` → `services` → `db` / `queue` / `domain`
- **Background jobs:** `queue/worker` → `services` → `db` / `queue` / `domain`

| Path | Responsibility |
| :--- | :--- |
| `src/lib.rs` | Thin library crate exposing modules for clean integration tests in `tests/` |
| `src/main.rs` | Binary entry point (currently stubbed; full wiring in Phase `10.2`) |
| `src/config.rs` | Typed environment configuration loading and validation |
| `src/domain/` | Pure Rust business logic with zero I/O (API keys, HMAC, retry math, SSRF guards) |
| `src/errors/` | Typed errors and HTTP JSON envelope mapping |
| `src/models/` | Shared database row structs and API request/response DTOs |
| `src/db/` | PostgreSQL pool and SQLx query repositories |
| `src/queue/` | RabbitMQ connection, topology setup, typed messages, and publisher |
| `src/queue/worker/` | Background Fan-Out and Delivery workers (never imports `routes/` or `controllers/`) |
| `src/services/` | Core workflows and database transaction orchestration |
| `src/controllers/` | HTTP request parsing and response formatting (never runs SQL directly) |
| `src/middlewares/` | Auth and `X-Request-Id` tracing middlewares |
| `src/routes/` | Route definitions attaching middlewares and controllers |

