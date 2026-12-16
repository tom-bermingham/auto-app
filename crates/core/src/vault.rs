use crate::error::{CoreError, CoreResult};
use chacha20poly1305::{
    aead::{Aead, KeyInit},
    XChaCha20Poly1305, XNonce,
};
use parking_lot::RwLock;
use rand::RngCore;
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

#[derive(Clone)]
pub struct Vault {
    key: [u8; 32],
    key_version: i64,
}

impl Vault {
    /// Load or generate a 32-byte XChaCha20-Poly1305 master key.
    /// Precedence: explicit hex key -> explicit key file -> <data_dir>/master.key (auto-created 0600).
    pub fn open(
        data_dir: &Path,
        key_hex: Option<&str>,
        key_file: Option<&Path>,
    ) -> CoreResult<Self> {
        if let Some(hex_str) = key_hex {
            let bytes = hex::decode(hex_str.trim())
                .map_err(|e| CoreError::Vault(format!("invalid AUTO_MASTER_KEY hex: {e}")))?;
            let key: [u8; 32] = bytes
                .try_into()
                .map_err(|_| CoreError::Vault("AUTO_MASTER_KEY must be 32 bytes (64 hex chars)".into()))?;
            return Ok(Self { key, key_version: 1 });
        }

        let path = key_file
            .map(|p| p.to_path_buf())
            .unwrap_or_else(|| data_dir.join("master.key"));

        if path.exists() {
            let content = fs::read_to_string(&path)
                .map_err(|e| CoreError::Vault(format!("failed reading master key file: {e}")))?;
            let bytes = hex::decode(content.trim())
                .map_err(|e| CoreError::Vault(format!("corrupt master key file: {e}")))?;
            let key: [u8; 32] = bytes
                .try_into()
                .map_err(|_| CoreError::Vault("master.key must be 32 bytes".into()))?;
            Ok(Self { key, key_version: 1 })
        } else {
            if let Some(parent) = path.parent() {
                fs::create_dir_all(parent)?;
            }
            let mut key = [0u8; 32];
            rand::thread_rng().fill_bytes(&mut key);
            let encoded = hex::encode(key);
            fs::write(&path, &encoded)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let _ = fs::set_permissions(&path, fs::Permissions::from_mode(0o600));
            }
            Ok(Self { key, key_version: 1 })
        }
    }

    pub fn from_raw_key(key: [u8; 32], key_version: i64) -> Self {
        Self { key, key_version }
    }

    pub fn key_version(&self) -> i64 {
        self.key_version
    }

    pub fn encrypt(&self, plaintext: &[u8]) -> CoreResult<(Vec<u8>, Vec<u8>)> {
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let mut nonce_bytes = [0u8; 24];
        rand::thread_rng().fill_bytes(&mut nonce_bytes);
        let nonce = XNonce::from_slice(&nonce_bytes);
        let ciphertext = cipher
            .encrypt(nonce, plaintext)
            .map_err(|e| CoreError::Vault(format!("encryption failed: {e}")))?;
        Ok((ciphertext, nonce_bytes.to_vec()))
    }

    pub fn decrypt(&self, ciphertext: &[u8], nonce_bytes: &[u8]) -> CoreResult<Vec<u8>> {
        if nonce_bytes.len() != 24 {
            return Err(CoreError::Vault("invalid XChaCha20 nonce length".into()));
        }
        let cipher = XChaCha20Poly1305::new((&self.key).into());
        let nonce = XNonce::from_slice(nonce_bytes);
        cipher
            .decrypt(nonce, ciphertext)
            .map_err(|e| CoreError::Vault(format!("decryption failed: {e}")))
    }

    pub fn encrypt_string(&self, plaintext: &str) -> CoreResult<(Vec<u8>, Vec<u8>)> {
        self.encrypt(plaintext.as_bytes())
    }

    pub fn decrypt_string(&self, ciphertext: &[u8], nonce_bytes: &[u8]) -> CoreResult<String> {
        let bytes = self.decrypt(ciphertext, nonce_bytes)?;
        String::from_utf8(bytes)
            .map_err(|e| CoreError::Vault(format!("decrypted secret not UTF-8: {e}")))
    }
}

pub fn sha256_hex(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    hex::encode(hasher.finalize())
}

pub fn generate_capability_token() -> String {
    use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
    let mut raw = [0u8; 32];
    rand::thread_rng().fill_bytes(&mut raw);
    URL_SAFE_NO_PAD.encode(raw)
}

pub fn generate_api_token() -> String {
    format!("auto_tok_{}", generate_capability_token())
}

/// Redacts any resolved secret plaintext from error messages, logs, or events.
#[derive(Default)]
pub struct SecretRedactor {
    entries: RwLock<Vec<(String, String)>>, // (name, plaintext)
}

impl SecretRedactor {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn register(&self, name: impl Into<String>, value: impl Into<String>) {
        let val = value.into();
        if val.len() >= 4 {
            self.entries.write().push((name.into(), val));
        }
    }

    pub fn redact(&self, input: &str) -> String {
        let entries = self.entries.read();
        if entries.is_empty() {
            return input.to_string();
        }
        let mut out = input.to_string();
        for (name, val) in entries.iter() {
            if out.contains(val.as_str()) {
                out = out.replace(val.as_str(), &format!("[REDACTED:{name}]"));
            }
        }
        out
    }
}
