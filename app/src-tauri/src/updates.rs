//! Signed updates for Vault.
//!
//! Vault never updates by itself. When the user presses "Check now" it
//! downloads a small list of versions (versions.json) and its signature,
//! and refuses the list unless it was signed with the Project Solutions key.
//! Every installer listed is signed too, and is checked again after download.
//! Downloaded installers are kept, so an earlier version can be put back
//! without the internet.

use std::{
    fs,
    path::{Path, PathBuf},
    process::Command,
    time::Duration,
};

use base64::{engine::general_purpose::STANDARD, Engine};
use minisign_verify::{PublicKey, Signature};
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Manager};

/// Where the signed list of versions lives.
const INDEX_URL: &str =
    "https://raw.githubusercontent.com/Project-Solutions-2026/Vault/main/versions.json";

/// The public half of the signing key. Safe to publish: it can only check
/// signatures, never make them.
const PUBLIC_KEY: &str = include_str!("../../../signing/project-solutions.key.pub");

const MAX_INDEX: u64 = 1024 * 1024; // 1 MB
const MAX_FILE: u64 = 300 * 1024 * 1024; // 300 MB

// ---------- data ----------

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct FileEntry {
    pub url: String,
    /// The contents of the .sig file made by the signing tool.
    pub sig: String,
    #[serde(default)]
    pub size: u64,
}

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Release {
    pub version: String,
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub notes: String,
    /// Keys: "windows", "appimage", "deb".
    pub files: std::collections::BTreeMap<String, FileEntry>,
}

#[derive(Serialize, Deserialize, Clone, Debug, Default)]
pub struct Index {
    #[serde(default)]
    pub vault: Vec<Release>,
}

#[derive(Serialize, Clone, Debug)]
pub struct VersionRow {
    pub version: String,
    pub date: String,
    pub notes: String,
    pub installed: bool,
    pub downloaded: bool,
    pub available_here: bool,
}

#[derive(Serialize, Clone, Debug)]
pub struct Overview {
    pub installed: String,
    pub platform: String,
    pub checked: bool,
    pub versions: Vec<VersionRow>,
}

// ---------- signatures ----------

fn public_key() -> Result<PublicKey, String> {
    let text = STANDARD
        .decode(PUBLIC_KEY.trim())
        .map_err(|_| "The built-in public key is damaged.".to_string())?;
    let text = String::from_utf8(text).map_err(|_| "The built-in public key is damaged.")?;
    PublicKey::decode(&text).map_err(|_| "The built-in public key is damaged.".to_string())
}

/// Checks `data` against a signature in the form the signing tool writes
/// (base64 of the minisign signature text).
pub fn verify(data: &[u8], sig_b64: &str) -> Result<(), String> {
    let bad = || "The signature does not match. This file was not made by Project Solutions or has been changed.".to_string();
    let text = STANDARD.decode(sig_b64.trim()).map_err(|_| bad())?;
    let text = String::from_utf8(text).map_err(|_| bad())?;
    let sig = Signature::decode(&text).map_err(|_| bad())?;
    public_key()?.verify(data, &sig, false).map_err(|_| bad())
}

// ---------- places on disk ----------

fn data_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn index_cache(app: &AppHandle) -> Result<PathBuf, String> {
    Ok(data_dir(app)?.join("versions.json"))
}

fn installers_dir(app: &AppHandle) -> Result<PathBuf, String> {
    let dir = data_dir(app)?.join("installers");
    fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    Ok(dir)
}

fn platform() -> &'static str {
    if cfg!(target_os = "windows") {
        "windows"
    } else if std::env::var_os("APPIMAGE").is_some() {
        "appimage"
    } else {
        "deb"
    }
}

fn file_name(entry: &FileEntry) -> String {
    let name = entry.url.rsplit('/').next().unwrap_or("installer");
    let name: String = name
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' })
        .collect();
    if name.is_empty() || name.starts_with('.') {
        "installer".into()
    } else {
        name
    }
}

fn safe_version(v: &str) -> Result<String, String> {
    semver::Version::parse(v)
        .map(|v| v.to_string())
        .map_err(|_| "That version number is not valid.".to_string())
}

