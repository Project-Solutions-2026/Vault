//! Vault's storage, locked with the Vault password.
//!
//! wallet/vault.bin = { v, salt, data }, where data is the wallet JSON encrypted with
//! AES-256-GCM under a key made from the Vault password with Argon2id (64 MiB, 3 passes).
//! Nothing in the file can be read without the password.

use std::{path::PathBuf, sync::Mutex};

use aes_gcm::{
    aead::{Aead, KeyInit, Payload},
    Aes256Gcm, Nonce,
};
use argon2::{Algorithm, Argon2, Params, Version};
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use tauri::{AppHandle, Manager};
use zeroize::Zeroizing;

const AAD: &[u8] = b"project-solutions/vault/v1";

#[derive(Serialize, Deserialize, Default, Clone)]
pub struct WalletData {
    pub phrase: String,
    pub created: i64,
    /// Test networks instead of real ones.
    #[serde(default)]
    pub test: bool,
    /// Per coin (and per network): next unused receive and change index, plus cached state.
    #[serde(default)]
    pub coins: serde_json::Map<String, Value>,
    /// Your own servers, per coin; empty means the public default.
    #[serde(default)]
    pub servers: serde_json::Map<String, Value>,
    /// Ethereum and Solana sends made from here (public servers don't list history for free).
    #[serde(default)]
    pub sent: Vec<Value>,
}

#[derive(Serialize, Deserialize)]
struct FileFormat {
    v: u32,
    salt: String,
    data: String,
}

struct Session {
    key: Zeroizing<Vec<u8>>,
    salt: Vec<u8>,
    data: WalletData,
}

static SESSION: Mutex<Option<Session>> = Mutex::new(None);

pub fn file(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?.join("wallet");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir.join("vault.bin"))
}

pub fn exists(app: &AppHandle) -> bool {
    file(app).map(|f| f.exists()).unwrap_or(false)
}

