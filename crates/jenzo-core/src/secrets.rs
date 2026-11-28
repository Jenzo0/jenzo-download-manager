//! OS-backed credential storage, Portable-mode DPAPI vault, secret extraction/hydration,
//! and owner-only filesystem ACL helpers (Windows DACL + Unix 0700/0600).
//!
//! Security model (SEC-01 / SEC-05):
//! * Installed mode: long-lived secrets (`settings:hugging_face:token`, `settings:proxy:password`)
//!   and in-flight download/grabber credentials are kept in the OS credential store (Windows
//!   Credential Manager via `CredWriteW`/`CredReadW`/`CredDeleteW`, macOS Keychain via
//!   `/usr/bin/security -i` over stdin, Linux Secret Service via `secret-tool` over stdin),
//!   cached in memory for lock-free runtime speed.
//! * Portable mode (`portable.txt` next to the executable): long-lived settings secrets are
//!   encrypted with Windows DPAPI (`CryptProtectData`) into `<data_dir>/vault.dpapi` on Windows,
//!   or with `JDMV1` authenticated encryption (BLAKE3 keyed XOF stream + Encrypt-then-MAC) backed
//!   by an OS-keyring 256-bit key (falling back with an explicit diagnostic warning to a
//!   machine-scoped key + `0600` permissions on headless hosts) on macOS/Linux, while per-item
//!   cookies/auth remain strictly in session memory so no session secrets are left behind.
//! * Ephemeral mode (automated tests / headless CI): strictly in-memory, never touching the
//!   developer's real OS keychain.

use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};

/// Masked sentinel returned to the WebView when a secret is stored in the vault.
/// If the UI sends this value back unchanged in a settings patch, the stored secret is kept.
pub const REDACTED_SECRET: &str = "••••••••";

const SERVICE_ID: &str = "dev.jenzo.manager";
pub const KEY_HF_TOKEN: &str = "settings:hugging_face:token";
pub const KEY_PROXY_PASSWORD: &str = "settings:proxy:password";

/// Sensitive fields stripped from a `DownloadItem::request` before SQLite persistence or UI IPC.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct ItemSecrets {
    pub auth_password: Option<String>,
    pub proxy_password: Option<String>,
    pub cookies: Option<String>,
    pub sensitive_headers: Vec<(String, String)>,
    /// Session cookies for `ItemKind::Video` (`request.context.cookies`).
    pub video_cookies: Option<String>,
    /// Sensitive headers for `ItemKind::Video` (`request.context.headers`).
    pub video_headers: Vec<(String, String)>,
}

impl std::fmt::Debug for ItemSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ItemSecrets")
            .field("has_auth_password", &self.auth_password.is_some())
            .field("has_proxy_password", &self.proxy_password.is_some())
            .field("has_cookies", &self.cookies.is_some())
            .field("sensitive_header_count", &self.sensitive_headers.len())
            .field("has_video_cookies", &self.video_cookies.is_some())
            .field("video_header_count", &self.video_headers.len())
            .finish()
    }
}

impl ItemSecrets {
    pub fn is_empty(&self) -> bool {
        self.auth_password.as_deref().is_none_or(str::is_empty)
            && self.proxy_password.as_deref().is_none_or(str::is_empty)
            && self.cookies.as_deref().is_none_or(str::is_empty)
            && self.sensitive_headers.is_empty()
            && self.video_cookies.as_deref().is_none_or(str::is_empty)
            && self.video_headers.is_empty()
    }
}

/// Sensitive fields stripped from a `GrabberConfig` before SQLite persistence.
#[derive(Clone, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(default)]
pub struct GrabberSecrets {
    pub cookies: Option<String>,
    pub login_password: Option<String>,
}

impl std::fmt::Debug for GrabberSecrets {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("GrabberSecrets")
            .field("has_cookies", &self.cookies.is_some())
            .field("has_login_password", &self.login_password.is_some())
            .finish()
    }
}

impl GrabberSecrets {
    pub fn is_empty(&self) -> bool {
        self.cookies.as_deref().is_none_or(str::is_empty)
            && self.login_password.as_deref().is_none_or(str::is_empty)
    }
}

/// Returns true if a header name carries credentials or session material.
pub fn is_sensitive_header_name(name: &str) -> bool {
    matches!(
        name.trim().to_ascii_lowercase().as_str(),
        "authorization"
            | "proxy-authorization"
            | "cookie"
            | "set-cookie"
            | "x-api-key"
            | "api-key"
            | "x-auth-token"
            | "x-access-token"
            | "x-session-token"
    )
}

