//! Versioned, opt-in, localhost-only (`127.0.0.1`) Scoped Local API (`/api/v1/*`).
//!
//! Security model:
//! - Disabled by default (`Settings.local_api.enabled == false`).
//! - Binds strictly to `127.0.0.1:<port>` (never `0.0.0.0`).
//! - Authenticates every endpoint with SHA-256-hashed scoped Bearer tokens (`read`,
//!   `downloads:write`, `models`, `admin`) — plaintext tokens are never persisted in SQLite.
//! - Rejects browser cross-origin requests (`Origin` header present → `403`) and DNS-rebinding
//!   attempts (non-loopback `Host` header → `403`).
//! - Enforces a `4 MiB` request body limit and sliding-window rate limiting (`429` after 20
//!   failed authentication attempts within 10 seconds).
//! - Exposes only sanitized public DTOs (`PublicDownloadItem`) — **never** cookies, passwords,
//!   auth headers, Hugging Face tokens, proxy credentials, or raw request payloads.

use std::collections::VecDeque;
use std::convert::Infallible;
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{DefaultBodyLimit, Path as AxumPath, Query, State};
use axum::http::{HeaderMap, StatusCode};
use axum::response::sse::{Event as SseEvent, KeepAlive, Sse};
use axum::routing::{get, post};
use axum::{Json, Router};
use futures_util::stream::{self, Stream};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::broadcast;

use crate::automation::AutomationLogEntry;
use crate::events::CoreEvent;
use crate::manager::{Core, NewItem, StartMode};
use crate::model::{DownloadItem, Queue, Status};
use crate::models::{LocalLibraryReport, ModelDownloadRequest, ModelInspection};

const MAX_API_BODY_BYTES: usize = 4 * 1024 * 1024;
const AUTH_FAIL_WINDOW: Duration = Duration::from_secs(10);
const MAX_AUTH_FAILURES: usize = 20;

/// Permission scope granted to a Local API Bearer token.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApiScope {
    /// Read downloads (sanitized), stats, queues, automation logs, local models, events, OpenAPI.
    Read,
    /// Add/pause/resume/remove downloads, import Metalink, start/stop queues.
    DownloadsWrite,
    /// Inspect and queue AI models (Ollama, GitHub Releases).
    Models,
    /// Trigger RSS polling and manage tokens/automation.
    Admin,
}

/// Stored metadata for one Local API token (never holds plaintext token material).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiTokenRecord {
    pub id: String,
    pub name: String,
    pub scopes: Vec<ApiScope>,
    /// Lowercase hex SHA-256 of the bearer token.
    pub token_sha256: String,
    pub created_at_ms: i64,
}

/// Newly minted API token returned ONCE to the creator.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct CreatedApiToken {
    pub record: ApiTokenRecord,
    pub token: String,
}

/// Opt-in Local API settings persisted in `Settings`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(default, rename_all = "camelCase")]
pub struct LocalApiSettings {
    /// Disabled by default (opt-in).
    pub enabled: bool,
    /// Loopback TCP port (`0` = ephemeral OS-assigned port).
    pub port: u16,
    /// Security guard: keep `false` unless intentionally allowing API/MCP callers to queue
    /// loopback, LAN, or private-network URLs.
    pub allow_private_network: bool,
    /// Hashed scoped API tokens (plaintext tokens are never stored here).
    pub tokens: Vec<ApiTokenRecord>,
}

/// Owner-only discovery file written to `<data_dir>/api.json` while the Local API is running.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiDiscoveryInfo {
    pub port: u16,
    pub pid: u32,
    pub version: String,
    /// Present only when the user explicitly created a CLI discovery token.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
}

/// Sanitized download DTO exposed over the Local API / CLI / MCP.
/// Intentionally omits `request`, `resume`, `cookies`, `headers`, `auth`, and `proxy`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PublicDownloadItem {
    pub id: String,
    pub url: String,
    pub file_name: String,
    pub save_dir: PathBuf,
    pub size: Option<u64>,
    pub downloaded: u64,
    pub speed: u64,
    pub status: Status,
    pub category: String,
    pub queue_id: Option<String>,
    pub added_at: i64,
    pub finished_at: Option<i64>,
    pub error: Option<String>,
}

impl PublicDownloadItem {
    fn from_item(d: &DownloadItem, speed: u64) -> Self {
        Self {
            id: d.id.clone(),
            url: crate::privacy::public_url(&d.url),
            file_name: d.file_name.clone(),
            save_dir: d.save_dir.clone(),
            size: d.size,
            downloaded: d.downloaded,
            speed,
            status: d.status,
            category: d.category.clone(),
            queue_id: d.queue_id.clone(),
            added_at: d.added_at,
            finished_at: d.finished_at,
            error: d.error.as_deref().map(crate::privacy::redact_log_line),
        }
    }
}

