//! The gist holds only ciphertext: AES-256-GCM under a key derived from the
//! sync passphrase with PBKDF2-HMAC-SHA256. GitHub, and anyone who sees the
//! gist, learns nothing but its size.

use std::num::NonZeroU32;

use ring::aead::{AES_256_GCM, Aad, LessSafeKey, NONCE_LEN, Nonce, UnboundKey};
use ring::pbkdf2;
use ring::rand::{SecureRandom, SystemRandom};
use serde::{Deserialize, Serialize};

pub const FORMAT: &str = "snekkie-sync";
pub const VERSION: u32 = 1;
/// OWASP's 2023 figure for PBKDF2-HMAC-SHA256.
pub const ITERATIONS: u32 = 600_000;
/// More than this is refused, so a tampered file can't hang Snekkie.
const MAX_ITERATIONS: u32 = 10_000_000;
const SALT_LEN: usize = 16;
const AAD: &[u8] = b"snekkie-sync-v1";

/// What the gist file holds.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Envelope {
    pub format: String,
    pub version: u32,
    pub kdf: String,
    pub iterations: u32,
    pub salt: String,
    pub nonce: String,
    pub ciphertext: String,
}

/// A key derived once per passphrase and salt, then reused for the session.
#[derive(Clone)]
pub struct Key {
    salt: Vec<u8>,
    iterations: u32,
    bytes: [u8; 32],
}

impl std::fmt::Debug for Key {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Key(..)")
    }
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(text: &str) -> Result<Vec<u8>, String> {
    if !text.len().is_multiple_of(2) || !text.is_ascii() {
        return Err("the sync file is damaged".into());
    }
    (0..text.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&text[i..i + 2], 16).map_err(|_| "the sync file is damaged".to_string()))
        .collect()
}

pub fn random_bytes(n: usize) -> Result<Vec<u8>, String> {
    let mut bytes = vec![0; n];
    SystemRandom::new().fill(&mut bytes).map_err(|_| "no secure random numbers available".to_string())?;
    Ok(bytes)
}

/// A random 128-bit id, as hex.
pub fn random_id() -> String {
    // The system RNG failing is not recoverable anywhere else either.
    hex(&random_bytes(16).expect("system random number generator"))
}

impl Key {
    pub fn derive(passphrase: &str, salt: &[u8], iterations: u32) -> Result<Key, String> {
        let rounds = NonZeroU32::new(iterations)
            .filter(|n| n.get() <= MAX_ITERATIONS)
            .ok_or("the sync file asks for an unreasonable key strength")?;
        let mut bytes = [0; 32];
        pbkdf2::derive(pbkdf2::PBKDF2_HMAC_SHA256, rounds, salt, passphrase.as_bytes(), &mut bytes);
        Ok(Key { salt: salt.to_vec(), iterations, bytes })
    }

    /// A key with a fresh salt, for the first upload.
    pub fn new(passphrase: &str, iterations: u32) -> Result<Key, String> {
        Key::derive(passphrase, &random_bytes(SALT_LEN)?, iterations)
    }

    /// Whether this key fits `envelope` without deriving again.
    pub fn fits(&self, envelope: &Envelope) -> bool {
        envelope.iterations == self.iterations && unhex(&envelope.salt).is_ok_and(|salt| salt == self.salt)
    }

    fn aead(&self) -> LessSafeKey {
        LessSafeKey::new(UnboundKey::new(&AES_256_GCM, &self.bytes).expect("32-byte AES key"))
    }

    pub fn seal(&self, plaintext: &[u8]) -> Result<Envelope, String> {
        let nonce: [u8; NONCE_LEN] = random_bytes(NONCE_LEN)?.try_into().expect("nonce length");
        let mut data = plaintext.to_vec();
        self.aead()
            .seal_in_place_append_tag(Nonce::assume_unique_for_key(nonce), Aad::from(AAD), &mut data)
            .map_err(|_| "could not encrypt".to_string())?;
        Ok(Envelope {
            format: FORMAT.into(),
            version: VERSION,
            kdf: "pbkdf2-sha256".into(),
            iterations: self.iterations,
            salt: hex(&self.salt),
            nonce: hex(&nonce),
            ciphertext: hex(&data),
        })
    }

    pub fn open(&self, envelope: &Envelope) -> Result<Vec<u8>, String> {
        let nonce: [u8; NONCE_LEN] =
            unhex(&envelope.nonce)?.try_into().map_err(|_| "the sync file is damaged".to_string())?;
        let mut data = unhex(&envelope.ciphertext)?;
        let plain = self
            .aead()
            .open_in_place(Nonce::assume_unique_for_key(nonce), Aad::from(AAD), &mut data)
            .map_err(|_| "the sync passphrase does not match the one used before, or the sync file was changed")?;
        Ok(plain.to_vec())
    }
}

pub fn parse(text: &str) -> Result<Envelope, String> {
    let envelope: Envelope = serde_json::from_str(text).map_err(|_| "the sync gist does not hold Snekkie data")?;
    if envelope.format != FORMAT || envelope.kdf != "pbkdf2-sha256" {
        return Err("the sync gist does not hold Snekkie data".into());
    }
    if envelope.version != VERSION {
        return Err(format!("the sync data was written by a newer Snekkie (format {})", envelope.version));
    }
    Ok(envelope)
}

/// The key for `envelope`: `cached` if it fits, else derived from `passphrase`.
pub fn key_for(envelope: &Envelope, passphrase: &str, cached: Option<&Key>) -> Result<Key, String> {
    match cached.filter(|key| key.fits(envelope)) {
        Some(key) => Ok(key.clone()),
        None => Key::derive(passphrase, &unhex(&envelope.salt)?, envelope.iterations),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trips_and_refuses_the_wrong_passphrase_or_tampering() {
        let key = Key::new("correct horse", 1000).unwrap();
        let envelope = key.seal(b"saved sessions").unwrap();
        assert!(!envelope.ciphertext.contains("saved"), "{envelope:?}");
        let text = serde_json::to_string(&envelope).unwrap();
        let parsed = parse(&text).unwrap();
        let again = key_for(&parsed, "correct horse", None).unwrap();
        assert_eq!(again.open(&parsed).unwrap(), b"saved sessions");
        assert!(key.fits(&parsed), "a cached key is reused");

        let wrong = key_for(&parsed, "wrong horse", None).unwrap();
        assert!(wrong.open(&parsed).unwrap_err().contains("passphrase"));
        let mut tampered = parsed.clone();
        let flipped = if tampered.ciphertext.starts_with('0') { "1" } else { "0" };
        tampered.ciphertext.replace_range(0..1, flipped);
        assert!(key.open(&tampered).is_err());
        assert_ne!(key.seal(b"x").unwrap().nonce, key.seal(b"x").unwrap().nonce, "fresh nonce per seal");
    }

    #[test]
    fn foreign_future_and_hostile_files_are_refused() {
        assert!(parse("{}").is_err());
        assert!(parse("not json").is_err());
        let mut envelope = Key::new("p", 1000).unwrap().seal(b"x").unwrap();
        envelope.version = 2;
        assert!(parse(&serde_json::to_string(&envelope).unwrap()).unwrap_err().contains("newer"));
        envelope.version = 1;
        envelope.iterations = u32::MAX;
        assert!(key_for(&envelope, "p", None).is_err(), "no endless key derivation");
        envelope.iterations = 0;
        assert!(key_for(&envelope, "p", None).is_err());
        envelope.salt = "zz".into();
        assert!(key_for(&envelope, "p", None).is_err());
        assert_eq!(random_id().len(), 32);
    }
}
