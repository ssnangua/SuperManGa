use std::fs;
use std::path::PathBuf;

use base64::{engine::general_purpose::STANDARD as B64, Engine as _};
use keyring::Entry;
use serde::Serialize;
use sha2::{Digest, Sha256};
use tauri::AppHandle;

use crate::app_cache;

const SERVICE: &str = "SuperManGa";
const TRANSLATION_USER: &str = "translation.providerKeys";
const FILE_NAME: &str = "translation.providerKeys.v1";
const APP_BOUND_SALT: &[u8] = b"supermanga-secrets-v1";
/// Stable seed for the app-bound file fallback (OS app-data `secrets/`, not SuperManGaData).
const STABLE_SEED: &[u8] = b"supermanga-portable-secrets-v2";

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SecretsEncryptionStatus {
    pub available: bool,
    pub backend: String,
}

fn translation_entry() -> Result<Entry, String> {
    Entry::new(SERVICE, TRANSLATION_USER).map_err(|err| err.to_string())
}

fn secrets_dir(app: &AppHandle) -> Result<PathBuf, String> {
    app_cache::secrets_dir(app)
}

fn secrets_file(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(secrets_dir(app)?.join(FILE_NAME))
}

fn stable_key() -> [u8; 32] {
    let mut hasher = Sha256::new();
    hasher.update(APP_BOUND_SALT);
    hasher.update(STABLE_SEED);
    hasher.update(APP_BOUND_SALT);
    let digest = hasher.finalize();
    let mut key = [0u8; 32];
    key.copy_from_slice(&digest);
    key
}

fn encrypt_app_bound(plain: &str) -> String {
    let key = stable_key();
    let bytes = plain.as_bytes();
    let mut out = Vec::with_capacity(1 + bytes.len() + 4);
    out.push(1); // version
    let mut checksum = Sha256::new();
    checksum.update(bytes);
    let sum = checksum.finalize();
    for (i, b) in bytes.iter().enumerate() {
        out.push(b ^ key[i % key.len()]);
    }
    out.extend_from_slice(&sum[..4]);
    B64.encode(out)
}

fn decrypt_app_bound(payload_b64: &str) -> Result<String, String> {
    let key = stable_key();
    let buf = B64.decode(payload_b64.trim()).map_err(|err| err.to_string())?;
    if buf.len() < 6 || buf[0] != 1 {
        return Err("invalid secrets payload".into());
    }
    let body = &buf[1..buf.len() - 4];
    let sum = &buf[buf.len() - 4..];
    let mut plain = Vec::with_capacity(body.len());
    for (i, b) in body.iter().enumerate() {
        plain.push(b ^ key[i % key.len()]);
    }
    let mut checksum = Sha256::new();
    checksum.update(&plain);
    let expect = checksum.finalize();
    if sum != &expect[..4] {
        return Err("secrets checksum mismatch".into());
    }
    String::from_utf8(plain).map_err(|err| err.to_string())
}

/// Decode a vault blob: prefer app-bound ciphertext; accept legacy plaintext JSON.
fn decode_stored_blob(raw: &str) -> Result<String, String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Ok(String::new());
    }
    match decrypt_app_bound(trimmed) {
        Ok(plain) => Ok(plain),
        // Legacy: keyring used to store plaintext JSON (and may have mangled `=` padding).
        Err(_) => Ok(trimmed.to_string()),
    }
}

fn read_file_secret(app: &AppHandle) -> Result<String, String> {
    let path = secrets_file(app)?;
    if !path.exists() {
        return Ok(String::new());
    }
    let raw = fs::read_to_string(path).map_err(|err| err.to_string())?;
    decode_stored_blob(&raw)
}

fn write_file_secret(app: &AppHandle, enc_blob: &str) -> Result<(), String> {
    let path = secrets_file(app)?;
    if enc_blob.trim().is_empty() {
        let _ = fs::remove_file(&path);
        return Ok(());
    }
    fs::write(path, format!("{}\n", enc_blob.trim())).map_err(|err| err.to_string())
}