impl From<&DownloadItem> for PublicDownloadItem {
    fn from(d: &DownloadItem) -> Self {
        Self::from_item(d, 0)
    }
}

/// Aggregate transfer statistics returned by `GET /api/v1/stats`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ApiStats {
    pub version: String,
    pub total_items: usize,
    pub active_items: usize,
    pub paused_items: usize,
    pub completed_items: usize,
    pub failed_items: usize,
    pub total_speed_bps: u64,
    pub total_downloaded_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApiErrorBody {
    error: String,
}

type ApiResult<T> = Result<Json<T>, (StatusCode, Json<ApiErrorBody>)>;

fn api_err(status: StatusCode, msg: impl Into<String>) -> (StatusCode, Json<ApiErrorBody>) {
    (status, Json(ApiErrorBody { error: msg.into() }))
}

/// Generates a cryptographically random `jdm_<64 hex>` bearer token and its hashed record.
pub fn mint_token(name: impl Into<String>, scopes: Vec<ApiScope>) -> CreatedApiToken {
    let mut raw = [0u8; 32];
    getrandom::fill(&mut raw).expect("OS random source");
    let token = format!("jdm_{}", hex::encode(raw));
    let token_sha256 = sha256_hex(token.as_bytes());
    let record = ApiTokenRecord {
        id: uuid::Uuid::new_v4().simple().to_string(),
        name: name.into(),
        scopes,
        token_sha256,
        created_at_ms: chrono::Utc::now().timestamp_millis(),
    };
    CreatedApiToken { record, token }
}

pub fn sha256_hex(bytes: &[u8]) -> String {
    let mut h = Sha256::new();
    h.update(bytes);
    hex::encode(h.finalize())
}

fn ct_eq(a: &[u8], b: &[u8]) -> bool {
    if a.len() != b.len() {
        return false;
    }
    let mut diff = 0u8;
    for (x, y) in a.iter().zip(b.iter()) {
        diff |= x ^ y;
    }
    diff == 0
}

#[derive(Clone)]
struct ApiState {
    core: Core,
    port: u16,
    auth_failures: Arc<Mutex<VecDeque<Instant>>>,
}

/// Running localhost-only Scoped Local API server handle.
pub struct LocalApiServer {
    pub info: ApiDiscoveryInfo,
    file: PathBuf,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
}

impl LocalApiServer {
    /// Starts the Local API server bound strictly to `127.0.0.1:<port>`.
    pub async fn start(
        core: Core,
        port: u16,
        discovery_file: &Path,
        discovery_token: Option<String>,
    ) -> std::io::Result<Self> {
        let listener =
            tokio::net::TcpListener::bind(SocketAddr::from(([127, 0, 0, 1], port))).await?;
        let bound_port = listener.local_addr()?.port();
        let state = ApiState {
            core,
            port: bound_port,
            auth_failures: Arc::new(Mutex::new(VecDeque::new())),
        };
        let app = Router::new()
            .route("/api/v1/health", get(health))
            .route("/api/v1/openapi.json", get(openapi))
            .route("/api/v1/stats", get(stats))
            .route("/api/v1/usage", get(usage))
            .route("/api/v1/library", get(library))
            .route("/api/v1/downloads", get(list_downloads).post(add_download))
            .route("/api/v1/downloads/metalink", post(add_metalink))
            .route(
                "/api/v1/downloads/{id}",
                get(get_download).delete(delete_download),
            )
            .route("/api/v1/downloads/{id}/pause", post(pause_download))
            .route("/api/v1/downloads/{id}/resume", post(resume_download))
            .route("/api/v1/queues", get(list_queues))
            .route("/api/v1/queues/{id}/start", post(start_queue))
            .route("/api/v1/queues/{id}/stop", post(stop_queue))
            .route("/api/v1/models/ollama", get(inspect_ollama))
            .route("/api/v1/models/github", get(inspect_github))
            .route("/api/v1/models/local", get(scan_local_models))
            .route("/api/v1/models/download", post(download_model))
            .route("/api/v1/automation/logs", get(automation_logs))
            .route("/api/v1/automation/rss/poll", post(poll_rss_now))
            .route("/api/v1/events", get(events_sse))
            .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES))
            .with_state(state);

        let (tx, rx) = tokio::sync::oneshot::channel::<()>();
        tokio::spawn(async move {
            let server = axum::serve(listener, app).with_graceful_shutdown(async {
                let _ = rx.await;
            });
            if let Err(e) = server.await {
                tracing::error!("local API server stopped: {e}");
            }
        });
        let info = ApiDiscoveryInfo {
            port: bound_port,
            pid: std::process::id(),
            version: crate::APP_VERSION.to_string(),
            token: discovery_token,
        };
        let bytes = serde_json::to_vec_pretty(&info)?;
        crate::secrets::write_private_file(discovery_file, &bytes)?;
        tracing::info!(port = bound_port, "scoped local API listening on 127.0.0.1");
        Ok(Self {
            info,
            file: discovery_file.to_path_buf(),
            shutdown: Some(tx),
        })
    }
}

