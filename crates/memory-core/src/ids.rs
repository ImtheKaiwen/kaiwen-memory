//! Opaque identifiers, secure random tokens, hashing and constant-time comparison.

use sha2::{Digest, Sha256};

/// `bytes` random bytes from the operating system, hex-encoded.
pub fn random_hex(bytes: usize) -> String {
    let mut buf = vec![0u8; bytes];
    getrandom::fill(&mut buf).expect("operating system randomness is unavailable");
    hex(&buf)
}

pub fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

/// `prefix_` + 128 random bits. Identifiers are opaque and unguessable.
pub fn new_id(prefix: &str) -> String {
    format!("{prefix}_{}", random_hex(16))
}

/// A bearer token: `kwn_` + 256 random bits. Only its SHA-256 is ever stored.
pub fn new_token() -> String {
    format!("kwn_{}", random_hex(32))
}

pub fn sha256_hex(data: &[u8]) -> String {
    hex(&Sha256::digest(data))
}

pub fn token_hash(token: &str) -> String {
    sha256_hex(token.as_bytes())
}

/// Identifier syntax accepted from clients: `prefix_hex...` (letters, digits, `_`, `-`; bounded).
pub fn is_valid_id(s: &str) -> bool {
    !s.is_empty()
        && s.len() <= 80
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Constant-time equality for secrets of equal length (unequal lengths return false).
pub fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    a.iter().zip(b).fold(0u8, |acc, (x, y)| acc | (x ^ y)) == 0
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn ids_are_unique_opaque_and_valid() {
        let a = new_id("mem");
        let b = new_id("mem");
        assert_ne!(a, b);
        assert!(a.starts_with("mem_") && a.len() == 36 && is_valid_id(&a));
        assert!(new_token().starts_with("kwn_") && new_token().len() == 68);
        assert!(
            !is_valid_id("")
                && !is_valid_id("a b")
                && !is_valid_id("../x")
                && !is_valid_id(&"x".repeat(81))
        );
    }
    #[test]
    fn constant_time_comparison() {
        assert!(ct_eq(b"abc", b"abc") && !ct_eq(b"abc", b"abd") && !ct_eq(b"abc", b"ab"));
        assert_eq!(token_hash("x").len(), 64);
    }
}
