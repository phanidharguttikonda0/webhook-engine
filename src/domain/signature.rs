//! Pure signing secret handling, HMAC-SHA256 payload signing, and constant-time verification.
//!
//! Endpoint signing secrets use the format `whsec_<64 lowercase hex chars>` (256 bits of
//! entropy from the operating system CSPRNG). Unlike tenant API keys, signing secrets
//! cannot be one-way hashed because the Delivery Worker must compute HMAC-SHA256 signatures
//! over `<unix_seconds>.<raw_payload>` for every outbound webhook attempt.

use std::fmt;

use hmac::{Hmac, KeyInit, Mac};
use rand::TryRng;
use rand::rngs::SysRng;
use sha2::Sha256;
use thiserror::Error;

use crate::domain::api_key::constant_time_eq;

/// Prefix applied to all endpoint signing secrets for easy recognition.
pub const SIGNING_SECRET_PREFIX: &str = "whsec_";

/// Number of random bytes encoded into each signing secret (256 bits of entropy).
pub const SIGNING_SECRET_RANDOM_BYTES: usize = 32;

/// Length of the lowercase hexadecimal portion of a signing secret.
pub const SIGNING_SECRET_HEX_LEN: usize = SIGNING_SECRET_RANDOM_BYTES * 2;

/// Total length of a valid `whsec_<64-hex>` signing secret string.
pub const SIGNING_SECRET_TOTAL_LEN: usize = SIGNING_SECRET_PREFIX.len() + SIGNING_SECRET_HEX_LEN;

/// Length of a lowercase hexadecimal HMAC-SHA256 digest (32 bytes = 64 hex chars).
pub const SIGNATURE_HEX_LEN: usize = 64;

/// Default timestamp tolerance window (5 minutes) for replay-attack protection.
pub const DEFAULT_TOLERANCE_SECS: u64 = 300;

type HmacSha256 = Hmac<Sha256>;

/// Errors returned when generating, parsing, signing with, or verifying signing secrets.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum SignatureError {
    #[error("operating system random number generator failed")]
    EntropyUnavailable,
    #[error("signing secret must match whsec_<64 lowercase hex>")]
    InvalidSecretFormat,
    #[error("invalid HMAC key length")]
    InvalidKey,
    #[error("signature must be 64 lowercase hex characters")]
    InvalidSignatureFormat,
    #[error("webhook timestamp is outside the allowed tolerance window")]
    TimestampOutOfWindow,
    #[error("webhook signature verification failed")]
    SignatureMismatch,
}

/// Wrapper for an endpoint signing secret (`whsec_<64 lowercase hex>`).
///
/// `Debug` is redacted and `Display` is intentionally not implemented so secrets
/// cannot accidentally leak into logs, traces, or formatted error messages.
#[derive(Clone)]
pub struct SigningSecret(String);

impl SigningSecret {
    /// Generates a fresh `whsec_<64-hex>` signing secret using the OS CSPRNG.
    pub fn generate() -> Result<Self, SignatureError> {
        let mut random_bytes = [0_u8; SIGNING_SECRET_RANDOM_BYTES];
        SysRng
            .try_fill_bytes(&mut random_bytes)
            .map_err(|_| SignatureError::EntropyUnavailable)?;
        Ok(Self::from_bytes(&random_bytes))
    }

    /// Formats 32 raw bytes into a canonical `whsec_<64 lowercase hex>` signing secret.
    pub fn from_bytes(random_bytes: &[u8; SIGNING_SECRET_RANDOM_BYTES]) -> Self {
        let mut secret = String::with_capacity(SIGNING_SECRET_TOTAL_LEN);
        secret.push_str(SIGNING_SECRET_PREFIX);
        secret.push_str(&hex::encode(random_bytes));
        Self(secret)
    }

    /// Parses an existing string after validating the `whsec_<64 lowercase hex>` format.
    pub fn parse(raw: &str) -> Result<Self, SignatureError> {
        if !is_valid_signing_secret_format(raw) {
            return Err(SignatureError::InvalidSecretFormat);
        }
        Ok(Self(raw.to_owned()))
    }