impl Drop for LocalApiServer {
    fn drop(&mut self) {
        if let Some(tx) = self.shutdown.take() {
            let _ = tx.send(());
        }
        if let Ok(text) = std::fs::read_to_string(&self.file)
            && serde_json::from_str::<ApiDiscoveryInfo>(&text)
                .is_ok_and(|i| i.port == self.info.port && i.pid == self.info.pid)
        {
            let _ = std::fs::remove_file(&self.file);
        }
    }
}

fn local_origin_allowed(state: &ApiState, headers: &HeaderMap) -> bool {
    if headers.contains_key(axum::http::header::ORIGIN) {
        return false;
    }
    if let Some(host) = headers
        .get(axum::http::header::HOST)
        .and_then(|v| v.to_str().ok())
    {
        let h = host.trim().to_ascii_lowercase();
        let expected_ip = format!("127.0.0.1:{}", state.port);
        let expected_lh = format!("localhost:{}", state.port);
        if h != expected_ip && h != expected_lh && h != "127.0.0.1" && h != "localhost" {
            return false;
        }
    }
    true
}

fn authorize(
    state: &ApiState,
    headers: &HeaderMap,
    required: ApiScope,
) -> Result<(), (StatusCode, Json<ApiErrorBody>)> {
    if !local_origin_allowed(state, headers) {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "Cross-origin or non-loopback Host rejected",
        ));
    }
    let now = Instant::now();
    {
        let mut q = state.auth_failures.lock();
        while q
            .front()
            .is_some_and(|t| now.saturating_duration_since(*t) > AUTH_FAIL_WINDOW)
        {
            q.pop_front();
        }
        if q.len() >= MAX_AUTH_FAILURES {
            return Err(api_err(
                StatusCode::TOO_MANY_REQUESTS,
                "Too many authentication failures; retry later",
            ));
        }
    }
    let raw_token = headers
        .get(axum::http::header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.strip_prefix("Bearer "))
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let Some(token) = raw_token else {
        state.auth_failures.lock().push_back(now);
        return Err(api_err(
            StatusCode::UNAUTHORIZED,
            "Missing Bearer authentication token",
        ));
    };

    let digest = sha256_hex(token.as_bytes());
    let tokens = state.core.api_tokens();
    let matched = tokens
        .iter()
        .find(|t| ct_eq(t.token_sha256.as_bytes(), digest.as_bytes()));
    let Some(record) = matched else {
        state.auth_failures.lock().push_back(now);
        return Err(api_err(StatusCode::UNAUTHORIZED, "Invalid API token"));
    };
    if record.scopes.contains(&ApiScope::Admin) || record.scopes.contains(&required) {
        Ok(())
    } else {
        Err(api_err(
            StatusCode::FORBIDDEN,
            format!(
                "Token '{}' lacks required scope {:?}",
                record.name, required
            ),
        ))
    }
}

/// Validates that an API-supplied `save_dir` lies within Jenzo's managed download/category/model
/// folders so an API/MCP client cannot direct writes to arbitrary OS paths (including via symlinks).
fn validate_managed_dir(
    core: &Core,
    dir: &Path,
) -> Result<PathBuf, (StatusCode, Json<ApiErrorBody>)> {
    let settings = core.settings();
    let mut allowed: Vec<PathBuf> = vec![settings.downloads.default_dir.clone()];
    if !settings.hugging_face.folder.trim().is_empty() {
        allowed.push(PathBuf::from(settings.hugging_face.folder.trim()));
    }
    for cat in core.categories() {
        if let Some(d) = cat.save_dir {
            allowed.push(d);
        }
    }
    if contains_symlink_component(dir) {
        return Err(api_err(
            StatusCode::FORBIDDEN,
            "saveDir must not traverse symbolic links",
        ));
    }
    let resolved = resolve_canonical_prefix(dir);
    let ok = allowed.iter().any(|root| {
        let canonical_root = resolve_canonical_prefix(root);
        resolved.starts_with(&canonical_root)
    });
    if ok {
        Ok(resolved)
    } else {
        Err(api_err(
            StatusCode::FORBIDDEN,
            "saveDir must be inside Jenzo's configured download, category, or models folder",
        ))
    }
}