fn read_keyring_secret() -> Result<Option<String>, String> {
    match translation_entry()?.get_password() {
        Ok(value) => Ok(Some(value)),
        Err(keyring::Error::NoEntry) => Ok(None),
        Err(err) => Err(err.to_string()),
    }
}

fn write_keyring_secret(enc_blob: &str) -> Result<(), String> {
    let entry = translation_entry()?;
    let trimmed = enc_blob.trim();
    if trimmed.is_empty() {
        match entry.delete_credential() {
            Ok(()) => Ok(()),
            Err(keyring::Error::NoEntry) => Ok(()),
            Err(err) => Err(err.to_string()),
        }
    } else {
        // Store ciphertext — never plaintext JSON — so OS password managers cannot
        // "normalize" Base64 secrets (e.g. strip trailing `=`).
        entry.set_password(trimmed).map_err(|err| err.to_string())
    }
}

fn delete_keyring_secret() {
    let _ = write_keyring_secret("");
}

fn delete_file_secret(app: &AppHandle) {
    let _ = write_file_secret(app, "");
}

fn decode_if_present(raw: &str) -> Option<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    decode_stored_blob(trimmed).ok().filter(|plain| !plain.trim().is_empty())
}

/// Read the translation vault. Prefer a matching copy; if keyring and file
/// diverge, use the file — Windows Credential Manager rejects blobs over 2560
/// bytes, so a later overflow write can land only in the encrypted file.
fn read_translation_vault(app: &AppHandle) -> Result<String, String> {
    let keyring_plain = match read_keyring_secret() {
        Ok(Some(value)) => decode_if_present(&value),
        Ok(None) | Err(_) => None,
    };
    let file_plain = match read_file_secret(app) {
        Ok(value) => {
            let trimmed = value.trim();
            if trimmed.is_empty() {
                None
            } else {
                Some(trimmed.to_string())
            }
        }
        Err(err) => {
            if keyring_plain.is_none() {
                return Err(err);
            }
            None
        }
    };
    match (keyring_plain, file_plain) {
        (Some(keyring), Some(file)) if keyring == file => Ok(keyring),
        (Some(_), Some(file)) => Ok(file),
        (Some(keyring), None) => Ok(keyring),
        (None, Some(file)) => Ok(file),
        (None, None) => Ok(String::new()),
    }
}

#[tauri::command]
pub fn secrets_encryption_status(app: AppHandle) -> SecretsEncryptionStatus {
    let keyring_ok = translation_entry().is_ok();
    let file_ok = secrets_dir(&app).is_ok();
    if keyring_ok {
        SecretsEncryptionStatus {
            available: true,
            backend: "keyring".into(),
        }
    } else if file_ok {
        SecretsEncryptionStatus {
            available: true,
            backend: "appBound".into(),
        }
    } else {
        SecretsEncryptionStatus {
            available: false,
            backend: "unavailable".into(),
        }
    }
}

#[tauri::command]
pub fn secrets_translation_get(app: AppHandle) -> Result<String, String> {
    read_translation_vault(&app)
}

#[tauri::command]
pub fn secrets_translation_set(app: AppHandle, value: String) -> Result<(), String> {
    let trimmed = value.trim().to_string();
    if trimmed.is_empty() {
        delete_keyring_secret();
        return write_file_secret(&app, "");
    }
    let enc = encrypt_app_bound(&trimmed);
    let keyring_result = write_keyring_secret(&enc);
    let file_result = write_file_secret(&app, &enc);
    match (keyring_result, file_result) {
        (Ok(()), Ok(())) => Ok(()),
        (Err(_), Ok(())) => {
            // Drop the stale keyring blob so a later read cannot hide the file copy.
            delete_keyring_secret();
            Ok(())
        }
        (Ok(()), Err(_)) => {
            // Keep keyring as the surviving copy; a leftover file would win on mismatch.
            delete_file_secret(&app);
            Ok(())
        }
        (Err(keyring_err), Err(file_err)) => {
            Err(format!("keyring: {keyring_err}; file: {file_err}"))
        }
    }
}
