//! Pure retry classification, exponential backoff + injectable jitter math, and retry tier indexing.
//!
//! Each delivery cycle allows 1 initial attempt plus up to 6 retries (7 total attempts).
//! After incrementing `attempt_count` on a transient failure:
//! - `1..=6` schedules retry tier `attempt_count` (`deliveries.retry.{1..=6}`).
//! - `7` (or higher) ends the cycle in `DEAD`.

use std::time::Duration;

use thiserror::Error;

/// Maximum number of automatic retries after the initial attempt fails.
pub const MAX_RETRIES: u32 = 6;

/// Total attempts allowed in one delivery cycle (1 initial + `MAX_RETRIES`).
pub const MAX_ATTEMPTS_PER_CYCLE: u32 = MAX_RETRIES + 1;

/// Default production backoff base in seconds (`2m -> 4m -> 8m -> 16m -> 32m -> 64m`).
pub const DEFAULT_RETRY_BASE_SECONDS: u64 = 120;

/// Maximum relative jitter applied in either direction (±15%).
pub const JITTER_FRACTION: f64 = 0.15;

/// High-level outcome category derived from an HTTP status code.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeliveryOutcome {
    Success,
    Retry,
    Dead,
}

/// Errors returned when validating inputs or computing retry delays.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum RetryError {
    #[error("retry base seconds must be greater than zero")]
    InvalidBaseSeconds,
    #[error("attempt count must be between 1 and {MAX_RETRIES} to schedule a retry")]
    InvalidRetryAttempt(u32),
    #[error("jitter ratio must be finite and within -1.0..=1.0")]
    InvalidJitterRatio,
    #[error("computed retry delay overflowed supported range")]
    DelayOverflow,
}

/// Returns `true` if an HTTP status code represents a transient failure worth retrying.
///
/// Retries `408` (Request Timeout), `429` (Too Many Requests), and all `5xx` responses.
/// Non-transient `4xx` responses and unfollowed `3xx` redirects are not retried.
pub fn is_retryable_status(status: u16) -> bool {
    matches!(status, 408 | 429 | 500..=599)
}

/// Classifies an HTTP status code into `Success`, `Retry`, or `Dead`.
pub fn classify_http_status(status: u16) -> DeliveryOutcome {
    match status {
        200..=299 => DeliveryOutcome::Success,
        s if is_retryable_status(s) => DeliveryOutcome::Retry,
        _ => DeliveryOutcome::Dead,
    }
}

/// Maps the post-failure `attempt_count` to a retry queue tier (`1..=6`).
///
/// Returns `None` for `0` (invalid post-failure count) or `>= 7` (retry budget exhausted).
pub fn next_retry_tier(attempt_count_after_failure: u32) -> Option<u8> {
    if (1..=MAX_RETRIES).contains(&attempt_count_after_failure) {
        u8::try_from(attempt_count_after_failure).ok()
    } else {
        None
    }
}

/// Computes the un-jittered exponential backoff delay: `base_seconds * 2^(attempt_count - 1)`.
pub fn base_retry_delay(base_seconds: u64, attempt_count: u32) -> Result<Duration, RetryError> {
    if base_seconds == 0 {
        return Err(RetryError::InvalidBaseSeconds);
    }

    if !(1..=MAX_RETRIES).contains(&attempt_count) {
        return Err(RetryError::InvalidRetryAttempt(attempt_count));
    }

    let multiplier = 1_u64
        .checked_shl(attempt_count - 1)
        .ok_or(RetryError::DelayOverflow)?;
    let delay_secs = base_seconds
        .checked_mul(multiplier)
        .ok_or(RetryError::DelayOverflow)?;

    Ok(Duration::from_secs(delay_secs))
}