/// Returns `true` if any existing prefix of `path` is a symbolic link or NTFS reparse point.
fn contains_symlink_component(path: &Path) -> bool {
    let mut cur = PathBuf::new();
    for comp in path.components() {
        cur.push(comp);
        if let Ok(meta) = std::fs::symlink_metadata(&cur)
            && meta.file_type().is_symlink()
        {
            return true;
        }
    }
    false
}

/// Canonicalizes the deepest existing ancestor of `path` and re-appends any non-existent tail
/// components after lexical normalization so symlink targets are always resolved before comparison.
fn resolve_canonical_prefix(path: &Path) -> PathBuf {
    let norm = normalize_lexical(path);
    let mut existing = norm.as_path();
    let mut tail = Vec::new();
    loop {
        if existing.exists() {
            let mut base =
                std::fs::canonicalize(existing).unwrap_or_else(|_| existing.to_path_buf());
            for seg in tail.into_iter().rev() {
                base.push(seg);
            }
            return base;
        }
        match (existing.parent(), existing.file_name()) {
            (Some(parent), Some(name)) if parent != existing => {
                tail.push(name.to_os_string());
                existing = parent;
            }
            _ => return norm,
        }
    }
}

fn normalize_lexical(path: &Path) -> PathBuf {
    let mut out = PathBuf::new();
    for c in path.components() {
        match c {
            std::path::Component::ParentDir => {
                out.pop();
            }
            std::path::Component::CurDir => {}
            other => out.push(other),
        }
    }
    out
}

// ----- Route Handlers -----------------------------------------------------------------------

async fn health(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::Read)?;
    Ok(Json(serde_json::json!({
        "ok": true,
        "product": "Jenzo Download Manager",
        "version": crate::APP_VERSION,
        "port": state.port,
    })))
}

async fn openapi(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::Read)?;
    Ok(Json(openapi_spec(state.port)))
}