/// A downloaded installer for `version`, if one is kept on disk.
fn kept_installer(app: &AppHandle, version: &str) -> Option<PathBuf> {
    let dir = installers_dir(app).ok()?.join(safe_version(version).ok()?);
    let mut found = None;
    for entry in fs::read_dir(&dir).ok()?.flatten() {
        let p = entry.path();
        if p.extension().map(|e| e != "sig").unwrap_or(true) && p.with_extension(sig_ext(&p)).exists() {
            found = Some(p);
        }
    }
    found
}

fn sig_ext(p: &Path) -> String {
    match p.extension() {
        Some(e) => format!("{}.sig", e.to_string_lossy()),
        None => "sig".into(),
    }
}

// ---------- network ----------

fn client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent("Vault")
        .connect_timeout(Duration::from_secs(20))
        .timeout(Duration::from_secs(60 * 30))
        .https_only(!allow_http())
        .build()
        .map_err(|e| e.to_string())
}

async fn fetch(url: &str, limit: u64) -> Result<Vec<u8>, String> {
    if !url.starts_with("https://") && !allow_http() {
        return Err("Only secure (https) downloads are allowed.".into());
    }
    let resp = client()?
        .get(url)
        .send()
        .await
        .map_err(|_| "Could not reach GitHub. Check your internet connection.".to_string())?;
    if !resp.status().is_success() {
        return Err(format!("GitHub answered with an error ({}).", resp.status().as_u16()));
    }
    if resp.content_length().unwrap_or(0) > limit {
        return Err("The download is larger than expected, so it was stopped.".into());
    }
    let mut resp = resp;
    let mut out = Vec::new();
    while let Some(chunk) = resp.chunk().await.map_err(|_| "The download was cut off.".to_string())? {
        out.extend_from_slice(&chunk);
        if out.len() as u64 > limit {
            return Err("The download is larger than expected, so it was stopped.".into());
        }
    }
    Ok(out)
}

fn read_cached_index(app: &AppHandle) -> Option<Index> {
    let data = fs::read(index_cache(app).ok()?).ok()?;
    let sig = fs::read_to_string(index_cache(app).ok()?.with_extension("json.sig")).ok()?;
    verify(&data, &sig).ok()?;
    serde_json::from_slice(&data).ok()
}

fn overview(app: &AppHandle, index: Option<&Index>) -> Overview {
    let installed = app.package_info().version.to_string();
    let plat = platform();
    let mut versions: Vec<VersionRow> = Vec::new();

    if let Some(index) = index {
        for r in &index.vault {
            let Ok(v) = safe_version(&r.version) else { continue };
            versions.push(VersionRow {
                installed: v == installed,
                downloaded: kept_installer(app, &v).is_some(),
                available_here: r.files.contains_key(plat),
                version: v,
                date: r.date.clone(),
                notes: r.notes.clone(),
            });
        }
    }
    // Versions kept on disk but no longer listed (or never checked) can still be put back.
    if let Ok(entries) = fs::read_dir(installers_dir(app).unwrap_or_default()) {
        for e in entries.flatten() {
            let v = e.file_name().to_string_lossy().to_string();
            if safe_version(&v).is_ok()
                && !versions.iter().any(|r| r.version == v)
                && kept_installer(app, &v).is_some()
            {
                versions.push(VersionRow {
                    installed: v == installed,
                    downloaded: true,
                    available_here: true,
                    version: v,
                    date: String::new(),
                    notes: String::new(),
                });
            }
        }
    }
    if !versions.iter().any(|r| r.installed) {
        versions.push(VersionRow {
            version: installed.clone(),
            date: String::new(),
            notes: String::new(),
            installed: true,
            downloaded: false,
            available_here: false,
        });
    }
    versions.sort_by(|a, b| {
        let pa = semver::Version::parse(&a.version).ok();
        let pb = semver::Version::parse(&b.version).ok();
        pb.cmp(&pa)
    });
    Overview {
        installed,
        platform: plat.into(),
        checked: index.is_some(),
        versions,
    }
}

// ---------- commands ----------

/// What is known without going online.
#[tauri::command]
pub fn updates_overview(app: AppHandle) -> Overview {
    let index = read_cached_index(&app);
    overview(&app, index.as_ref())
}

