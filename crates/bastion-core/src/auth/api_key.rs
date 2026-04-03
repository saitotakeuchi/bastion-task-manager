use argon2::{
    password_hash::{rand_core::OsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString},
    Argon2,
};
use rand::Rng;
use sha2::{Digest, Sha256};

const BASE62_CHARS: &[u8] = b"0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz";

/// Generate a new API key: `bst_` + 32 bytes encoded as base62 (~43 chars).
pub fn generate_api_key() -> String {
    let mut rng = rand::thread_rng();
    let random_bytes: Vec<u8> = (0..32).map(|_| rng.r#gen::<u8>()).collect();
    let encoded = base62_encode(&random_bytes);
    format!("bst_{}", encoded)
}

/// SHA-256 hex hash for fast O(1) lookup in the database index.
pub fn hash_key_for_lookup(key: &str) -> String {
    let mut hasher = Sha256::new();
    hasher.update(key.as_bytes());
    let result = hasher.finalize();
    hex::encode(result)
}

/// Argon2id hash for cryptographic verification of the key.
/// Returns Err if argon2 hashing fails (should not happen with valid inputs).
pub fn hash_key_for_storage(key: &str) -> Result<String, String> {
    let salt = SaltString::generate(&mut OsRng);
    let argon2 = Argon2::default();
    argon2
        .hash_password(key.as_bytes(), &salt)
        .map(|h| h.to_string())
        .map_err(|e| format!("Argon2 hashing failed: {}", e))
}

/// Verify a plaintext key against an argon2id hash.
pub fn verify_key(key: &str, hash: &str) -> bool {
    let parsed_hash = match PasswordHash::new(hash) {
        Ok(h) => h,
        Err(_) => return false,
    };
    Argon2::default()
        .verify_password(key.as_bytes(), &parsed_hash)
        .is_ok()
}

fn base62_encode(bytes: &[u8]) -> String {
    if bytes.is_empty() {
        return String::new();
    }
    // Big-integer base conversion: treat bytes as a big-endian unsigned integer
    // and convert to base62.
    let mut digits: Vec<u8> = Vec::new();
    for &byte in bytes {
        let mut carry = byte as u32;
        for d in digits.iter_mut() {
            carry += (*d as u32) * 256;
            *d = (carry % 62) as u8;
            carry /= 62;
        }
        while carry > 0 {
            digits.push((carry % 62) as u8);
            carry /= 62;
        }
    }
    // Reverse and map to characters
    digits
        .iter()
        .rev()
        .map(|&d| BASE62_CHARS[d as usize] as char)
        .collect()
}

// hex encode helper (avoid pulling in `hex` crate)
mod hex {
    pub fn encode(bytes: impl AsRef<[u8]>) -> String {
        bytes
            .as_ref()
            .iter()
            .map(|b| format!("{:02x}", b))
            .collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn generated_key_starts_with_prefix() {
        let key = generate_api_key();
        assert!(key.starts_with("bst_"), "Key should start with bst_, got: {}", key);
    }

    #[test]
    fn generated_key_reasonable_length() {
        let key = generate_api_key();
        // bst_ (4) + base62 of 32 bytes (~43 chars) = ~47
        assert!(key.len() >= 30, "Key too short: {} chars", key.len());
        assert!(key.len() <= 60, "Key too long: {} chars", key.len());
    }

    #[test]
    fn two_keys_are_different() {
        let k1 = generate_api_key();
        let k2 = generate_api_key();
        assert_ne!(k1, k2);
    }

    #[test]
    fn lookup_hash_is_deterministic() {
        let key = "bst_test_key_1234";
        let h1 = hash_key_for_lookup(key);
        let h2 = hash_key_for_lookup(key);
        assert_eq!(h1, h2);
        // SHA-256 produces 64 hex chars
        assert_eq!(h1.len(), 64);
    }

    #[test]
    fn storage_hash_is_argon2() {
        let key = generate_api_key();
        let hash = hash_key_for_storage(&key).unwrap();
        assert!(hash.starts_with("$argon2"), "Expected argon2 hash, got: {}", hash);
    }

    #[test]
    fn verify_correct_key() {
        let key = generate_api_key();
        let hash = hash_key_for_storage(&key).unwrap();
        assert!(verify_key(&key, &hash));
    }

    #[test]
    fn verify_wrong_key() {
        let key = generate_api_key();
        let hash = hash_key_for_storage(&key).unwrap();
        assert!(!verify_key("bst_wrong_key", &hash));
    }
}