/// Strips sensitive fields from a serialized `DownloadRequest` JSON value and returns them
/// as [`ItemSecrets`]. Non-sensitive fields (`url`, `auth.username`, `variant`, `source`,
/// `infoHash`, `boostedTrackers`, normal headers, etc.) are preserved intact.
pub fn extract_request_secrets(req: &mut serde_json::Value) -> ItemSecrets {
    let mut out = ItemSecrets::default();
    let Some(obj) = req.as_object_mut() else {
        return out;
    };
    if let Some(cookies) = obj
        .remove("cookies")
        .and_then(|v| v.as_str().map(String::from))
        .filter(|s| !s.is_empty())
    {
        out.cookies = Some(cookies);
    }
    if let Some(auth) = obj.get_mut("auth").and_then(|a| a.as_object_mut())
        && let Some(pw) = auth
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
    {
        out.auth_password = Some(pw);
        auth.insert("password".into(), serde_json::Value::String(String::new()));
    }
    if let Some(proxy) = obj.get_mut("proxy").and_then(|p| p.as_object_mut())
        && let Some(pw) = proxy
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
    {
        out.proxy_password = Some(pw);
        proxy.insert("password".into(), serde_json::Value::Null);
    }
    if let Some(headers) = obj.get_mut("headers").and_then(|h| h.as_array_mut()) {
        let mut kept = Vec::with_capacity(headers.len());
        for entry in headers.drain(..) {
            let name = entry
                .get(0)
                .and_then(|n| n.as_str())
                .unwrap_or_default()
                .to_string();
            let val = entry
                .get(1)
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string();
            if is_sensitive_header_name(&name) {
                if !val.is_empty() {
                    out.sensitive_headers.push((name, val));
                }
            } else {
                kept.push(entry);
            }
        }
        *headers = kept;
    }
    // Also strip browser session cookies / auth headers stored under video `request.context`.
    if let Some(ctx) = obj.get_mut("context").and_then(|c| c.as_object_mut()) {
        if let Some(cookies) = ctx
            .remove("cookies")
            .and_then(|v| v.as_str().map(String::from))
            .filter(|s| !s.is_empty())
        {
            out.video_cookies = Some(cookies);
        }
        if let Some(headers) = ctx.get_mut("headers").and_then(|h| h.as_array_mut()) {
            let mut kept = Vec::with_capacity(headers.len());
            for entry in headers.drain(..) {
                let name = entry
                    .get(0)
                    .and_then(|n| n.as_str())
                    .unwrap_or_default()
                    .to_string();
                let val = entry
                    .get(1)
                    .and_then(|v| v.as_str())
                    .unwrap_or_default()
                    .to_string();
                if is_sensitive_header_name(&name) {
                    if !val.is_empty() {
                        out.video_headers.push((name, val));
                    }
                } else {
                    kept.push(entry);
                }
            }
            *headers = kept;
        }
    }
    out
}

/// Restores video session cookies and sensitive headers into a [`jenzo_video::RequestContext`].
pub fn hydrate_video_context(ctx: &mut jenzo_video::RequestContext, secrets: &ItemSecrets) {
    if ctx.cookies.is_none()
        && let Some(c) = secrets.video_cookies.as_ref().filter(|s| !s.is_empty())
    {
        ctx.cookies = Some(c.clone());
    }
    for (k, v) in &secrets.video_headers {
        if !ctx.headers.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
            ctx.headers.push((k.clone(), v.clone()));
        }
    }
}

/// Restores [`ItemSecrets`] into an in-memory [`jenzo_engine::DownloadRequest`] right before
/// executing network requests.
pub fn hydrate_request_secrets(req: &mut jenzo_engine::DownloadRequest, secrets: &ItemSecrets) {
    if req.cookies.is_none()
        && let Some(c) = secrets.cookies.as_ref().filter(|s| !s.is_empty())
    {
        req.cookies = Some(c.clone());
    }
    if let Some(pw) = secrets.auth_password.as_ref().filter(|s| !s.is_empty())
        && let Some(auth) = req.auth.as_mut()
        && auth.password.is_empty()
    {
        auth.password = pw.clone();
    }
    if let Some(pw) = secrets.proxy_password.as_ref().filter(|s| !s.is_empty()) {
        match req.proxy.as_mut() {
            Some(
                jenzo_engine::ProxyConfig::Http { password, .. }
                | jenzo_engine::ProxyConfig::Socks5 { password, .. },
            ) if password.as_deref().is_none_or(str::is_empty) => {
                *password = Some(pw.clone());
            }
            _ => {}
        }
    }
    for (k, v) in &secrets.sensitive_headers {
        if !req.headers.iter().any(|(ek, _)| ek.eq_ignore_ascii_case(k)) {
            req.headers.push((k.clone(), v.clone()));
        }
    }
}

/// Strips cookies and login password from a `GrabberConfig` JSON value before persisting to SQLite.
pub fn extract_grabber_secrets(cfg: &mut serde_json::Value) -> GrabberSecrets {
    let mut out = GrabberSecrets::default();
    let Some(obj) = cfg.as_object_mut() else {
        return out;
    };
    if let Some(c) = obj
        .get("cookies")
        .and_then(|v| v.as_str())
        .filter(|s| !s.is_empty())
        .map(String::from)
    {
        out.cookies = Some(c);
        obj.insert("cookies".into(), serde_json::Value::String(String::new()));
    }
    if let Some(login) = obj.get_mut("login").and_then(|l| l.as_object_mut())
        && let Some(pw) = login
            .get("password")
            .and_then(|v| v.as_str())
            .filter(|s| !s.is_empty())
            .map(String::from)
    {
        out.login_password = Some(pw);
        login.insert("password".into(), serde_json::Value::String(String::new()));
    }
    out
}

#[derive(Debug, Clone)]
enum Backend {
    /// Strictly in-memory (tests, CI, or fallback).
    Ephemeral,
    /// Portable mode: long-lived settings encrypted via Windows DPAPI (or owner-only vault on Unix);
    /// ephemeral session credentials kept strictly in memory.
    Portable { vault_file: PathBuf },
    /// Standard installed mode: OS Credential Manager / Keychain / Secret Service.
    OsKeyring { scope: String },
}

/// Unified credential vault for Jenzo Download Manager.
pub struct SecretStore {
    backend: Backend,
    /// In-memory cache of loaded secrets (also serves as the entire backing store in Ephemeral
    /// mode and for session-only item credentials in Portable mode).
    cache: Mutex<HashMap<String, String>>,
    /// Keys that are known to be absent in the OS backend (avoids repeated OS probes).
    known_missing: Mutex<std::collections::HashSet<String>>,
    /// True when a non-Windows portable vault had to fall back from OS keyring to machine-scoped key.
    portable_machine_fallback: AtomicBool,
}

impl SecretStore {
    /// Strictly in-memory store (for tests and headless runs).
    pub fn ephemeral() -> Self {
        Self {
            backend: Backend::Ephemeral,
            cache: Mutex::new(HashMap::new()),
            known_missing: Mutex::new(Default::default()),
            portable_machine_fallback: AtomicBool::new(false),
        }
    }

