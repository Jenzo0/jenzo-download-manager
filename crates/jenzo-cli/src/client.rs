//! Loopback client and symlink-safe discovery for JDM's Scoped Local API (`127.0.0.1`).

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result, anyhow};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::Value;
use url::Url;

const MAX_DISCOVERY_BYTES: u64 = 64 * 1024;
const REQUEST_TIMEOUT: Duration = Duration::from_secs(30);

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DiscoveryInfo {
    pub port: u16,
    #[serde(default)]
    pub token: Option<String>,
}

/// Authenticated HTTP client talking strictly to JDM's localhost Scoped Local API.
#[derive(Clone)]
pub struct ApiClient {
    base_url: String,
    token: String,
    http: reqwest::Client,
}

impl ApiClient {
    /// Connects using `JENZO_API_URL` / `JENZO_API_TOKEN` environment variables or falls back to
    /// reading owner-only `api.json` inside JDM's data directory.
    pub fn connect(url_override: Option<&str>, token_override: Option<&str>) -> Result<Self> {
        let env_url = std::env::var("JENZO_API_URL")
            .ok()
            .filter(|s| !s.trim().is_empty());
        let env_tok = std::env::var("JENZO_API_TOKEN")
            .ok()
            .filter(|s| !s.trim().is_empty());

        let discovery = read_discovery(&data_dir()).ok();

        let base_url = url_override
            .map(str::to_string)
            .or(env_url)
            .or_else(|| discovery.as_ref().map(|d| format!("http://127.0.0.1:{}", d.port)))
            .ok_or_else(|| {
                anyhow!(
                    "JDM Local API not found. Enable Settings -> Local API in Jenzo Download Manager, \
                     or set JENZO_API_URL and JENZO_API_TOKEN."
                )
            })?;

        let parsed = Url::parse(&base_url).context("invalid JENZO_API_URL")?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(anyhow!("unsupported API URL scheme: {}", parsed.scheme()));
        }
        let host = parsed.host_str().unwrap_or("").to_ascii_lowercase();
        if host != "127.0.0.1" && host != "localhost" && host != "::1" && host != "[::1]" {
            return Err(anyhow!(
                "refusing non-loopback JDM API host '{host}' (Local API is localhost-only)"
            ));
        }

        let token = token_override
            .map(str::to_string)
            .or(env_tok)
            .or_else(|| discovery.and_then(|d| d.token))
            .ok_or_else(|| {
                anyhow!("Missing API token. Create a scoped token in JDM (or set JENZO_API_TOKEN).")
            })?;

        Self::new(base_url, token)
    }

    pub fn new(base_url: String, token: String) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(REQUEST_TIMEOUT)
            .no_proxy()
            .user_agent(format!("jdm-cli/{}", env!("CARGO_PKG_VERSION")))
            .build()?;
        Ok(Self {
            base_url: base_url.trim_end_matches('/').to_string(),
            token,
            http,
        })
    }

    pub async fn get_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .http
            .get(url)
            .bearer_auth(&self.token)
            .send()
            .await
            .context("failed to reach JDM Local API")?;
        decode_response(resp).await
    }

    pub async fn post_json<T: DeserializeOwned>(&self, path: &str, body: &Value) -> Result<T> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .http
            .post(url)
            .bearer_auth(&self.token)
            .json(body)
            .send()
            .await
            .context("failed to reach JDM Local API")?;
        decode_response(resp).await
    }

    pub async fn delete_json<T: DeserializeOwned>(&self, path: &str) -> Result<T> {
        let url = format!("{}{}", self.base_url, path);
        let resp = self
            .http
            .delete(url)
            .bearer_auth(&self.token)
            .send()
            .await
            .context("failed to reach JDM Local API")?;
        decode_response(resp).await
    }
}

async fn decode_response<T: DeserializeOwned>(resp: reqwest::Response) -> Result<T> {
    let status = resp.status();
    let text = resp.text().await?;
    if !status.is_success() {
        if let Ok(v) = serde_json::from_str::<Value>(&text)
            && let Some(msg) = v.get("error").and_then(|e| e.as_str())
        {
            return Err(anyhow!("HTTP {}: {msg}", status.as_u16()));
        }
        return Err(anyhow!("HTTP {}: {}", status.as_u16(), text.trim()));
    }
    serde_json::from_str(&text).with_context(|| format!("invalid JSON from JDM API: {text}"))
}

fn data_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("JENZO_DATA_DIR") {
        return PathBuf::from(dir);
    }
    if let Ok(exe) = std::env::current_exe()
        && let Some(dir) = exe.parent()
        && dir.join("portable.txt").exists()
    {
        return dir.join("data");
    }
    let base = dirs::data_dir().unwrap_or_else(|| PathBuf::from("."));
    if cfg!(target_os = "linux") {
        base.join("jenzo")
    } else {
        base.join("Jenzo")
    }
}

/// Reads `api.json` with symlink rejection and a strict 64 KiB cap.
pub fn read_discovery(dir: &Path) -> Result<DiscoveryInfo> {
    let path = dir.join("api.json");
    let meta = std::fs::symlink_metadata(&path)?;
    if meta.file_type().is_symlink() || !meta.is_file() {
        return Err(anyhow!("api.json is not a regular file"));
    }
    if meta.len() > MAX_DISCOVERY_BYTES {
        return Err(anyhow!("api.json exceeds size cap"));
    }
    let text = std::fs::read_to_string(&path)?;
    serde_json::from_str(&text).context("invalid api.json")
}
