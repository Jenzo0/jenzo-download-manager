//! `invoke` commands exposed to the UI. Thin wrappers over `jenzo_core::Core`.

use crate::windows;
use jenzo_core::events::{BatchInfo, CaptureInfo, CaptureSource, VideoCapture};
use jenzo_core::grabber::GrabberConfig;
use jenzo_core::manager::{
    BatchDecision, Bootstrap, CaptureDecision, Core, ItemDetails, ItemPatch, NewItem, StartMode,
    VideoDecision,
};
use jenzo_core::model::*;
use jenzo_core::settings::Settings;
use serde::Deserialize;
use std::path::PathBuf;
use tauri::{AppHandle, Manager, State};
use tauri_plugin_opener::OpenerExt;

pub(crate) type CmdResult<T> = Result<T, String>;

/// Maximum size accepted when reading a `.torrent` file from disk (32 MiB).
const MAX_TORRENT_FILE_BYTES: u64 = 32 * 1024 * 1024;
/// Maximum size accepted when importing a JSON download list or settings file (16 MiB).
const MAX_IMPORT_FILE_BYTES: u64 = 16 * 1024 * 1024;

fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}

fn canonical_or_norm(p: &std::path::Path) -> PathBuf {
    std::fs::canonicalize(p).unwrap_or_else(|_| p.to_path_buf())
}

/// Collects all directories and files owned or configured by the user inside JDM, used to
/// prevent untrusted frontend calls from opening or reading arbitrary system paths (SEC-04).
fn allowed_roots(core: &Core, app: &AppHandle) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    let boot = core.bootstrap();
    roots.push(canonical_or_norm(core.data_dir()));
    roots.push(canonical_or_norm(&boot.settings.downloads.default_dir));
    if !boot.settings.hugging_face.folder.trim().is_empty() {
        roots.push(canonical_or_norm(std::path::Path::new(
            boot.settings.hugging_face.folder.trim(),
        )));
    }
    for c in &boot.categories {
        if let Some(dir) = &c.save_dir {
            roots.push(canonical_or_norm(dir));
        }
    }
    for r in &boot.settings.downloads.smart_rules {
        if !r.target_dir.trim().is_empty() {
            roots.push(canonical_or_norm(std::path::Path::new(r.target_dir.trim())));
        }
    }
    for item in &boot.items {
        roots.push(canonical_or_norm(&item.save_dir));
    }
    for job in core.media_jobs() {
        if let Some(out) = &job.output {
            roots.push(canonical_or_norm(out));
            if let Some(parent) = out.parent() {
                roots.push(canonical_or_norm(parent));
            }
        }
        for inp in &job.inputs {
            if let Some(parent) = inp.parent() {
                roots.push(canonical_or_norm(parent));
            }
        }
    }
    if let Some(d) = crate::integration::extension_dir(app) {
        roots.push(canonical_or_norm(&d));
    }
    if let Some(d) = crate::integration::extension_folder(app, false) {
        roots.push(canonical_or_norm(&d));
    }
    if let Some(d) = crate::integration::extension_folder(app, true) {
        roots.push(canonical_or_norm(&d));
    }
    roots
}

fn path_within_allowed(core: &Core, app: &AppHandle, candidate: &std::path::Path) -> bool {
    let cand = canonical_or_norm(candidate);
    allowed_roots(core, app)
        .iter()
        .any(|root| !root.as_os_str().is_empty() && cand.starts_with(root))
}

#[tauri::command]
pub async fn bootstrap(core: State<'_, Core>) -> CmdResult<Bootstrap> {
    Ok(core.bootstrap())
}

#[tauri::command]
pub async fn update_settings(
    core: State<'_, Core>,
    app: AppHandle,
    patch: serde_json::Value,
) -> CmdResult<Settings> {
    let settings = core.update_settings(&patch).map_err(err)?;
    crate::apply_shell_settings(&app, &core.settings());
    Ok(settings)
}

#[tauri::command]
pub async fn toggle_speed_limiter(core: State<'_, Core>, app: AppHandle) -> CmdResult<bool> {
    let on = core.toggle_speed_limiter().map_err(err)?;
    crate::tray::refresh(&app);
    Ok(on)
}

// ----- adding downloads ---------------------------------------------------------------------

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddUrlArgs {
    url: String,
    referer: Option<String>,
    username: Option<String>,
    password: Option<String>,
    file_name: Option<String>,
}

/// Open the "Download File" dialog for a URL typed or pasted by the user.
#[tauri::command]
pub async fn add_url(core: State<'_, Core>, args: AddUrlArgs) -> CmdResult<CaptureInfo> {
    let url = args.url.trim().to_string();
    if url.is_empty() {
        return Err("Enter an address".into());
    }
    if !(url.contains("://") || url.starts_with("magnet:")) {
        return Err("The address must start with http://, https://, ftp:// or magnet:".into());
    }
    let n = NewItem {
        url,
        referer: args.referer,
        username: args.username.filter(|u| !u.is_empty()),
        password: args.password,
        file_name: args.file_name.filter(|f| !f.is_empty()),
        ..Default::default()
    };
    Ok(core.capture(n, CaptureSource::Manual))
}