    /// Chooses the appropriate backend for `data_dir`.
    /// * When `ephemeral` is true (or `JENZO_EPHEMERAL_SECRETS=1`), uses in-memory storage.
    /// * When Portable mode is active (`portable.txt` next to exe), uses the Portable encrypted vault.
    /// * Otherwise uses the OS Credential Manager / Keychain / Secret Service scoped to `data_dir`.
    pub fn open(data_dir: &Path, ephemeral: bool) -> Self {
        if ephemeral
            || std::env::var("JENZO_EPHEMERAL_SECRETS")
                .is_ok_and(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        {
            return Self::ephemeral();
        }
        if crate::paths::is_portable() {
            let vault_file = data_dir.join("vault.dpapi");
            let store = Self {
                backend: Backend::Portable {
                    vault_file: vault_file.clone(),
                },
                cache: Mutex::new(HashMap::new()),
                known_missing: Mutex::new(Default::default()),
                portable_machine_fallback: AtomicBool::new(false),
            };
            store.load_portable_vault(&vault_file);
            return store;
        }
        // Scope keys by a short hash of the canonical data_dir so multiple profiles don't collide.
        let scope = scope_id(data_dir);
        Self {
            backend: Backend::OsKeyring { scope },
            cache: Mutex::new(HashMap::new()),
            known_missing: Mutex::new(Default::default()),
            portable_machine_fallback: AtomicBool::new(false),
        }
    }

    /// Returns a human-readable backend label for diagnostics (never reveals secret values).
    pub fn backend_name(&self) -> &'static str {
        match &self.backend {
            Backend::Ephemeral => "ephemeral",
            Backend::Portable { .. } => {
                if cfg!(windows) {
                    "portable-dpapi"
                } else if self.portable_machine_fallback.load(Ordering::Relaxed) {
                    "portable-machine-fallback (warning: OS keyring unavailable)"
                } else {
                    "portable-keyring-encrypted"
                }
            }
            Backend::OsKeyring { .. } => {
                if cfg!(windows) {
                    "windows-credential-manager"
                } else if cfg!(target_os = "macos") {
                    "macos-keychain"
                } else {
                    "linux-secret-service"
                }
            }
        }
    }

    /// Store a secret. Empty values delete the secret.
    pub fn set(&self, key: &str, value: &str) {
        if value.is_empty() {
            self.delete(key);
            return;
        }
        self.known_missing.lock().remove(key);
        self.cache.lock().insert(key.to_string(), value.to_string());
        match &self.backend {
            Backend::Ephemeral => {}
            Backend::Portable { vault_file } => {
                // In Portable mode (approved Option A): persist long-lived settings via DPAPI,
                // keep ephemeral per-item/grabber session secrets strictly in RAM.
                if is_persistent_portable_key(key) {
                    self.save_portable_vault(vault_file);
                }
            }
            Backend::OsKeyring { scope } => {
                if let Err(e) = os_keyring::write(scope, key, value) {
                    tracing::warn!(
                        key,
                        "OS credential store write failed (kept in memory): {e}"
                    );
                }
            }
        }
    }

    /// Retrieve a secret if present and non-empty.
    pub fn get(&self, key: &str) -> Option<String> {
        if let Some(v) = self.cache.lock().get(key) {
            return (!v.is_empty()).then(|| v.clone());
        }
        if self.known_missing.lock().contains(key) {
            return None;
        }
        match &self.backend {
            Backend::Ephemeral | Backend::Portable { .. } => None,
            Backend::OsKeyring { scope } => match os_keyring::read(scope, key) {
                Ok(Some(v)) if !v.is_empty() => {
                    self.cache.lock().insert(key.to_string(), v.clone());
                    Some(v)
                }
                Ok(_) => {
                    self.known_missing.lock().insert(key.to_string());
                    None
                }
                Err(e) => {
                    tracing::debug!(key, "OS credential store read unavailable: {e}");
                    None
                }
            },
        }
    }

    pub fn has(&self, key: &str) -> bool {
        self.get(key).is_some()
    }

    /// Remove a secret from memory and any backing store.
    pub fn delete(&self, key: &str) {
        self.cache.lock().remove(key);
        self.known_missing.lock().insert(key.to_string());
        match &self.backend {
            Backend::Ephemeral => {}
            Backend::Portable { vault_file } => {
                if is_persistent_portable_key(key) {
                    self.save_portable_vault(vault_file);
                }
            }
            Backend::OsKeyring { scope } => {
                let _ = os_keyring::delete(scope, key);
            }
        }
    }

    // ----- typed helpers --------------------------------------------------------------------

    pub fn set_item_secrets(&self, item_id: &str, secrets: &ItemSecrets) {
        let key = format!("item:{item_id}");
        if secrets.is_empty() {
            self.delete(&key);
            return;
        }
        if let Ok(json) = serde_json::to_string(secrets) {
            self.set(&key, &json);
        }
    }

