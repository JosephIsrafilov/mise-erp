//! Django-compatible PBKDF2-SHA256 password hashing and constant-time verification.
//! Format: `pbkdf2_sha256$<iterations>$<salt>$<base64(digest)>`

use base64::{engine::general_purpose::STANDARD, Engine as _};
use hmac::Hmac;
use pbkdf2::pbkdf2;
use rand::distributions::Alphanumeric;
use rand::Rng;
use sha2::Sha256;
use subtle::ConstantTimeEq;

const DEFAULT_ITERATIONS: u32 = 1_000_000;
/// Iterations for short 4-6 digit staff PINs protected by device pairing + 5-attempt/60s lockout.
const PIN_ITERATIONS: u32 = 10_000;

pub fn hash_password_django_pbkdf2(password: &str) -> anyhow::Result<String> {
    hash_password_with_iterations(password, DEFAULT_ITERATIONS)
}

pub fn hash_pin_pbkdf2(pin: &str) -> anyhow::Result<String> {
    hash_password_with_iterations(pin, PIN_ITERATIONS)
}

pub fn hash_password_with_iterations(password: &str, iterations: u32) -> anyhow::Result<String> {
    let salt: String = rand::thread_rng()
        .sample_iter(&Alphanumeric)
        .take(22)
        .map(char::from)
        .collect();
    let mut dk = [0u8; 32];
    pbkdf2::<Hmac<Sha256>>(password.as_bytes(), salt.as_bytes(), iterations, &mut dk)
        .map_err(|e| anyhow::anyhow!("pbkdf2 error: {e}"))?;
    let b64 = STANDARD.encode(dk);
    Ok(format!("pbkdf2_sha256${iterations}${salt}${b64}"))
}

pub fn verify_password_django(password: &str, encoded: &str) -> bool {
    let parts: Vec<&str> = encoded.split('$').collect();
    if parts.len() != 4 || parts[0] != "pbkdf2_sha256" {
        return false;
    }
    let Ok(iterations) = parts[1].parse::<u32>() else {
        return false;
    };
    if iterations == 0 {
        return false;
    }
    let salt = parts[2];
    let Ok(expected) = STANDARD.decode(parts[3]) else {
        return false;
    };
    let mut actual = vec![0u8; expected.len()];
    if pbkdf2::<Hmac<Sha256>>(
        password.as_bytes(),
        salt.as_bytes(),
        iterations,
        &mut actual,
    )
    .is_err()
    {
        return false;
    }
    bool::from(actual.ct_eq(&expected))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_password() {
        let encoded = hash_password_with_iterations("S3cure!Pass", 10_000).unwrap();
        assert!(encoded.starts_with("pbkdf2_sha256$10000$"));
        assert!(verify_password_django("S3cure!Pass", &encoded));
        assert!(!verify_password_django("WrongPass", &encoded));
        assert!(!verify_password_django("S3cure!Pass", "argon2$invalid"));
        let pin_encoded = hash_pin_pbkdf2("1111").unwrap();
        assert!(pin_encoded.starts_with("pbkdf2_sha256$10000$"));
        assert!(verify_password_django("1111", &pin_encoded));
        assert!(!verify_password_django("0000", &pin_encoded));
    }
}
