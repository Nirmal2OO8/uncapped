use aes_gcm::{
    aead::{Aead, KeyInit},
    Aes256Gcm, Nonce,
};
use argon2::{
    password_hash::{
        rand_core::OsRng as HashOsRng, PasswordHash, PasswordHasher, PasswordVerifier, SaltString,
    },
    Algorithm, Argon2, Params, Version,
};
use rand::{rngs::OsRng, RngCore};

pub struct EncryptedBody {
    pub ciphertext: Vec<u8>,
    pub salt: Vec<u8>,
    pub nonce: Vec<u8>,
}

pub fn encrypt_body(body: &str, password: &str) -> Result<EncryptedBody, String> {
    if password.is_empty() {
        return Err("password cannot be empty".to_string());
    }

    let mut salt = vec![0_u8; 16];
    let mut nonce = vec![0_u8; 12];
    let mut random = OsRng;
    random
        .try_fill_bytes(&mut salt)
        .map_err(|error| format!("could not generate encryption salt: {error}"))?;
    random
        .try_fill_bytes(&mut nonce)
        .map_err(|error| format!("could not generate encryption nonce: {error}"))?;

    let key = derive_key(password, &salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize note encryption".to_string())?;
    let ciphertext = cipher
        .encrypt(Nonce::from_slice(&nonce), body.as_ref())
        .map_err(|_| "could not encrypt note body".to_string())?;

    Ok(EncryptedBody {
        ciphertext,
        salt,
        nonce,
    })
}

pub fn decrypt_body(
    ciphertext: &[u8],
    salt: &[u8],
    nonce: &[u8],
    password: &str,
) -> Result<String, String> {
    if password.is_empty() {
        return Err("password cannot be empty".to_string());
    }
    if salt.len() != 16 || nonce.len() != 12 {
        return Err("invalid encryption metadata".to_string());
    }

    let key = derive_key(password, salt)?;
    let cipher = Aes256Gcm::new_from_slice(&key)
        .map_err(|_| "could not initialize note decryption".to_string())?;
    let plaintext = cipher
        .decrypt(Nonce::from_slice(nonce), ciphertext)
        .map_err(|_| "incorrect password or corrupted encrypted data".to_string())?;

    String::from_utf8(plaintext).map_err(|_| "decrypted note is not valid UTF-8".to_string())
}

pub fn hash_app_pin(pin: &str) -> Result<String, String> {
    if pin.len() < 4 || !pin.chars().all(|character| character.is_ascii_digit()) {
        return Err("app PIN must contain at least 4 digits".to_string());
    }
    let salt = SaltString::generate(&mut HashOsRng);
    let hash = Argon2::default()
        .hash_password(pin.as_bytes(), &salt)
        .map_err(|error| format!("could not hash app PIN: {error}"))?;
    Ok(hash.to_string())
}

pub fn verify_app_pin(pin: &str, hash: &str) -> Result<(), String> {
    let parsed = PasswordHash::new(hash).map_err(|_| "stored app PIN is invalid".to_string())?;
    Argon2::default()
        .verify_password(pin.as_bytes(), &parsed)
        .map_err(|_| "incorrect app PIN".to_string())
}

fn derive_key(password: &str, salt: &[u8]) -> Result<[u8; 32], String> {
    let params = Params::new(19 * 1024, 2, 1, Some(32))
        .map_err(|error| format!("invalid password key configuration: {error}"))?;
    let argon2 = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = [0_u8; 32];
    argon2
        .hash_password_into(password.as_bytes(), salt, &mut key)
        .map_err(|error| format!("could not derive encryption key: {error}"))?;
    Ok(key)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encrypted_body_round_trip() {
        let encrypted = encrypt_body("private note", "correct horse").unwrap();
        let decrypted = decrypt_body(
            &encrypted.ciphertext,
            &encrypted.salt,
            &encrypted.nonce,
            "correct horse",
        )
        .unwrap();
        assert_eq!(decrypted, "private note");
    }

    #[test]
    fn app_pin_hash_verifies() {
        let hash = hash_app_pin("1234").unwrap();
        verify_app_pin("1234", &hash).unwrap();
        assert!(verify_app_pin("9999", &hash).is_err());
        assert!(hash_app_pin("12").is_err());
    }

    #[test]
    fn wrong_password_is_rejected() {
        let encrypted = encrypt_body("private note", "correct horse").unwrap();
        assert!(decrypt_body(
            &encrypted.ciphertext,
            &encrypted.salt,
            &encrypted.nonce,
            "wrong password",
        )
        .is_err());
    }
}