    /// Exposes the raw signing secret string for persistence or HMAC computation.
    ///
    /// Never pass this return value to logs, error messages, or `GET` responses.
    pub fn expose_secret(&self) -> &str {
        &self.0
    }
}

impl fmt::Debug for SigningSecret {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("SigningSecret([REDACTED])")
    }
}

impl PartialEq for SigningSecret {
    fn eq(&self, other: &Self) -> bool {
        constant_time_eq(&self.0, &other.0)
    }
}

impl Eq for SigningSecret {}

/// Validates that `candidate` matches the exact `whsec_<64 lowercase hex>` format.
pub fn is_valid_signing_secret_format(candidate: &str) -> bool {
    if candidate.len() != SIGNING_SECRET_TOTAL_LEN {
        return false;
    }

    let Some(hex_part) = candidate.strip_prefix(SIGNING_SECRET_PREFIX) else {
        return false;
    };

    is_lowercase_hex(hex_part)
}

/// Validates that `candidate` is an exact 64-character lowercase hexadecimal digest.
pub fn is_valid_signature_hex(candidate: &str) -> bool {
    candidate.len() == SIGNATURE_HEX_LEN && is_lowercase_hex(candidate)
}

/// Builds the exact byte slice signed for webhook delivery: `<unix_seconds>.<raw_payload>`.
pub fn build_signed_payload(timestamp_secs: i64, payload: &[u8]) -> Vec<u8> {
    let timestamp_str = timestamp_secs.to_string();
    let mut signed = Vec::with_capacity(timestamp_str.len() + 1 + payload.len());
    signed.extend_from_slice(timestamp_str.as_bytes());
    signed.push(b'.');
    signed.extend_from_slice(payload);
    signed
}

/// Computes the lowercase hexadecimal HMAC-SHA256 tag for `message` using `key`.
pub fn compute_hmac_sha256_hex(key: &[u8], message: &[u8]) -> Result<String, SignatureError> {
    let mut mac = HmacSha256::new_from_slice(key).map_err(|_| SignatureError::InvalidKey)?;
    mac.update(message);
    let tag = mac.finalize().into_bytes();
    Ok(hex::encode(tag))
}

/// Signs `<timestamp_secs>.<payload>` with `secret` using HMAC-SHA256 (lowercase hex).
pub fn sign_payload(
    secret: &SigningSecret,
    timestamp_secs: i64,
    payload: &[u8],
) -> Result<String, SignatureError> {
    let signed_payload = build_signed_payload(timestamp_secs, payload);
    compute_hmac_sha256_hex(secret.expose_secret().as_bytes(), &signed_payload)
}

/// Verifies a webhook signature and timestamp freshness using constant-time comparison.
///
/// Rejects timestamps older or newer than `tolerance_secs` relative to `now_secs`
/// (preventing replay attacks and excessive future clock skew), malformed hex strings,
/// and mismatched HMAC tags.
pub fn verify_signature(
    secret: &SigningSecret,
    timestamp_secs: i64,
    payload: &[u8],
    signature_hex: &str,
    now_secs: i64,
    tolerance_secs: u64,
) -> Result<(), SignatureError> {
    if now_secs.abs_diff(timestamp_secs) > tolerance_secs {
        return Err(SignatureError::TimestampOutOfWindow);
    }

    if !is_valid_signature_hex(signature_hex) {
        return Err(SignatureError::InvalidSignatureFormat);
    }

    let expected_hex = sign_payload(secret, timestamp_secs, payload)?;
    if !constant_time_eq(&expected_hex, signature_hex) {
        return Err(SignatureError::SignatureMismatch);
    }

    Ok(())
}

