//! Secondary windows: capture dialogs, details, completion, mini mode, drop zone.
//!
//! Every window loads the same SPA; the hash route (`#/capture/<id>`) selects the view.

use jenzo_core::manager::Core;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, PhysicalSize, WebviewUrl, WebviewWindow,
    WebviewWindowBuilder,
};

struct Spec {
    width: f64,
    height: f64,
    always_on_top: bool,
    resizable: bool,
    title: &'static str,
    /// Smallest the user can resize to. `None` falls back to the generic
    /// `width.min(420) × height.min(240)` — fine for simple forms, but windows with a fixed
    /// footer (buttons that must not get squeezed against its own edges) or a multi-section
    /// layout (content that can overlap the footer if the window gets too short) need a real
    /// floor instead.
    min_size: Option<(f64, f64)>,
}

fn spec(kind: &str) -> Spec {
    let s = |width, height, always_on_top, resizable, title| Spec {
        width,
        height,
        always_on_top,
        resizable,
        title,
        min_size: None,
    };
    match kind {
        "capture" => s(600.0, 440.0, true, false, "Download File"),
        "batch" => s(820.0, 580.0, true, true, "Download Links"),
        "video" => s(680.0, 590.0, true, true, "Download Video"),
        "complete" => s(580.0, 400.0, true, false, "Download Complete"),
        "details" => Spec {
            min_size: Some((640.0, 460.0)),
            ..s(760.0, 580.0, false, true, "Download Details")
        },
        // The auto-opened progress popup: header + connections only, no speed chart/stats —
        // matches IDM's simpler always-on progress dialog, so it's shorter than "details".
        "progress" => Spec {
            min_size: Some((620.0, 340.0)),
            ..s(700.0, 420.0, false, true, "Downloading")
        },
        "torrent" => s(680.0, 580.0, true, true, "Add Torrent"),
        "model" => Spec {
            min_size: Some((600.0, 480.0)),
            ..s(760.0, 610.0, false, true, "Download Model")
        },
        // Convert / Make smaller: file cards, the choices and the jobs below.
        "tools" => Spec {
            min_size: Some((560.0, 500.0)),
            ..s(640.0, 580.0, false, true, "Tools")
        },
        "addurl" => s(600.0, 300.0, true, false, "Add URL"),
        "mini" => s(360.0, 220.0, true, false, "JDM Mini"),
        "dropzone" => s(112.0, 112.0, true, false, "JDM Drop Zone"),
        _ => s(720.0, 560.0, false, true, "JDM"),
    }
}

/// Windows are shown as soon as they are created, not after the page's first paint:
/// * macOS: WKWebView doesn't render into a hidden window.
/// * Linux (#30): a WebKitGTK window that goes from hidden to shown sometimes stays blank on KDE
///   Plasma (#18 was the same for a window shown again from the tray). The windows are
///   transparent, so one shown before its page paints has nothing to flash.
///
/// Windows (WebView2) keeps them hidden until the first paint, so no white frame shows.
pub const SHOW_ON_CREATE: bool = cfg!(any(target_os = "macos", target_os = "linux"));

/// Labels of windows that are being built right now. Tauri checks a label before it creates the
/// window but registers it only afterwards, so two requests at the same moment both built one
/// (#37: the core's `BatchRequested` and the page's `open_window`); the second one replaced the
/// first in Tauri's list, and the first stayed on screen frozen and impossible to close.
static OPENING: Mutex<Vec<String>> = Mutex::new(Vec::new());

/// Takes a label off `OPENING` when the build is over, whether it worked or not.
struct Opening(String);

impl Drop for Opening {
    fn drop(&mut self) {
        let mut opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
        opening.retain(|l| l != &self.0);
    }
}

/// Open (or focus) a window for `kind` with an optional entity id.
pub fn open(app: &AppHandle, kind: &str, id: Option<&str>) -> tauri::Result<()> {
    let label = match id {
        Some(id) => format!("{kind}-{id}"),
        None => kind.to_string(),
    };
    let Some(_opening) = claim(app, kind, &label) else {
        return Ok(());
    };
    // A `#` inside WebviewUrl::App is percent-encoded into the path, so the page is loaded
    // plainly and the hash route is set before any app script runs.
    let route = match id {
        Some(id) => format!("/{kind}/{id}"),
        None => format!("/{kind}"),
    };
    create(app, kind, &label, &route)
}

