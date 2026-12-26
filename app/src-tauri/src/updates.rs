//! In-app updates: GitHub's `latest.json` → download the signed package → checkpoint every
//! download → install → restart into the new version.
//!
//! When `latest.json` is absent (for example, an unsigned release) or lacks an entry for the
//! current target, [`check_update`] falls back to GitHub's Releases API and offers a manual link
//! (`can_install: false`) instead of failing silently or auto-installing an unverified binary.

use std::sync::atomic::Ordering;
use std::time::Duration;

use jenzo_core::manager::Core;
use serde::{Deserialize, Serialize};
use tauri::{AppHandle, Emitter, Manager};
use tauri_plugin_updater::UpdaterExt;

use crate::commands::CmdResult;

const GITHUB_LATEST_RELEASE_URL: &str =
    "https://api.github.com/repos/Jenzo0/jenzo-download-manager/releases/latest";
const GITHUB_API_TIMEOUT: Duration = Duration::from_secs(10);
const MAX_GITHUB_RELEASE_BYTES: usize = 2 * 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateInfo {
    pub version: String,
    pub current: String,
    pub notes: Option<String>,
    /// `false` where the app can't replace itself (deb/rpm, portable, or unsigned release): offer the release page instead.
    pub can_install: bool,
}

#[derive(Debug, Deserialize)]
struct GitHubRelease {
    tag_name: String,
    #[serde(default)]
    body: Option<String>,
    #[serde(default)]
    draft: bool,
    #[serde(default)]
    prerelease: bool,
}

#[derive(Debug, Clone, PartialEq, Eq)]
enum PreReleaseId {
    Numeric(u64),
    AlphaNumeric(String),
}

impl Ord for PreReleaseId {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (Self::Numeric(a), Self::Numeric(b)) => a.cmp(b),
            (Self::Numeric(_), Self::AlphaNumeric(_)) => std::cmp::Ordering::Less,
            (Self::AlphaNumeric(_), Self::Numeric(_)) => std::cmp::Ordering::Greater,
            (Self::AlphaNumeric(a), Self::AlphaNumeric(b)) => a.cmp(b),
        }
    }
}

impl PartialOrd for PreReleaseId {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SemVer {
    major: u64,
    minor: u64,
    patch: u64,
    pre: Vec<PreReleaseId>,
}

impl SemVer {
    fn parse(raw: &str) -> Result<Self, String> {
        let trimmed = raw.trim();
        let without_v = trimmed
            .strip_prefix('v')
            .or_else(|| trimmed.strip_prefix('V'))
            .unwrap_or(trimmed);
        let core_and_pre = without_v
            .split_once('+')
            .map(|(head, _)| head)
            .unwrap_or(without_v);
        let (core, pre_raw) = match core_and_pre.split_once('-') {
            Some((c, p)) => {
                if p.is_empty() {
                    return Err(format!("Invalid semver prerelease in '{raw}'"));
                }
                (c, Some(p))
            }
            None => (core_and_pre, None),
        };
        let mut parts = core.split('.');
        let parse_num = |part: Option<&str>| -> Result<u64, String> {
            let p = part.ok_or_else(|| format!("Invalid semver version '{raw}'"))?;
            if p.is_empty() || !p.bytes().all(|b| b.is_ascii_digit()) {
                return Err(format!("Invalid semver version '{raw}'"));
            }
            p.parse::<u64>()
                .map_err(|_| format!("Invalid semver number in '{raw}'"))
        };
        let major = parse_num(parts.next())?;
        let minor = parse_num(parts.next())?;
        let patch = parse_num(parts.next())?;
        if parts.next().is_some() {
            return Err(format!("Invalid semver version '{raw}'"));
        }
        let pre = match pre_raw {
            Some(p) => {
                let mut ids = Vec::new();
                for seg in p.split('.') {
                    if seg.is_empty()
                        || !seg.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-')
                    {
                        return Err(format!("Invalid semver prerelease segment in '{raw}'"));
                    }
                    if seg.bytes().all(|b| b.is_ascii_digit()) {
                        let num = seg
                            .parse::<u64>()
                            .map_err(|_| format!("Invalid semver prerelease number in '{raw}'"))?;
                        ids.push(PreReleaseId::Numeric(num));
                    } else {
                        ids.push(PreReleaseId::AlphaNumeric(seg.to_string()));
                    }
                }
                ids
            }
            None => Vec::new(),
        };
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl Ord for SemVer {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre.is_empty(), other.pre.is_empty()) {
                (true, true) => std::cmp::Ordering::Equal,
                (true, false) => std::cmp::Ordering::Greater,
                (false, true) => std::cmp::Ordering::Less,
                (false, false) => self.pre.cmp(&other.pre),
            })
    }
}

