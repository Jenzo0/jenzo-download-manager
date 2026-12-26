//! The download manager: owns every item, runs jobs, enforces queues and schedules,
//! persists state and publishes [`CoreEvent`]s.
//!
//! Concurrency model: one `parking_lot::Mutex<State>` protects all mutable state and
//! is never held across an `.await`. Jobs run as independent tokio tasks and report
//! back through an outcome channel; a few periodic tasks drive progress events
//! (250 ms), resume checkpoints (2 s) and queue/schedule evaluation (1 s).

mod capture;
mod grab;
mod jobs;
mod maintenance;
mod peek;
mod queues;
mod usage;

pub use capture::{
    BatchDecision, CaptureDecision, NewItem, ONE_AT_A_TIME_QUEUE, StartMode, VideoDecision,
    VideoEntry,
};
pub use jobs::ItemDetails;
pub(crate) use jobs::{engine_config, http_preference, proxy_config};
pub use peek::{PeekProblem, ZipFile};

use crate::categories;
use crate::db::Db;
use crate::events::*;
use crate::model::*;
use crate::paths;
use crate::settings::Settings;
use anyhow::{Context, Result, anyhow};
use jobs::{Job, JobOutcome};
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;
use tokio::sync::{broadcast, mpsc};

/// Number of speed samples kept per item for the details graph (1 sample / 500 ms).
const SPEED_HISTORY: usize = 240;

pub struct CoreOptions {
    pub data_dir: PathBuf,
    /// Start the browser IPC server (disabled in tests).
    pub ipc: bool,
    pub clipboard: bool,
}

impl Default for CoreOptions {
    fn default() -> Self {
        Self {
            data_dir: paths::data_dir(),
            ipc: true,
            clipboard: true,
        }
    }
}

/// Everything the UI needs on startup.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Bootstrap {
    pub version: String,
    pub items: Vec<DownloadItem>,
    pub categories: Vec<Category>,
    pub queues: Vec<Queue>,
    pub settings: Settings,
    pub grabber_projects: Vec<GrabberProject>,
    pub data_dir: PathBuf,
    pub captures: Vec<CaptureInfo>,
}

/// Fields the user may edit on an existing item (Properties dialog).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct ItemPatch {
    pub file_name: Option<String>,
    pub save_dir: Option<PathBuf>,
    pub description: Option<String>,
    pub category: Option<String>,
    /// `Some(None)` removes the item from its queue.
    pub queue_id: Option<Option<String>>,
    /// New address ("Refresh download address").
    pub url: Option<String>,
    pub connections: Option<u8>,
    pub speed_limit: Option<u64>,
    pub checksum: Option<Option<String>>,
    pub username: Option<String>,
    pub password: Option<String>,
}

pub(crate) struct State {
    pub settings: Settings,
    pub items: HashMap<String, DownloadItem>,
    pub categories: Vec<Category>,
    pub queues: Vec<Queue>,
    pub jobs: HashMap<String, Job>,
    deleting: HashSet<String>,
    pub captures: HashMap<String, capture::PendingCapture>,
    pub batches: HashMap<String, BatchInfo>,
    pub videos: HashMap<String, VideoCapture>,
    /// Recent yt-dlp probes by page URL (the in-page menu probes, then picks a format).
    pub video_probes: HashMap<String, (std::time::Instant, serde_json::Value)>,
    pub grabbers: HashMap<String, crate::grabber::CancelFlag>,
    pub speed_history: HashMap<String, VecDeque<u64>>,
    /// Items whose row must be persisted at the next checkpoint.
    pub dirty: HashSet<String>,
    /// Queues that were running in the previous tick (to detect "queue finished").
    pub queue_was_busy: HashSet<String>,
    pub last_schedule_tick: chrono::NaiveDateTime,
}

pub(crate) struct Inner {
    pub db: Db,
    usage: Mutex<usage::Usage>,
    pub secrets: crate::secrets::SecretStore,
    pub state: Mutex<State>,
    pub events: broadcast::Sender<CoreEvent>,
    pub engine: jenzo_engine::Engine,
    pub video: jenzo_video::VideoService,
    pub torrent: tokio::sync::OnceCell<jenzo_torrent::TorrentEngine>,
    pub queue_limiters: Mutex<HashMap<String, Arc<jenzo_engine::RateLimiter>>>,
    /// Held while queue admission counts free slots and starts items (see `admit`).
    pub admission: Mutex<()>,
    lifecycle: Mutex<()>,
    scans: tokio::sync::Semaphore,
    pub outcomes: mpsc::UnboundedSender<JobOutcome>,
    pub data_dir: PathBuf,
    pub ipc: Mutex<Option<crate::ipc::IpcServer>>,
    pub local_api: Mutex<Option<crate::api::LocalApiServer>>,
    pub automation_log: Mutex<crate::automation::AutomationLog>,
    pub rss_seen: Mutex<HashSet<String>>,
    pub rss_last_polled: Mutex<HashMap<String, std::time::Instant>>,
    pub active_bw_schedule: Mutex<Option<(String, u64)>>,
    pub clipboard: Mutex<Option<crate::clipboard::ClipboardMonitor>>,
    pub post_action_cancel: Mutex<Option<tokio_util::sync::CancellationToken>>,
    /// Last time the browser extension talked to us (ms since epoch, 0 = never).
    pub ext_seen: std::sync::atomic::AtomicI64,
    /// ffmpeg resolved by the video service (managed or system), for the engine's remuxer.
    pub ffmpeg_path: Mutex<Option<PathBuf>>,
    /// One `probe_video` per page at a time: a second request waits for the first's result.
    pub probe_locks: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// Version the browser extension reported in its last hello, and how the browser installed
    /// it (`management.getSelf().installType`, sent since 1.0.7); kept across restarts in
    /// `extension-version` (version, then install type on a second line).
    pub ext_version: Mutex<Option<String>>,
    pub ext_install_type: Mutex<Option<String>>,
    /// The Tools' jobs (convert, make smaller, ZIP).
    pub media: crate::media::MediaJobs,
}

/// Cheap, cloneable handle to the application core.
#[derive(Clone)]
pub struct Core(pub(crate) Arc<Inner>);

impl Core {
    /// Open storage, restore state and start background services.
    pub async fn start(opts: CoreOptions) -> Result<Self> {
        crate::rt::init();
        std::fs::create_dir_all(&opts.data_dir).context("create data dir")?;
        std::fs::create_dir_all(opts.data_dir.join("logs")).ok();
        let db = Db::open(&opts.data_dir.join("jenzo.db")).context("open database")?;
        if db.recovered_from_corruption() {
            tracing::warn!("database integrity check recovered from a corrupt database file");
        }
        restrict_permissions(&opts.data_dir);
        let secrets = crate::secrets::SecretStore::open(&opts.data_dir, !opts.ipc);

        let mut settings: Settings = db
            .get_setting("settings")?
            .and_then(|s| serde_json::from_str(&s).ok())
            .unwrap_or_default();
        let mut settings_dirty = false;
        if db.get_setting("migrated_v1_2_progress")?.is_none() {
            settings.general.show_progress_window = true;
            settings_dirty = true;
            let _ = db.set_setting("migrated_v1_2_progress", "1");
        }
        // Migrate any legacy plaintext secrets from SQLite into SecretStore.
        if !settings.hugging_face.token.is_empty()
            && settings.hugging_face.token != crate::secrets::REDACTED_SECRET
        {
            secrets.set(crate::secrets::KEY_HF_TOKEN, &settings.hugging_face.token);
            settings_dirty = true;
        }
        if !settings.proxy.password.is_empty()
            && settings.proxy.password != crate::secrets::REDACTED_SECRET
        {
            secrets.set(crate::secrets::KEY_PROXY_PASSWORD, &settings.proxy.password);
            settings_dirty = true;
        }
        if settings_dirty && let Ok(json) = serde_json::to_string(&settings.redacted_for_storage())
        {
            let _ = db.set_setting("settings", &json);
        }
        // Hydrate live runtime settings from SecretStore (never stored plaintext in SQLite).
        settings.hugging_face.token = secrets
            .get(crate::secrets::KEY_HF_TOKEN)
            .unwrap_or_default();
        settings.proxy.password = secrets
            .get(crate::secrets::KEY_PROXY_PASSWORD)
            .unwrap_or_default();

        // Migrate any legacy plaintext grabber secrets out of SQLite.
        if let Ok(projects) = db.grabber_projects() {
            for mut p in projects {
                let sec = crate::secrets::extract_grabber_secrets(&mut p.config);
                if !sec.is_empty() {
                    secrets.set_grabber_secrets(&p.id, &sec);
                    let _ = db.upsert_grabber_project(&p);
                }
            }
        }

        let mut categories = db.categories()?;
        if categories.is_empty() {
            for c in categories::builtin_categories() {
                db.upsert_category(&c)?;
            }
            categories = db.categories()?;
        }
        let mut queues = db.queues()?;
        if queues.is_empty() {
            let main = Queue {
                id: "main".into(),
                name: "Main queue".into(),
                max_concurrent: 3,
                builtin: true,
                ..Default::default()
            };
            db.upsert_queue(&main)?;
            queues = vec![main];
        }

        let mut items: HashMap<String, DownloadItem> = HashMap::new();
        for mut item in db.downloads()? {
            let mut changed = false;
            // Anything that was running when the app died is resumable from its checkpoint.
            if item.status.is_active() || item.status == Status::Queued {
                item.status = Status::Paused;
                changed = true;
            }
            // Migrate any legacy plaintext request secrets out of SQLite into SecretStore.
            if let Some(req) = item.request.as_mut() {
                let sec = crate::secrets::extract_request_secrets(req);
                if !sec.is_empty() {
                    if item.status != Status::Completed {
                        secrets.set_item_secrets(&item.id, &sec);
                    }
                    changed = true;
                }
            }
            if changed {
                db.upsert_download(&item)?;
            }
            items.insert(item.id.clone(), item);
        }

        let engine = jenzo_engine::Engine::new(jobs::engine_config(&settings));
        let video = jenzo_video::VideoService::new(
            opts.data_dir.join("tools"),
            jobs::video_options(&settings),
        );
        let (outcome_tx, outcome_rx) = mpsc::unbounded_channel();
        let (events, _) = broadcast::channel(1024);
        let ext_seen =
            std::fs::read_to_string(opts.data_dir.join("extension-version")).unwrap_or_default();
        let mut ext_seen = ext_seen
            .lines()
            .map(|l| Some(l.trim().to_string()).filter(|l| !l.is_empty()));
        let (ext_version, ext_install_type) =
            (ext_seen.next().flatten(), ext_seen.next().flatten());

        let state = State {
            settings,
            items,
            categories,
            queues,
            jobs: HashMap::new(),
            deleting: HashSet::new(),
            captures: HashMap::new(),
            batches: HashMap::new(),
            videos: HashMap::new(),
            video_probes: HashMap::new(),
            grabbers: HashMap::new(),
            speed_history: HashMap::new(),
            dirty: HashSet::new(),
            queue_was_busy: HashSet::new(),
            last_schedule_tick: chrono::Local::now().naive_local(),
        };
        let usage = db
            .get_setting("usage_v1")?
            .and_then(|v| serde_json::from_str(&v).ok())
            .unwrap_or_default();
        let core = Core(Arc::new(Inner {
            usage: Mutex::new(usage),
            db,
            secrets,
            state: Mutex::new(state),
            events,
            engine,
            video,
            torrent: tokio::sync::OnceCell::new(),
            queue_limiters: Mutex::new(HashMap::new()),
            admission: Mutex::new(()),
            lifecycle: Mutex::new(()),
            scans: tokio::sync::Semaphore::new(2),
            outcomes: outcome_tx,
            data_dir: opts.data_dir.clone(),
            ipc: Mutex::new(None),
            local_api: Mutex::new(None),
            automation_log: Mutex::new(crate::automation::AutomationLog::default()),
            rss_seen: Mutex::new(HashSet::new()),
            rss_last_polled: Mutex::new(HashMap::new()),
            active_bw_schedule: Mutex::new(None),
            clipboard: Mutex::new(None),
            post_action_cancel: Mutex::new(None),
            ext_seen: std::sync::atomic::AtomicI64::new(
                std::fs::read_to_string(opts.data_dir.join("extension-seen"))
                    .ok()
                    .and_then(|t| t.trim().parse().ok())
                    .unwrap_or(0),
            ),
            ffmpeg_path: Mutex::new(None),
            probe_locks: Mutex::new(HashMap::new()),
            ext_version: Mutex::new(ext_version),
            ext_install_type: Mutex::new(ext_install_type),
            media: Default::default(),
        }));
        core.apply_runtime_settings();
        core.spawn_background(outcome_rx);

        if opts.ipc {
            let handler: Arc<dyn crate::ipc::IpcHandler> = Arc::new(core.clone());
            match crate::ipc::IpcServer::start(
                handler,
                &opts.data_dir.join("ipc.json"),
                crate::APP_VERSION,
            )
            .await
            {
                Ok(server) => *core.0.ipc.lock() = Some(server),
                Err(e) => tracing::error!("browser IPC unavailable: {e}"),
            }
            if core.settings().local_api.enabled {
                core.sync_local_api(None).await;
            }
        }
        if opts.clipboard {
            core.start_clipboard_monitor();
        }
        // Torrents that were active need the session; start it lazily in the background.
        if core
            .0
            .state
            .lock()
            .items
            .values()
            .any(|i| i.kind == ItemKind::Torrent && !i.trashed)
        {
            let c = core.clone();
            tokio::spawn(async move {
                if let Err(e) = c.torrent_engine().await {
                    tracing::warn!("torrent session failed to start: {e:#}");
                }
            });
        }
        // After an in-app update: continue what was running before the restart.
        core.resume_after_restart();
        // HLS/DASH need ffmpeg to join video and audio: find it now, not only after an update.
        let c = core.clone();
        tokio::spawn(async move { c.sync_ffmpeg_path().await });
        let c = core.clone();
        tokio::spawn(async move { c.remove_deleted_files().await });
        Ok(core)
    }