/// Brings `label`'s window forward if it exists; otherwise the right to build it, or `None` when
/// another request is building it right now (that one shows and focuses it).
fn claim(app: &AppHandle, kind: &str, label: &str) -> Option<Opening> {
    let mut opening = OPENING.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = app.get_webview_window(label) {
        drop(opening);
        bring_app_forward(app, kind);
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return None;
    }
    if opening.iter().any(|l| l == label) {
        return None;
    }
    opening.push(label.to_string());
    Some(Opening(label.to_string()))
}

/// The Tools window (one, whatever it was opened for): an open one gets the request as a
/// `tools-request` event and comes forward; a new one reads it from its route.
pub fn open_tools(app: &AppHandle, request: &serde_json::Value) -> tauri::Result<()> {
    if let Some(w) = app.get_webview_window("tools") {
        let _ = app.emit_to("tools", "tools-request", request);
        bring_app_forward(app, "tools");
        let _ = w.unminimize();
        let _ = w.show();
        let _ = w.set_focus();
        return Ok(());
    }
    let tab = match request.get("tab").and_then(|t| t.as_str()) {
        Some("shrink") => "shrink",
        _ => "convert",
    };
    let has_files = request
        .get("paths")
        .and_then(|p| p.as_array())
        .is_some_and(|p| !p.is_empty());
    let route = if has_files {
        let hex: String = request
            .to_string()
            .bytes()
            .map(|b| format!("{b:02x}"))
            .collect();
        format!("/tools/{tab}/{hex}")
    } else {
        format!("/tools/{tab}")
    };
    let Some(_opening) = claim(app, "tools", "tools") else {
        return Ok(());
    };
    create(app, "tools", "tools", &route)
}

fn create(app: &AppHandle, kind: &str, label: &str, route: &str) -> tauri::Result<()> {
    let sp = spec(kind);
    let (min_w, min_h) = sp
        .min_size
        .unwrap_or((sp.width.min(420.0), sp.height.min(240.0)));
    let init = format!("if (!location.hash) history.replaceState(null, '', '#{route}');");
    let builder = WebviewWindowBuilder::new(app, label, WebviewUrl::App("index.html".into()))
        .initialization_script(&init)
        .title(sp.title)
        .inner_size(sp.width, sp.height)
        .min_inner_size(min_w, min_h)
        .resizable(sp.resizable)
        .decorations(false)
        .transparent(true)
        .shadow(false)
        .always_on_top(sp.always_on_top)
        .skip_taskbar(matches!(kind, "mini" | "dropzone"))
        // Windows: hidden until the page has painted (no white flash). macOS and Linux: shown
        // right away (see `SHOW_ON_CREATE`). Corner windows are positioned first and shown below.
        .visible(SHOW_ON_CREATE && !matches!(kind, "mini" | "dropzone"))
        .focused(!matches!(kind, "mini" | "dropzone"));
    // HTML5 drag & drop (links from the browser) instead of Tauri's file-only handler, except in
    // the Tools window: files dropped there need their paths, which only Tauri's handler gives.
    let builder = if kind == "tools" {
        builder
    } else {
        builder.disable_drag_drop_handler()
    };
    let builder = if matches!(kind, "mini" | "dropzone") {
        builder
    } else {
        builder.center()
    };
    let window = builder.build()?;
    if matches!(kind, "mini" | "dropzone") {
        place_bottom_right(&window, kind == "dropzone");
        if SHOW_ON_CREATE {
            let _ = window.show();
        }
    } else {
        ensure_window_in_work_area(&window);
    }
    bring_app_forward(app, kind);
    // The page calls `show()` itself once it has rendered (no white flash). A webview that
    // never paints while hidden (WKWebView can pause animation frames for invisible windows)
    // must not leave the dialog invisible, so show it anyway after a moment.
    let fallback = window.clone();
    let what = label.to_string();
    std::thread::spawn(move || {
        std::thread::sleep(std::time::Duration::from_millis(1500));
        if !fallback.is_visible().unwrap_or(true) {
            tracing::warn!("window {what} did not show itself; showing it");
            let _ = fallback.show();
            let _ = fallback.set_focus();
        }
    });
    tracing::info!("opened window {label}");
    Ok(())
}

/// On macOS a background app's new window opens behind the browser; activate the app so
/// dialogs (Download File, video picker, …) come to the front.
fn bring_app_forward(app: &AppHandle, kind: &str) {
    #[cfg(target_os = "macos")]
    if !matches!(kind, "mini" | "dropzone") {
        let _ = app.show();
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, kind);
}

