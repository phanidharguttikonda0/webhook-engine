//! Pure API key generation, SHA-256 hashing, format validation, and constant-time equality.
//!
//! Raw API keys use the format `whk_<64 lowercase hex chars>` (256 bits of entropy from
//! the operating system CSPRNG). Only the one-way SHA-256 hex digest is persisted in
//! PostgreSQL so raw keys can never be recovered after initial provisioning.

use rand::TryRng;
use rand::rngs::SysRng;
use sha2::{Digest, Sha256};
use subtle::ConstantTimeEq;
use thiserror::Error;

/// Prefix applied to all tenant API keys for easy human and secret-scanner recognition.
pub const API_KEY_PREFIX: &str = "whk_";

/// Number of random bytes encoded into each API key (256 bits of entropy).
pub const API_KEY_RANDOM_BYTES: usize = 32;

/// Length of the lowercase hexadecimal portion of an API key.
pub const API_KEY_HEX_LEN: usize = API_KEY_RANDOM_BYTES * 2;

/// Total length of a valid `whk_<64-hex>` API key string.
pub const API_KEY_TOTAL_LEN: usize = API_KEY_PREFIX.len() + API_KEY_HEX_LEN;

/// Errors returned when generating an API key.
#[derive(Debug, Error, PartialEq, Eq)]
pub enum ApiKeyError {
    #[error("operating system random number generator failed")]
    EntropyUnavailable,
}

/// Generates a fresh `whk_<64-hex>` API key using the OS CSPRNG.
pub fn generate_api_key() -> Result<String, ApiKeyError> {
    let mut random_bytes = [0_u8; API_KEY_RANDOM_BYTES];
    SysRng
        .try_fill_bytes(&mut random_bytes)
        .map_err(|_| ApiKeyError::EntropyUnavailable)?;
    Ok(format_api_key(&random_bytes))
}

/// Formats 32 raw bytes into the canonical `whk_<64 lowercase hex>` API key string.
pub fn format_api_key(random_bytes: &[u8; API_KEY_RANDOM_BYTES]) -> String {
    let mut key = String::with_capacity(API_KEY_TOTAL_LEN);
    key.push_str(API_KEY_PREFIX);
    key.push_str(&hex::encode(random_bytes));
    key
}

/// Computes the deterministic lowercase SHA-256 hex digest of a raw API key.
pub fn hash_api_key(raw_key: &str) -> String {
    let digest = Sha256::digest(raw_key.as_bytes());
    hex::encode(digest)
}

/// Validates that `candidate` matches the exact `whk_<64 lowercase hex>` format.
pub fn is_valid_api_key_format(candidate: &str) -> bool {
    if candidate.len() != API_KEY_TOTAL_LEN {
        return false;
    }

    let Some(hex_part) = candidate.strip_prefix(API_KEY_PREFIX) else {
        return false;
    };

    hex_part
        .bytes()
        .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

/// Compares two strings in constant time to reduce timing side-channel risk.
pub fn constant_time_eq(left: &str, right: &str) -> bool {
    left.as_bytes().ct_eq(right.as_bytes()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_keys_have_valid_format_and_are_unique() {
        let first = generate_api_key().expect("generate first key");
        let second = generate_api_key().expect("generate second key");

        assert!(is_valid_api_key_format(&first));
        assert!(is_valid_api_key_format(&second));
        assert_eq!(first.len(), API_KEY_TOTAL_LEN);
        assert_ne!(first, second);
    }

    #[test]
    fn format_api_key_is_deterministic_lowercase_hex() {
        let bytes = [0x0a_u8; API_KEY_RANDOM_BYTES];
        let key = format_api_key(&bytes);

        assert_eq!(key, format!("whk_{}", "0a".repeat(API_KEY_RANDOM_BYTES)));
        assert!(is_valid_api_key_format(&key));
    }

    #[test]
    fn hash_api_key_matches_known_sha256_vector() {
        // NIST SHA-256 test vector for "abc".
        assert_eq!(
            hash_api_key("abc"),
            "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad"
        );
        assert_eq!(hash_api_key("abc").len(), 64);
        assert_ne!(hash_api_key("abc"), hash_api_key("abd"));
    }

    #[test]
    fn validates_key_format_strictly() {
        let valid = format!("whk_{}", "a1b2c3d4".repeat(8));
        assert!(is_valid_api_key_format(&valid));

        // Wrong prefix, uppercase hex, non-hex char, short, long, empty.
        assert!(!is_valid_api_key_format(&format!(
            "whsec_{}",
            "a".repeat(64)
        )));
        assert!(!is_valid_api_key_format(&format!("whk_{}", "A".repeat(64))));
        assert!(!is_valid_api_key_format(&format!("whk_{}", "g".repeat(64))));
        assert!(!is_valid_api_key_format(&format!("whk_{}", "a".repeat(63))));
        assert!(!is_valid_api_key_format(&format!("whk_{}", "a".repeat(65))));
        assert!(!is_valid_api_key_format(""));
    }

    #[test]
    fn constant_time_eq_checks_exact_equality() {
        let hash_a = hash_api_key("whk_example_a");
        let hash_b = hash_api_key("whk_example_b");

        assert!(constant_time_eq(&hash_a, &hash_a));
        assert!(!constant_time_eq(&hash_a, &hash_b));
        assert!(!constant_time_eq(&hash_a, "short"));
    }
}