    pub fn subscribe(&self) -> broadcast::Receiver<CoreEvent> {
        self.0.events.subscribe()
    }

    pub(crate) fn emit(&self, event: CoreEvent) {
        let _ = self.0.events.send(event);
    }

    pub fn data_dir(&self) -> &Path {
        &self.0.data_dir
    }

    /// When the browser extension last contacted the app (ms since epoch).
    pub fn extension_last_seen(&self) -> Option<i64> {
        let v = self.0.ext_seen.load(std::sync::atomic::Ordering::Relaxed);
        (v > 0).then_some(v)
    }

    /// Version of the browser extension that last said hello.
    pub fn extension_version(&self) -> Option<String> {
        self.0.ext_version.lock().clone()
    }

    /// How the browser installed the extension that last said hello: "development" (loaded
    /// unpacked), "normal" (from a store), "admin" (by policy)... `None` before 1.0.7.
    pub fn extension_install_type(&self) -> Option<String> {
        self.0.ext_install_type.lock().clone()
    }

    /// The browser runs an extension older than the one this app ships: browsers don't reload
    /// an unpacked extension's files by themselves after an update. One installed from a store
    /// or by policy is updated by the browser (and may well lag behind the app for a while).
    pub fn extension_outdated(&self) -> bool {
        let managed = matches!(
            self.extension_install_type().as_deref(),
            Some("normal" | "admin")
        );
        !managed
            && self
                .extension_version()
                .is_some_and(|v| capture::version_older(&v, crate::APP_VERSION))
    }

    pub fn ipc_port(&self) -> Option<u16> {
        self.0.ipc.lock().as_ref().map(|s| s.info.port)
    }

    pub fn local_api_port(&self) -> Option<u16> {
        self.0.local_api.lock().as_ref().map(|s| s.info.port)
    }

    /// Snapshot of all download items (sanitized).
    pub fn items(&self) -> Vec<DownloadItem> {
        self.0.state.lock().items.values().cloned().collect()
    }

    /// Live speed (bytes/s) for a running download, or `0` when inactive.
    pub fn item_live_speed(&self, id: &str) -> u64 {
        let st = self.0.state.lock();
        match (st.jobs.get(id), st.items.get(id)) {
            (Some(job), Some(item)) => job.progress(item).speed,
            _ => 0,
        }
    }

    /// Snapshot of configured categories.
    pub fn categories(&self) -> Vec<Category> {
        self.0.state.lock().categories.clone()
    }

    pub fn api_tokens(&self) -> Vec<crate::api::ApiTokenRecord> {
        self.0.state.lock().settings.local_api.tokens.clone()
    }

    /// Mints a new scoped Bearer token for the opt-in Local API. Only the SHA-256 hash is
    /// persisted in `Settings`; the plaintext token is returned once.
    pub fn create_api_token(
        &self,
        name: String,
        scopes: Vec<crate::api::ApiScope>,
        write_discovery: bool,
    ) -> Result<crate::api::CreatedApiToken> {
        let trimmed = name.trim();
        if trimmed.is_empty() {
            return Err(anyhow!("Token name cannot be empty"));
        }
        if scopes.is_empty() {
            return Err(anyhow!("At least one API scope is required"));
        }
        let created = crate::api::mint_token(trimmed, scopes);
        let settings = {
            let mut st = self.0.state.lock();
            let mut next = st.settings.clone();
            next.local_api.tokens.push(created.record.clone());
            self.0.db.set_setting(
                "settings",
                &serde_json::to_string(&next.redacted_for_storage())?,
            )?;
            st.settings = next.clone();
            next
        };
        if write_discovery {
            self.0.secrets.set("local_api_cli_token", &created.token);
            let core = self.clone();
            let tok = created.token.clone();
            tokio::spawn(async move {
                if core.settings().local_api.enabled {
                    core.sync_local_api(Some(tok)).await;
                }
            });
        }
        let ui = settings.redacted_for_ui();
        self.emit(CoreEvent::SettingsChanged(Box::new(ui)));
        Ok(created)
    }

    /// Revokes a scoped Local API token by ID.
    pub fn revoke_api_token(&self, id: &str) -> Result<bool> {
        let (removed, settings) = {
            let mut st = self.0.state.lock();
            let mut next = st.settings.clone();
            next.local_api.tokens.retain(|t| t.id != id);
            let removed = next.local_api.tokens.len() != st.settings.local_api.tokens.len();
            if removed {
                self.0.db.set_setting(
                    "settings",
                    &serde_json::to_string(&next.redacted_for_storage())?,
                )?;
                st.settings = next.clone();
            }
            (removed, next)
        };
        if removed {
            let ui = settings.redacted_for_ui();
            self.emit(CoreEvent::SettingsChanged(Box::new(ui)));
        }
        Ok(removed)
    }

    /// Starts or stops the opt-in localhost Scoped Local API server to match `settings.local_api`.
    pub async fn sync_local_api(&self, discovery_token: Option<String>) {
        let cfg = self.settings().local_api;
        if !cfg.enabled {
            self.0.local_api.lock().take();
            return;
        }
        let already_same_port = self.0.local_api.lock().as_ref().is_some_and(|s| {
            discovery_token.is_none() && (cfg.port == 0 || s.info.port == cfg.port)
        });
        if already_same_port {
            return;
        }
        // Drop previous listener before rebinding if port/discovery changed.
        self.0.local_api.lock().take();
        let tok = discovery_token.or_else(|| self.0.secrets.get("local_api_cli_token"));
        match crate::api::LocalApiServer::start(
            self.clone(),
            cfg.port,
            &self.0.data_dir.join("api.json"),
            tok,
        )
        .await
        {
            Ok(srv) => *self.0.local_api.lock() = Some(srv),
            Err(e) => tracing::error!("scoped local API failed to start: {e}"),
        }
    }

    pub fn automation_logs(&self) -> Vec<crate::automation::AutomationLogEntry> {
        self.0.automation_log.lock().list()
    }

    pub(crate) fn record_automation(
        &self,
        kind: &str,
        rule_name: impl Into<String>,
        target: impl Into<String>,
        success: bool,
        detail: impl Into<String>,
    ) {
        self.0
            .automation_log
            .lock()
            .record(crate::automation::AutomationLogEntry {
                timestamp_ms: now_ms(),
                kind: kind.to_string(),
                rule_name: rule_name.into(),
                target: redact_log_line(&target.into()),
                success,
                detail: redact_log_line(&detail.into()),
            });
    }