fn place_bottom_right(window: &WebviewWindow, higher: bool) {
    if let (Ok(Some(monitor)), Ok(size)) = (window.current_monitor(), window.outer_size()) {
        let area = monitor.work_area();
        let margin = (24.0 * monitor.scale_factor()) as i32;
        let x = area.position.x + area.size.width as i32 - size.width as i32 - margin;
        let lift = if higher {
            (260.0 * monitor.scale_factor()) as i32
        } else {
            0
        };
        let y = area.position.y + area.size.height as i32 - size.height as i32 - margin - lift;
        let _ = window.set_position(PhysicalPosition::new(x, y));
    }
}

pub fn open_details(app: &AppHandle, id: &str) -> tauri::Result<()> {
    open(app, "details", Some(id))
}

/// The auto-opened progress popup — a distinct window kind from `open_details` so it never
/// collides with (or gets reused by) a manually-opened full details window for the same item.
pub fn open_progress(app: &AppHandle, id: &str) -> tauri::Result<()> {
    open(app, "progress", Some(id))
}

/// Closes the auto-opened progress popup for `id`, if one is open (used when the download
/// finishes — the completion dialog takes over, so the simpler popup doesn't need to linger).
pub fn close_progress(app: &AppHandle, id: &str) {
    if let Some(w) = app.get_webview_window(&format!("progress-{id}")) {
        let _ = w.close();
    }
}

fn toggle(app: &AppHandle, kind: &str) -> tauri::Result<bool> {
    if let Some(w) = app.get_webview_window(kind) {
        w.close()?;
        Ok(false)
    } else {
        open(app, kind, None)?;
        Ok(true)
    }
}

pub fn toggle_mini(app: &AppHandle) -> tauri::Result<bool> {
    toggle(app, "mini")
}

pub fn toggle_dropzone(app: &AppHandle) -> tauri::Result<bool> {
    toggle(app, "dropzone")
}

/// How long the main window waits hidden in the tray before it is closed to free its web view's
/// memory (#11: WebView2 keeps 100+ MB that downloads don't need). Opening Jenzo creates a new
/// one; a quick close and reopen keeps the same window.
#[cfg(not(target_os = "macos"))]
const RELEASE_HIDDEN_MAIN_AFTER: Duration = Duration::from_secs(60);

/// Set once the user opens the main window, so a newly created one shows itself after its first
/// paint (see `commands::main_window_starts_visible`).
pub static MAIN_WANTED: AtomicBool = AtomicBool::new(false);
/// A new main window is on its way; another "Open Jenzo" meanwhile has nothing to do.
static CREATING_MAIN: AtomicBool = AtomicBool::new(false);
/// Counts trips to the tray and reopenings: only the latest trip's timer may close the window.
#[cfg(not(target_os = "macos"))]
static TRAY_TRIP: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Monotonic counter used to debounce disk flushes of `.window-state.json`.
static SAVE_STATE_GEN: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
/// Guards against a double-click on the tray icon running `restore_from_tray` twice in a row.
static LAST_TRAY_RESTORE: Mutex<Option<std::time::Instant>> = Mutex::new(None);

/// Persists window state on the main event loop turn (never re-entrantly inside
/// `on_window_event` and never from a background thread).
///
/// Calling `save_window_state` directly inside `WindowEvent::Moved`/`Resized` deadlocks the main
/// UI thread whenever `tauri-plugin-window-state`'s `on_window_ready` -> `restore_state` holds
/// `WindowStateCache`'s non-re-entrant `Mutex` while moving/resizing a recreated window; calling
/// it from a background thread can AB-BA deadlock with main-thread window events.
pub fn schedule_save_window_state(app: &AppHandle, delay: Duration) {
    let generation = SAVE_STATE_GEN.fetch_add(1, Ordering::SeqCst) + 1;
    let app = app.clone();
    tauri::async_runtime::spawn(async move {
        if !delay.is_zero() {
            tokio::time::sleep(delay).await;
        }
        if SAVE_STATE_GEN.load(Ordering::SeqCst) != generation
            || crate::QUITTING.load(Ordering::SeqCst)
        {
            return;
        }
        let app_for_main = app.clone();
        let _ = app.run_on_main_thread(move || {
            if SAVE_STATE_GEN.load(Ordering::SeqCst) != generation
                || crate::QUITTING.load(Ordering::SeqCst)
            {
                return;
            }
            use tauri_plugin_window_state::{AppHandleExt, StateFlags};
            let _ = app_for_main.save_window_state(StateFlags::all() - StateFlags::VISIBLE);
        });
    });
}