fn derive(password: &str, salt: &[u8]) -> Result<Zeroizing<Vec<u8>>, String> {
    // 64 MiB, 3 passes: slow to guess, quick enough to open.
    let params = Params::new(64 * 1024, 3, 1, Some(32)).map_err(|e| e.to_string())?;
    let mut out = Zeroizing::new(vec![0u8; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(password.as_bytes(), salt, &mut out)
        .map_err(|e| e.to_string())?;
    Ok(out)
}

fn seal(key: &[u8], plain: &[u8]) -> Result<Vec<u8>, String> {
    let cipher = Aes256Gcm::new_from_slice(key).map_err(|e| e.to_string())?;
    let mut iv = [0u8; 12];
    getrandom(&mut iv);
    let ct = cipher.encrypt(Nonce::from_slice(&iv), Payload { msg: plain, aad: AAD }).map_err(|_| "encrypt failed")?;
    let mut out = iv.to_vec();
    out.extend_from_slice(&ct);
    Ok(out)
}

fn open_sealed(key: &[u8], data: &[u8]) -> Option<Vec<u8>> {
    if data.len() < 28 {
        return None;
    }
    let cipher = Aes256Gcm::new_from_slice(key).ok()?;
    cipher.decrypt(Nonce::from_slice(&data[..12]), Payload { msg: &data[12..], aad: AAD }).ok()
}

pub fn getrandom(buf: &mut [u8]) {
    use aes_gcm::aead::{rand_core::RngCore, OsRng};
    OsRng.fill_bytes(buf);
}

fn read_file(app: &AppHandle) -> Result<FileFormat, String> {
    let path = file(app)?;
    if !path.exists() {
        return Err("Vault hasn't been set up yet.".into());
    }
    let raw = std::fs::read(&path).map_err(|e| e.to_string())?;
    serde_json::from_slice(&raw).map_err(|_| "Vault's file is damaged.".to_string())
}

fn write_file(app: &AppHandle, key: &[u8], salt: &[u8], data: &WalletData) -> Result<(), String> {
    let plain = Zeroizing::new(serde_json::to_vec(data).map_err(|e| e.to_string())?);
    let f = FileFormat { v: 1, salt: B64.encode(salt), data: B64.encode(seal(key, &plain)?) };
    write_atomic(&file(app)?, &serde_json::to_vec(&f).map_err(|e| e.to_string())?)
}

/// Writes to a temporary file first, then swaps it in, so a crash can't leave half a wallet.
fn write_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    let tmp = path.with_extension("tmp");
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    // On Linux, only your own user account can read the file.
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut opts, 0o600);
    let mut f = opts.open(&tmp).map_err(|e| e.to_string())?;
    std::io::Write::write_all(&mut f, bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())?;
    drop(f);
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// Creates Vault with a new password. Fails if one already exists.
pub fn create(app: &AppHandle, password: &str, data: WalletData) -> Result<(), String> {
    if exists(app) {
        return Err("Vault is already set up on this computer.".into());
    }
    check_strength(password)?;
    let mut salt = vec![0u8; 16];
    getrandom(&mut salt);
    let key = derive(password, &salt)?;
    write_file(app, &key, &salt, &data)?;
    *SESSION.lock().map_err(|_| "busy")? = Some(Session { key, salt, data });
    Ok(())
}

pub fn check_strength(password: &str) -> Result<(), String> {
    if password.chars().count() < 8 {
        return Err("Use at least 8 characters for the Vault password.".into());
    }
    Ok(())
}

/// Opens Vault with its password. Returns false for a wrong password.
pub fn unlock(app: &AppHandle, password: &str) -> Result<bool, String> {
    let f = read_file(app)?;
    let salt = B64.decode(&f.salt).map_err(|e| e.to_string())?;
    let key = derive(password, &salt)?;
    let sealed = B64.decode(&f.data).map_err(|e| e.to_string())?;
    let Some(plain) = open_sealed(&key, &sealed).map(Zeroizing::new) else { return Ok(false) };
    let data: WalletData = serde_json::from_slice(&plain).map_err(|_| "Vault's file is damaged.".to_string())?;
    *SESSION.lock().map_err(|_| "busy")? = Some(Session { key, salt, data });
    Ok(true)
}

/// Checks the password again (for sending and for showing the recovery phrase).
pub fn verify(app: &AppHandle, password: &str) -> Result<bool, String> {
    let f = read_file(app)?;
    let salt = B64.decode(&f.salt).map_err(|e| e.to_string())?;
    let key = derive(password, &salt)?;
    Ok(open_sealed(&key, &B64.decode(&f.data).map_err(|e| e.to_string())?).is_some())
}

pub fn lock() {
    if let Ok(mut s) = SESSION.lock() {
        *s = None;
    }
}

pub fn is_unlocked() -> bool {
    SESSION.lock().map(|s| s.is_some()).unwrap_or(false)
}

/// Reads the open wallet.
pub fn with<T>(f: impl FnOnce(&WalletData) -> T) -> Result<T, String> {
    let s = SESSION.lock().map_err(|_| "busy")?;
    let sess = s.as_ref().ok_or("Vault is locked.")?;
    Ok(f(&sess.data))
}

/// Changes the open wallet and saves it.
pub fn update<T>(app: &AppHandle, f: impl FnOnce(&mut WalletData) -> T) -> Result<T, String> {
    let mut s = SESSION.lock().map_err(|_| "busy")?;
    let sess = s.as_mut().ok_or("Vault is locked.")?;
    let out = f(&mut sess.data);
    write_file(app, &sess.key, &sess.salt, &sess.data)?;
    Ok(out)
}

/// Changes the Vault password (needs the current one).
pub fn change_password(app: &AppHandle, old: &str, new: &str) -> Result<(), String> {
    if !verify(app, old)? {
        return Err("The current Vault password isn't right.".into());
    }
    check_strength(new)?;
    let mut s = SESSION.lock().map_err(|_| "busy")?;
    let sess = s.as_mut().ok_or("Vault is locked.")?;
    let mut salt = vec![0u8; 16];
    getrandom(&mut salt);
    let key = derive(new, &salt)?;
    write_file(app, &key, &salt, &sess.data)?;
    sess.key = key;
    sess.salt = salt;
    Ok(())
}

/// Removes Vault from this computer (needs the password).
pub fn delete(app: &AppHandle, password: &str) -> Result<(), String> {
    if !verify(app, password)? {
        return Err("That Vault password isn't right.".into());
    }
    lock();
    std::fs::remove_file(file(app)?).map_err(|e| e.to_string())
}