    pub fn get_item_secrets(&self, item_id: &str) -> Option<ItemSecrets> {
        let key = format!("item:{item_id}");
        let raw = self.get(&key)?;
        serde_json::from_str::<ItemSecrets>(&raw)
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn delete_item_secrets(&self, item_id: &str) {
        self.delete(&format!("item:{item_id}"));
    }

    pub fn set_grabber_secrets(&self, project_id: &str, secrets: &GrabberSecrets) {
        let key = format!("grabber:{project_id}");
        if secrets.is_empty() {
            self.delete(&key);
            return;
        }
        if let Ok(json) = serde_json::to_string(secrets) {
            self.set(&key, &json);
        }
    }

    pub fn get_grabber_secrets(&self, project_id: &str) -> Option<GrabberSecrets> {
        let key = format!("grabber:{project_id}");
        let raw = self.get(&key)?;
        serde_json::from_str::<GrabberSecrets>(&raw)
            .ok()
            .filter(|s| !s.is_empty())
    }

    pub fn delete_grabber_secrets(&self, project_id: &str) {
        self.delete(&format!("grabber:{project_id}"));
    }

    // ----- Portable vault persistence -------------------------------------------------------

    fn load_portable_vault(&self, vault_file: &Path) {
        let Ok(raw) = std::fs::read(vault_file) else {
            return;
        };
        let was_legacy_plaintext = !cfg!(windows) && raw.first() == Some(&b'{');
        #[cfg(not(windows))]
        if raw.starts_with(PORTABLE_V1_MAGIC)
            && raw.get(PORTABLE_V1_MAGIC.len()) == Some(&PORTABLE_MODE_MACHINE)
        {
            self.portable_machine_fallback
                .store(true, Ordering::Relaxed);
        }
        let plain = match portable_unprotect(&raw, vault_file) {
            Ok(p) => p,
            Err(e) => {
                tracing::warn!("could not unlock portable secret vault: {e}");
                return;
            }
        };
        if let Ok(map) = serde_json::from_slice::<HashMap<String, String>>(&plain) {
            let mut loaded_any = false;
            {
                let mut cache = self.cache.lock();
                for (k, v) in map {
                    if !v.is_empty() {
                        cache.insert(k, v);
                        loaded_any = true;
                    }
                }
            }
            // Immediately re-encrypt legacy plaintext portable vaults on first startup so
            // cleartext secrets are never left sitting on disk waiting for the next edit.
            if was_legacy_plaintext && loaded_any {
                tracing::info!("migrating legacy plaintext portable vault to encrypted JDMV1");
                self.save_portable_vault(vault_file);
            }
        }
    }

    fn save_portable_vault(&self, vault_file: &Path) {
        let map: HashMap<String, String> = self
            .cache
            .lock()
            .iter()
            .filter(|(k, v)| is_persistent_portable_key(k) && !v.is_empty())
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect();
        if map.is_empty() {
            let _ = std::fs::remove_file(vault_file);
            return;
        }
        let Ok(plain) = serde_json::to_vec(&map) else {
            return;
        };
        let protected = match portable_protect(&plain, vault_file) {
            Ok(b) => b,
            Err(e) => {
                tracing::warn!("could not protect portable secret vault: {e}");
                return;
            }
        };
        #[cfg(not(windows))]
        {
            let used_fallback = protected.starts_with(PORTABLE_V1_MAGIC)
                && protected.get(PORTABLE_V1_MAGIC.len()) == Some(&PORTABLE_MODE_MACHINE);
            self.portable_machine_fallback
                .store(used_fallback, Ordering::Relaxed);
        }
        if let Err(e) = write_private_file(vault_file, &protected) {
            tracing::warn!("could not save portable secret vault: {e}");
        }
    }
}

fn is_persistent_portable_key(key: &str) -> bool {
    key.starts_with("settings:")
}

fn scope_id(data_dir: &Path) -> String {
    use sha2::{Digest, Sha256};
    let norm = std::fs::canonicalize(data_dir)
        .unwrap_or_else(|_| data_dir.to_path_buf())
        .to_string_lossy()
        .to_ascii_lowercase();
    let digest = Sha256::digest(norm.as_bytes());
    hex::encode(&digest[..6])
}

/// Atomically writes `bytes` to `path` with owner-only permissions BEFORE rename
/// (eliminates Unix TOCTOU races and applies a restrictive Windows DACL).
pub fn write_private_file(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    use std::io::Write;
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let mut rnd = [0u8; 8];
    let _ = getrandom::fill(&mut rnd);
    let tmp_name = format!(
        ".{}.{}.tmp",
        path.file_name()
            .map(|n| n.to_string_lossy())
            .unwrap_or_default(),
        hex::encode(rnd)
    );
    let tmp = path.with_file_name(tmp_name);
    let mut opts = std::fs::OpenOptions::new();
    opts.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let mut file = opts.open(&tmp)?;
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    let _ = restrict_owner_only(&tmp, false);
    if let Err(e) = std::fs::rename(&tmp, path) {
        let _ = std::fs::remove_file(&tmp);
        return Err(e);
    }
    let _ = restrict_owner_only(path, false);
    Ok(())
}

/// Restricts `path` so only the current OS user can access it.
/// * Unix: `0o700` for directories, `0o600` for files.
/// * Windows: protected DACL granting `FILE_ALL_ACCESS` strictly to the current process user SID
///   (strips inherited `Users`/`Everyone` permissions — critical for Portable mode and `ipc.json`).
pub fn restrict_owner_only(path: &Path, is_dir: bool) -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = if is_dir { 0o700 } else { 0o600 };
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(mode))
    }
    #[cfg(windows)]
    {
        windows_acl::restrict_owner_only(path, is_dir)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = (path, is_dir);
        Ok(())
    }
}

// ----- Portable vault protection ------------------------------------------------------------

#[cfg(any(not(windows), test))]
const PORTABLE_V1_MAGIC: &[u8; 5] = b"JDMV1";
#[cfg(any(not(windows), test))]
const PORTABLE_MODE_KEYRING: u8 = 1;
#[cfg(any(not(windows), test))]
const PORTABLE_MODE_MACHINE: u8 = 2;