impl PartialOrd for SemVer {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// Pure helper comparing `candidate` against `current` using SemVer 2.0.0 precedence.
pub(crate) fn is_newer_version(candidate: &str, current: &str) -> Result<bool, String> {
    let cand = SemVer::parse(candidate)?;
    let curr = SemVer::parse(current)?;
    Ok(cand > curr)
}

/// Parses a GitHub `/releases/latest` JSON payload and returns an `UpdateInfo` with
/// `can_install: false` when a newer non-draft, non-prerelease version is available.
pub(crate) fn parse_github_release(
    payload: &[u8],
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    let release: GitHubRelease = serde_json::from_slice(payload)
        .map_err(|e| format!("Invalid GitHub release payload: {e}"))?;
    if release.draft || release.prerelease {
        return Ok(None);
    }
    let trimmed_tag = release.tag_name.trim();
    let version = trimmed_tag
        .strip_prefix('v')
        .or_else(|| trimmed_tag.strip_prefix('V'))
        .unwrap_or(trimmed_tag)
        .to_string();
    if !is_newer_version(&version, current_version)? {
        return Ok(None);
    }
    let notes = release.body.and_then(|b| {
        let trimmed = b.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.to_string())
        }
    });
    Ok(Some(UpdateInfo {
        version,
        current: current_version.to_string(),
        notes,
        can_install: false,
    }))
}

async fn check_github_release(
    api_url: &str,
    current_version: &str,
) -> Result<Option<UpdateInfo>, String> {
    let client = reqwest::Client::builder()
        .timeout(GITHUB_API_TIMEOUT)
        .user_agent("jenzo-download-manager")
        .build()
        .map_err(|e| format!("Failed to build HTTP client: {e}"))?;
    let resp = client
        .get(api_url)
        .header(reqwest::header::ACCEPT, "application/vnd.github+json")
        .send()
        .await
        .map_err(|e| format!("GitHub release request failed: {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!(
            "GitHub release check returned HTTP {}",
            status.as_u16()
        ));
    }
    if let Some(len) = resp.content_length()
        && len > MAX_GITHUB_RELEASE_BYTES as u64
    {
        return Err("GitHub release payload exceeds size limit".to_string());
    }
    let bytes = resp
        .bytes()
        .await
        .map_err(|e| format!("Failed reading GitHub release response: {e}"))?;
    if bytes.len() > MAX_GITHUB_RELEASE_BYTES {
        return Err("GitHub release payload exceeds size limit".to_string());
    }
    parse_github_release(&bytes, current_version)
}

/// Only installs the updater can replace in place: the per-user setup (NSIS), the macOS app
/// and the AppImage. MSI (per-machine) would get a second, per-user copy, deb/rpm belong to the
/// package manager and the portable zip must stay portable — those get the release page instead.
fn can_self_update() -> bool {
    use tauri::utils::config::BundleType;
    let portable = std::env::current_exe()
        .ok()
        .and_then(|e| e.parent().map(|d| d.join("portable.txt").exists()))
        .unwrap_or(false);
    if portable {
        return false;
    }
    match tauri::utils::platform::bundle_type() {
        Some(BundleType::Nsis | BundleType::App) => true,
        Some(BundleType::AppImage) => std::env::var_os("APPIMAGE").is_some(),
        _ => false,
    }
}