async fn stats(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<ApiStats> {
    authorize(&state, &headers, ApiScope::Read)?;
    let items = state.core.items();
    let mut active = 0usize;
    let mut paused = 0usize;
    let mut completed = 0usize;
    let mut failed = 0usize;
    let mut total_speed = 0u64;
    let mut total_downloaded = 0u64;
    for i in &items {
        if i.trashed {
            continue;
        }
        total_downloaded = total_downloaded.saturating_add(i.downloaded);
        if i.status.is_active() || i.status == Status::Queued {
            active += 1;
            total_speed = total_speed.saturating_add(state.core.item_live_speed(&i.id));
        } else {
            match i.status {
                Status::Paused => paused += 1,
                Status::Completed => completed += 1,
                Status::Failed => failed += 1,
                _ => {}
            }
        }
    }
    Ok(Json(ApiStats {
        version: crate::APP_VERSION.to_string(),
        total_items: items.iter().filter(|i| !i.trashed).count(),
        active_items: active,
        paused_items: paused,
        completed_items: completed,
        failed_items: failed,
        total_speed_bps: total_speed,
        total_downloaded_bytes: total_downloaded,
    }))
}

#[derive(Deserialize)]
struct ListQuery {
    status: Option<String>,
}

async fn list_downloads(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<ListQuery>,
) -> ApiResult<Vec<PublicDownloadItem>> {
    authorize(&state, &headers, ApiScope::Read)?;
    let filter = q.status.as_deref().map(str::to_ascii_lowercase);
    let out: Vec<PublicDownloadItem> = state
        .core
        .items()
        .iter()
        .filter(|i| !i.trashed)
        .filter(|i| match filter.as_deref() {
            None | Some("all") => true,
            Some("active") => i.status.is_active() || i.status == Status::Queued,
            Some("paused") => i.status == Status::Paused,
            Some("completed") => i.status == Status::Completed,
            Some("failed") => i.status == Status::Failed,
            _ => true,
        })
        .map(|i| PublicDownloadItem::from_item(i, state.core.item_live_speed(&i.id)))
        .collect();
    Ok(Json(out))
}

async fn get_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<PublicDownloadItem> {
    authorize(&state, &headers, ApiScope::Read)?;
    let Some(item) = state.core.item(&id) else {
        return Err(api_err(StatusCode::NOT_FOUND, "Download not found"));
    };
    let speed = state.core.item_live_speed(&item.id);
    Ok(Json(PublicDownloadItem::from_item(&item, speed)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddDownloadBody {
    url: String,
    file_name: Option<String>,
    save_dir: Option<PathBuf>,
    checksum: Option<String>,
    queue_id: Option<String>,
    description: Option<String>,
    #[serde(default)]
    mirrors: Vec<String>,
    #[serde(default = "default_true")]
    start: bool,
}

fn default_true() -> bool {
    true
}

async fn add_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(body): Json<AddDownloadBody>,
) -> ApiResult<PublicDownloadItem> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    let allow_private = state.core.settings().local_api.allow_private_network;
    let trimmed = body.url.trim();
    if !trimmed.starts_with("magnet:?") {
        let parsed = crate::automation::validate_public_download_url(trimmed, allow_private)
            .map_err(|e| {
                let code = if e.to_string().contains("SSRF") {
                    StatusCode::FORBIDDEN
                } else {
                    StatusCode::BAD_REQUEST
                };
                api_err(code, e.to_string())
            })?;
        crate::automation::verify_url_dns_not_private(&parsed, allow_private, false)
            .await
            .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
    }
    let save_dir = match body.save_dir {
        Some(ref p) => Some(validate_managed_dir(&state.core, p)?),
        None => None,
    };
    let mode = if let Some(qid) = body.queue_id {
        StartMode::Queue(qid)
    } else if body.start {
        StartMode::Now
    } else {
        StartMode::Later
    };
    let mut mirrors = Vec::new();
    for m in body.mirrors {
        if let Ok(u) = crate::automation::validate_public_download_url(m.trim(), allow_private)
            && crate::automation::verify_url_dns_not_private(&u, allow_private, false)
                .await
                .is_ok()
        {
            mirrors.push(u.to_string());
        }
    }
    let ssrf_policy = if allow_private {
        jenzo_engine::SsrfPolicy::AllowAll
    } else {
        jenzo_engine::SsrfPolicy::StrictPublic
    };
    let item = NewItem {
        url: trimmed.to_string(),
        file_name: body.file_name,
        save_dir,
        checksum: body.checksum,
        description: body.description.unwrap_or_default(),
        mirrors,
        ssrf_policy,
        ..NewItem::default()
    };
    let added = state
        .core
        .add_items(vec![item], mode)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    let first = added
        .first()
        .ok_or_else(|| api_err(StatusCode::INTERNAL_SERVER_ERROR, "No item created"))?;
    Ok(Json(PublicDownloadItem::from(first)))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct AddMetalinkBody {
    xml: String,
    save_dir: Option<PathBuf>,
    #[serde(default = "default_true")]
    start: bool,
}

async fn add_metalink(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(body): Json<AddMetalinkBody>,
) -> ApiResult<Vec<PublicDownloadItem>> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    let allow_private = state.core.settings().local_api.allow_private_network;
    let doc = jenzo_engine::parse_metalink(body.xml.as_bytes())
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    for file in &doc.files {
        for u in &file.urls {
            let parsed =
                crate::automation::validate_public_download_url(u.url.as_str(), allow_private)
                    .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
            crate::automation::verify_url_dns_not_private(&parsed, allow_private, false)
                .await
                .map_err(|e| api_err(StatusCode::FORBIDDEN, e.to_string()))?;
        }
    }
    let save_dir = match body.save_dir {
        Some(ref p) => Some(validate_managed_dir(&state.core, p)?),
        None => None,
    };
    let added = state
        .core
        .add_metalink_bytes(body.xml.as_bytes(), save_dir, body.start)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(added.iter().map(PublicDownloadItem::from).collect()))
}

async fn pause_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    if state.core.item(&id).is_none() {
        return Err(api_err(StatusCode::NOT_FOUND, "Download not found"));
    }
    state.core.pause_items(std::slice::from_ref(&id));
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn resume_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    if state.core.item(&id).is_none() {
        return Err(api_err(StatusCode::NOT_FOUND, "Download not found"));
    }
    state.core.start_items(std::slice::from_ref(&id));
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct DeleteQuery {
    #[serde(default)]
    delete_file: bool,
}

async fn delete_download(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
    Query(q): Query<DeleteQuery>,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    if state.core.item(&id).is_none() {
        return Err(api_err(StatusCode::NOT_FOUND, "Download not found"));
    }
    state
        .core
        .delete_items(std::slice::from_ref(&id), q.delete_file, false)
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?;
    Ok(Json(serde_json::json!({ "ok": true, "id": id })))
}

async fn usage(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::Read)?;
    Ok(Json(serde_json::json!(state.core.monthly_usage())))
}

