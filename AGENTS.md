# Rust Webhook Engine — Project Rules

- Read ARCHITECTURE.md before planning any feature to match the exact tables, flows, and API contracts.

- Read PROGRESS.md at the start of each session and update it after completing a slice.

## Goal & Collaboration Style
- This is a learning-focused, production-style Webhook Delivery Engine written in Rust.
- Before introducing major architectural patterns or new crates, briefly explain the trade-off and wait for approval.
- Keep changes minimal and scoped strictly to the requested task; do not refactor unrelated modules.

## Tech Stack (Update as modules are added)
- Language: Rust (Edition 2025 / stable)
- HTTP / Async: [e.g., Axum + Tokio]
- Storage / Queue: [e.g., PostgreSQL + Redis]

## Mandatory Rust Invariants
- Never use `.unwrap()` or `.expect()` in non-test production code; propagate errors cleanly using `Result` and typed errors.
- Never log secrets, HMAC signing keys, raw `.env` values, or sensitive webhook payload headers.
- Prefer idiomatic ownership and borrowing over unnecessary `.clone()` calls unless justified for concurrency.

## Verification Commands
Run these after code edits before claiming a task is complete:
- `cargo fmt --check`
- `cargo clippy --all-targets -- -D warnings`
- `cargo test`
- Make Sure inform, what happend for these commands a strong summary.

## Folder Structure ( Follow strict Folder structure)
- src/domain/ -> pure bussiness logic with zero I/O like HMAC signing, backoff + jitter math, api key generation type of things will be written over there.

- src/errors/ -> all our custom errors will be written over there.

- src/models/ -> shared domain structs & DTO's will be over here like request models, response models, db models etc.

- src/services/ -> our bussiness logic and database transaction logic actually takes place over here.

- src/routes/ -> all our routes will be defined over here.

- src/db/ -> all our database connection and query code will be over here.

- src/middlewares/ -> all our middlewares will be defined over here like auth middleware, logging middleware etc.

- src/controllers/ -> all our http request and responses handled over here.

- src/queue/ -> all our queue related logic will be over here.

- src/queue/worker/ -> all our queue worker logic will be over here.

- src/config.rs -> all our application configurations will be over here.

- src/main.rs - is our starting point

- Controllers never run SQL queries directly; src/domain/ must stay pure Rust with zero I/O; src/queue/worker/ never imports from src/routes/ or src/controllers/.