/// Encrypts `plain` with BLAKE3 keyed XOF stream + Encrypt-then-MAC (`JDMV1`).
#[cfg(any(not(windows), test))]
fn seal_portable_v1(plain: &[u8], key: &[u8; 32], mode: u8) -> std::io::Result<Vec<u8>> {
    let mut nonce = [0u8; 24];
    getrandom::fill(&mut nonce)
        .map_err(|e| std::io::Error::other(format!("random nonce failed: {e}")))?;
    let enc_key = blake3::derive_key("jenzo-portable-vault-v1-enc", key);
    let mac_key = blake3::derive_key("jenzo-portable-vault-v1-mac", key);

    let mut keystream = vec![0u8; plain.len()];
    blake3::Hasher::new_keyed(&enc_key)
        .update(&nonce)
        .finalize_xof()
        .fill(&mut keystream);
    let ct: Vec<u8> = plain
        .iter()
        .zip(keystream.iter())
        .map(|(p, k)| p ^ k)
        .collect();

    let mut mac_h = blake3::Hasher::new_keyed(&mac_key);
    mac_h.update(PORTABLE_V1_MAGIC);
    mac_h.update(&[mode]);
    mac_h.update(&nonce);
    mac_h.update(&ct);
    let tag = mac_h.finalize();

    let mut out = Vec::with_capacity(PORTABLE_V1_MAGIC.len() + 1 + 24 + ct.len() + 32);
    out.extend_from_slice(PORTABLE_V1_MAGIC);
    out.push(mode);
    out.extend_from_slice(&nonce);
    out.extend_from_slice(&ct);
    out.extend_from_slice(tag.as_bytes());
    Ok(out)
}

/// Verifies the Encrypt-then-MAC tag in constant time and decrypts a `JDMV1` portable vault blob.
#[cfg(any(not(windows), test))]
fn open_portable_v1(blob: &[u8], key: &[u8; 32]) -> std::io::Result<Vec<u8>> {
    let header_len = PORTABLE_V1_MAGIC.len() + 1 + 24;
    if blob.len() < header_len + 32 || !blob.starts_with(PORTABLE_V1_MAGIC) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "invalid portable vault header",
        ));
    }
    let mode = blob[PORTABLE_V1_MAGIC.len()];
    let nonce = &blob[PORTABLE_V1_MAGIC.len() + 1..header_len];
    let ct = &blob[header_len..blob.len() - 32];
    let tag = &blob[blob.len() - 32..];

    let mac_key = blake3::derive_key("jenzo-portable-vault-v1-mac", key);
    let mut mac_h = blake3::Hasher::new_keyed(&mac_key);
    mac_h.update(PORTABLE_V1_MAGIC);
    mac_h.update(&[mode]);
    mac_h.update(nonce);
    mac_h.update(ct);
    let expected = mac_h.finalize();
    let mut diff = 0u8;
    for (a, b) in expected.as_bytes().iter().zip(tag.iter()) {
        diff |= a ^ b;
    }
    if diff != 0 {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "portable vault authentication failed",
        ));
    }

    let enc_key = blake3::derive_key("jenzo-portable-vault-v1-enc", key);
    let mut keystream = vec![0u8; ct.len()];
    blake3::Hasher::new_keyed(&enc_key)
        .update(nonce)
        .finalize_xof()
        .fill(&mut keystream);
    Ok(ct
        .iter()
        .zip(keystream.iter())
        .map(|(c, k)| c ^ k)
        .collect())
}

#[cfg(not(windows))]
fn portable_machine_key(vault_file: &Path) -> [u8; 32] {
    let mut h = blake3::Hasher::new();
    h.update(b"jenzo-portable-machine-key-v1");
    if let Ok(mid) = std::fs::read_to_string("/etc/machine-id")
        .or_else(|_| std::fs::read_to_string("/var/lib/dbus/machine-id"))
    {
        h.update(mid.trim().as_bytes());
    }
    if let Ok(user) = std::env::var("USER").or_else(|_| std::env::var("LOGNAME")) {
        h.update(user.as_bytes());
    }
    if let Some(parent) = vault_file.parent() {
        let canon = std::fs::canonicalize(parent).unwrap_or_else(|_| parent.to_path_buf());
        h.update(canon.to_string_lossy().as_bytes());
    }
    *h.finalize().as_bytes()
}

#[cfg(not(windows))]
fn portable_keyring_key(vault_file: &Path, create: bool) -> Option<[u8; 32]> {
    let scope = scope_id(vault_file.parent().unwrap_or(vault_file));
    if let Ok(Some(hex_key)) = os_keyring::read(&scope, "portable-vault-key")
        && let Ok(bytes) = hex::decode(hex_key.trim())
        && bytes.len() == 32
    {
        let mut out = [0u8; 32];
        out.copy_from_slice(&bytes);
        return Some(out);
    }
    if !create {
        return None;
    }
    let mut fresh = [0u8; 32];
    if getrandom::fill(&mut fresh).is_err() {
        return None;
    }
    if os_keyring::write(&scope, "portable-vault-key", &hex::encode(fresh)).is_ok() {
        Some(fresh)
    } else {
        None
    }
}

#[cfg(windows)]
fn portable_protect(plain: &[u8], _vault_file: &Path) -> std::io::Result<Vec<u8>> {
    windows_dpapi::protect(plain)
}

#[cfg(windows)]
fn portable_unprotect(cipher: &[u8], _vault_file: &Path) -> std::io::Result<Vec<u8>> {
    windows_dpapi::unprotect(cipher)
}

#[cfg(not(windows))]
fn portable_protect(plain: &[u8], vault_file: &Path) -> std::io::Result<Vec<u8>> {
    if let Some(key) = portable_keyring_key(vault_file, true) {
        return seal_portable_v1(plain, &key, PORTABLE_MODE_KEYRING);
    }
    tracing::warn!(
        "OS keyring unavailable in portable mode; encrypting vault with machine-scoped key + 0600 permissions"
    );
    let key = portable_machine_key(vault_file);
    seal_portable_v1(plain, &key, PORTABLE_MODE_MACHINE)
}