/// Computes exponential backoff with injectable ±15% jitter (millisecond precision).
///
/// `jitter_ratio` must be finite and within `-1.0..=1.0`:
/// - `-1.0` applies `-15%` (`0.85x` base delay)
/// - `0.0` applies no jitter (`1.00x` base delay)
/// - `+1.0` applies `+15%` (`1.15x` base delay)
pub fn compute_retry_delay(
    base_seconds: u64,
    attempt_count: u32,
    jitter_ratio: f64,
) -> Result<Duration, RetryError> {
    if !jitter_ratio.is_finite() || !(-1.0..=1.0).contains(&jitter_ratio) {
        return Err(RetryError::InvalidJitterRatio);
    }

    let base_delay = base_retry_delay(base_seconds, attempt_count)?;
    let base_ms = u64::try_from(base_delay.as_millis()).map_err(|_| RetryError::DelayOverflow)?;
    let factor = 1.0 + (jitter_ratio * JITTER_FRACTION);
    let jittered_ms = (base_ms as f64 * factor).round();

    if !jittered_ms.is_finite() || jittered_ms < 0.0 || jittered_ms >= (u64::MAX as f64) {
        return Err(RetryError::DelayOverflow);
    }

    Ok(Duration::from_millis(jittered_ms as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn constants_match_cycle_budget() {
        assert_eq!(MAX_RETRIES, 6);
        assert_eq!(MAX_ATTEMPTS_PER_CYCLE, 7);
        assert_eq!(DEFAULT_RETRY_BASE_SECONDS, 120);
    }

    #[test]
    fn is_retryable_status_matches_policy() {
        for retryable in [408, 429, 500, 502, 503, 504, 599] {
            assert!(
                is_retryable_status(retryable),
                "expected {retryable} to be retryable"
            );
        }

        for non_retryable in [
            100, 200, 201, 204, 299, 301, 302, 307, 400, 401, 403, 404, 405, 409, 410, 413, 422,
            499,
        ] {
            assert!(
                !is_retryable_status(non_retryable),
                "expected {non_retryable} not to be retryable"
            );
        }
    }

    #[test]
    fn classify_http_status_maps_all_categories() {
        assert_eq!(classify_http_status(200), DeliveryOutcome::Success);
        assert_eq!(classify_http_status(204), DeliveryOutcome::Success);
        assert_eq!(classify_http_status(299), DeliveryOutcome::Success);

        assert_eq!(classify_http_status(408), DeliveryOutcome::Retry);
        assert_eq!(classify_http_status(429), DeliveryOutcome::Retry);
        assert_eq!(classify_http_status(500), DeliveryOutcome::Retry);
        assert_eq!(classify_http_status(503), DeliveryOutcome::Retry);

        assert_eq!(classify_http_status(302), DeliveryOutcome::Dead);
        assert_eq!(classify_http_status(400), DeliveryOutcome::Dead);
        assert_eq!(classify_http_status(401), DeliveryOutcome::Dead);
        assert_eq!(classify_http_status(403), DeliveryOutcome::Dead);
        assert_eq!(classify_http_status(404), DeliveryOutcome::Dead);
        assert_eq!(classify_http_status(422), DeliveryOutcome::Dead);
    }

    #[test]
    fn next_retry_tier_maps_one_through_six_only() {
        assert_eq!(next_retry_tier(0), None);
        for attempt in 1..=MAX_RETRIES {
            assert_eq!(next_retry_tier(attempt), Some(attempt as u8));
        }
        assert_eq!(next_retry_tier(MAX_ATTEMPTS_PER_CYCLE), None);
        assert_eq!(next_retry_tier(100), None);
    }

    #[test]
    fn base_retry_delay_matches_prod_and_test_schedules() {
        // Production schedule: 2m -> 4m -> 8m -> 16m -> 32m -> 64m (126m total).
        let prod_expected = [120, 240, 480, 960, 1_920, 3_840];
        let mut prod_total = 0_u64;
        for (idx, expected_secs) in prod_expected.iter().enumerate() {
            let attempt = (idx + 1) as u32;
            let delay = base_retry_delay(DEFAULT_RETRY_BASE_SECONDS, attempt).expect("prod delay");
            assert_eq!(delay, Duration::from_secs(*expected_secs));
            prod_total += delay.as_secs();
        }
        assert_eq!(prod_total, 7_560);

        // Test schedule: 1s -> 2s -> 4s -> 8s -> 16s -> 32s.
        let test_expected = [1, 2, 4, 8, 16, 32];
        for (idx, expected_secs) in test_expected.iter().enumerate() {
            let attempt = (idx + 1) as u32;
            let delay = base_retry_delay(1, attempt).expect("test delay");
            assert_eq!(delay, Duration::from_secs(*expected_secs));
        }
    }

    #[test]
    fn compute_retry_delay_applies_injectable_plus_minus_15_percent_jitter() {
        // Prod retry #1 (120s base): 102s ..= 138s.
        assert_eq!(
            compute_retry_delay(DEFAULT_RETRY_BASE_SECONDS, 1, -1.0).expect("min jitter"),
            Duration::from_secs(102)
        );
        assert_eq!(
            compute_retry_delay(DEFAULT_RETRY_BASE_SECONDS, 1, 0.0).expect("zero jitter"),
            Duration::from_secs(120)
        );
        assert_eq!(
            compute_retry_delay(DEFAULT_RETRY_BASE_SECONDS, 1, 1.0).expect("max jitter"),
            Duration::from_secs(138)
        );

        // Test retry #1 (1s base): 850ms ..= 1150ms (sub-second precision preserved).
        assert_eq!(
            compute_retry_delay(1, 1, -1.0).expect("min test jitter"),
            Duration::from_millis(850)
        );
        assert_eq!(
            compute_retry_delay(1, 1, 0.5).expect("half positive jitter"),
            Duration::from_millis(1_075)
        );
        assert_eq!(
            compute_retry_delay(1, 1, 1.0).expect("max test jitter"),
            Duration::from_millis(1_150)
        );
    }

    #[test]
    fn delay_helpers_reject_invalid_inputs_and_overflow() {
        assert_eq!(base_retry_delay(0, 1), Err(RetryError::InvalidBaseSeconds));
        assert_eq!(
            base_retry_delay(120, 0),
            Err(RetryError::InvalidRetryAttempt(0))
        );
        assert_eq!(
            base_retry_delay(120, 7),
            Err(RetryError::InvalidRetryAttempt(7))
        );
        assert_eq!(
            base_retry_delay(u64::MAX, 2),
            Err(RetryError::DelayOverflow)
        );

        // Valid secs multiplier, but converting to millis overflows u64.
        assert_eq!(
            compute_retry_delay(u64::MAX / 2, 1, 0.0),
            Err(RetryError::DelayOverflow)
        );

        for bad_jitter in [-1.01, 1.01, f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            assert_eq!(
                compute_retry_delay(120, 1, bad_jitter),
                Err(RetryError::InvalidJitterRatio)
            );
        }
    }
}