#[tauri::command]
pub async fn check_update(app: AppHandle) -> CmdResult<Option<UpdateInfo>> {
    let updater_err = match app.updater() {
        Ok(updater) => match updater.check().await {
            Ok(update) => {
                return Ok(update.map(|u| UpdateInfo {
                    version: u.version.clone(),
                    current: u.current_version.clone(),
                    notes: u.body.clone(),
                    can_install: can_self_update(),
                }));
            }
            Err(e) => {
                tracing::info!("tauri updater check failed, trying GitHub Releases fallback: {e}");
                e.to_string()
            }
        },
        Err(e) => {
            tracing::info!("tauri updater unavailable, trying GitHub Releases fallback: {e}");
            e.to_string()
        }
    };

    check_github_release(GITHUB_LATEST_RELEASE_URL, env!("CARGO_PKG_VERSION"))
        .await
        .map_err(|gh_err| {
            tracing::info!("GitHub Releases fallback failed: {gh_err}");
            format!("{updater_err}; {gh_err}")
        })
}

#[tauri::command]
pub async fn install_update(app: AppHandle) -> CmdResult<()> {
    if !can_self_update() {
        return Err("This installation is updated by your package manager or by hand.".into());
    }
    let update = app
        .updater()
        .map_err(|e| e.to_string())?
        .check()
        .await
        .map_err(|e| e.to_string())?
        .ok_or("JDM is up to date.")?;
    tracing::info!("downloading update {}", update.version);
    let mut received = 0u64;
    let bytes = update
        .download(
            |chunk, total| {
                received += chunk as u64;
                let _ = app.emit("update-progress", (received, total));
            },
            || {},
        )
        .await
        .map_err(|e| format!("Download failed: {e}"))?;
    install_and_restart(&app, update, bytes).await
}

/// Windows: the installer replaces the running app and exits it, so everything is saved
/// first, keeping services alive until installer launch succeeds. macOS/Linux: the
/// bundle is replaced in place first, so a failure leaves the app fully working.
async fn install_and_restart(
    app: &AppHandle,
    update: tauri_plugin_updater::Update,
    bytes: Vec<u8>,
) -> CmdResult<()> {
    #[cfg(windows)]
    {
        let core = app.try_state::<Core>();
        if let Some(c) = &core {
            c.prepare_restart().await.map_err(|e| e.to_string())?;
        }
        crate::QUITTING.store(true, Ordering::SeqCst);
        tracing::info!("installing update {}", update.version);
        if let Err(e) = update.install(bytes) {
            crate::QUITTING.store(false, Ordering::SeqCst);
            if let Some(c) = core
                && let Err(err) = c.cancel_restart()
            {
                tracing::error!("Cancelling restart: {err}");
            }
            return Err(format!("Install failed: {e}"));
        }
        app.restart();
    }
    #[cfg(not(windows))]
    {
        tracing::info!("installing update {}", update.version);
        update
            .install(bytes)
            .map_err(|e| format!("Install failed: {e}"))?;
        shutdown_for_restart(app).await;
        app.restart();
    }
}