    /// Polls all enabled RSS/Atom feeds immediately and queues matching new items.
    pub async fn poll_rss_feeds_now(&self) -> usize {
        let automation = self.settings().automation;
        let feeds = automation.rss_feeds;
        let allow_private = automation.allow_private_rss;
        let ssrf_policy = if allow_private {
            jenzo_engine::SsrfPolicy::AllowAll
        } else {
            jenzo_engine::SsrfPolicy::StrictPublic
        };
        let mut total_queued = 0usize;
        let Ok(client) = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .dns_resolver(std::sync::Arc::new(jenzo_engine::SsrfGuardResolver::new(
                ssrf_policy,
                false,
            )))
            .redirect(reqwest::redirect::Policy::custom(move |attempt| {
                if attempt.previous().len() >= 5 {
                    attempt.error("too many redirects")
                } else if crate::automation::validate_public_download_url(
                    attempt.url().as_str(),
                    allow_private,
                )
                .is_err()
                {
                    attempt.error("RSS redirect blocked by SSRF guard")
                } else {
                    attempt.follow()
                }
            }))
            .user_agent(format!("Jenzo-RSS/{}", crate::APP_VERSION))
            .build()
        else {
            return 0;
        };
        for rule in feeds.into_iter().filter(|r| r.enabled) {
            let u = match crate::automation::validate_public_download_url(
                &rule.feed_url,
                allow_private,
            ) {
                Ok(u) if matches!(u.scheme(), "http" | "https") => u,
                Ok(_) => continue,
                Err(e) => {
                    self.record_automation("rss", &rule.name, &rule.feed_url, false, e.to_string());
                    continue;
                }
            };
            if let Err(e) =
                crate::automation::verify_url_dns_not_private(&u, allow_private, true).await
            {
                self.record_automation("rss", &rule.name, &rule.feed_url, false, e.to_string());
                continue;
            }
            match client.get(u).send().await {
                Ok(resp) if resp.status().is_success() => {
                    if let Ok(bytes) = resp.bytes().await {
                        match crate::automation::parse_feed_xml(&bytes) {
                            Ok(entries) => {
                                let new_entries = {
                                    let mut seen = self.0.rss_seen.lock();
                                    crate::automation::select_new_feed_entries(
                                        &rule, entries, &mut seen,
                                    )
                                };
                                match new_entries {
                                    Ok(matched) if !matched.is_empty() => {
                                        let mode = if let Some(ref qid) = rule.queue_id {
                                            StartMode::Queue(qid.clone())
                                        } else if rule.auto_start {
                                            StartMode::Now
                                        } else {
                                            StartMode::Later
                                        };
                                        let mut direct_items = Vec::new();
                                        let mut queued_here = 0usize;
                                        for e in matched {
                                            if e.url
                                                .trim()
                                                .to_ascii_lowercase()
                                                .starts_with("magnet:")
                                            {
                                                let name = if e.title.trim().is_empty() {
                                                    "RSS Torrent".to_string()
                                                } else {
                                                    e.title.clone()
                                                };
                                                let src = jenzo_torrent::TorrentSource::Url(e.url);
                                                if self
                                                    .add_torrent(
                                                        src,
                                                        name,
                                                        None,
                                                        None,
                                                        rule.save_dir.clone(),
                                                        None,
                                                        mode.clone(),
                                                    )
                                                    .is_ok()
                                                {
                                                    queued_here += 1;
                                                }
                                            } else if crate::automation::validate_public_download_url(
                                                &e.url,
                                                allow_private,
                                            )
                                            .is_ok()
                                            {
                                                direct_items.push(NewItem {
                                                    url: e.url,
                                                    save_dir: rule.save_dir.clone(),
                                                    description: format!(
                                                        "RSS ({}): {}",
                                                        rule.name, e.title
                                                    ),
                                                    ssrf_policy,
                                                    ..NewItem::default()
                                                });
                                            } else {
                                                self.record_automation(
                                                    "rss",
                                                    &rule.name,
                                                    &e.url,
                                                    false,
                                                    "RSS entry blocked by SSRF guard",
                                                );
                                            }
                                        }
                                        if !direct_items.is_empty() {
                                            let n = direct_items.len();
                                            match self.add_items(direct_items, mode) {
                                                Ok(_) => queued_here += n,
                                                Err(e) => {
                                                    self.record_automation(
                                                        "rss",
                                                        &rule.name,
                                                        &rule.feed_url,
                                                        false,
                                                        e.to_string(),
                                                    );
                                                }
                                            }
                                        }
                                        if queued_here > 0 {
                                            total_queued += queued_here;
                                            self.record_automation(
                                                "rss",
                                                &rule.name,
                                                &rule.feed_url,
                                                true,
                                                format!("Queued {queued_here} new item(s)"),
                                            );
                                        }
                                    }
                                    Ok(_) => {}
                                    Err(e) => self.record_automation(
                                        "rss",
                                        &rule.name,
                                        &rule.feed_url,
                                        false,
                                        e.to_string(),
                                    ),
                                }
                            }
                            Err(e) => self.record_automation(
                                "rss",
                                &rule.name,
                                &rule.feed_url,
                                false,
                                e.to_string(),
                            ),
                        }
                    }
                }
                Ok(resp) => self.record_automation(
                    "rss",
                    &rule.name,
                    &rule.feed_url,
                    false,
                    format!("HTTP {}", resp.status().as_u16()),
                ),
                Err(e) => {
                    self.record_automation("rss", &rule.name, &rule.feed_url, false, e.to_string())
                }
            }
            self.0
                .rss_last_polled
                .lock()
                .insert(rule.id.clone(), std::time::Instant::now());
        }
        total_queued
    }

    fn automation_tick(&self) {
        let s = self.settings();
        let now = chrono::Local::now().naive_local();
        let active =
            crate::automation::active_bandwidth_limit(&s.automation.bandwidth_schedules, now);
        let changed = {
            let mut slot = self.0.active_bw_schedule.lock();
            if *slot != active {
                *slot = active.clone();
                true
            } else {
                false
            }
        };
        if changed {
            if let Some((ref name, limit)) = active {
                self.apply_runtime_settings();
                self.record_automation(
                    "schedule",
                    name,
                    "global_limiter",
                    true,
                    if limit == 0 {
                        "Bandwidth schedule active: unlimited".to_string()
                    } else {
                        format!("Bandwidth schedule active: {limit} B/s")
                    },
                );
            } else {
                self.apply_runtime_settings();
                self.record_automation(
                    "schedule",
                    "default",
                    "global_limiter",
                    true,
                    "Bandwidth schedule ended; restored default speed limit",
                );
            }
        }
    }

    pub fn bootstrap(&self) -> Bootstrap {
        let st = self.0.state.lock();
        let mut items: Vec<DownloadItem> = st.items.values().cloned().collect();
        items.sort_by_key(|i| i.added_at);
        Bootstrap {
            version: crate::APP_VERSION.into(),
            items,
            categories: st.categories.clone(),
            queues: st.queues.clone(),
            settings: st.settings.redacted_for_ui(),
            grabber_projects: self.0.db.grabber_projects().unwrap_or_default(),
            data_dir: self.0.data_dir.clone(),
            captures: st.captures.values().map(|c| c.info.clone()).collect(),
        }
    }

    pub fn settings(&self) -> Settings {
        self.0.state.lock().settings.clone()
    }

    /// Settings with secrets masked for frontend display.
    pub fn public_settings(&self) -> Settings {
        self.0.state.lock().settings.redacted_for_ui()
    }

