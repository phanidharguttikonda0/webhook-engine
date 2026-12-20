---
trigger: glob
globs: "tests/**/*.rs, **/*test*.rs"
description: "Apply when writing or updating Rust unit or integration tests."
---
# Rust Testing Rules

1. Never make real external internet requests in tests; use a local mock HTTP server (e.g., `wiremock` or a local Axum test listener).
2. Always test both the happy path and failure modes: timeouts, 500 responses, 4xx non-retryable responses, and malformed payloads.
3. Keep tests isolated so `cargo test` passes deterministically when run in parallel.