#[tauri::command]
pub async fn get_capture(core: State<'_, Core>, id: String) -> CmdResult<Option<CaptureInfo>> {
    Ok(core.pending_capture(&id))
}

#[tauri::command]
pub async fn confirm_capture(
    core: State<'_, Core>,
    decision: CaptureDecision,
) -> CmdResult<DownloadItem> {
    core.confirm_capture(decision).map_err(err)
}

#[tauri::command]
pub async fn cancel_capture(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_capture(&id);
    Ok(())
}

#[tauri::command]
pub async fn reprobe_capture(
    core: State<'_, Core>,
    id: String,
    username: Option<String>,
    password: Option<String>,
) -> CmdResult<()> {
    core.reprobe_capture(&id, username, password);
    Ok(())
}

#[tauri::command]
pub async fn batch_from_pattern(core: State<'_, Core>, pattern: String) -> CmdResult<BatchInfo> {
    core.batch_from_pattern(&pattern).map_err(err)
}

/// Batch from pasted text / a text file: every URL found becomes an entry.
#[tauri::command]
pub async fn batch_from_text(core: State<'_, Core>, text: String) -> CmdResult<BatchInfo> {
    let entries: Vec<jenzo_core::events::BatchEntry> = text
        .split_whitespace()
        .filter(|t| t.contains("://") || t.starts_with("magnet:"))
        .map(|u| jenzo_core::events::BatchEntry {
            url: u.to_string(),
            ..Default::default()
        })
        .collect();
    if entries.is_empty() {
        return Err("No addresses found".into());
    }
    Ok(core.open_batch("Links from text".into(), None, entries))
}

#[tauri::command]
pub async fn get_batch(core: State<'_, Core>, id: String) -> CmdResult<Option<BatchInfo>> {
    Ok(core.pending_batch(&id))
}

#[tauri::command]
pub async fn confirm_batch(core: State<'_, Core>, decision: BatchDecision) -> CmdResult<usize> {
    core.confirm_batch(decision).map(|v| v.len()).map_err(err)
}

#[tauri::command]
pub async fn cancel_batch(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_batch(&id);
    Ok(())
}

#[tauri::command]
pub async fn get_video(core: State<'_, Core>, id: String) -> CmdResult<Option<VideoCapture>> {
    Ok(core.pending_video(&id))
}

/// Open the video quality picker for a page URL typed by the user.
#[tauri::command]
pub async fn open_video_url(core: State<'_, Core>, url: String) -> CmdResult<VideoCapture> {
    Ok(core.open_video(url, None, Vec::new(), None))
}