#[cfg(not(windows))]
fn portable_unprotect(cipher: &[u8], vault_file: &Path) -> std::io::Result<Vec<u8>> {
    if cipher.starts_with(PORTABLE_V1_MAGIC) && cipher.len() > PORTABLE_V1_MAGIC.len() {
        let mode = cipher[PORTABLE_V1_MAGIC.len()];
        let key = match mode {
            PORTABLE_MODE_KEYRING => portable_keyring_key(vault_file, false).ok_or_else(|| {
                std::io::Error::new(
                    std::io::ErrorKind::PermissionDenied,
                    "portable vault keyring key not found",
                )
            })?,
            PORTABLE_MODE_MACHINE => portable_machine_key(vault_file),
            _ => {
                return Err(std::io::Error::new(
                    std::io::ErrorKind::InvalidData,
                    "unsupported portable vault mode",
                ));
            }
        };
        return open_portable_v1(cipher, &key);
    }
    // Legacy plaintext JSON fallback so existing non-Windows portable vaults migrate seamlessly on next save.
    if cipher.first() == Some(&b'{') {
        return Ok(cipher.to_vec());
    }
    Err(std::io::Error::new(
        std::io::ErrorKind::InvalidData,
        "unrecognized portable vault format",
    ))
}

/// Validates and escapes a string interpolated into double-quoted macOS `security -i` commands.
#[cfg(any(target_os = "macos", test))]
fn escape_security_interactive_arg(raw: &str) -> std::io::Result<String> {
    if raw.bytes().any(|b| b < 0x20 || b == 0x7f) {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "keychain identifier contains control characters",
        ));
    }
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        if ch == '\\' || ch == '"' {
            out.push('\\');
        }
        out.push(ch);
    }
    Ok(out)
}

#[cfg(windows)]
mod windows_dpapi {
    use std::io;
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{
        CRYPT_INTEGER_BLOB, CRYPTPROTECT_UI_FORBIDDEN, CryptProtectData, CryptUnprotectData,
    };

    const ENTROPY: &[u8] = b"dev.jenzo.manager.portable.vault.v1";