    /// Active credential store backend name (for diagnostics).
    pub fn secret_store_backend(&self) -> &'static str {
        self.0.secrets.backend_name()
    }

    /// True if `SecretStore` holds credentials/cookies for download `id` (never exposes values).
    pub fn item_has_secrets(&self, id: &str) -> bool {
        self.0.secrets.get_item_secrets(id).is_some()
    }

    /// Number of running jobs.
    pub fn active_count(&self) -> usize {
        self.0.state.lock().jobs.len()
    }

    pub fn item(&self, id: &str) -> Option<DownloadItem> {
        self.0.state.lock().items.get(id).cloned()
    }

    /// Strips any plaintext secrets from `item.request` and merges them into [`SecretStore`].
    fn sanitize_item_for_storage(&self, item: &mut DownloadItem) {
        let Some(req) = item.request.as_mut() else {
            return;
        };
        let extracted = crate::secrets::extract_request_secrets(req);
        if extracted.is_empty() {
            return;
        }
        let mut merged = self
            .0
            .secrets
            .get_item_secrets(&item.id)
            .unwrap_or_default();
        if extracted.auth_password.is_some() {
            merged.auth_password = extracted.auth_password;
        }
        if extracted.proxy_password.is_some() {
            merged.proxy_password = extracted.proxy_password;
        }
        if extracted.cookies.is_some() {
            merged.cookies = extracted.cookies;
        }
        if !extracted.sensitive_headers.is_empty() {
            merged.sensitive_headers = extracted.sensitive_headers;
        }
        if extracted.video_cookies.is_some() {
            merged.video_cookies = extracted.video_cookies;
        }
        if !extracted.video_headers.is_empty() {
            merged.video_headers = extracted.video_headers;
        }
        self.0.secrets.set_item_secrets(&item.id, &merged);
    }

    // ----- settings -----------------------------------------------------------------------

    pub fn update_settings(&self, patch: &serde_json::Value) -> Result<Settings> {
        let settings = {
            let mut st = self.0.state.lock();
            let prev_hf = st.settings.hugging_face.token.clone();
            let prev_proxy = st.settings.proxy.password.clone();
            let mut s = st.settings.clone();
            s.apply_patch(patch).context("invalid settings")?;
            if s.antivirus != st.settings.antivirus {
                crate::antivirus::validate(&s.antivirus)?;
            }
            self.0.db.set_setting(
                "settings",
                &serde_json::to_string(&s.redacted_for_storage())?,
            )?;
            if s.hugging_face.token == crate::secrets::REDACTED_SECRET {
                s.hugging_face.token = prev_hf;
            } else if s.hugging_face.token != prev_hf {
                self.0
                    .secrets
                    .set(crate::secrets::KEY_HF_TOKEN, &s.hugging_face.token);
            }
            if s.proxy.password == crate::secrets::REDACTED_SECRET {
                s.proxy.password = prev_proxy;
            } else if s.proxy.password != prev_proxy {
                self.0
                    .secrets
                    .set(crate::secrets::KEY_PROXY_PASSWORD, &s.proxy.password);
            }
            st.settings = s.clone();
            s
        };
        self.apply_runtime_settings();
        if self.0.ipc.lock().is_some() {
            let core = self.clone();
            tokio::spawn(async move { core.sync_local_api(None).await });
        }
        let ui_settings = settings.redacted_for_ui();
        self.emit(CoreEvent::SettingsChanged(Box::new(ui_settings.clone())));
        Ok(ui_settings)
    }

    pub fn replace_settings(&self, settings: Settings) -> Result<Settings> {
        let value = serde_json::to_value(&settings)?;
        self.update_settings(&value)
    }

    fn effective_limit(&self, s: &Settings) -> u64 {
        let global = if s.downloads.speed_limiter_enabled {
            s.downloads.speed_limit
        } else {
            0
        };
        self.0
            .active_bw_schedule
            .lock()
            .as_ref()
            .map(|(_, limit)| *limit)
            .or_else(|| s.network_limits.get(&s.connection.bind_interface).copied())
            .unwrap_or(global)
    }

    /// Push settings that affect running components (limiters, engine, clipboard, video).
    fn apply_runtime_settings(&self) {
        let s = self.settings();
        let global = self.effective_limit(&s);
        self.0.engine.global_limiter().set_rate(global);
        self.apply_engine_config();
        self.0.video.set_options(jobs::video_options(&s));
        if let Some(t) = self.0.torrent.get() {
            let up = if s.downloads.upload_speed_limit > 0 {
                s.downloads.upload_speed_limit
            } else {
                global
            };
            t.set_limits(global, up);
        }
    }

    pub fn toggle_speed_limiter(&self) -> Result<bool> {
        let on = !self.settings().downloads.speed_limiter_enabled;
        self.update_settings(&serde_json::json!({"downloads": {"speedLimiterEnabled": on}}))?;
        Ok(on)
    }

    // ----- item mutation helpers -------------------------------------------------------------

    /// Mutate an item, persist it and broadcast the change.
    pub(crate) fn with_item<R>(
        &self,
        id: &str,
        f: impl FnOnce(&mut DownloadItem) -> R,
    ) -> Option<R> {
        let mut st = self.0.state.lock();
        let item = st.items.get_mut(id)?;
        let r = f(item);
        self.sanitize_item_for_storage(item);
        let item = item.clone();
        // Serialize saves with checkpoints/deletion. Failed writes stay pending for retry.
        if let Err(e) = self.0.db.upsert_download(&item) {
            tracing::error!("persist {id}: {e}");
            if st.dirty.insert(id.to_owned()) {
                self.emit(CoreEvent::Notify {
                    title: "Download not saved".into(),
                    body: "Database write failed. Retrying automatically.".into(),
                });
            }
        } else {
            st.dirty.remove(id);
        }
        self.emit(CoreEvent::ItemUpdated(item));
        Some(r)
    }

    pub(crate) fn insert_items(&self, new_items: &mut [DownloadItem]) -> Result<()> {
        if new_items.is_empty() {
            return Ok(());
        }
        for item in new_items.iter_mut() {
            self.sanitize_item_for_storage(item);
        }
        self.0.db.upsert_downloads(new_items)?;
        {
            let mut st = self.0.state.lock();
            for item in new_items.iter() {
                st.items.insert(item.id.clone(), item.clone());
            }
        }
        self.emit(CoreEvent::ItemsAdded(new_items.to_vec()));
        Ok(())
    }

    /// Next free position at the end of a queue.
    pub(crate) fn next_position(&self, queue_id: Option<&str>) -> i64 {
        let st = self.0.state.lock();
        st.items
            .values()
            .filter(|i| i.queue_id.as_deref() == queue_id)
            .map(|i| i.position)
            .max()
            .unwrap_or(0)
            + 1
    }

    pub fn update_item(&self, id: &str, patch: ItemPatch) -> Result<DownloadItem> {
        let _rt = crate::rt::enter();
        let running = self.0.state.lock().jobs.contains_key(id);
        if running && (patch.file_name.is_some() || patch.save_dir.is_some()) {
            return Err(anyhow!("Pause the download before renaming or moving it"));
        }
        let current = self.item(id).ok_or_else(|| anyhow!("unknown item"))?;
        // Moving/renaming a finished file moves it on disk too.
        if current.status == Status::Completed
            && (patch.file_name.is_some() || patch.save_dir.is_some())
        {
            let from = current.path();
            let to_dir = patch.save_dir.clone().unwrap_or(current.save_dir.clone());
            let to_name = patch.file_name.clone().unwrap_or(current.file_name.clone());
            let to = to_dir.join(sanitize_name(&to_name));
            if from.exists() && from != to {
                std::fs::create_dir_all(&to_dir)?;
                move_file(&from, &to)?;
            }
        }
        let limit = patch.speed_limit;
        let connections = patch.connections;
        let updated = self
            .with_item(id, |item| {
                if let Some(v) = patch.file_name {
                    item.file_name = sanitize_name(&v);
                }
                if let Some(v) = patch.save_dir {
                    item.save_dir = v;
                }
                if let Some(v) = patch.description {
                    item.description = v;
                }
                if let Some(v) = patch.category {
                    item.category = v;
                }
                if let Some(v) = patch.queue_id {
                    item.queue_id = v;
                }
                if let Some(v) = patch.connections {
                    item.connections = v.clamp(1, 32);
                }
                if let Some(v) = patch.speed_limit {
                    item.speed_limit = v;
                }
                if let Some(v) = patch.checksum {
                    item.checksum = v.filter(|s| !s.trim().is_empty());
                }
                if let Some(url) = patch.url {
                    item.url = url.clone();
                    item.final_url = None;
                    jobs::set_request_url(item, &url);
                }
                if patch.username.is_some() || patch.password.is_some() {
                    let user = patch.username.unwrap_or_default();
                    let pass = patch.password.unwrap_or_default();
                    if user.is_empty() {
                        self.0.secrets.delete_item_secrets(id);
                    }
                    jobs::set_request_auth(item, user, pass);
                }
                item.clone()
            })
            .ok_or_else(|| anyhow!("unknown item"))?;
        // Live adjustments of a running job.
        let st = self.0.state.lock();
        if let Some(job) = st.jobs.get(id) {
            if let Some(l) = limit {
                job.set_speed_limit(l);
            }
            if let Some(c) = connections {
                job.set_connections(c);
            }
            if let Some(url) = updated
                .url
                .parse()
                .ok()
                .filter(|_| updated.final_url.is_none())
            {
                job.change_url(url);
            }
        }
        Ok(updated)
    }

    // ----- start / pause / delete --------------------------------------------------------------

    /// Start items immediately (bypassing queue limits), like IDM's "Resume".
    pub fn start_items(&self, ids: &[String]) {
        let _rt = crate::rt::enter();
        for id in ids {
            if let Err(e) = self.start_item(id) {
                tracing::warn!("start {id}: {e:#}");
                self.with_item(id, |i| {
                    i.status = Status::Failed;
                    i.error = Some(format!("{e:#}"));
                });
            }
        }
    }

    pub(crate) fn start_item(&self, id: &str) -> Result<()> {
        let _transition = self.0.lifecycle.lock();
        self.start_locked(id)
    }

    fn start_locked(&self, id: &str) -> Result<()> {
        let item = {
            let st = self.0.state.lock();
            if st.jobs.contains_key(id) || st.deleting.contains(id) {
                return Ok(());
            }
            st.items
                .get(id)
                .cloned()
                .ok_or_else(|| anyhow!("unknown item"))?
        };
        if item.trashed || matches!(item.status, Status::Completed | Status::Processing) {
            return Ok(());
        }
        self.with_item(id, |i| {
            i.status = Status::Connecting;
            i.error = None;
            i.last_try_at = Some(now_ms());
        });
        let job = jobs::spawn(self, &item)?;
        self.0.state.lock().jobs.insert(id.to_string(), job);
        platform_keep_awake(self);
        Ok(())
    }

    pub fn pause_items(&self, ids: &[String]) {
        for id in ids {
            let job_exists = {
                let st = self.0.state.lock();
                if let Some(job) = st.jobs.get(id) {
                    job.pause();
                    true
                } else {
                    false
                }
            };
            if !job_exists {
                // Queued/idle items simply leave the queue's waiting list.
                self.with_item(id, |i| {
                    if i.status == Status::Queued {
                        i.status = Status::Paused;
                    }
                });
            }
        }
    }

    pub fn pause_all(&self) {
        let ids: Vec<String> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .filter(|i| i.status.is_active() || i.status == Status::Queued)
                .map(|i| i.id.clone())
                .collect()
        };
        self.pause_items(&ids);
    }

    pub fn resume_all(&self) {
        let _rt = crate::rt::enter();
        let ids: Vec<String> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .filter(|i| {
                    !i.trashed && matches!(i.status, Status::Paused | Status::Failed | Status::Idle)
                })
                .map(|i| i.id.clone())
                .collect()
        };
        self.start_items(&ids);
    }

    /// "Remove downloads whose files were deleted" (Settings › General): finished downloads whose
    /// file is gone from a folder that's still there leave the list. A missing folder (an
    /// unplugged drive) keeps them, and so do torrents, whose folder can be named differently.
    /// Returns how many were removed.
    pub async fn remove_deleted_files(&self) -> usize {
        if !self.settings().general.remove_deleted_files {
            return 0;
        }
        let finished: Vec<(String, PathBuf, PathBuf)> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .filter(|i| {
                    i.status == Status::Completed
                        && !i.trashed
                        && i.kind != ItemKind::Torrent
                        && !i.file_name.is_empty()
                })
                .map(|i| (i.id.clone(), i.save_dir.clone(), i.path()))
                .collect()
        };
        let gone: Vec<String> = finished
            .into_iter()
            .filter(|(_, dir, path)| dir.is_dir() && !path.exists())
            .map(|(id, _, _)| id)
            .collect();
        if gone.is_empty() {
            return 0;
        }
        match self.delete_items(&gone, false, true).await {
            Ok(()) => {
                tracing::info!("removed {} downloads whose files were deleted", gone.len());
                gone.len()
            }
            Err(e) => {
                tracing::warn!("could not remove downloads whose files were deleted: {e:#}");
                0
            }
        }
    }

    /// Delete items. With `use_trash` (and not `permanent`) they move to Trash and can be
    /// restored; otherwise they are forgotten. `delete_files` also removes data on disk.
    pub async fn delete_items(
        &self,
        ids: &[String],
        delete_files: bool,
        permanent: bool,
    ) -> Result<()> {
        let use_trash = self.settings().general.use_trash && !permanent;
        for id in ids {
            let _deletion = maintenance::Deletion::begin(self, id)?;
            let Some(item) = self.item(id) else { continue };
            let leaving_list = !(use_trash && !item.trashed);
            if leaving_list || delete_files {
                let job = self.0.state.lock().jobs.remove(id);
                if let Some(job) = job {
                    job.cancel(delete_files);
                    self.with_item(id, |i| i.status = Status::Paused);
                    platform_keep_awake(self);
                }
                if item.kind == ItemKind::Torrent
                    && let (Some(t), Some(hash)) = (self.0.torrent.get(), jobs::torrent_hash(&item))
                {
                    t.remove(&hash, delete_files).await?;
                }
            } else if let Some(job) = self.0.state.lock().jobs.get(id) {
                // Into the trash: pause (not cancel) so the resume point is saved and the
                // download continues where it stopped once it is restored.
                job.pause();
            }
            if delete_files {
                remove_item_files(&item)?;
            } else if leaving_list && item.status != Status::Completed {
                // A partial file can't be resumed once its item is gone: don't leave it behind.
                remove_partial_files(&item)?;
            }
            if !leaving_list {
                self.with_item(id, |i| {
                    i.trashed = true;
                    if i.status.is_active() || i.status == Status::Queued {
                        i.status = Status::Paused;
                    }
                    if delete_files {
                        i.downloaded = 0;
                        i.resume = None;
                        if i.status == Status::Completed {
                            i.status = Status::Idle;
                        }
                    }
                });
            } else {
                let mut st = self.0.state.lock();
                self.0.db.delete_download(id)?;
                st.items.remove(id);
                st.dirty.remove(id);
                st.speed_history.remove(id);
                self.0.secrets.delete_item_secrets(id);
                self.emit(CoreEvent::ItemsRemoved(vec![id.clone()]));
            }
        }
        Ok(())
    }

    pub fn restore_items(&self, ids: &[String]) {
        for id in ids {
            self.with_item(id, |i| i.trashed = false);
        }
    }

    pub async fn empty_trash(&self) -> Result<()> {
        let ids: Vec<String> = self
            .0
            .state
            .lock()
            .items
            .values()
            .filter(|i| i.trashed)
            .map(|i| i.id.clone())
            .collect();
        self.delete_items(&ids, false, true).await
    }

    /// Remove finished items from the list (files stay on disk).
    pub async fn remove_completed(&self) -> Result<()> {
        let ids: Vec<String> = self
            .0
            .state
            .lock()
            .items
            .values()
            .filter(|i| i.status == Status::Completed && !i.trashed)
            .map(|i| i.id.clone())
            .collect();
        self.delete_items(&ids, false, false).await
    }

    /// Download again from scratch (keeps settings, discards data).
    pub fn redownload(&self, id: &str) -> Result<()> {
        let _rt = crate::rt::enter();
        let _transition = self.0.lifecycle.lock();
        if self.0.state.lock().deleting.contains(id) {
            anyhow::bail!("Deletion in progress");
        }
        if self.0.state.lock().jobs.contains_key(id) {
            anyhow::bail!("Pause the download before restarting it from scratch");
        }
        let item = self.item(id).ok_or_else(|| anyhow!("unknown item"))?;
        if item.status == Status::Processing {
            anyhow::bail!("Wait for processing to finish");
        }
        remove_item_files(&item)?;
        self.with_item(id, |i| {
            i.downloaded = 0;
            i.resume = None;
            i.status = Status::Idle;
            i.error = None;
            i.finished_at = None;
            i.trashed = false;
        });
        self.start_locked(id)
    }

    pub fn item_details(&self, id: &str) -> Option<ItemDetails> {
        let st = self.0.state.lock();
        let item = st.items.get(id)?.clone();
        let job = st.jobs.get(id);
        let (torrent_meta, torrent_progress, trackers) = if item.kind == ItemKind::Torrent {
            let hash = jobs::torrent_hash(&item);
            let t_eng = self.0.torrent.get();
            let meta = hash.as_deref().and_then(|h| t_eng.and_then(|t| t.meta(h)));
            let prog = hash
                .as_deref()
                .and_then(|h| t_eng.and_then(|t| t.progress(h)));
            let tr = extract_item_trackers(&item);
            (meta, prog, tr)
        } else {
            (None, None, Vec::new())
        };
        Some(ItemDetails {
            segments: job
                .map(|j| j.segments())
                .unwrap_or_else(|| jobs::stored_segments(&item)),
            progress: job.map(|j| j.progress(&item)),
            speed_history: st
                .speed_history
                .get(id)
                .map(|h| h.iter().copied().collect())
                .unwrap_or_default(),
            item,
            torrent_meta,
            torrent_progress,
            trackers,
        })
    }

    // ----- background loops -------------------------------------------------------------------

    fn spawn_background(&self, mut outcomes: mpsc::UnboundedReceiver<JobOutcome>) {
        // Job outcomes.
        let core = self.clone();
        tokio::spawn(async move {
            while let Some(outcome) = outcomes.recv().await {
                let core = core.clone();
                tokio::spawn(async move {
                    core.handle_outcome(outcome).await;
                });
            }
        });
        // Live progress at 4 Hz, speed history at 2 Hz.
        let core = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_millis(250));
            let mut n: u64 = 0;
            loop {
                tick.tick().await;
                n += 1;
                if !n.is_multiple_of(4) && core.0.state.lock().settings.low_resource {
                    continue;
                }
                core.progress_tick(n.is_multiple_of(2));
            }
        });
        // Checkpoints every 2 s.
        let core = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(2));
            loop {
                tick.tick().await;
                core.checkpoint().await;
            }
        });
        // Queue admission and schedules every second.
        let core = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(1));
            loop {
                tick.tick().await;
                core.queue_tick();
            }
        });
        // Automation bandwidth schedules & RSS feed polling every 30 s.
        let core = self.clone();
        tokio::spawn(async move {
            let mut tick = tokio::time::interval(Duration::from_secs(30));
            tick.tick().await;
            loop {
                tick.tick().await;
                core.automation_tick();
                let due_rss = {
                    let feeds = core.settings().automation.rss_feeds;
                    let last = core.0.rss_last_polled.lock();
                    feeds.iter().any(|r| {
                        if !r.enabled {
                            return false;
                        }
                        let interval = Duration::from_secs(
                            u64::from(r.poll_interval_mins.clamp(5, 1440)) * 60,
                        );
                        last.get(&r.id).is_none_or(|t| t.elapsed() >= interval)
                    })
                };
                if due_rss {
                    let _ = core.poll_rss_feeds_now().await;
                }
            }
        });
    }

    fn progress_tick(&self, sample_history: bool) {
        // Sent while the state is locked: a job that finishes meanwhile (handle_outcome takes the
        // same lock to remove it) announces its end only after this progress, never before it
        // (#41: late progress kept a finished row "downloading").
        let mut st = self.0.state.lock();
        let alert = st.settings.monthly_alert_bytes;
        let progress: Vec<Progress> = {
            let mut out = Vec::new();
            let ids: Vec<String> = st.jobs.keys().cloned().collect();
            for id in ids {
                let Some(item) = st.items.get(&id).cloned() else {
                    continue;
                };
                let p = st.jobs[&id].progress(&item);
                if sample_history {
                    let h = st.speed_history.entry(id.clone()).or_default();
                    h.push_back(p.speed);
                    while h.len() > SPEED_HISTORY {
                        h.pop_front();
                    }
                }
                if let Some(item) = st.items.get_mut(&id) {
                    self.record_bytes(p.downloaded.saturating_sub(item.downloaded), alert);
                    item.downloaded = p.downloaded;
                    if p.size.is_some() {
                        item.size = p.size;
                    }
                    if item.status != p.status && p.status.is_active() {
                        item.status = p.status;
                    }
                }
                st.dirty.insert(id.clone());
                out.push(p);
            }
            out
        };
        if !progress.is_empty() {
            let total_speed: u64 = progress.iter().map(|p| p.speed).sum();
            if total_speed > st.settings.downloads.peak_speed_bps {
                st.settings.downloads.peak_speed_bps = total_speed;
            }
            self.emit(CoreEvent::Progress(progress));
        }
        drop(st);
    }

    /// Persist resume state of running jobs. Each job's checkpoint flushes and fsyncs its
    /// data first, so the stored state never claims bytes that are not on disk.
    pub async fn checkpoint(&self) {
        let jobs: Vec<(String, Job)> = {
            let st = self.0.state.lock();
            st.jobs
                .iter()
                .map(|(k, v)| (k.clone(), v.clone()))
                .collect()
        };
        for (id, job) in jobs {
            if let Some(resume) = job.checkpoint().await {
                let mut st = self.0.state.lock();
                if st
                    .jobs
                    .get(&id)
                    .is_some_and(|current| current.same_run(&job))
                    && let Some(item) = st.items.get_mut(&id)
                {
                    item.resume = Some(resume);
                    st.dirty.insert(id);
                }
            }
        }
        let mut st = self.0.state.lock();
        if let Err(e) = self.flush_usage() {
            tracing::warn!("Saving transfer usage: {e}");
        }
        let dirty: Vec<_> = st
            .dirty
            .iter()
            .filter_map(|id| st.items.get(id).cloned())
            .collect();
        if dirty.is_empty() {
            return;
        }
        match self.0.db.upsert_downloads(&dirty) {
            Ok(()) => st.dirty.clear(),
            Err(e) => tracing::error!("checkpoint failed, retrying: {e}"),
        }
    }

    async fn handle_outcome(&self, outcome: JobOutcome) {
        let id = outcome.id.clone();
        let transition = self.0.lifecycle.lock();
        {
            let mut st = self.0.state.lock();
            if !st.jobs.get(&id).is_some_and(|j| j.same_run(&outcome.job)) {
                return;
            }
            st.jobs.remove(&id);
        }
        platform_keep_awake(self);
        match outcome.result {
            jobs::JobResult::Completed { path, size } => {
                let file_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let alert = self.settings().monthly_alert_bytes;
                self.with_item(&id, |i| {
                    self.record_bytes(size.saturating_sub(i.downloaded), alert);
                    i.status = Status::Processing;
                    if let Some(name) = file_name {
                        i.file_name = name;
                    }
                    if let Some(dir) = path.parent() {
                        i.save_dir = dir.to_path_buf();
                    }
                    i.size = Some(size);
                    i.downloaded = size;
                    i.resume = None;
                });
                drop(transition);
                let av = self.settings().antivirus;
                let scan = if crate::antivirus::should_scan(&av, &path) {
                    let Ok(_slot) = self.0.scans.acquire().await else {
                        return;
                    };
                    crate::antivirus::scan(&av, &path).await
                } else {
                    crate::antivirus::ScanResult::Skipped
                };
                let _transition = self.0.lifecycle.lock();
                if !self.item(&id).is_some_and(|i| {
                    !i.trashed && i.status == Status::Processing && i.path() == path
                }) {
                    return;
                }
                let error = match &scan {
                    crate::antivirus::ScanResult::Infected { detail } => {
                        let outcome = match crate::antivirus::quarantine(&path) {
                            Ok(target) => {
                                self.with_item(&id, |i| {
                                    i.file_name = target
                                        .file_name()
                                        .unwrap_or_default()
                                        .to_string_lossy()
                                        .into_owned()
                                });
                                "file quarantined".to_string()
                            }
                            Err(e) => format!("could not quarantine file: {e}"),
                        };
                        Some(format!("Antivirus: threat detected, {outcome}\n{detail}"))
                    }
                    crate::antivirus::ScanResult::Error { detail } => {
                        Some(format!("Antivirus: file unverified\n{detail}"))
                    }
                    _ => None,
                };
                let item = self.with_item(&id, |i| {
                    i.finished_at = Some(now_ms());
                    if let Some(e) = &error {
                        i.status = Status::Failed;
                        i.error = Some(e.clone());
                    } else {
                        i.status = Status::Completed;
                        i.error = None;
                        // Browser cookies and passwords were only needed to fetch the file.
                        self.0.secrets.delete_item_secrets(&id);
                        forget_credentials(i);
                        #[cfg(unix)]
                        if i.kind == ItemKind::Video {
                            // Tools can leave the output executable; a video never should be.
                            use std::os::unix::fs::PermissionsExt;
                            let _ = std::fs::set_permissions(
                                &path,
                                std::fs::Permissions::from_mode(0o644),
                            );
                        }
                    }
                    i.clone()
                });
                if let Some(item) = item {
                    let s = self.settings();
                    if item.status == Status::Completed {
                        if s.sounds.enabled && s.sounds.on_complete {
                            self.emit(CoreEvent::PlaySound {
                                kind: "complete".into(),
                            });
                        }
                        // Fire matching Automation Rule webhook or default post-download webhook.
                        let rule = crate::automation::evaluate_rules(
                            &s.automation.rules,
                            &crate::automation::RuleInput {
                                url: &item.url,
                                file_name: &item.file_name,
                                size: item.size,
                            },
                        );
                        if rule
                            .as_ref()
                            .and_then(|m| m.auto_extract)
                            .unwrap_or(s.downloads.auto_extract)
                            && Self::is_archive_path(&path)
                        {
                            let core_clone = self.clone();
                            let archive_path = path.clone();
                            tokio::task::spawn_blocking(move || {
                                if let Ok(dest) = Self::extract_archive_file(&archive_path, None) {
                                    core_clone.emit(CoreEvent::Notify {
                                        title: "Archive extracted".into(),
                                        body: dest.to_string_lossy().into_owned(),
                                    });
                                }
                            });
                        }
                        let rule_hook = rule.and_then(|m| m.webhook_url.map(|u| (m.rule_name, u)));
                        let hook = rule_hook.or_else(|| {
                            (!s.automation.default_webhook_url.trim().is_empty()).then(|| {
                                (
                                    "default".to_string(),
                                    s.automation.default_webhook_url.trim().to_string(),
                                )
                            })
                        });
                        if let Some((rule_name, hook_url)) = hook {
                            let core_clone = self.clone();
                            let allow_private = s.automation.allow_private_webhooks;
                            let payload = crate::automation::WebhookPayload {
                                event: "download.completed".into(),
                                item_id: item.id.clone(),
                                file_name: item.file_name.clone(),
                                status: "completed".into(),
                                size: item.size,
                                category: item.category.clone(),
                                timestamp_ms: now_ms(),
                            };
                            tokio::spawn(async move {
                                match crate::automation::dispatch_webhook(
                                    &hook_url,
                                    allow_private,
                                    &payload,
                                )
                                .await
                                {
                                    Ok(code) => core_clone.record_automation(
                                        "webhook",
                                        rule_name,
                                        hook_url,
                                        true,
                                        format!("HTTP {code}"),
                                    ),
                                    Err(e) => core_clone.record_automation(
                                        "webhook",
                                        rule_name,
                                        hook_url,
                                        false,
                                        e.to_string(),
                                    ),
                                }
                            });
                        }
                        self.emit(CoreEvent::Completed(item));
                    } else {
                        self.emit(CoreEvent::Failed(item));
                    }
                }
            }
            jobs::JobResult::Paused { resume } => {
                self.with_item(&id, |i| {
                    if resume.is_some() {
                        i.resume = resume;
                    }
                    if i.status != Status::Completed {
                        i.status = Status::Paused;
                    }
                });
            }
            jobs::JobResult::Cancelled => {}
            jobs::JobResult::Failed {
                error,
                resume,
                resumable,
            } => {
                let item = self.with_item(&id, |i| {
                    i.status = Status::Failed;
                    i.error = Some(error.clone());
                    if resume.is_some() {
                        i.resume = resume;
                    }
                    if let Some(r) = resumable {
                        i.resumable = Some(r);
                    }
                    i.clone()
                });
                if let Some(item) = item {
                    let s = self.settings();
                    if s.sounds.enabled && s.sounds.on_failed {
                        self.emit(CoreEvent::PlaySound {
                            kind: "failed".into(),
                        });
                    }
                    self.emit(CoreEvent::Failed(item));
                }
            }
        }
    }

    // ----- torrent & clipboard ------------------------------------------------------------------

    pub(crate) async fn torrent_engine(&self) -> Result<&jenzo_torrent::TorrentEngine> {
        let data_dir = self.0.data_dir.clone();
        let dl = self.settings().downloads;
        let default_dir = dl.default_dir;
        let cfg = jenzo_torrent::TorrentSessionConfig {
            listen_port: dl.torrent_listen_port,
            enable_upnp: dl.torrent_enable_upnp,
            enable_dht: dl.torrent_enable_dht,
            enable_lsd: true,
        };
        let engine = self
            .0
            .torrent
            .get_or_try_init(|| async move {
                jenzo_torrent::TorrentEngine::start_with_config(
                    &data_dir.join("torrent-session"),
                    default_dir,
                    cfg,
                )
                .await
            })
            .await?;
        let s = self.settings();
        let global = self.effective_limit(&s);
        let up = if s.downloads.upload_speed_limit > 0 {
            s.downloads.upload_speed_limit
        } else {
            global
        };
        engine.set_limits(global, up);
        Ok(engine)
    }

    /// Update selected file indices for an active or paused torrent item live.
    pub async fn update_torrent_files(&self, id: &str, only_files: Vec<usize>) -> Result<()> {
        if only_files.is_empty() {
            return Err(anyhow!("Select at least one file in the torrent"));
        }
        let item = self.item(id).ok_or_else(|| anyhow!("unknown item"))?;
        if item.kind != ItemKind::Torrent {
            return Err(anyhow!("Item is not a torrent"));
        }
        let hash = jobs::torrent_hash(&item).ok_or_else(|| anyhow!("Torrent not initialized"))?;
        let engine = self.torrent_engine().await?;
        let set: HashSet<usize> = only_files.iter().copied().collect();
        engine.update_only_files(&hash, &set).await?;
        self.with_item(id, |i| {
            if let Some(obj) = i.request.as_mut().and_then(|r| r.as_object_mut()) {
                obj.insert("onlyFiles".into(), serde_json::json!(only_files));
            }
        });
        Ok(())
    }

    /// Curated fast public BitTorrent trackers for one-click JTM Tracker Boost.
    pub const PUBLIC_TRACKERS: &[&str] = &[
        "udp://tracker.opentrackr.org:1337/announce",
        "udp://open.stealth.si:80/announce",
        "udp://tracker.torrent.eu.org:451/announce",
        "udp://tracker.bittor.pw:1337/announce",
        "udp://public.popcorn-tracker.org:6969/announce",
        "udp://tracker.dler.org:6969/announce",
        "udp://exodus.desync.com:6969/announce",
        "udp://open.demonii.com:1337/announce",
        "udp://tracker.openbittorrent.com:6969/announce",
        "udp://tracker.moeking.me:6969/announce",
        "udp://explodie.org:6969/announce",
        "udp://tracker1.bt.moack.co.kr:80/announce",
        "udp://tracker.theoks.net:6969/announce",
        "http://tracker.opentrackr.org:1337/announce",
        "https://tracker.tamersunion.org:443/announce",
    ];

    /// Inject fast public BitTorrent trackers into a torrent item and trigger re-announce.
    pub fn boost_torrent_trackers(&self, id: &str) -> Result<usize> {
        let _rt = crate::rt::enter();
        let current = self.item(id).ok_or_else(|| anyhow!("unknown item"))?;
        if current.kind != ItemKind::Torrent {
            return Err(anyhow!("Item is not a torrent"));
        }
        let mut existing = extract_item_trackers(&current);
        let mut added = 0usize;
        for &tr in Self::PUBLIC_TRACKERS {
            if !existing.iter().any(|e| e.eq_ignore_ascii_case(tr)) {
                existing.push(tr.to_string());
                added += 1;
            }
        }
        let was_active = current.status.is_active();
        self.with_item(id, |item| {
            if item.url.to_ascii_lowercase().starts_with("magnet:") {
                let mut new_url = item.url.clone();
                for &tr in Self::PUBLIC_TRACKERS {
                    let encoded: String = percent_encoding::utf8_percent_encode(
                        tr,
                        percent_encoding::NON_ALPHANUMERIC,
                    )
                    .to_string();
                    if !new_url.contains(tr) && !new_url.contains(&encoded) {
                        new_url.push_str("&tr=");
                        new_url.push_str(&encoded);
                    }
                }
                item.url = new_url.clone();
                if let Some(obj) = item.request.as_mut().and_then(|r| r.as_object_mut()) {
                    obj.insert(
                        "source".into(),
                        serde_json::json!(jenzo_torrent::TorrentSource::Url(new_url)),
                    );
                }
            }
            if let Some(obj) = item.request.as_mut().and_then(|r| r.as_object_mut()) {
                obj.insert("boostedTrackers".into(), serde_json::json!(existing));
            }
        });
        if was_active {
            self.pause_items(&[id.to_string()]);
            self.start_items(&[id.to_string()]);
        }
        Ok(if added > 0 { added } else { existing.len() })
    }

    /// Check whether a path is a supported archive for safe pure-Rust extraction.
    pub fn is_archive_path(path: &Path) -> bool {
        crate::archive::is_supported_archive(path)
    }

    /// Compute SHA-256 hex digest of a file on disk.
    pub fn compute_file_sha256(path: &Path) -> Result<String> {
        Self::compute_file_checksum(path, jenzo_engine::ChecksumAlgo::Sha256)
    }

    /// Compute a streaming file checksum (`blake3`, `sha512`, `sha256`, or legacy `sha1`/`md5`).
    pub fn compute_file_checksum(path: &Path, algo: jenzo_engine::ChecksumAlgo) -> Result<String> {
        if !path.is_file() {
            return Err(anyhow!("The file isn’t there any more"));
        }
        jenzo_engine::checksum::hash_file(path, algo).map_err(Into::into)
    }

    /// List active OS network interfaces available for optional source-IP binding.
    pub fn list_network_interfaces() -> Vec<jenzo_engine::NetworkInterfaceInfo> {
        jenzo_engine::list_network_interfaces()
    }

    /// Parse a Metalink v3/v4 XML document and queue every file entry with its validated mirrors,
    /// sanitized filename, and strongest cryptographic checksum (`BLAKE3` > `SHA-512` > `SHA-256`).
    pub fn add_metalink_bytes(
        &self,
        xml: &[u8],
        save_dir: Option<PathBuf>,
        start_now: bool,
    ) -> Result<Vec<DownloadItem>> {
        let doc = jenzo_engine::parse_metalink(xml).map_err(|e| anyhow!("{e}"))?;
        let new_items: Vec<NewItem> = doc
            .files
            .into_iter()
            .filter_map(|f| {
                let first = f.urls.first()?.url.to_string();
                let mirrors: Vec<String> =
                    f.urls.iter().skip(1).map(|u| u.url.to_string()).collect();
                let checksum = f
                    .best_checksum()
                    .map(|c| format!("{}:{}", c.algo.as_str(), c.hex));
                Some(NewItem {
                    url: first,
                    mirrors,
                    file_name: (!f.name.is_empty()).then_some(f.name),
                    save_dir: save_dir.clone(),
                    size: f.size,
                    description: f.description.unwrap_or_default(),
                    checksum,
                    ..NewItem::default()
                })
            })
            .collect();
        if new_items.is_empty() {
            return Err(anyhow!("Metalink contains no downloadable files"));
        }
        let mode = if start_now {
            StartMode::Now
        } else {
            StartMode::Later
        };
        self.add_items(new_items, mode)
    }

    /// Extract a supported archive safely using pure-Rust extractors (no external `tar`
    /// binary, protected against Zip Slip, symlinks, and decompression bombs).
    pub fn extract_archive_file(path: &Path, dest_dir: Option<PathBuf>) -> Result<PathBuf> {
        crate::archive::extract_safe(path, dest_dir)
    }

    fn start_clipboard_monitor(&self) {
        let weak = Arc::downgrade(&self.0);
        let weak2 = weak.clone();
        let monitor = crate::clipboard::ClipboardMonitor::spawn(
            move || {
                let inner = weak.upgrade()?;
                let st = inner.state.lock();
                st.settings
                    .clipboard
                    .monitor
                    .then(|| st.settings.capture.extensions.clone())
            },
            move |urls| {
                if let Some(inner) = weak2.upgrade() {
                    let _ = inner.events.send(CoreEvent::ClipboardUrls(urls));
                }
            },
        );
        *self.0.clipboard.lock() = Some(monitor);
    }

    /// Flush everything before exit.
    /// Shut down for an app restart (in-app update): remember what was downloading or waiting
    /// in a queue, so [`Core::start`] continues it in the new version.
    pub async fn shutdown_for_restart(&self) {
        if let Err(e) = self.prepare_restart().await {
            tracing::error!("Saving restart state: {e}");
        }
        self.shutdown().await;
    }

    pub async fn prepare_restart(&self) -> Result<()> {
        self.checkpoint().await;
        // Check the write under the same lock as the snapshot, not after another progress tick.

        let running: Vec<(String, bool)> = {
            let mut st = self.0.state.lock();
            let unsaved: Vec<_> = st
                .dirty
                .iter()
                .filter_map(|id| st.items.get(id).cloned())
                .collect();
            if !unsaved.is_empty() {
                self.0.db.upsert_downloads(&unsaved)?;
                st.dirty.clear();
            }
            st.items
                .values()
                .filter(|i| !i.trashed && (i.status.is_active() || i.status == Status::Queued))
                .map(|i| (i.id.clone(), i.status == Status::Queued))
                .collect()
        };
        std::fs::write(
            self.0.data_dir.join(RESUME_FILE),
            serde_json::to_vec(&running)?,
        )?;
        Ok(())
    }

    pub fn cancel_restart(&self) -> Result<()> {
        remove_path(&self.0.data_dir.join(RESUME_FILE), false)
    }

    fn resume_after_restart(&self) {
        let path = self.0.data_dir.join(RESUME_FILE);
        let Ok(data) = std::fs::read(&path) else {
            return;
        };
        let _ = std::fs::remove_file(&path);
        let Ok(list) = serde_json::from_slice::<Vec<(String, bool)>>(&data) else {
            return;
        };
        let mut start = Vec::new();
        for (id, queued) in list {
            let Some(item) = self.item(&id) else { continue };
            if item.trashed || item.status == Status::Completed {
                continue;
            }
            if queued {
                // Waiting items go back to their queue, which admits them as before.
                self.with_item(&id, |i| i.status = Status::Queued);
            } else {
                start.push(id);
            }
        }
        if !start.is_empty() {
            tracing::info!("continuing {} download(s) after restart", start.len());
            self.start_items(&start);
        }
    }

    pub async fn shutdown(&self) {
        let ids: Vec<String> = self.0.state.lock().jobs.keys().cloned().collect();
        self.checkpoint().await;
        self.pause_items(&ids);
        // Give jobs a moment to flush and report.
        for _ in 0..20 {
            if self.0.state.lock().jobs.is_empty() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
        self.checkpoint().await;
        if let Some(t) = self.0.torrent.get() {
            t.shutdown().await;
        }
        self.0.local_api.lock().take();
        self.0.ipc.lock().take();
        platform::set_keep_awake(false);
        // Fold the write-ahead log back into jenzo.db and keep a rotating backup.
        self.0.db.checkpoint();
        if let Err(e) = self.0.db.backup_to(&self.0.data_dir.join("backups")) {
            tracing::warn!("database backup failed: {e}");
        }
    }

    // ----- import / export -----------------------------------------------------------------------

    /// Export the download list (without resume data) as JSON.
    pub fn export_list(&self) -> Result<String> {
        let st = self.0.state.lock();
        let mut items: Vec<&DownloadItem> = st.items.values().filter(|i| !i.trashed).collect();
        items.sort_by_key(|i| i.added_at);
        let list: Vec<serde_json::Value> = items
            .iter()
            .map(|i| {
                serde_json::json!({
                    "url": crate::privacy::public_url(&i.url), "fileName": i.file_name, "saveDir": i.save_dir, "category": i.category,
                    "description": i.description, "referer": i.referer.as_deref().map(crate::privacy::public_url), "status": i.status, "size": i.size,
                    "checksum": i.checksum, "kind": i.kind,
                })
            })
            .collect();
        Ok(serde_json::to_string_pretty(
            &serde_json::json!({"app": "jenzo", "version": 1, "items": list}),
        )?)
    }

    /// Import a list exported by [`export_list`] or a plain text file with one URL per line.
    pub fn import_list(&self, text: &str) -> Result<usize> {
        let urls: Vec<ImportedEntry> =
            if let Ok(v) = serde_json::from_str::<serde_json::Value>(text) {
                v["items"]
                    .as_array()
                    .map(|a| {
                        a.iter()
                            .filter_map(|i| {
                                Some((
                                    i["url"].as_str()?.to_string(),
                                    i["fileName"].as_str().map(String::from),
                                    i["saveDir"].as_str().map(PathBuf::from),
                                    i["description"].as_str().map(String::from),
                                ))
                            })
                            .collect()
                    })
                    .unwrap_or_default()
            } else {
                text.lines()
                    .map(str::trim)
                    .filter(|l| l.contains("://") || l.starts_with("magnet:"))
                    .map(|l| (l.to_string(), None, None, None))
                    .collect()
            };
        let count = urls.len();
        let entries = urls
            .into_iter()
            .map(|(url, name, dir, desc)| capture::NewItem {
                url,
                file_name: name,
                save_dir: dir,
                description: desc.unwrap_or_default(),
                ..Default::default()
            })
            .collect();
        self.add_items(entries, StartMode::Later)?;
        Ok(count)
    }

    pub fn export_settings(&self) -> Result<String> {
        Ok(serde_json::to_string_pretty(&self.settings().for_export())?)
    }

    pub fn import_settings(&self, text: &str) -> Result<Settings> {
        let mut s: Settings = serde_json::from_str(text).context("not a Jenzo settings file")?;
        let stripped = s.sanitize_imported();
        if !stripped.is_empty() {
            tracing::warn!(
                fields = ?stripped,
                "stripped executable paths from imported settings for security"
            );
        }
        // Preserve already-stored secrets when an exported (redacted) settings file is imported.
        if s.hugging_face.token.is_empty() && self.0.secrets.has(crate::secrets::KEY_HF_TOKEN) {
            s.hugging_face.token = crate::secrets::REDACTED_SECRET.to_string();
        }
        if s.proxy.password.is_empty() && self.0.secrets.has(crate::secrets::KEY_PROXY_PASSWORD) {
            s.proxy.password = crate::secrets::REDACTED_SECRET.to_string();
        }
        self.replace_settings(s)
    }

    /// Sanitized, zero-secret health & telemetry snapshot for the in-app Diagnostics Center.
    pub fn diagnostics_snapshot(&self) -> DiagnosticsSnapshot {
        let s = self.settings();
        let (total_downloads, active_downloads, failed_downloads) = {
            let st = self.0.state.lock();
            let mut total = 0usize;
            let mut active = 0usize;
            let mut failed = 0usize;
            for item in st.items.values().filter(|i| !i.trashed) {
                total += 1;
                if item.status.is_active() {
                    active += 1;
                } else if item.status == Status::Failed {
                    failed += 1;
                }
            }
            (total, active, failed)
        };
        let backups_dir = self.0.data_dir.join("backups");
        let db_backup_count = std::fs::read_dir(&backups_dir)
            .ok()
            .map(|rd| {
                rd.flatten()
                    .filter(|e| {
                        e.path()
                            .extension()
                            .is_some_and(|ext| ext.eq_ignore_ascii_case("db"))
                    })
                    .count()
            })
            .unwrap_or(0);
        let local_api_port = self.local_api_port();
        DiagnosticsSnapshot {
            version: crate::APP_VERSION.to_string(),
            os: std::env::consts::OS.to_string(),
            arch: std::env::consts::ARCH.to_string(),
            portable: crate::paths::is_portable(),
            data_dir: self.0.data_dir.to_string_lossy().into_owned(),
            secret_store_backend: self.0.secrets.backend_name().to_string(),
            has_hf_token: self.0.secrets.has(crate::secrets::KEY_HF_TOKEN),
            has_proxy_password: self.0.secrets.has(crate::secrets::KEY_PROXY_PASSWORD),
            db_schema_version: Db::schema_version(),
            db_recovered_from_corruption: self.0.db.recovered_from_corruption(),
            db_backup_count,
            db_size_bytes: self.0.db.file_size_bytes(),
            ipc_port: self.ipc_port(),
            local_api_enabled: s.local_api.enabled,
            local_api_running: local_api_port.is_some(),
            local_api_port,
            local_api_token_count: s.local_api.tokens.len(),
            total_downloads,
            active_downloads,
            failed_downloads,
            torrent_session_active: self.0.torrent.get().is_some(),
            adaptive_connections: s.connection.adaptive_connections,
            bind_interface: s.connection.bind_interface,
            automation_rules_count: s.automation.rules.len(),
            rss_feeds_count: s.automation.rss_feeds.len(),
            recent_automation_logs: self.automation_logs(),
            network_interfaces: Self::list_network_interfaces(),
            recent_log_lines: read_sanitized_log_tail(&self.0.data_dir.join("logs"), 40),
        }
    }

    /// Zip logs, settings (without secrets) and a redacted item summary.
    pub fn export_diagnostics(&self, target: &Path) -> Result<()> {
        use std::io::Write;
        let file = std::fs::File::create(target)?;
        let mut zip = zip::ZipWriter::new(file);
        let opts: zip::write::SimpleFileOptions = zip::write::SimpleFileOptions::default()
            .compression_method(zip::CompressionMethod::Deflated);
        let mut settings = self.settings().for_export();
        if self.0.secrets.has(crate::secrets::KEY_HF_TOKEN) {
            settings.hugging_face.token = "(set)".into();
        }
        if self.0.secrets.has(crate::secrets::KEY_PROXY_PASSWORD) {
            settings.proxy.password = "(set)".into();
        }
        zip.start_file("settings.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&settings)?.as_bytes())?;
        let summary: Vec<serde_json::Value> = {
            let st = self.0.state.lock();
            st.items
                .values()
                .map(|i| {
                    let host = url::Url::parse(&i.url).ok().and_then(|u| u.host_str().map(String::from));
                    serde_json::json!({"id": i.id, "kind": i.kind, "host": host, "status": i.status,
                        "error": i.error.as_deref().map(redact_log_line), "size": i.size, "downloaded": i.downloaded, "resumable": i.resumable})
                })
                .collect()
        };
        zip.start_file("items.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&summary)?.as_bytes())?;
        let mut info = serde_json::json!({
            "version": crate::APP_VERSION, "os": std::env::consts::OS, "arch": std::env::consts::ARCH,
            "ipcPort": self.ipc_port(),
            "secretStore": self.0.secrets.backend_name(),
            "dbRecoveredFromCorruption": self.0.db.recovered_from_corruption(),
        });
        if let Some(session) = crate::platform::desktop_session() {
            info["desktop"] = session;
        }
        zip.start_file("system.json", opts)?;
        zip.write_all(serde_json::to_string_pretty(&info)?.as_bytes())?;
        zip.start_file("logs/recent.log", opts)?;
        for line in read_sanitized_log_tail(&self.0.data_dir.join("logs"), 500) {
            writeln!(zip, "{line}")?;
        }
        zip.finish()?;
        Ok(())
    }
}

/// `(url, file name, folder, description)` of an imported list entry.
type ImportedEntry = (String, Option<String>, Option<PathBuf>, Option<String>);

fn platform_keep_awake(core: &Core) {
    let busy = !core.0.state.lock().jobs.is_empty();
    platform::set_keep_awake(busy);
}

use crate::platform;

/// Make a user-typed file name safe for every supported file system.
pub fn sanitize_name(name: &str) -> String {
    jenzo_engine::filename::sanitize(name)
}

fn move_file(from: &Path, to: &Path) -> std::io::Result<()> {
    match std::fs::rename(from, to) {
        Ok(()) => Ok(()),
        // Different volume: copy + delete.
        Err(_) => {
            std::fs::copy(from, to)?;
            std::fs::remove_file(from)
        }
    }
}

fn remove_path(path: &Path, directory: bool) -> Result<()> {
    let r = if directory {
        std::fs::remove_dir_all(path)
    } else {
        std::fs::remove_file(path)
    };
    match r {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
            Err(e).with_context(|| format!("Cannot remove {}", path.display()))
        }
        _ => Ok(()),
    }
}

fn remove_item_files(item: &DownloadItem) -> Result<()> {
    remove_path(&item.path(), false)?;
    remove_partial_files(item)
}

/// What was running before a restart for an update (see [`Core::shutdown_for_restart`]).
const RESUME_FILE: &str = "resume-after-restart.json";

/// Owner-only permissions on the data folder and database files (Unix 0700/0600 + Windows DACL).
fn restrict_permissions(data_dir: &Path) {
    let _ = crate::secrets::restrict_owner_only(data_dir, true);
    for f in [
        "jenzo.db",
        "jenzo.db-wal",
        "jenzo.db-shm",
        "settings.json",
        "vault.dpapi",
        "ipc.json",
        "api.json",
    ] {
        let p = data_dir.join(f);
        if p.exists() {
            let _ = crate::secrets::restrict_owner_only(&p, false);
        }
    }
}

/// Drops session cookies, passwords and sensitive headers from a finished item's saved request.
fn forget_credentials(item: &mut DownloadItem) {
    let Some(req) = item.request.as_mut() else {
        return;
    };
    let _ = crate::secrets::extract_request_secrets(req);
    if let Some(obj) = req.as_object_mut() {
        obj.remove("auth");
        obj.remove("cookies");
    }
}

/// Where the engine keeps the in-progress file (may differ from the item's current name).
fn resume_part_path(item: &DownloadItem) -> Option<PathBuf> {
    let r = item.resume.as_ref()?;
    r.get("part_path")
        .or_else(|| r.get("partPath"))
        .and_then(|v| v.as_str())
        .map(PathBuf::from)
}

/// The in-progress file, its sidecar directory and a video's temp folder.
fn remove_partial_files(item: &DownloadItem) -> Result<()> {
    if let Some(part) = resume_part_path(item) {
        // Only Jenzo's own partial files/folders (the path may come from an imported list).
        let name = part
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default();
        if name.ends_with(".jenzopart.d") && part.is_dir() {
            remove_path(&part, true)?;
        } else if name.ends_with(".jenzopart") {
            remove_path(&part, false)?;
        }
    }
    let mut part = item.path().into_os_string();
    part.push(".jenzopart");
    let part = PathBuf::from(part);
    remove_path(&part, false)?;
    let mut side = part.into_os_string();
    side.push(".d");
    remove_path(&PathBuf::from(side), true)?;
    if item.kind == ItemKind::Video {
        remove_path(&jobs::video_temp_dir(item), true)?;
    }
    Ok(())
}

/// Sanitized, zero-secret health snapshot rendered in the in-app Diagnostics Center.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DiagnosticsSnapshot {
    pub version: String,
    pub os: String,
    pub arch: String,
    pub portable: bool,
    pub data_dir: String,
    pub secret_store_backend: String,
    pub has_hf_token: bool,
    pub has_proxy_password: bool,
    pub db_schema_version: i64,
    pub db_recovered_from_corruption: bool,
    pub db_backup_count: usize,
    pub db_size_bytes: u64,
    pub ipc_port: Option<u16>,
    pub local_api_enabled: bool,
    pub local_api_running: bool,
    pub local_api_port: Option<u16>,
    pub local_api_token_count: usize,
    pub total_downloads: usize,
    pub active_downloads: usize,
    pub failed_downloads: usize,
    pub torrent_session_active: bool,
    pub adaptive_connections: bool,
    pub bind_interface: String,
    pub automation_rules_count: usize,
    pub rss_feeds_count: usize,
    pub recent_automation_logs: Vec<crate::automation::AutomationLogEntry>,
    pub network_interfaces: Vec<jenzo_engine::NetworkInterfaceInfo>,
    pub recent_log_lines: Vec<String>,
}