async fn library(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<Vec<serde_json::Value>> {
    authorize(&state, &headers, ApiScope::Admin)?;
    let rows = tokio::task::spawn_blocking(move || state.core.library_report())
        .await
        .map_err(|_| api_err(StatusCode::INTERNAL_SERVER_ERROR, "Library scan failed"))?;
    Ok(Json(rows))
}

async fn list_queues(State(state): State<ApiState>, headers: HeaderMap) -> ApiResult<Vec<Queue>> {
    authorize(&state, &headers, ApiScope::Read)?;
    Ok(Json(state.core.queues()))
}

async fn start_queue(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    state.core.start_queue(&id);
    Ok(Json(serde_json::json!({ "ok": true, "queueId": id })))
}

async fn stop_queue(
    State(state): State<ApiState>,
    headers: HeaderMap,
    AxumPath(id): AxumPath<String>,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::DownloadsWrite)?;
    state.core.stop_queue(&id);
    Ok(Json(serde_json::json!({ "ok": true, "queueId": id })))
}

#[derive(Deserialize)]
struct RefQuery {
    r#ref: String,
}

async fn inspect_ollama(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<RefQuery>,
) -> ApiResult<ModelInspection> {
    authorize(&state, &headers, ApiScope::Models)?;
    let res = state
        .core
        .inspect_ollama_model(&q.r#ref)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(res))
}

async fn inspect_github(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<RefQuery>,
) -> ApiResult<ModelInspection> {
    authorize(&state, &headers, ApiScope::Models)?;
    let res = state
        .core
        .inspect_github_model_release(&q.r#ref)
        .await
        .map_err(|e| api_err(StatusCode::BAD_GATEWAY, e.to_string()))?;
    Ok(Json(res))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct LocalModelQuery {
    #[serde(default)]
    hashes: bool,
}

async fn scan_local_models(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Query(q): Query<LocalModelQuery>,
) -> ApiResult<LocalLibraryReport> {
    authorize(&state, &headers, ApiScope::Read)?;
    let core = state.core.clone();
    let report = tokio::task::spawn_blocking(move || core.scan_local_models(None, q.hashes))
        .await
        .map_err(|e| api_err(StatusCode::INTERNAL_SERVER_ERROR, e.to_string()))?
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(report))
}

async fn download_model(
    State(state): State<ApiState>,
    headers: HeaderMap,
    Json(mut req): Json<ModelDownloadRequest>,
) -> ApiResult<Vec<PublicDownloadItem>> {
    authorize(&state, &headers, ApiScope::Models)?;
    if let Some(ref p) = req.save_dir {
        req.save_dir = Some(validate_managed_dir(&state.core, p)?);
    }
    let added = state
        .core
        .add_model_assets(req)
        .map_err(|e| api_err(StatusCode::BAD_REQUEST, e.to_string()))?;
    Ok(Json(added.iter().map(PublicDownloadItem::from).collect()))
}

async fn automation_logs(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<Vec<AutomationLogEntry>> {
    authorize(&state, &headers, ApiScope::Read)?;
    Ok(Json(state.core.automation_logs()))
}

async fn poll_rss_now(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> ApiResult<serde_json::Value> {
    authorize(&state, &headers, ApiScope::Admin)?;
    let queued = state.core.poll_rss_feeds_now().await;
    Ok(Json(serde_json::json!({ "ok": true, "queued": queued })))
}

async fn events_sse(
    State(state): State<ApiState>,
    headers: HeaderMap,
) -> Result<Sse<impl Stream<Item = Result<SseEvent, Infallible>>>, (StatusCode, Json<ApiErrorBody>)>
{
    authorize(&state, &headers, ApiScope::Read)?;
    let rx = state.core.subscribe();
    let stream = stream::unfold(rx, |mut rx| async move {
        loop {
            match rx.recv().await {
                Ok(ev) => {
                    if let Some((name, payload)) = sanitize_event_for_api(&ev) {
                        let data = serde_json::to_string(&payload).unwrap_or_default();
                        return Some((Ok(SseEvent::default().event(name).data(data)), rx));
                    }
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    });
    Ok(Sse::new(stream).keep_alive(KeepAlive::new().interval(Duration::from_secs(15))))
}

/// Only emits safe, non-sensitive lifecycle events on the Local API stream.
fn sanitize_event_for_api(ev: &CoreEvent) -> Option<(&'static str, serde_json::Value)> {
    match ev {
        CoreEvent::ItemsAdded(items) => Some((
            "items_added",
            serde_json::to_value(
                items
                    .iter()
                    .map(PublicDownloadItem::from)
                    .collect::<Vec<_>>(),
            )
            .ok()?,
        )),
        CoreEvent::ItemUpdated(item) => Some((
            "item_updated",
            serde_json::to_value(PublicDownloadItem::from(item)).ok()?,
        )),
        CoreEvent::ItemsRemoved(ids) => Some(("items_removed", serde_json::json!({ "ids": ids }))),
        CoreEvent::Progress(p) => Some(("progress", serde_json::to_value(p).ok()?)),
        CoreEvent::Completed(item) => Some((
            "completed",
            serde_json::to_value(PublicDownloadItem::from(item)).ok()?,
        )),
        CoreEvent::Failed(item) => Some((
            "failed",
            serde_json::to_value(PublicDownloadItem::from(item)).ok()?,
        )),
        CoreEvent::QueueFinished { queue_id, name } => Some((
            "queue_finished",
            serde_json::json!({ "queueId": queue_id, "name": name }),
        )),
        _ => None,
    }
}

/// OpenAPI 3.1.0 specification describing JDM's Scoped Local API.
pub fn openapi_spec(port: u16) -> serde_json::Value {
    serde_json::json!({
        "openapi": "3.1.0",
        "info": {
            "title": "Jenzo Download Manager (JDM) Local API",
            "version": crate::APP_VERSION,
            "description": "Opt-in, localhost-only (127.0.0.1) scoped REST + SSE API for Jenzo Download Manager."
        },
        "servers": [{ "url": format!("http://127.0.0.1:{port}") }],
        "components": {
            "securitySchemes": {
                "bearerAuth": {
                    "type": "http",
                    "scheme": "bearer",
                    "description": "Scoped API token (read, downloads:write, models, admin)"
                }
            }
        },
        "security": [{ "bearerAuth": [] }],
        "paths": {
            "/api/v1/health": { "get": { "summary": "API health check (scope: read)" } },
            "/api/v1/openapi.json": { "get": { "summary": "OpenAPI 3.1.0 specification (scope: read)" } },
            "/api/v1/library":{"get":{"summary":"SHA-256 library and recovery report (admin)"}},
            "/api/v1/usage":{"get":{"summary":"Monthly payload bytes (read)"}},
            "/api/v1/stats": { "get": { "summary": "Aggregate transfer statistics (scope: read)" } },
            "/api/v1/downloads": {
                "get": { "summary": "List sanitized downloads (scope: read)" },
                "post": { "summary": "Add a download URL (scope: downloads:write)" }
            },
            "/api/v1/downloads/metalink": {
                "post": { "summary": "Import Metalink v3/v4 XML (scope: downloads:write)" }
            },
            "/api/v1/downloads/{id}": {
                "get": { "summary": "Get one sanitized download (scope: read)" },
                "delete": { "summary": "Delete a download (scope: downloads:write)" }
            },
            "/api/v1/downloads/{id}/pause": { "post": { "summary": "Pause a download (scope: downloads:write)" } },
            "/api/v1/downloads/{id}/resume": { "post": { "summary": "Resume a download (scope: downloads:write)" } },
            "/api/v1/queues": { "get": { "summary": "List queues (scope: read)" } },
            "/api/v1/queues/{id}/start": { "post": { "summary": "Start a queue (scope: downloads:write)" } },
            "/api/v1/queues/{id}/stop": { "post": { "summary": "Stop a queue (scope: downloads:write)" } },
            "/api/v1/models/ollama": { "get": { "summary": "Inspect Ollama OCI model manifest (scope: models)" } },
            "/api/v1/models/github": { "get": { "summary": "Inspect GitHub Release AI model assets (scope: models)" } },
            "/api/v1/models/local": { "get": { "summary": "Scan local AI model library read-only (scope: read)" } },
            "/api/v1/models/download": { "post": { "summary": "Queue selected AI model assets (scope: models)" } },
            "/api/v1/automation/logs": { "get": { "summary": "List automation execution history (scope: read)" } },
            "/api/v1/automation/rss/poll": { "post": { "summary": "Trigger RSS feed polling (scope: admin)" } },
            "/api/v1/events": { "get": { "summary": "Sanitized Server-Sent Events stream (scope: read)" } }
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::manager::CoreOptions;

    #[tokio::test]
    async fn enforces_scopes_blocks_csrf_and_never_leaks_secrets() {
        let dir = tempfile::tempdir().unwrap();
        let core = Core::start(CoreOptions {
            data_dir: dir.path().to_path_buf(),
            ipc: false,
            clipboard: false,
        })
        .await
        .unwrap();

        let read_tok = core
            .create_api_token("readonly".into(), vec![ApiScope::Read], false)
            .unwrap();
        let write_tok = core
            .create_api_token(
                "writer".into(),
                vec![ApiScope::Read, ApiScope::DownloadsWrite],
                false,
            )
            .unwrap();

        // Store sensitive credentials in an item and settings to verify zero leakage.
        core.update_settings(&serde_json::json!({
            "huggingFace": { "token": "hf_super_secret_token_999" },
            "proxy": { "password": "proxy_secret_password_888" }
        }))
        .unwrap();
        let _ = core
            .add_items(
                vec![NewItem {
                    url: "https://example.com/private.bin".into(),
                    cookies: Some("session=top_secret_cookie_777".into()),
                    username: Some("alice".into()),
                    password: Some("download_secret_pass_666".into()),
                    ..NewItem::default()
                }],
                StartMode::Later,
            )
            .unwrap();

        let srv = LocalApiServer::start(core.clone(), 0, &dir.path().join("api.json"), None)
            .await
            .unwrap();
        let base = format!("http://127.0.0.1:{}", srv.info.port);
        let client = reqwest::Client::new();

        // 1. Unauthenticated request → 401
        let r = client
            .get(format!("{base}/api/v1/health"))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 401);

        // 2. Origin header (CSRF attempt) → 403 even with valid token
        let r = client
            .get(format!("{base}/api/v1/health"))
            .header("Origin", "https://evil.example")
            .bearer_auth(&read_tok.token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);

        // 3. Read-only token can read downloads, and ZERO secrets appear in response body
        let r = client
            .get(format!("{base}/api/v1/downloads"))
            .bearer_auth(&read_tok.token)
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);
        let body = r.text().await.unwrap();
        assert!(body.contains("private.bin"), "{body}");
        assert!(!body.contains("top_secret_cookie_777"), "leaked cookie!");
        assert!(
            !body.contains("download_secret_pass_666"),
            "leaked password!"
        );
        assert!(
            !body.contains("hf_super_secret_token_999"),
            "leaked HF token!"
        );

        // 4. Read-only token is FORBIDDEN (403) from writing downloads
        let r = client
            .post(format!("{base}/api/v1/downloads"))
            .bearer_auth(&read_tok.token)
            .json(&serde_json::json!({ "url": "https://example.com/x.zip", "start": false }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);

        // 5. Write token rejects unsafe file:// scheme (400) and unmanaged saveDir (403)
        let r = client
            .post(format!("{base}/api/v1/downloads"))
            .bearer_auth(&write_tok.token)
            .json(&serde_json::json!({ "url": "file:///etc/passwd", "start": false }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 400);

        let r = client
            .post(format!("{base}/api/v1/downloads"))
            .bearer_auth(&write_tok.token)
            .json(&serde_json::json!({
                "url": "https://example.com/ok.bin",
                "saveDir": "/completely/outside/jenzo/dir",
                "start": false
            }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 403);

        // 5b. Write token rejects SSRF targets (cloud metadata / loopback / private IPs) by default
        for ssrf_url in [
            "http://169.254.169.254/latest/meta-data/",
            "http://127.0.0.1:8080/internal",
            "http://localhost/admin",
            "http://[::1]/secret",
            "http://192.168.1.1/config",
        ] {
            let r = client
                .post(format!("{base}/api/v1/downloads"))
                .bearer_auth(&write_tok.token)
                .json(&serde_json::json!({ "url": ssrf_url, "start": false }))
                .send()
                .await
                .unwrap();
            assert_eq!(
                r.status(),
                403,
                "expected 403 SSRF rejection for {ssrf_url}"
            );
        }

        // 6. Write token succeeds with valid URL + OpenAPI 3.1 returns 200
        let r = client
            .post(format!("{base}/api/v1/downloads"))
            .bearer_auth(&write_tok.token)
            .json(&serde_json::json!({ "url": "https://example.com/ok.bin", "start": false }))
            .send()
            .await
            .unwrap();
        assert_eq!(r.status(), 200);

        let spec: serde_json::Value = client
            .get(format!("{base}/api/v1/openapi.json"))
            .bearer_auth(&read_tok.token)
            .send()
            .await
            .unwrap()
            .json()
            .await
            .unwrap();
        assert_eq!(spec["openapi"], "3.1.0");
    }
}