fn is_lowercase_hex(input: &str) -> bool {
    input
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture_secret() -> SigningSecret {
        SigningSecret::from_bytes(&[0x1a_u8; SIGNING_SECRET_RANDOM_BYTES])
    }

    #[test]
    fn generated_secrets_are_valid_unique_and_redacted_in_debug() {
        let first = SigningSecret::generate().expect("generate first secret");
        let second = SigningSecret::generate().expect("generate second secret");

        assert!(is_valid_signing_secret_format(first.expose_secret()));
        assert!(is_valid_signing_secret_format(second.expose_secret()));
        assert_eq!(first.expose_secret().len(), SIGNING_SECRET_TOTAL_LEN);
        assert_ne!(first, second);

        let dbg = format!("{first:?}");
        assert_eq!(dbg, "SigningSecret([REDACTED])");
        assert!(!dbg.contains(SIGNING_SECRET_PREFIX));
        assert!(!dbg.contains(first.expose_secret()));
    }

    #[test]
    fn parse_validates_signing_secret_format_strictly() {
        let valid_raw = format!("whsec_{}", "0123456789abcdef".repeat(4));
        let parsed = SigningSecret::parse(&valid_raw).expect("parse valid secret");
        assert_eq!(parsed.expose_secret(), valid_raw);
        assert_eq!(parsed, SigningSecret::parse(&valid_raw).expect("re-parse"));

        for invalid in [
            format!("whk_{}", "a".repeat(64)),
            format!("whsec_{}", "A".repeat(64)),
            format!("whsec_{}", "g".repeat(64)),
            format!("whsec_{}", "a".repeat(63)),
            format!("whsec_{}", "a".repeat(65)),
            String::new(),
        ] {
            assert_eq!(
                SigningSecret::parse(&invalid),
                Err(SignatureError::InvalidSecretFormat)
            );
        }
    }

    #[test]
    fn compute_hmac_sha256_matches_rfc_4231_vector() {
        // RFC 4231 Section 4.3, Test Case 2.
        let digest = compute_hmac_sha256_hex(b"Jefe", b"what do ya want for nothing?")
            .expect("compute RFC 4231 vector");
        assert_eq!(
            digest,
            "5bdcc146bf60754e6a042426089575c75a003f089d2739839dec58b964ec3843"
        );
    }

    #[test]
    fn sign_payload_matches_known_timestamp_dot_body_vector() {
        let secret = fixture_secret();
        let timestamp = 1_735_460_000_i64;
        let payload = br#"{"order_id":42,"amount":500}"#;

        let signature = sign_payload(&secret, timestamp, payload).expect("sign payload");
        let expected_message = br#"1735460000.{"order_id":42,"amount":500}"#;
        let expected = compute_hmac_sha256_hex(secret.expose_secret().as_bytes(), expected_message)
            .expect("compute expected hmac");

        assert_eq!(signature.len(), SIGNATURE_HEX_LEN);
        assert!(is_valid_signature_hex(&signature));
        assert_eq!(signature, expected);
    }

    #[test]
    fn verify_signature_accepts_valid_and_fresh_retry_with_new_timestamp() {
        let secret = fixture_secret();
        let payload = br#"{"event":"order.paid","amount":500}"#;
        let initial_ts = 1_735_460_000_i64;
        let sig_initial = sign_payload(&secret, initial_ts, payload).expect("sign initial");

        assert_eq!(
            verify_signature(
                &secret,
                initial_ts,
                payload,
                &sig_initial,
                initial_ts,
                DEFAULT_TOLERANCE_SECS
            ),
            Ok(())
        );

        // Retry arriving 2 hours later succeeds because the worker signs with a fresh timestamp.
        let retry_ts = initial_ts + 7_200;
        let sig_retry = sign_payload(&secret, retry_ts, payload).expect("sign retry");
        assert_ne!(sig_initial, sig_retry);
        assert_eq!(
            verify_signature(
                &secret,
                retry_ts,
                payload,
                &sig_retry,
                retry_ts,
                DEFAULT_TOLERANCE_SECS
            ),
            Ok(())
        );
    }

    #[test]
    fn verify_signature_rejects_tampered_payload_timestamp_or_secret() {
        let secret = fixture_secret();
        let other_secret = SigningSecret::from_bytes(&[0x2b_u8; SIGNING_SECRET_RANDOM_BYTES]);
        let timestamp = 1_735_460_000_i64;
        let payload = br#"{"amount":500}"#;
        let sig = sign_payload(&secret, timestamp, payload).expect("sign payload");

        // Body modified (even a single digit or extra space).
        assert_eq!(
            verify_signature(
                &secret,
                timestamp,
                br#"{"amount":999999}"#,
                &sig,
                timestamp,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::SignatureMismatch)
        );
        assert_eq!(
            verify_signature(
                &secret,
                timestamp,
                br#"{ "amount": 500 }"#,
                &sig,
                timestamp,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::SignatureMismatch)
        );

        // Attacker swaps in a fresh timestamp inside the tolerance window.
        assert_eq!(
            verify_signature(
                &secret,
                timestamp + 10,
                payload,
                &sig,
                timestamp + 10,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::SignatureMismatch)
        );

        // Receiver holds a different signing secret.
        assert_eq!(
            verify_signature(
                &other_secret,
                timestamp,
                payload,
                &sig,
                timestamp,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::SignatureMismatch)
        );
    }

    #[test]
    fn verify_signature_enforces_timestamp_tolerance_without_overflow() {
        let secret = fixture_secret();
        let payload = br#"{"ok":true}"#;
        let ts = 1_735_460_000_i64;
        let sig = sign_payload(&secret, ts, payload).expect("sign payload");

        // Exact past and future boundaries are allowed.
        assert_eq!(
            verify_signature(
                &secret,
                ts,
                payload,
                &sig,
                ts + DEFAULT_TOLERANCE_SECS as i64,
                DEFAULT_TOLERANCE_SECS
            ),
            Ok(())
        );
        assert_eq!(
            verify_signature(
                &secret,
                ts,
                payload,
                &sig,
                ts - DEFAULT_TOLERANCE_SECS as i64,
                DEFAULT_TOLERANCE_SECS
            ),
            Ok(())
        );

        // One second past either boundary is rejected.
        assert_eq!(
            verify_signature(
                &secret,
                ts,
                payload,
                &sig,
                ts + DEFAULT_TOLERANCE_SECS as i64 + 1,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::TimestampOutOfWindow)
        );
        assert_eq!(
            verify_signature(
                &secret,
                ts,
                payload,
                &sig,
                ts - DEFAULT_TOLERANCE_SECS as i64 - 1,
                DEFAULT_TOLERANCE_SECS
            ),
            Err(SignatureError::TimestampOutOfWindow)
        );

        // Extreme timestamps do not overflow or panic.
        assert_eq!(
            verify_signature(&secret, i64::MIN, payload, &sig, ts, DEFAULT_TOLERANCE_SECS),
            Err(SignatureError::TimestampOutOfWindow)
        );
        assert_eq!(
            verify_signature(&secret, i64::MAX, payload, &sig, ts, DEFAULT_TOLERANCE_SECS),
            Err(SignatureError::TimestampOutOfWindow)
        );
    }

    #[test]
    fn verify_signature_rejects_malformed_hex_signatures() {
        let secret = fixture_secret();
        let payload = br#"{"ok":true}"#;
        let ts = 1_735_460_000_i64;
        let valid_sig = sign_payload(&secret, ts, payload).expect("sign payload");
        let uppercase_sig = valid_sig.to_ascii_uppercase();

        for bad in [
            uppercase_sig.as_str(),
            "not-hex",
            "",
            &valid_sig[..SIGNATURE_HEX_LEN - 1],
            &format!("{valid_sig}0"),
        ] {
            assert_eq!(
                verify_signature(&secret, ts, payload, bad, ts, DEFAULT_TOLERANCE_SECS),
                Err(SignatureError::InvalidSignatureFormat)
            );
        }
    }
}