/// Checkpoint every download and remember what was running, so it continues after the restart.
#[cfg(not(windows))]
async fn shutdown_for_restart(app: &AppHandle) {
    crate::QUITTING.store(true, Ordering::SeqCst);
    if let Some(core) = app.try_state::<Core>() {
        core.shutdown_for_restart().await;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn semver_comparison_handles_numeric_prerelease_and_prefixes() {
        assert_eq!(is_newer_version("v1.0.3", "1.0.2"), Ok(true));
        assert_eq!(is_newer_version("1.10.0", "1.9.2"), Ok(true));
        assert_eq!(is_newer_version("2.0.0", "1.99.99"), Ok(true));
        assert_eq!(is_newer_version("v1.0.2+build.1", "1.0.2"), Ok(false));
        assert_eq!(is_newer_version("1.0.1", "1.0.2"), Ok(false));
        assert_eq!(is_newer_version("1.0.3", "1.0.3-rc.1"), Ok(true));
        assert_eq!(is_newer_version("1.0.3-rc.1", "1.0.3"), Ok(false));
        assert_eq!(is_newer_version("1.0.3-beta.11", "1.0.3-beta.2"), Ok(true));
        assert!(is_newer_version("nightly", "1.0.2").is_err());
    }

    #[test]
    fn parse_github_release_returns_manual_update_when_newer() {
        let json = br###"{
            "tag_name": "v1.0.3",
            "body": "## What's New in v1.0.3\n\n- Fixes",
            "draft": false,
            "prerelease": false
        }"###;
        let info = parse_github_release(json, "1.0.2")
            .expect("valid release JSON")
            .expect("newer release expected");
        assert_eq!(
            info,
            UpdateInfo {
                version: "1.0.3".to_string(),
                current: "1.0.2".to_string(),
                notes: Some("## What's New in v1.0.3\n\n- Fixes".to_string()),
                can_install: false,
            }
        );
    }

    #[test]
    fn parse_github_release_returns_none_when_up_to_date_or_older() {
        let same =
            br#"{"tag_name": "v1.0.2", "body": "Same", "draft": false, "prerelease": false}"#;
        assert_eq!(parse_github_release(same, "1.0.2"), Ok(None));

        let older =
            br#"{"tag_name": "v1.0.1", "body": "Old", "draft": false, "prerelease": false}"#;
        assert_eq!(parse_github_release(older, "1.0.2"), Ok(None));
    }

    #[test]
    fn parse_github_release_skips_drafts_and_prereleases() {
        let draft =
            br#"{"tag_name": "v1.1.0", "body": "Draft", "draft": true, "prerelease": false}"#;
        assert_eq!(parse_github_release(draft, "1.0.2"), Ok(None));

        let prerelease =
            br#"{"tag_name": "v1.1.0", "body": "Pre", "draft": false, "prerelease": true}"#;
        assert_eq!(parse_github_release(prerelease, "1.0.2"), Ok(None));
    }

    #[test]
    fn parse_github_release_rejects_malformed_json_or_tag() {
        assert!(parse_github_release(b"{not json", "1.0.2").is_err());
        let bad_tag = br#"{"tag_name": "latest", "draft": false, "prerelease": false}"#;
        assert!(parse_github_release(bad_tag, "1.0.2").is_err());
    }

    #[tokio::test]
    async fn check_github_release_sends_required_headers_and_handles_http_errors() {
        let listener = TcpListener::bind("127.0.0.1:0").await.expect("bind");
        let addr = listener.local_addr().expect("addr");

        let server = tokio::spawn(async move {
            // Request 1: 200 OK with newer release
            let (mut sock, _) = listener.accept().await.expect("accept 1");
            let mut buf = [0u8; 4096];
            let n = sock.read(&mut buf).await.expect("read 1");
            let req = String::from_utf8_lossy(&buf[..n]).to_ascii_lowercase();
            assert!(
                req.contains("user-agent: jenzo-download-manager\r\n"),
                "req: {req}"
            );
            assert!(
                req.contains("accept: application/vnd.github+json\r\n"),
                "req: {req}"
            );
            let body = r#"{"tag_name":"v1.0.3","body":"Notes","draft":false,"prerelease":false}"#;
            let resp = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            sock.write_all(resp.as_bytes()).await.expect("write 1");

            // Request 2: 404 Not Found
            let (mut sock2, _) = listener.accept().await.expect("accept 2");
            let _ = sock2.read(&mut buf).await;
            let resp2 = "HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
            sock2.write_all(resp2.as_bytes()).await.expect("write 2");
        });

        let url = format!("http://{addr}/repos/Jenzo0/jenzo-download-manager/releases/latest");
        let ok_res = check_github_release(&url, "1.0.2")
            .await
            .expect("200 OK should succeed")
            .expect("newer release expected");
        assert_eq!(ok_res.version, "1.0.3");
        assert!(!ok_res.can_install);

        let err_res = check_github_release(&url, "1.0.2").await;
        assert!(err_res.is_err());

        server.await.expect("server join");
    }
}
