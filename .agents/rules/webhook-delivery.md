---
trigger: model_decision
description: "Apply when implementing or modifying webhook delivery, HTTP dispatching, HMAC signing, retries, backoff, dead-letter queues, or SSRF protection."
---
# Webhook Delivery & Security Rules

1. **Signing:** Sign outbound payloads using HMAC-SHA256 with a timestamp header to prevent replay attacks; verify signatures using constant-time comparison.
2. **Timeouts:** Every outbound HTTP client must enforce explicit connect and total request timeouts—never rely on infinite default timeouts.
3. **Retries & Backoff:** Use bounded exponential backoff with jitter. Retry on network failures, HTTP 408, HTTP 429, and 5xx responses; do not retry non-transient 4xx errors (except 408/429).
4. **Idempotency:** Attach a unique delivery/event ID header to every attempt so consumers can deduplicate retries.
5. **SSRF Guard:** Validate target webhook URLs to block private/loopback IP ranges (e.g., `127.0.0.0/8`, `10.0.0.0/8`, `169.254.169.254`) in non-test environments.