/// Restores any progress/details windows hidden to the system tray; if none were hidden,
/// opens the main window.
pub fn restore_from_tray(app: &AppHandle) {
    {
        let mut last = LAST_TRAY_RESTORE.lock().unwrap_or_else(|e| e.into_inner());
        let now = std::time::Instant::now();
        if last.is_some_and(|t| now.duration_since(t) < Duration::from_millis(350)) {
            return;
        }
        *last = Some(now);
    }
    let mut restored_any = false;
    for (label, w) in app.webview_windows() {
        if (label.starts_with("progress-") || label.starts_with("details-"))
            && !w.is_visible().unwrap_or(true)
        {
            let _ = w.show();
            let _ = w.unminimize();
            let _ = w.set_focus();
            restored_any = true;
        }
    }
    if !restored_any {
        show_main(app);
    }
}

pub fn show_main(app: &AppHandle) {
    MAIN_WANTED.store(true, Ordering::SeqCst);
    update_dock(app, true);
    #[cfg(not(target_os = "macos"))]
    TRAY_TRIP.fetch_add(1, Ordering::SeqCst);
    if CREATING_MAIN.load(Ordering::SeqCst) {
        return;
    }
    match app.get_webview_window("main") {
        // Linux (#18): a transparent WebKitGTK window that was hidden can come back without
        // painting anything — invisible, though the desktop shows it as open (KDE Plasma). A new
        // window always paints, so a hidden main window is replaced instead of shown again.
        Some(w) if cfg!(target_os = "linux") && !w.is_visible().unwrap_or(true) => {
            let _ = w.destroy();
            create_main(app);
        }
        Some(w) => {
            let _ = w.show();
            let _ = w.unminimize();
            ensure_window_in_work_area(&w);
            let _ = w.set_focus();
        }
        None => create_main(app),
    }
}

/// Ensures a non-maximized, non-minimized window fits completely within the current monitor's
/// work area (excluding the taskbar) so its right/bottom edges and window controls are never
/// clipped off-screen on smaller displays (e.g., 1366×768).
pub fn ensure_window_in_work_area(window: &WebviewWindow) {
    if window.is_maximized().unwrap_or(false) || window.is_minimized().unwrap_or(false) {
        return;
    }
    let monitor = window
        .current_monitor()
        .ok()
        .flatten()
        .or_else(|| window.primary_monitor().ok().flatten());
    let Some(monitor) = monitor else {
        return;
    };
    let area = monitor.work_area();
    let scale = monitor.scale_factor();
    let pad = (8.0 * scale).round() as u32;
    let max_w = area.size.width.saturating_sub(pad * 2).max(640);
    let max_h = area.size.height.saturating_sub(pad * 2).max(420);

    if let Ok(size) = window.outer_size()
        && (size.width > max_w || size.height > max_h)
    {
        let new_w = size.width.min(max_w);
        let new_h = size.height.min(max_h);
        let _ = window.set_size(PhysicalSize::new(new_w, new_h));
    }

    if let (Ok(size), Ok(pos)) = (window.outer_size(), window.outer_position()) {
        let min_x = area.position.x;
        let min_y = area.position.y;
        let max_x = (area.position.x + area.size.width as i32 - size.width as i32).max(min_x);
        let max_y = (area.position.y + area.size.height as i32 - size.height as i32).max(min_y);
        let clamped_x = pos.x.clamp(min_x, max_x);
        let clamped_y = pos.y.clamp(min_y, max_y);
        if clamped_x != pos.x || clamped_y != pos.y {
            let _ = window.set_position(PhysicalPosition::new(clamped_x, clamped_y));
        }
    }
}