    pub fn protect(plain: &[u8]) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(plain.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "vault too large"))?,
            pbData: plain.as_ptr() as *mut u8,
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: ENTROPY.len() as u32,
            pbData: ENTROPY.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` and `entropy` point to valid buffers for the duration of the call;
        // `output.pbData` is allocated by DPAPI and freed below via `LocalFree`.
        let ok = unsafe {
            CryptProtectData(
                &input,
                std::ptr::null(),
                &entropy,
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = unsafe {
            let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
            let v = slice.to_vec();
            LocalFree(output.pbData as _);
            v
        };
        Ok(bytes)
    }

    pub fn unprotect(cipher: &[u8]) -> io::Result<Vec<u8>> {
        let input = CRYPT_INTEGER_BLOB {
            cbData: u32::try_from(cipher.len())
                .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "vault too large"))?,
            pbData: cipher.as_ptr() as *mut u8,
        };
        let entropy = CRYPT_INTEGER_BLOB {
            cbData: ENTROPY.len() as u32,
            pbData: ENTROPY.as_ptr() as *mut u8,
        };
        let mut output = CRYPT_INTEGER_BLOB::default();
        // SAFETY: `input` and `entropy` remain valid; `output.pbData` is freed via `LocalFree`.
        let ok = unsafe {
            CryptUnprotectData(
                &input,
                std::ptr::null_mut(),
                &entropy,
                std::ptr::null_mut(),
                std::ptr::null(),
                CRYPTPROTECT_UI_FORBIDDEN,
                &mut output,
            )
        };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        let bytes = unsafe {
            let slice = std::slice::from_raw_parts(output.pbData, output.cbData as usize);
            let v = slice.to_vec();
            LocalFree(output.pbData as _);
            v
        };
        Ok(bytes)
    }
}

#[cfg(windows)]
mod windows_acl {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW,
        TRUSTEE_IS_SID, TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, NO_INHERITANCE,
        PROTECTED_DACL_SECURITY_INFORMATION, SUB_CONTAINERS_AND_OBJECTS_INHERIT, TOKEN_QUERY,
        TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    pub fn restrict_owner_only(path: &Path, is_dir: bool) -> io::Result<()> {
        let mut token: HANDLE = std::ptr::null_mut();
        // SAFETY: `GetCurrentProcess` returns a pseudo-handle; `token` is closed before returning.
        if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let mut needed: u32 = 0;
        unsafe {
            GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &mut needed);
        }
        if needed == 0 {
            unsafe { CloseHandle(token) };
            return Err(io::Error::last_os_error());
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr() as *mut core::ffi::c_void,
                needed,
                &mut needed,
            )
        };
        unsafe { CloseHandle(token) };
        if ok == 0 {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `buf` was populated by `GetTokenInformation(TokenUser)` and outlives `ea`.
        let user_sid = unsafe { (*(buf.as_ptr() as *const TOKEN_USER)).User.Sid };
        let ea = EXPLICIT_ACCESS_W {
            grfAccessPermissions: FILE_ALL_ACCESS,
            grfAccessMode: SET_ACCESS,
            grfInheritance: if is_dir {
                SUB_CONTAINERS_AND_OBJECTS_INHERIT
            } else {
                NO_INHERITANCE
            },
            Trustee: TRUSTEE_W {
                pMultipleTrustee: std::ptr::null_mut(),
                MultipleTrusteeOperation: 0,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: user_sid as *mut u16,
            },
        };
        let mut dacl: *mut ACL = std::ptr::null_mut();
        let err = unsafe { SetEntriesInAclW(1, &ea, std::ptr::null(), &mut dacl) };
        if err != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(err as i32));
        }
        let mut wide: Vec<u16> = path
            .as_os_str()
            .encode_wide()
            .chain(std::iter::once(0))
            .collect();
        let res = unsafe {
            SetNamedSecurityInfoW(
                wide.as_mut_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                dacl,
                std::ptr::null_mut(),
            )
        };
        unsafe { LocalFree(dacl as _) };
        if res != ERROR_SUCCESS {
            Err(io::Error::from_raw_os_error(res as i32))
        } else {
            Ok(())
        }
    }
}

// ----- OS Credential Store backends ---------------------------------------------------------

#[cfg(windows)]
mod os_keyring {
    use super::SERVICE_ID;
    use std::io;
    use windows_sys::Win32::Foundation::ERROR_NOT_FOUND;
    use windows_sys::Win32::Security::Credentials::{
        CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_GENERIC, CREDENTIALW, CredDeleteW, CredFree,
        CredReadW, CredWriteW,
    };

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn target(scope: &str, key: &str) -> Vec<u16> {
        to_wide(&format!("{SERVICE_ID}:{scope}:{key}"))
    }

    pub fn write(scope: &str, key: &str, value: &str) -> io::Result<()> {
        let mut target_w = target(scope, key);
        let mut user_w = to_wide("jenzo");
        let bytes = value.as_bytes();
        let blob_len = u32::try_from(bytes.len())
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "secret too large"))?;
        let cred = CREDENTIALW {
            Flags: 0,
            Type: CRED_TYPE_GENERIC,
            TargetName: target_w.as_mut_ptr(),
            Comment: std::ptr::null_mut(),
            LastWritten: unsafe { std::mem::zeroed() },
            CredentialBlobSize: blob_len,
            CredentialBlob: bytes.as_ptr() as *mut u8,
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            AttributeCount: 0,
            Attributes: std::ptr::null_mut(),
            TargetAlias: std::ptr::null_mut(),
            UserName: user_w.as_mut_ptr(),
        };
        // SAFETY: all pointers inside `cred` remain valid for the duration of `CredWriteW`.
        if unsafe { CredWriteW(&cred, 0) } == 0 {
            Err(io::Error::last_os_error())
        } else {
            Ok(())
        }
    }

    pub fn read(scope: &str, key: &str) -> io::Result<Option<String>> {
        let target_w = target(scope, key);
        let mut ptr: *mut CREDENTIALW = std::ptr::null_mut();
        // SAFETY: `target_w` is NUL-terminated; `ptr` is freed via `CredFree` on success.
        if unsafe { CredReadW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0, &mut ptr) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(None);
            }
            return Err(err);
        }
        let val = unsafe {
            let cred = &*ptr;
            let bytes = if cred.CredentialBlob.is_null() || cred.CredentialBlobSize == 0 {
                &[]
            } else {
                std::slice::from_raw_parts(cred.CredentialBlob, cred.CredentialBlobSize as usize)
            };
            let s = String::from_utf8(bytes.to_vec()).ok();
            CredFree(ptr as _);
            s
        };
        Ok(val)
    }

    pub fn delete(scope: &str, key: &str) -> io::Result<()> {
        let target_w = target(scope, key);
        if unsafe { CredDeleteW(target_w.as_ptr(), CRED_TYPE_GENERIC, 0) } == 0 {
            let err = io::Error::last_os_error();
            if err.raw_os_error() == Some(ERROR_NOT_FOUND as i32) {
                return Ok(());
            }
            return Err(err);
        }
        Ok(())
    }
}

#[cfg(target_os = "macos")]
mod os_keyring {
    use super::SERVICE_ID;
    use std::io::{self, Write};
    use std::process::{Command, Stdio};

    fn account(scope: &str, key: &str) -> String {
        format!("{scope}:{key}")
    }

    /// Uses `security -i` so the secret is sent over stdin and never exposed in process arguments.
    pub fn write(scope: &str, key: &str, value: &str) -> io::Result<()> {
        let mut child = Command::new("/usr/bin/security")
            .arg("-i")
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            // Hex-encode the value using `-X` and escape the account identifier so quotes/newlines
            // cannot inject extra `security -i` arguments or commands.
            let hex_val = hex::encode(value.as_bytes());
            let acct = super::escape_security_interactive_arg(&account(scope, key))?;
            writeln!(
                stdin,
                "add-generic-password -U -s \"{SERVICE_ID}\" -a \"{acct}\" -X {hex_val}"
            )?;
        }
        let out = child.wait_with_output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ))
        }
    }

    pub fn read(scope: &str, key: &str) -> io::Result<Option<String>> {
        let out = Command::new("/usr/bin/security")
            .args([
                "find-generic-password",
                "-s",
                SERVICE_ID,
                "-a",
                &account(scope, key),
                "-w",
            ])
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout)
            .trim_end_matches(['\r', '\n'])
            .to_string();
        Ok((!s.is_empty()).then_some(s))
    }

    pub fn delete(scope: &str, key: &str) -> io::Result<()> {
        let _ = Command::new("/usr/bin/security")
            .args([
                "delete-generic-password",
                "-s",
                SERVICE_ID,
                "-a",
                &account(scope, key),
            ])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }
}

#[cfg(all(unix, not(target_os = "macos")))]
mod os_keyring {
    use super::SERVICE_ID;
    use std::io::{self, Write};
    use std::process::{Command, Stdio};

    pub fn write(scope: &str, key: &str, value: &str) -> io::Result<()> {
        let mut child = Command::new("secret-tool")
            .args([
                "store",
                "--label=Jenzo Download Manager",
                "service",
                SERVICE_ID,
                "scope",
                scope,
                "key",
                key,
            ])
            .stdin(Stdio::piped())
            .stdout(Stdio::null())
            .stderr(Stdio::piped())
            .spawn()?;
        if let Some(mut stdin) = child.stdin.take() {
            stdin.write_all(value.as_bytes())?;
        }
        let out = child.wait_with_output()?;
        if out.status.success() {
            Ok(())
        } else {
            Err(io::Error::other(
                String::from_utf8_lossy(&out.stderr).trim().to_string(),
            ))
        }
    }

    pub fn read(scope: &str, key: &str) -> io::Result<Option<String>> {
        let out = Command::new("secret-tool")
            .args(["lookup", "service", SERVICE_ID, "scope", scope, "key", key])
            .stdin(Stdio::null())
            .output()?;
        if !out.status.success() {
            return Ok(None);
        }
        let s = String::from_utf8_lossy(&out.stdout).to_string();
        Ok((!s.is_empty()).then_some(s))
    }

    pub fn delete(scope: &str, key: &str) -> io::Result<()> {
        let _ = Command::new("secret-tool")
            .args(["clear", "service", SERVICE_ID, "scope", scope, "key", key])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ephemeral_store_roundtrip_and_delete() {
        let store = SecretStore::ephemeral();
        assert!(!store.has(KEY_HF_TOKEN));
        store.set(KEY_HF_TOKEN, "hf_test_12345");
        assert_eq!(store.get(KEY_HF_TOKEN).as_deref(), Some("hf_test_12345"));
        store.set(KEY_HF_TOKEN, "");
        assert!(!store.has(KEY_HF_TOKEN));

        let item_sec = ItemSecrets {
            auth_password: Some("pw123".into()),
            proxy_password: Some("px456".into()),
            cookies: Some("sid=xyz".into()),
            sensitive_headers: vec![("Authorization".into(), "Bearer tok".into())],
            ..Default::default()
        };
        store.set_item_secrets("id-1", &item_sec);
        assert_eq!(store.get_item_secrets("id-1"), Some(item_sec));
        store.delete_item_secrets("id-1");
        assert!(store.get_item_secrets("id-1").is_none());
    }

    #[test]
    fn extract_and_hydrate_strips_all_plaintext_secrets() {
        let mut raw = serde_json::json!({
            "url": "https://example.com/file.bin",
            "cookies": "session=secret-cookie",
            "auth": { "username": "alice", "password": "secret-password", "scheme": "basic" },
            "proxy": { "type": "http", "url": "http://127.0.0.1:8080", "username": "puser", "password": "secret-proxy-password" },
            "headers": [
                ["Authorization", "Bearer secret-bearer"],
                ["X-Api-Key", "secret-key"],
                ["X-Normal", "public-value"]
            ],
            "destination": { "dir": "/tmp" }
        });
        let extracted = extract_request_secrets(&mut raw);
        let dumped = raw.to_string();
        assert!(!dumped.contains("secret-cookie"), "{dumped}");
        assert!(!dumped.contains("secret-password"), "{dumped}");
        assert!(!dumped.contains("secret-proxy-password"), "{dumped}");
        assert!(!dumped.contains("secret-bearer"), "{dumped}");
        assert!(!dumped.contains("secret-key"), "{dumped}");
        assert!(dumped.contains("alice"), "{dumped}");
        assert!(dumped.contains("public-value"), "{dumped}");

        let mut req: jenzo_engine::DownloadRequest = serde_json::from_value(raw).unwrap();
        hydrate_request_secrets(&mut req, &extracted);
        assert_eq!(req.cookies.as_deref(), Some("session=secret-cookie"));
        assert_eq!(req.auth.as_ref().unwrap().password, "secret-password");
        assert!(
            req.headers
                .iter()
                .any(|(k, v)| k == "Authorization" && v == "Bearer secret-bearer")
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_dpapi_and_acl_work() {
        let dir = tempfile::tempdir().unwrap();
        restrict_owner_only(dir.path(), true).unwrap();
        let file = dir.path().join("vault.dpapi");
        let plain = b"{\"settings:hugging_face:token\":\"hf_secret_dpapi\"}";
        let cipher = portable_protect(plain, &file).unwrap();
        assert_ne!(cipher, plain);
        assert!(!String::from_utf8_lossy(&cipher).contains("hf_secret_dpapi"));
        write_private_file(&file, &cipher).unwrap();
        let read_back = std::fs::read(&file).unwrap();
        assert_eq!(portable_unprotect(&read_back, &file).unwrap(), plain);
    }

    #[test]
    fn portable_v1_authenticated_encryption_roundtrip_and_tamper_rejection() {
        let key = [0x42u8; 32];
        let plain = b"{\"settings:hugging_face:token\":\"hf_portable_secret\"}";
        for mode in [PORTABLE_MODE_KEYRING, PORTABLE_MODE_MACHINE] {
            let mut blob = seal_portable_v1(plain, &key, mode).unwrap();
            assert!(blob.starts_with(PORTABLE_V1_MAGIC));
            assert!(!String::from_utf8_lossy(&blob).contains("hf_portable_secret"));
            assert_eq!(open_portable_v1(&blob, &key).unwrap(), plain);
            // Tampering with ciphertext or tag must fail authentication.
            let last = blob.len() - 1;
            blob[last] ^= 0x01;
            assert!(open_portable_v1(&blob, &key).is_err());
        }
    }

    #[test]
    fn security_interactive_arg_escaping_and_sensitive_headers() {
        assert_eq!(
            escape_security_interactive_arg(r#"scope:a"b\c"#).unwrap(),
            r#"scope:a\"b\\c"#
        );
        assert!(escape_security_interactive_arg("bad\nadd-generic-password").is_err());
        assert!(escape_security_interactive_arg("bad\rline").is_err());
        assert!(is_sensitive_header_name("X-Access-Token"));
        assert!(is_sensitive_header_name("api-key"));
        assert!(is_sensitive_header_name("X-Session-Token"));
    }
}