/// Fetches and checks the signed list of versions.
#[tauri::command]
pub async fn updates_check(app: AppHandle) -> Result<Overview, String> {
    let url = index_url();
    let data = fetch(&url, MAX_INDEX).await?;
    let sig = fetch(&format!("{url}.sig"), 64 * 1024).await?;
    let sig = String::from_utf8(sig).map_err(|_| "The version list signature is damaged.")?;
    verify(&data, &sig).map_err(|_| {
        "The version list is not signed by Project Solutions, so it was ignored.".to_string()
    })?;
    let index: Index =
        serde_json::from_slice(&data).map_err(|_| "The version list could not be read.")?;
    let cache = index_cache(&app)?;
    fs::write(&cache, &data).map_err(|e| e.to_string())?;
    fs::write(cache.with_extension("json.sig"), sig).map_err(|e| e.to_string())?;
    Ok(overview(&app, Some(&index)))
}

/// Downloads (if needed), checks and starts the installer for `version`.
#[tauri::command]
pub async fn updates_install(app: AppHandle, version: String) -> Result<String, String> {
    let version = safe_version(&version)?;
    if version == app.package_info().version.to_string() {
        return Err("That version is already installed.".into());
    }

    let path = match kept_installer(&app, &version) {
        Some(p) => p,
        None => {
            let index = read_cached_index(&app)
                .ok_or("Press Check now first, so Vault knows which versions exist.")?;
            let release = index
                .vault
                .iter()
                .find(|r| safe_version(&r.version).ok().as_deref() == Some(version.as_str()))
                .ok_or("That version is not in the list.")?;
            let entry = release
                .files
                .get(platform())
                .ok_or("That version is not available for this computer.")?;
            let data = fetch(&entry.url, MAX_FILE).await?;
            verify(&data, &entry.sig)?;
            let dir = installers_dir(&app)?.join(&version);
            fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
            let path = dir.join(file_name(entry));
            fs::write(&path, &data).map_err(|e| e.to_string())?;
            fs::write(path.with_extension(sig_ext(&path)), &entry.sig).map_err(|e| e.to_string())?;
            path
        }
    };

    // Check again right before running, in case the kept file was changed.
    let data = fs::read(&path).map_err(|e| e.to_string())?;
    let sig = fs::read_to_string(path.with_extension(sig_ext(&path))).map_err(|e| e.to_string())?;
    verify(&data, &sig)?;
    drop(data);

    launch(&app, &path)
}

fn launch(app: &AppHandle, path: &Path) -> Result<String, String> {
    match platform() {
        "windows" => {
            Command::new(path)
                .spawn()
                .map_err(|_| "The installer could not be started.".to_string())?;
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(800));
                app.exit(0);
            });
            Ok("The installer has started. Vault will close so it can be replaced.".into())
        }
        "appimage" => {
            let target = PathBuf::from(std::env::var_os("APPIMAGE").ok_or("AppImage path not found.")?);
            let tmp = target.with_extension("new");
            fs::copy(path, &tmp).map_err(|e| e.to_string())?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                fs::set_permissions(&tmp, fs::Permissions::from_mode(0o755)).map_err(|e| e.to_string())?;
            }
            fs::rename(&tmp, &target).map_err(|e| e.to_string())?;
            Command::new(&target)
                .spawn()
                .map_err(|_| "The new version could not be started.".to_string())?;
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(800));
                app.exit(0);
            });
            Ok("Switching to the chosen version now.".into())
        }
        _ => {
            Command::new("xdg-open")
                .arg(path)
                .spawn()
                .map_err(|_| "The package could not be opened.".to_string())?;
            Ok("The package has opened in your software installer. Finish there, then open Vault again.".into())
        }
    }
}

fn allow_http() -> bool {
    cfg!(debug_assertions) && std::env::var_os("VAULT_ALLOW_HTTP").is_some()
}

fn index_url() -> String {
    // Test builds can point at another list; release builds always use GitHub.
    #[cfg(debug_assertions)]
    if let Ok(u) = std::env::var("VAULT_INDEX_URL") {
        return u;
    }
    INDEX_URL.to_string()
}