/// Creates the main window again from its configuration (it was closed while in the tray).
fn create_main(app: &AppHandle) {
    if CREATING_MAIN.swap(true, Ordering::SeqCst) {
        return;
    }
    struct CreatingMainGuard;
    impl Drop for CreatingMainGuard {
        fn drop(&mut self) {
            CREATING_MAIN.store(false, Ordering::SeqCst);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let trip = TRAY_TRIP.load(Ordering::SeqCst);
    let app = app.clone();
    // Off the caller's thread: building a window inside an event handler can deadlock WebView2.
    std::thread::spawn(move || {
        let _guard = CreatingMainGuard;
        // A window that is being destroyed keeps its label for a moment.
        for _ in 0..60 {
            if app.get_webview_window("main").is_none() {
                break;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        let built = (|| -> tauri::Result<WebviewWindow> {
            let config = app
                .config()
                .app
                .windows
                .iter()
                .find(|c| c.label == "main")
                .cloned()
                .ok_or(tauri::Error::WindowNotFound)?;
            WebviewWindowBuilder::from_config(&app, &config)?.build()
        })();
        drop(_guard);
        match built {
            Ok(window) => {
                tracing::info!("opened the main window again");
                // `tauri-plugin-window-state`'s `on_window_ready` was just queued on the main
                // thread by `build()` and restores saved size/position there. Queue clamping +
                // window material right behind it on the main thread so we never race or deadlock
                // on `WindowStateCache`.
                let w = window.clone();
                let app_for_main = app.clone();
                let _ = window.run_on_main_thread(move || {
                    ensure_window_in_work_area(&w);
                    crate::apply_window_material(&w, &app_for_main.state::<Core>().settings());
                    // macOS and Linux show it now (see `SHOW_ON_CREATE`).
                    if SHOW_ON_CREATE {
                        let _ = w.show();
                        let _ = w.set_focus();
                    }
                });
                // The page shows the window after its first paint; this is only a fallback.
                std::thread::sleep(Duration::from_millis(1500));
                #[cfg(not(target_os = "macos"))]
                let still_wanted = TRAY_TRIP.load(Ordering::SeqCst) == trip;
                #[cfg(target_os = "macos")]
                let still_wanted = true;
                if still_wanted && !window.is_visible().unwrap_or(true) {
                    let _ = window.show();
                    let _ = window.unminimize();
                    let _ = window.set_focus();
                }
            }
            Err(e) => tracing::error!("could not open the main window: {e}"),
        }
    });
}

/// macOS (#34): the Dock icon as last set — 0 shown (the default), 1 hidden.
#[cfg(target_os = "macos")]
static DOCK_HIDDEN: std::sync::atomic::AtomicU8 = std::sync::atomic::AtomicU8::new(0);

/// macOS (#34): with "Hide the Dock icon" on, Jenzo has no Dock icon while it waits in the menu
/// bar; while the main window is open the icon is there, so Cmd+Tab and the menu bar work.
pub fn update_dock(app: &AppHandle, main_open: bool) {
    #[cfg(target_os = "macos")]
    {
        let hide = !main_open && app.state::<Core>().settings().general.hide_dock_icon;
        if hide {
            DOCK_HIDDEN.store(1, Ordering::SeqCst);
            let _ = app.set_dock_visibility(false);
            // macOS ignores hiding within a second of showing (it would leave a stray icon), so
            // a window closed right after it opened is checked again.
            let app = app.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_millis(1200));
                if DOCK_HIDDEN.load(Ordering::SeqCst) == 1 && !main_is_open(&app) {
                    let _ = app.set_dock_visibility(false);
                }
            });
        } else if DOCK_HIDDEN.swap(0, Ordering::SeqCst) == 1 {
            let _ = app.set_dock_visibility(true);
        }
    }
    #[cfg(not(target_os = "macos"))]
    let _ = (app, main_open);
}

/// Whether the main window is on screen.
pub fn main_is_open(app: &AppHandle) -> bool {
    app.get_webview_window("main")
        .is_some_and(|w| w.is_visible().unwrap_or(false))
}

/// The main window went to the tray, or Jenzo started there: after a while the hidden window is
/// closed to free its memory (#11), and `show_main` creates it again. macOS keeps it.
pub fn release_main_later(app: &AppHandle) {
    #[cfg(not(target_os = "macos"))]
    {
        let trip = TRAY_TRIP.fetch_add(1, Ordering::SeqCst) + 1;
        let app = app.clone();
        std::thread::spawn(move || {
            std::thread::sleep(RELEASE_HIDDEN_MAIN_AFTER);
            if TRAY_TRIP.load(Ordering::SeqCst) != trip || CREATING_MAIN.load(Ordering::SeqCst) {
                return;
            }
            if let Some(w) = app.get_webview_window("main")
                && !w.is_visible().unwrap_or(true)
            {
                tracing::info!("closed the hidden main window to free its memory");
                let _ = w.destroy();
            }
        });
    }
    #[cfg(target_os = "macos")]
    let _ = app;
}