/// Reads up to `max_lines` from the most recent log file in `log_dir`, redacting any
/// accidental credential-like tokens before returning to the UI.
fn read_sanitized_log_tail(log_dir: &Path, max_lines: usize) -> Vec<String> {
    let Ok(rd) = std::fs::read_dir(log_dir) else {
        return Vec::new();
    };
    let mut files: Vec<(std::time::SystemTime, PathBuf)> = rd
        .flatten()
        .filter_map(|e| {
            let p = e.path();
            if !e.file_type().ok()?.is_file() {
                return None;
            }
            let m = e.metadata().ok()?.modified().ok()?;
            Some((m, p))
        })
        .collect();
    files.sort_by_key(|a| std::cmp::Reverse(a.0));
    let Some((_, latest)) = files.first() else {
        return Vec::new();
    };
    use std::io::{Read, Seek, SeekFrom};
    let Ok(mut file) = std::fs::File::open(latest) else {
        return vec![];
    };
    let Ok(meta) = file.metadata() else {
        return vec![];
    };
    let start = meta.len().saturating_sub(65536);
    let mut bytes = Vec::new();
    if file.seek(SeekFrom::Start(start)).is_err()
        || file.take(65536).read_to_end(&mut bytes).is_err()
    {
        return vec![];
    }
    let text = String::from_utf8_lossy(&bytes);
    let text = if start > 0 {
        text.split_once('\n').map_or("", |(_, s)| s)
    } else {
        &text
    };
    let lines: Vec<&str> = text.lines().collect();
    let start = lines.len().saturating_sub(max_lines);
    lines[start..].iter().map(|l| redact_log_line(l)).collect()
}

use crate::privacy::redact_log_line;

/// Extract trackers from a torrent item's magnet URL (`&tr=...`) and any boosted trackers stored in `request`.
fn extract_item_trackers(item: &DownloadItem) -> Vec<String> {
    let mut out: Vec<String> = Vec::new();
    let mut push_unique = |s: String| {
        let trimmed = s.trim().to_string();
        if !trimmed.is_empty() && !out.iter().any(|x| x.eq_ignore_ascii_case(&trimmed)) {
            out.push(trimmed);
        }
    };
    if let Some(arr) = item
        .request
        .as_ref()
        .and_then(|r| r.get("boostedTrackers"))
        .and_then(|v| v.as_array())
    {
        for v in arr {
            if let Some(s) = v.as_str() {
                push_unique(s.to_string());
            }
        }
    }
    if item.url.to_ascii_lowercase().starts_with("magnet:")
        && let Ok(parsed) = url::Url::parse(&item.url)
    {
        for (k, v) in parsed.query_pairs() {
            if k.eq_ignore_ascii_case("tr") {
                push_unique(v.into_owned());
            }
        }
    }
    out
}