#[tauri::command]
pub async fn probe_video(core: State<'_, Core>, url: String) -> CmdResult<serde_json::Value> {
    // The browser tab's session when the window came from its in-page button.
    core.probe_video_for_window(&url)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn confirm_video(core: State<'_, Core>, decision: VideoDecision) -> CmdResult<usize> {
    core.confirm_video(decision).map(|v| v.len()).map_err(err)
}

#[tauri::command]
pub async fn cancel_video(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.cancel_video(&id);
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StreamArgs {
    stream: jenzo_core::events::SniffedStream,
    page_url: Option<String>,
    title: Option<String>,
}

#[tauri::command]
pub async fn add_stream(core: State<'_, Core>, args: StreamArgs) -> CmdResult<DownloadItem> {
    core.add_stream(args.stream, args.page_url, args.title, StartMode::Now)
        .map_err(err)
}

#[tauri::command]
pub async fn inspect_torrent(
    core: State<'_, Core>,
    source: jenzo_torrent::TorrentSource,
) -> CmdResult<jenzo_torrent::TorrentMeta> {
    core.inspect_torrent(source)
        .await
        .map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn read_torrent_file(path: PathBuf) -> CmdResult<jenzo_torrent::TorrentSource> {
    let is_torrent = path
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("torrent"));
    if !is_torrent {
        return Err("Only .torrent files can be loaded".into());
    }
    let meta = tokio::fs::metadata(&path).await.map_err(err)?;
    if !meta.is_file() {
        return Err("Selected path is not a regular file".into());
    }
    if meta.len() > MAX_TORRENT_FILE_BYTES {
        return Err("Torrent file exceeds the 32 MiB safety limit".into());
    }
    let bytes = tokio::fs::read(&path).await.map_err(err)?;
    Ok(jenzo_torrent::TorrentSource::File(bytes))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddTorrentArgs {
    source: jenzo_torrent::TorrentSource,
    name: String,
    size: Option<u64>,
    only_files: Option<Vec<usize>>,
    save_dir: Option<PathBuf>,
    category: Option<String>,
    mode: Option<StartMode>,
}

#[tauri::command]
pub async fn add_torrent(core: State<'_, Core>, args: AddTorrentArgs) -> CmdResult<DownloadItem> {
    core.add_torrent(
        args.source,
        args.name,
        args.size,
        args.only_files,
        args.save_dir,
        args.category,
        args.mode.unwrap_or_default(),
    )
    .map_err(err)
}

// ----- "What's inside" a ZIP in the Download File window -------------------------------------

/// The files in the ZIP a Download File window is about to download. Errors are codes the
/// window explains (`zip:noRanges`, `zip:notZip`, `zip:protected`, …).
#[tauri::command]
pub async fn zip_contents(
    core: State<'_, Core>,
    id: String,
) -> CmdResult<Vec<jenzo_core::manager::ZipFile>> {
    core.zip_contents(&id).await.map_err(err)
}

/// Downloads one file of that ZIP into `dir`; returns where it was saved.
#[tauri::command]
pub async fn extract_zip_file(
    core: State<'_, Core>,
    id: String,
    index: u32,
    dir: PathBuf,
) -> CmdResult<PathBuf> {
    core.extract_zip_file(&id, index, &dir).await.map_err(err)
}

#[tauri::command]
pub async fn cancel_zip_file(core: State<'_, Core>, id: String, index: u32) -> CmdResult<()> {
    core.cancel_zip_file(&id, index);
    Ok(())
}

// ----- Hugging Face models (#29) ------------------------------------------------------------

/// Whether the OS puts a material (Mica / vibrancy) behind the window (see main.rs).
#[tauri::command]
pub fn native_material() -> bool {
    crate::native_material_supported()
}

#[tauri::command]
pub async fn hf_context(core: State<'_, Core>) -> CmdResult<jenzo_core::huggingface::Context> {
    Ok(core.hf_context())
}

/// Errors are codes the window explains (`hf:notFound`, `hf:needsToken`, …).
#[tauri::command]
pub async fn hf_repo(
    core: State<'_, Core>,
    input: String,
) -> CmdResult<jenzo_core::huggingface::Repo> {
    core.hf_repo(&input).await.map_err(err)
}

#[tauri::command]
pub async fn hf_search(
    core: State<'_, Core>,
    query: String,
) -> CmdResult<Vec<jenzo_core::huggingface::Hit>> {
    core.hf_search(&query).await.map_err(err)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HfPresentArgs {
    kind: jenzo_core::huggingface::RepoKind,
    id: String,
    sha: String,
    folder: PathBuf,
    files: Vec<jenzo_core::huggingface::RepoFile>,
}

#[tauri::command]
pub async fn hf_present(
    core: State<'_, Core>,
    args: HfPresentArgs,
) -> CmdResult<jenzo_core::huggingface::Present> {
    let core = core.inner().clone();
    tauri::async_runtime::spawn_blocking(move || {
        core.hf_present(args.kind, &args.id, &args.sha, &args.folder, &args.files)
    })
    .await
    .map_err(err)
}

#[tauri::command]
pub async fn hf_add(
    core: State<'_, Core>,
    args: jenzo_core::huggingface::AddModel,
) -> CmdResult<usize> {
    core.hf_add(args).map_err(err)
}

// ----- Tools: convert, make smaller, ZIP -----------------------------------------------------

/// Read files for the Tools window (ffmpeg is downloaded first if there's none).
#[tauri::command]
pub async fn media_inspect(
    core: State<'_, Core>,
    paths: Vec<PathBuf>,
) -> CmdResult<Vec<jenzo_core::media::MediaInfo>> {
    Ok(core.media_inspect(paths).await)
}

/// The "Make smaller" estimate (no work done).
#[tauri::command]
pub fn media_plan(
    core: State<'_, Core>,
    files: Vec<jenzo_core::media::MediaInfo>,
    target_bytes: u64,
) -> Vec<jenzo_core::media::ShrinkPlan> {
    core.media_plan(&files, target_bytes)
}

#[tauri::command]
pub async fn media_start(
    core: State<'_, Core>,
    request: jenzo_core::media::MediaRequest,
) -> CmdResult<Vec<jenzo_core::media::MediaJob>> {
    core.media_start(request).map_err(err)
}

#[tauri::command]
pub fn media_cancel(core: State<'_, Core>, id: String) {
    core.media_cancel(&id);
}

#[tauri::command]
pub fn media_jobs(core: State<'_, Core>) -> Vec<jenzo_core::media::MediaJob> {
    core.media_jobs()
}

#[tauri::command]
pub fn media_clear(core: State<'_, Core>) -> Vec<jenzo_core::media::MediaJob> {
    core.media_clear()
}

/// Open (or bring forward) the Tools window: `{tab, paths?, preset?}`.
#[tauri::command]
pub async fn open_tools(app: AppHandle, request: serde_json::Value) -> CmdResult<()> {
    windows::open_tools(&app, &request).map_err(err)
}

/// Open a file (a tracked download or Tools result). Arbitrary system paths are refused.
#[tauri::command]
pub async fn open_file(core: State<'_, Core>, app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if !path.is_file() {
        return Err("The file isn’t there any more".into());
    }
    if !path_within_allowed(&core, &app, &path) {
        return Err("Refusing to open a file outside Jenzo's managed folders".into());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(err)
}

/// Show a file in its folder (or the folder, if the file is gone).
#[tauri::command]
pub async fn reveal_path(core: State<'_, Core>, app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if !path_within_allowed(&core, &app, &path)
        && !path
            .parent()
            .is_some_and(|p| path_within_allowed(&core, &app, p))
    {
        return Err("Refusing to reveal a path outside Jenzo's managed folders".into());
    }
    if path.exists() {
        return app.opener().reveal_item_in_dir(&path).map_err(err);
    }
    let dir = path
        .parent()
        .filter(|d| d.is_dir())
        .ok_or("The folder isn’t there any more")?;
    app.opener()
        .open_path(dir.to_string_lossy(), None::<&str>)
        .map_err(err)
}

// ----- item control -----------------------------------------------------------------------

#[tauri::command]
pub async fn start_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.start_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.pause_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn pause_all(core: State<'_, Core>) -> CmdResult<()> {
    core.pause_all();
    Ok(())
}

#[tauri::command]
pub async fn resume_all(core: State<'_, Core>) -> CmdResult<()> {
    core.resume_all();
    Ok(())
}

#[tauri::command]
pub async fn delete_items(
    core: State<'_, Core>,
    ids: Vec<String>,
    delete_files: bool,
    permanent: bool,
) -> CmdResult<()> {
    core.delete_items(&ids, delete_files, permanent)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn restore_items(core: State<'_, Core>, ids: Vec<String>) -> CmdResult<()> {
    core.restore_items(&ids);
    Ok(())
}

#[tauri::command]
pub async fn empty_trash(core: State<'_, Core>) -> CmdResult<()> {
    core.empty_trash().await.map_err(err)
}

#[tauri::command]
pub async fn remove_completed(core: State<'_, Core>) -> CmdResult<()> {
    core.remove_completed().await.map_err(err)
}

#[tauri::command]
pub async fn redownload(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.redownload(&id).map_err(err)
}

#[tauri::command]
pub async fn update_item(
    core: State<'_, Core>,
    id: String,
    patch: ItemPatch,
) -> CmdResult<DownloadItem> {
    core.checked_update(&id, patch).await.map_err(err)
}

#[tauri::command]
pub async fn item_details(core: State<'_, Core>, id: String) -> CmdResult<Option<ItemDetails>> {
    Ok(core.item_details(&id))
}

#[tauri::command]
pub async fn open_item(core: State<'_, Core>, app: AppHandle, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    if item.status != Status::Completed || item.trashed {
        return Err("Only completed downloads can be opened".into());
    }
    app.opener()
        .open_path(item.path().to_string_lossy(), None::<&str>)
        .map_err(err)
}

#[tauri::command]
pub async fn open_with_item(core: State<'_, Core>, app: AppHandle, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    if item.status != Status::Completed || item.trashed {
        return Err("Only completed downloads can be opened".into());
    }
    let path = item.path();
    if !path.exists() {
        return Err("The file isn’t there any more".into());
    }
    #[cfg(target_os = "windows")]
    {
        std::process::Command::new("rundll32.exe")
            .arg("shell32.dll,OpenAs_RunDLL")
            .arg(&path)
            .spawn()
            .map_err(err)?;
        let _ = app;
        Ok(())
    }
    #[cfg(not(target_os = "windows"))]
    {
        app.opener()
            .open_path(path.to_string_lossy(), None::<&str>)
            .map_err(err)
    }
}

#[tauri::command]
pub async fn reveal_item(core: State<'_, Core>, app: AppHandle, id: String) -> CmdResult<()> {
    let item = core.item(&id).ok_or("unknown item")?;
    let path = item.path();
    if path.exists() {
        app.opener().reveal_item_in_dir(&path).map_err(err)
    } else {
        std::fs::create_dir_all(&item.save_dir).ok();
        app.opener()
            .open_path(item.save_dir.to_string_lossy(), None::<&str>)
            .map_err(err)
    }
}

#[tauri::command]
pub async fn open_path(core: State<'_, Core>, app: AppHandle, path: PathBuf) -> CmdResult<()> {
    if !path_within_allowed(&core, &app, &path) {
        return Err("Refusing to open a folder outside Jenzo's configured folders".into());
    }
    if !path.exists() {
        let p = path.clone();
        tokio::task::spawn_blocking(move || std::fs::create_dir_all(&p))
            .await
            .map_err(err)?
            .map_err(err)?;
    }
    if !path.is_dir() {
        return Err("Path is not a directory".into());
    }
    app.opener()
        .open_path(path.to_string_lossy(), None::<&str>)
        .map_err(err)
}

// ----- queues & categories ----------------------------------------------------------------

#[tauri::command]
pub async fn assign_to_queue(
    core: State<'_, Core>,
    ids: Vec<String>,
    queue_id: Option<String>,
) -> CmdResult<()> {
    core.assign_to_queue(&ids, queue_id);
    Ok(())
}

#[tauri::command]
pub async fn move_in_queue(core: State<'_, Core>, ids: Vec<String>, delta: i64) -> CmdResult<()> {
    core.move_in_queue(&ids, delta);
    Ok(())
}

#[tauri::command]
pub async fn upsert_queue(
    core: State<'_, Core>,
    app: AppHandle,
    queue: Queue,
) -> CmdResult<Vec<Queue>> {
    let r = core.upsert_queue(queue).map_err(err);
    core.arm_wake_timers();
    let _ = app;
    r
}

#[tauri::command]
pub async fn delete_queue(core: State<'_, Core>, id: String) -> CmdResult<Vec<Queue>> {
    core.delete_queue(&id).map_err(err)
}

#[tauri::command]
pub async fn start_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.start_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn stop_queue(core: State<'_, Core>, id: String) -> CmdResult<()> {
    core.stop_queue(&id);
    Ok(())
}

#[tauri::command]
pub async fn next_schedule_runs(core: State<'_, Core>) -> CmdResult<Vec<(String, Option<String>)>> {
    Ok(core.next_schedule_runs())
}

#[tauri::command]
pub async fn cancel_post_action(core: State<'_, Core>) -> CmdResult<()> {
    core.cancel_post_action();
    Ok(())
}

#[tauri::command]
pub async fn run_post_action(core: State<'_, Core>, action: PostAction) -> CmdResult<()> {
    core.run_post_action(action);
    Ok(())
}

#[tauri::command]
pub async fn upsert_category(
    core: State<'_, Core>,
    category: Category,
) -> CmdResult<Vec<Category>> {
    core.upsert_category(category).map_err(err)
}

#[tauri::command]
pub async fn delete_category(core: State<'_, Core>, id: String) -> CmdResult<Vec<Category>> {
    core.delete_category(&id).map_err(err)
}

// ----- grabber ------------------------------------------------------------------------------

#[tauri::command]
pub async fn grabber_projects(core: State<'_, Core>) -> CmdResult<Vec<GrabberProject>> {
    Ok(core.grabber_projects())
}

#[tauri::command]
pub async fn start_grabber(
    core: State<'_, Core>,
    project_id: Option<String>,
    name: String,
    config: GrabberConfig,
) -> CmdResult<GrabberProject> {
    core.start_grabber(project_id, name, config).map_err(err)
}

#[tauri::command]
pub async fn stop_grabber(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.stop_grabber(&project_id);
    Ok(())
}

#[tauri::command]
pub async fn delete_grabber_project(core: State<'_, Core>, project_id: String) -> CmdResult<()> {
    core.delete_grabber_project(&project_id).map_err(err)
}

#[tauri::command]
pub async fn download_grabbed(
    core: State<'_, Core>,
    project_id: String,
    urls: Vec<String>,
    save_dir: Option<PathBuf>,
    keep_structure: bool,
    mode: Option<StartMode>,
) -> CmdResult<usize> {
    core.download_grabbed(
        &project_id,
        &urls,
        save_dir,
        keep_structure,
        mode.unwrap_or(StartMode::Now),
    )
    .map(|v| v.len())
    .map_err(err)
}

// ----- import / export ----------------------------------------------------------------------

#[tauri::command]
pub async fn export_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    let data = core.export_list().map_err(err)?;
    tokio::task::spawn_blocking(move || std::fs::write(path, data))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn import_list(core: State<'_, Core>, path: PathBuf) -> CmdResult<usize> {
    let meta = tokio::fs::metadata(&path).await.map_err(err)?;
    if !meta.is_file() || meta.len() > MAX_IMPORT_FILE_BYTES {
        return Err("Import file is missing or exceeds the 16 MiB safety limit".into());
    }
    let text = tokio::task::spawn_blocking(move || std::fs::read_to_string(path))
        .await
        .map_err(err)?
        .map_err(err)?;
    core.import_list(&text).map_err(err)
}

#[tauri::command]
pub async fn export_settings(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    let data = core.export_settings().map_err(err)?;
    tokio::task::spawn_blocking(move || std::fs::write(path, data))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn import_settings(
    core: State<'_, Core>,
    app: AppHandle,
    path: PathBuf,
) -> CmdResult<Settings> {
    let meta = tokio::fs::metadata(&path).await.map_err(err)?;
    if !meta.is_file() || meta.len() > MAX_IMPORT_FILE_BYTES {
        return Err("Settings file is missing or exceeds the 16 MiB safety limit".into());
    }
    let text = tokio::task::spawn_blocking(move || std::fs::read_to_string(path))
        .await
        .map_err(err)?
        .map_err(err)?;
    let s = core.import_settings(&text).map_err(err)?;
    crate::apply_shell_settings(&app, &core.settings());
    Ok(s)
}

#[tauri::command]
pub async fn export_diagnostics(core: State<'_, Core>, path: PathBuf) -> CmdResult<()> {
    let core = core.inner().clone();
    tokio::task::spawn_blocking(move || core.export_diagnostics(&path))
        .await
        .map_err(err)?
        .map_err(err)
}

// ----- tools & integration -----------------------------------------------------------------

#[tauri::command]
pub async fn tool_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(core.tool_status().await)
}

#[tauri::command]
pub async fn ensure_tools(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    core.ensure_tools().await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn update_ytdlp(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    core.update_ytdlp().await.map_err(|e| format!("{e:#}"))
}

#[tauri::command]
pub async fn integration_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    Ok(with_extension_state(crate::integration::status(), &core))
}

#[tauri::command]
pub async fn repair_integration(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    crate::integration::register()
        .map(|s| with_extension_state(s, &core))
        .map_err(err)
}

fn with_extension_state(mut status: serde_json::Value, core: &Core) -> serde_json::Value {
    let seen = core.extension_last_seen();
    status["lastSeen"] = serde_json::json!(seen);
    // The extension says hello on browser start and every few minutes while active.
    status["extensionConnected"] =
        serde_json::json!(seen.is_some_and(|t| now_ms() - t < 10 * 60 * 1000));
    // The browser keeps running an unpacked extension's old files until it is reloaded.
    status["extensionVersion"] = serde_json::json!(core.extension_version());
    status["extensionInstallType"] = serde_json::json!(core.extension_install_type());
    status["extensionOutdated"] = serde_json::json!(core.extension_outdated());
    status["appVersion"] = serde_json::json!(jenzo_core::APP_VERSION);
    status
}

#[tauri::command]
pub async fn extension_dir(app: AppHandle) -> CmdResult<Option<PathBuf>> {
    Ok(crate::integration::extension_dir(&app))
}

#[tauri::command]
pub async fn extension_folder(app: AppHandle, firefox: bool) -> CmdResult<Option<PathBuf>> {
    Ok(crate::integration::extension_folder(&app, firefox))
}

#[tauri::command]
pub async fn open_browser(browser: String) -> CmdResult<()> {
    crate::integration::open_browser(&browser)
}

/// Opens Jenzo's Chrome Web Store page in `browser`, or in the default browser when that one
/// can't be started.
/// Linux: plays a sound through the system's player (Settings › Sounds' preview); elsewhere the
/// window plays it itself.
#[tauri::command]
pub async fn play_sound(
    core: State<'_, Core>,
    kind: String,
    complete_sound: Option<String>,
) -> CmdResult<()> {
    #[cfg(target_os = "linux")]
    {
        let s = core.settings().sounds;
        let complete = complete_sound.unwrap_or(s.complete_sound);
        crate::sound::play(&kind, &complete, s.volume);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = (core, kind, complete_sound);
    Ok(())
}

#[tauri::command]
pub async fn open_extension_store(app: AppHandle, browser: String) -> CmdResult<()> {
    if crate::integration::open_extension_store(&browser).is_ok() {
        return Ok(());
    }
    app.opener()
        .open_url(crate::integration::store_url(&browser), None::<&str>)
        .map_err(err)
}

// ----- shell / windows ---------------------------------------------------------------------

#[tauri::command]
pub async fn open_details(app: AppHandle, id: String) -> CmdResult<()> {
    windows::open_details(&app, &id).map_err(err)
}

#[tauri::command]
pub async fn open_window(app: AppHandle, kind: String, id: Option<String>) -> CmdResult<()> {
    windows::open(&app, &kind, id.as_deref()).map_err(err)
}

#[tauri::command]
pub async fn toggle_mini(app: AppHandle) -> CmdResult<bool> {
    windows::toggle_mini(&app).map_err(err)
}

#[tauri::command]
pub async fn toggle_dropzone(app: AppHandle) -> CmdResult<bool> {
    windows::toggle_dropzone(&app).map_err(err)
}

#[tauri::command]
pub async fn main_window_starts_visible(core: State<'_, Core>) -> CmdResult<bool> {
    // The main window is created hidden and the UI shows it after its first paint, unless
    // Jenzo started in the background (autostart) or "Start minimized" is on: then it stays
    // in the tray until the user opens it. A main window created again (after it was closed in
    // the tray, see windows::release_main_later) is one the user asked for.
    use std::sync::atomic::Ordering;
    let background = crate::STARTED_IN_BACKGROUND.load(Ordering::Relaxed);
    Ok(crate::windows::MAIN_WANTED.load(Ordering::SeqCst)
        || (!background && !core.settings().general.start_minimized))
}

/// Identifies this run of Jenzo, so a main window created again after a while in the tray can
/// keep choices that last until Jenzo quits (an update postponed with "Later").
#[tauri::command]
pub fn app_run_id() -> u64 {
    static RUN: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *RUN.get_or_init(|| {
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_millis() as u64)
            .unwrap_or(1)
    })
}

/// The language the UI shows (already resolved from the setting), for the tray and notifications.
#[tauri::command]
pub async fn set_ui_language(app: AppHandle, language: String) -> CmdResult<()> {
    if crate::i18n::set_language(&language) {
        crate::tray::relabel(&app);
    }
    Ok(())
}

/// Settings › General › "Remove downloads whose files were deleted" (the main window asks when it
/// comes to the front). Returns how many were removed.
#[tauri::command]
pub async fn remove_deleted_files(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.remove_deleted_files().await)
}

#[tauri::command]
pub async fn show_main(app: AppHandle) -> CmdResult<()> {
    windows::show_main(&app);
    Ok(())
}

#[tauri::command]
pub async fn set_autostart(app: AppHandle, enabled: bool) -> CmdResult<bool> {
    use tauri_plugin_autostart::ManagerExt;
    let al = app.autolaunch();
    if enabled { al.enable() } else { al.disable() }.map_err(err)?;
    al.is_enabled().map_err(err)
}

#[tauri::command]
pub async fn quit_app(app: AppHandle) {
    crate::quit(&app).await
}

#[tauri::command]
pub async fn free_space(path: PathBuf) -> CmdResult<Option<u64>> {
    Ok(jenzo_core::platform::available_space(&path))
}

#[tauri::command]
pub async fn clipboard_read() -> CmdResult<String> {
    Ok({
        arboard::Clipboard::new()
            .and_then(|mut c| c.get_text())
            .unwrap_or_default()
    })
}

#[tauri::command]
pub async fn clipboard_write(text: String) -> CmdResult<()> {
    arboard::Clipboard::new()
        .and_then(|mut c| c.set_text(text))
        .map_err(err)
}

#[tauri::command]
pub async fn data_dir(app: AppHandle) -> CmdResult<PathBuf> {
    Ok(app.state::<Core>().data_dir().to_path_buf())
}

#[tauri::command]
pub async fn compute_file_sha256(
    core: State<'_, Core>,
    app: AppHandle,
    path: PathBuf,
) -> CmdResult<String> {
    if !path_within_allowed(&core, &app, &path) {
        return Err("Refusing to hash a file outside Jenzo's managed folders".into());
    }
    tokio::task::spawn_blocking(move || Core::compute_file_sha256(&path))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn compute_file_checksum(
    core: State<'_, Core>,
    app: AppHandle,
    path: PathBuf,
    algo: String,
) -> CmdResult<String> {
    if !path_within_allowed(&core, &app, &path) {
        return Err("Refusing to hash a file outside Jenzo's managed folders".into());
    }
    let parsed = jenzo_core::ChecksumAlgo::parse(&algo)
        .ok_or_else(|| format!("Unsupported checksum algorithm: {algo}"))?;
    tokio::task::spawn_blocking(move || Core::compute_file_checksum(&path, parsed))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn list_network_interfaces() -> CmdResult<Vec<jenzo_core::NetworkInterfaceInfo>> {
    tokio::task::spawn_blocking(Core::list_network_interfaces)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn import_metalink(
    core: State<'_, Core>,
    path: PathBuf,
    save_dir: Option<PathBuf>,
    start: Option<bool>,
) -> CmdResult<Vec<DownloadItem>> {
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .map(str::to_ascii_lowercase);
    if !matches!(ext.as_deref(), Some("meta4" | "metalink" | "xml")) {
        return Err("Only .meta4, .metalink, or .xml Metalink files are supported".into());
    }
    let bytes = tokio::task::spawn_blocking(move || -> Result<Vec<u8>, String> {
        let meta = std::fs::metadata(&path).map_err(|e| e.to_string())?;
        if !meta.is_file() {
            return Err("Selected path is not a regular file".into());
        }
        if meta.len() > jenzo_core::MAX_METALINK_BYTES as u64 {
            return Err("Metalink file is too large (max 2 MiB)".into());
        }
        std::fs::read(&path).map_err(|e| e.to_string())
    })
    .await
    .map_err(err)??;
    core.add_metalink_bytes(&bytes, save_dir, start.unwrap_or(true))
        .map_err(err)
}

#[tauri::command]
pub async fn extract_archive(
    core: State<'_, Core>,
    app: AppHandle,
    path: PathBuf,
    dest_dir: Option<PathBuf>,
) -> CmdResult<PathBuf> {
    if !path_within_allowed(&core, &app, &path) {
        return Err("Refusing to extract an archive outside Jenzo's managed folders".into());
    }
    if let Some(ref dest) = dest_dir
        && !path_within_allowed(&core, &app, dest)
        && !dest
            .parent()
            .is_some_and(|p| path_within_allowed(&core, &app, p))
    {
        return Err("Refusing to extract into a folder outside Jenzo's configured folders".into());
    }
    tokio::task::spawn_blocking(move || Core::extract_archive_file(&path, dest_dir))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn boost_torrent_trackers(core: State<'_, Core>, id: String) -> CmdResult<usize> {
    core.boost_torrent_trackers(&id).map_err(err)
}

#[tauri::command]
pub async fn inspect_ollama_model(
    core: State<'_, Core>,
    model_ref: String,
) -> CmdResult<jenzo_core::models::ModelInspection> {
    core.inspect_ollama_model(&model_ref).await.map_err(err)
}

#[tauri::command]
pub async fn inspect_github_model_release(
    core: State<'_, Core>,
    repo_ref: String,
) -> CmdResult<jenzo_core::models::ModelInspection> {
    core.inspect_github_model_release(&repo_ref)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn scan_local_models(
    core: State<'_, Core>,
    compute_hashes: Option<bool>,
) -> CmdResult<jenzo_core::models::LocalLibraryReport> {
    let core = core.inner().clone();
    let hashes = compute_hashes.unwrap_or(false);
    tokio::task::spawn_blocking(move || core.scan_local_models(None, hashes))
        .await
        .map_err(err)?
        .map_err(err)
}

#[tauri::command]
pub async fn add_model_assets(
    core: State<'_, Core>,
    req: jenzo_core::models::ModelDownloadRequest,
) -> CmdResult<Vec<DownloadItem>> {
    core.add_model_assets(req).map_err(err)
}

#[tauri::command]
pub async fn create_api_token(
    core: State<'_, Core>,
    name: String,
    scopes: Vec<jenzo_core::api::ApiScope>,
    write_discovery: Option<bool>,
) -> CmdResult<jenzo_core::api::CreatedApiToken> {
    core.create_api_token(name, scopes, write_discovery.unwrap_or(false))
        .map_err(err)
}

#[tauri::command]
pub async fn revoke_api_token(core: State<'_, Core>, id: String) -> CmdResult<bool> {
    core.revoke_api_token(&id).map_err(err)
}

#[tauri::command]
pub async fn local_api_status(core: State<'_, Core>) -> CmdResult<serde_json::Value> {
    let s = core.settings().local_api;
    let port = core.local_api_port();
    Ok(serde_json::json!({
        "enabled": s.enabled,
        "running": port.is_some(),
        "port": port,
        "tokenCount": s.tokens.len(),
    }))
}

#[tauri::command]
pub async fn automation_logs(
    core: State<'_, Core>,
) -> CmdResult<Vec<jenzo_core::automation::AutomationLogEntry>> {
    Ok(core.automation_logs())
}

#[tauri::command]
pub async fn poll_rss_feeds_now(core: State<'_, Core>) -> CmdResult<usize> {
    Ok(core.poll_rss_feeds_now().await)
}

#[tauri::command]
pub async fn diagnostics_snapshot(
    core: State<'_, Core>,
) -> CmdResult<jenzo_core::DiagnosticsSnapshot> {
    let core = core.inner().clone();
    tokio::task::spawn_blocking(move || core.diagnostics_snapshot())
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn update_torrent_files(
    core: State<'_, Core>,
    id: String,
    only_files: Vec<usize>,
) -> CmdResult<()> {
    core.update_torrent_files(&id, only_files)
        .await
        .map_err(err)
}

#[tauri::command]
pub async fn model_hardware() -> serde_json::Value {
    jenzo_core::hardware::capacities().await
}

#[tauri::command]
pub async fn monthly_usage(core: State<'_, Core>) -> std::collections::BTreeMap<String, u64> {
    core.monthly_usage()
}

#[tauri::command]
pub async fn check_library(core: State<'_, Core>) -> CmdResult<Vec<serde_json::Value>> {
    let core = core.inner().clone();
    tokio::task::spawn_blocking(move || core.library_report())
        .await
        .map_err(err)
}
