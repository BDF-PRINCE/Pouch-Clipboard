//! Encryption for the secret vault.
//!
//! Every secret has its own password, its own random salt and its own random
//! nonce. The key is derived with Argon2id (64 MiB, 3 passes) and the payload is
//! sealed with XChaCha20-Poly1305. The secret's id and title are bound in as
//! associated data, so a tampered title or a swapped ciphertext fails to open.
//! A wrong password fails authentication; nothing about the password is stored.

use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{XChaCha20Poly1305, XNonce};
use zeroize::{Zeroize, Zeroizing};

use crate::store::{KdfParams, Secret};
use crate::util;

pub const TITLE_MAX: usize = 32;
pub const PASSWORD_MAX: usize = 16;

/// Decrypted secret content.
pub struct Plain {
    pub mime: String,
    pub data: Zeroizing<Vec<u8>>,
}

#[derive(Debug)]
pub enum CryptoError {
    WrongPassword,
    Corrupt(String),
}

impl std::fmt::Display for CryptoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            CryptoError::WrongPassword => write!(f, "Incorrect password"),
            CryptoError::Corrupt(e) => write!(f, "Secret is damaged: {e}"),
        }
    }
}

fn default_kdf() -> KdfParams {
    KdfParams {
        m_cost: 64 * 1024,
        t_cost: 3,
        p_cost: 1,
    }
}

fn derive_key(password: &str, salt: &[u8], kdf: &KdfParams) -> Result<Zeroizing<[u8; 32]>, CryptoError> {
    let params = Params::new(kdf.m_cost, kdf.t_cost, kdf.p_cost, Some(32))
        .map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    let argon = Argon2::new(Algorithm::Argon2id, Version::V0x13, params);
    let mut key = Zeroizing::new([0u8; 32]);
    argon
        .hash_password_into(password.as_bytes(), salt, key.as_mut())
        .map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    Ok(key)
}

fn aad(id: &str, title: &str) -> Vec<u8> {
    format!("pouch-secret-v1\0{id}\0{title}").into_bytes()
}

/// Encrypt `data` into a new vault secret.
pub fn seal(title: &str, password: &str, mime: &str, data: &[u8]) -> Result<Secret, CryptoError> {
    let id = util::new_id();
    let kdf = default_kdf();
    let mut salt = [0u8; 16];
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut salt).map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    getrandom::fill(&mut nonce).map_err(|e| CryptoError::Corrupt(e.to_string()))?;

    let key = derive_key(password, &salt, &kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());

    // payload = [u16 mime length][mime][data]
    let mut plain = Zeroizing::new(Vec::with_capacity(2 + mime.len() + data.len()));
    plain.extend_from_slice(&(mime.len() as u16).to_le_bytes());
    plain.extend_from_slice(mime.as_bytes());
    plain.extend_from_slice(data);

    let aad = aad(&id, title);
    let ct = cipher
        .encrypt(XNonce::from_slice(&nonce), Payload { msg: &plain, aad: &aad })
        .map_err(|_| CryptoError::Corrupt("encryption failed".into()))?;

    Ok(Secret {
        id,
        title: title.to_string(),
        created: util::now_ms(),
        kind: if mime.starts_with("image/") { "image".into() } else { "text".into() },
        kdf,
        salt: B64.encode(salt),
        nonce: B64.encode(nonce),
        ciphertext: B64.encode(ct),
        version: 1,
    })
}

/// Decrypt a vault secret with its password.
pub fn open(secret: &Secret, password: &str) -> Result<Plain, CryptoError> {
    let salt = B64.decode(&secret.salt).map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    let nonce = B64.decode(&secret.nonce).map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    let ct = B64
        .decode(&secret.ciphertext)
        .map_err(|e| CryptoError::Corrupt(e.to_string()))?;
    if nonce.len() != 24 {
        return Err(CryptoError::Corrupt("bad nonce".into()));
    }
    let key = derive_key(password, &salt, &secret.kdf)?;
    let cipher = XChaCha20Poly1305::new(key.as_ref().into());
    let aad = aad(&secret.id, &secret.title);
    let mut plain = cipher
        .decrypt(XNonce::from_slice(&nonce), Payload { msg: &ct, aad: &aad })
        .map_err(|_| CryptoError::WrongPassword)?;

    if plain.len() < 2 {
        plain.zeroize();
        return Err(CryptoError::Corrupt("payload too short".into()));
    }
    let mlen = u16::from_le_bytes([plain[0], plain[1]]) as usize;
    if plain.len() < 2 + mlen {
        plain.zeroize();
        return Err(CryptoError::Corrupt("payload truncated".into()));
    }
    let mime = String::from_utf8_lossy(&plain[2..2 + mlen]).to_string();
    let data = Zeroizing::new(plain[2 + mlen..].to_vec());
    plain.zeroize();
    Ok(Plain { mime, data })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn roundtrip_and_wrong_password() {
        let s = seal("bank pin", "hunter2", "text/plain;charset=utf-8", b"1234").unwrap();
        let p = open(&s, "hunter2").unwrap();
        assert_eq!(&p.data[..], b"1234");
        assert_eq!(p.mime, "text/plain;charset=utf-8");
        assert!(matches!(open(&s, "hunter3"), Err(CryptoError::WrongPassword)));

        // Survives a serialize / deserialize cycle (i.e. an app restart).
        let json = serde_json::to_string(&s).unwrap();
        let back: Secret = serde_json::from_str(&json).unwrap();
        assert_eq!(&open(&back, "hunter2").unwrap().data[..], b"1234");

        // Tampering with the title breaks authentication.
        let mut t = back.clone();
        t.title = "other".into();
        assert!(open(&t, "hunter2").is_err());
    }
}
