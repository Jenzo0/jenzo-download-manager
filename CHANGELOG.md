# Changelog — Jenzo Download Manager (JDM & JTM)

All notable changes, features, visual refinements, and bug fixes for **Jenzo Download Manager** are documented in this file.

---

## [2.0.0] — 2026-11-27

### 🎨 Jenzo Download Suite Polish, JTM Real Telemetry, AMOLED Theme & Packaging
1. **JTM BitTorrent Telemetry & Network Controls (`jenzo-torrent`, `jenzo-core`, `BottomPane.tsx`, `SettingsSheet.tsx`):**
   - Fixed the `TorrentProgress` serialization contract mismatch between `jenzo-torrent` and the React UI (`downloadedBytes`, `totalBytes`, `uploadedBytes`, `peersLive`, `peersSeen`) and exposed real `librqbit` v9 swarm telemetry (`peersConnecting`, `peersQueued`, `peersDead`, `peersTcp`, `peersUtp`, `downloadedPieces`, `averagePieceMs`, and per-file `fileProgress` bars).
   - Added `TorrentSessionConfig` with explicit **Listen port**, **UPnP port forwarding**, and **DHT peer discovery** controls plus `update_torrent_files` for live torrent file selection.
   - Upgraded RSS automation (`poll_rss_feeds_now`) so matched `magnet:` entries are routed directly into JTM BitTorrent downloads.
2. **AMOLED Theme, Diagnostics Center & v1.8–v1.9 UI Controls (`tokens.css`, `sheets.css`, `SettingsSheet.tsx`, `Onboarding.tsx`, all 10 locales):**
   - Added true **AMOLED** (`#000000` canvas, WCAG AAA `19.6:1` primary text, pure-black OLED glass tint) alongside Light, Dark, Liquid Glass, and Match system.
   - Built an in-app **Diagnostics Center** backed by zero-secret `diagnostics_snapshot` showing Secret Vault mode, SQLite schema v2 health/backups/size, Browser IPC bridge, Local API status, engine adaptive/interface config, automation activity, and defensively redacted log tail.
   - Wired UI controls for **Adaptive connections**, **Network interface** selector, and **Local API & CLI** opt-in toggle + scoped token creation/revocation across all 10 languages (including full Arabic RTL).
3. **Browser Extension 2.0 Privacy & Store Readiness (`extension/`):**
   - Added configurable **Cookie transfer privacy policy** (`All captured sites`, `Only allowed domains`, or `Never forward browser cookies`) in Extension Options with unit tests.
   - Added `extension/STORE_SUBMISSION.md` covering Chrome Web Store, Edge Add-ons, and Firefox AMO permission disclosures and reproducible builds.
4. **Distribution Packaging & Portable Suite (`packaging/`, `make-portable.ps1`):**
   - Added **Winget**, **Scoop**, and **Homebrew Cask** manifest templates + `packaging/README.md`.
   - Updated `scripts/make-portable.ps1` to bundle `jdm.exe` alongside `jenzo.exe`, `jenzo-native-host.exe`, `portable.txt`, and both MV3 browser extensions.

---

## [1.9.0] — 2026-11-27

### 🤖 AI Model Center 2.0, `jdm` CLI, Scoped Local API, Automation & Safe MCP Bridge
1. **AI Model Center 2.0 (`jenzo-core/src/models.rs`, `commands.rs`):**
   - Extended Hugging Face support to **Ollama Registry** (OCI v2 manifest & verified SHA-256 layer blobs) and **GitHub Releases** (`.gguf`, `.safetensors`, `.onnx` asset discovery & quantization detection).
   - Added read-only **Local Model Library Scanner** (bounded depth/entry count, symlink-safe, `BLAKE3` duplicate detection), numeric RAM/VRAM fit estimation, and disk-space preflight with 5% safety margin.
2. **Unified Automation Engine (`jenzo-core/src/automation.rs`, `manager/`):**
   - Added multi-condition `AutomationRule` evaluation (domain, extension, safe size-capped filename regex, min/max size) for routing, categorization, queueing, and per-rule overrides.
   - Added overnight-capable `BandwidthSchedule` windows, pure-Rust **RSS 2.0 / Atom** feed polling with GUID deduplication (`quick-xml`), SSRF-hardened post-download **Webhooks** (HTTPS enforcement, private/loopback/cloud-metadata IP & DNS-rebinding block), and a bounded execution history log (`AutomationLog`).
3. **Versioned Opt-In Scoped Local API (`jenzo-core/src/api.rs`):**
   - Added localhost-only (`127.0.0.1`) `/api/v1/*` REST API + sanitized Server-Sent Events (`/api/v1/events`) + **OpenAPI 3.1.0** (`/api/v1/openapi.json`), disabled by default (`opt-in`).
   - Protected with SHA-256-hashed scoped Bearer tokens (`read`, `downloads:write`, `models`, `admin`), anti-CSRF `Origin`/`Host` validation (`403`), `4 MiB` body cap, `429` auth-failure rate limiting, managed-directory write scoping, and strictly sanitized `PublicDownloadItem` DTOs (zero cookies/passwords/tokens exposed).
4. **Official CLI (`jdm`) & Safe Opt-In MCP Server (`crates/jenzo-cli`):**
   - Added standalone lightweight `jdm` binary (`health`, `stats`, `list`, `add`, `metalink`, `pause`, `resume`, `remove`, `queue`, `model ollama|github|local`, `automation logs|poll-rss`, `openapi`).
   - Built **`jdm mcp`** — an opt-in Model Context Protocol (`2024-11-05` JSON-RPC 2.0 over stdio) server exposing 8 strictly scoped tools backed by the Local API, excluding credentials, cookies, settings, and shell execution.

---

## [1.8.0] — 2026-11-27

### ⚡ Next-Generation Download Engine & Verified Benchmark Lab
1. **Deterministic Adaptive Connection Controller (`segmented/adaptive.rs`, `supervisor.rs`, `worker.rs`):**
   - Added a deterministic slow-start/AIMD throughput-gradient controller that rapidly saturates fast links, holds steady on bandwidth-capped lines without opening unnecessary sockets, backs off smoothly on congestion drops, disk saturation, or zero-progress error bursts, and replaces persistently lagging connections.
   - Configurable via `Connection.adaptive_connections` (enabled by default).
2. **EWMA Ranked Smart Mirrors & Pure-Rust Metalink v3/v4 (`metalink.rs`, `http/mod.rs`, `http/download.rs`, `http/fetcher.rs`):**
   - Upgraded mirror selection from round-robin to EWMA latency/throughput weighted load-balancing (`score / (1 + active)`) with exponential failure benching and automatic failover when the primary source degrades.
   - Parallelized mirror validation (bounded concurrency) verifying total size, same-origin strong ETag, byte-0 content parity, and initial TTFB latency before any mirror joins the active pool.
   - Added a pure-Rust Metalink v4 (RFC 5854) and Metalink v3 XML parser (`quick-xml`) with 2 MiB size caps, traversal-safe filename sanitization, safe scheme filtering (`http`/`https`/`ftp`/`ftps`), priority sorting, and automatic strongest-hash selection (`BLAKE3` > `SHA-512` > `SHA-256` > `SHA-1` > `MD5`), wired into `Core::add_metalink_bytes`, Tauri `import_metalink`, and `jenzo-get --metalink`.
3. **Expanded Integrity Checksums (`checksum.rs`, `request.rs`, `jobs.rs`, `commands.rs`):**
   - Added streaming `BLAKE3` and `SHA-512` checksum verification alongside `SHA-256` (with `SHA-1` and `MD5` explicitly marked as legacy compatibility hashes), plus path-scoped `compute_file_checksum` Tauri command.
4. **Storage & Writer I/O Telemetry (`segmented/writer.rs`):**
   - Added lock-free pending-bytes, EWMA write-latency, and memory-budget pressure metrics feeding the adaptive controller, plus adaptive write coalescing for seek-heavy HDD/USB drives.
5. **Optional Network Interface / Local IP Binding (`netif.rs`, `http/client.rs`, `settings.rs`, `commands.rs`):**
   - Added cross-platform interface discovery (`list_network_interfaces`) and optional source-IP socket binding (`DownloadRequest::local_address` / `Connection.bind_interface`) with documented OS routing and VPN behavior.
6. **Reproducible Multi-Trial Benchmark Laboratory (`scripts/bench-lab/`):**
   - Added cross-platform `run-bench.ps1` and `run-bench.sh` running repeated SHA-256-verified trials (`N >= 5`) with `p50`/`p95`/`mean`/`min`/`max` speed and peak RAM reporting, validating `+19.2%` p50 unthrottled throughput and `-25.9%` p95 latency for `[profile.dist]` Thin-LTO over `[profile.release]`.

---

## [1.7.0] — 2026-11-27

### 🔒 Critical Security Hardening & Credential Protection
1. **OS Credential Vault & Zero Plaintext Secrets (`secrets.rs`, `settings.rs`, `manager/`, `request.rs`):**
   - Added `jenzo-core/src/secrets.rs` storing Hugging Face tokens, proxy passwords, per-download HTTP/FTP credentials, cookies, sensitive headers (`Authorization`, `Proxy-Authorization`, `X-Api-Key`, `X-Auth-Token`), and site-grabber credentials outside SQLite: **OS Credential Manager** (Windows `CredWriteW`/`CredReadW`, macOS Keychain via `security -i`, Linux `secret-tool`) in installed mode, and **Windows DPAPI** (`vault.dpapi` + RAM-only session store for per-item/grabber secrets) in Portable mode.
   - Transparently migrates legacy plaintext secrets out of `jenzo.db` on first startup, scrubs secrets from UI payloads (`••••••••`), redacts `export_settings()`, sanitizes executable paths (`antivirus.command`, `ytdlp_path`, `ffmpeg_path`) during `import_settings()`, deletes item credentials on completion/removal, and redacts all sensitive fields in `Debug` output.
2. **Cross-Origin Redirect & Header Injection Protection (`jenzo-engine/src/http/`):**
   - Stripped `Cookie`, `Authorization`, `Proxy-Authorization`, `X-Api-Key`, and `X-Auth-Token` headers and suppressed `AuthState` (Basic/Digest/NTLM) whenever redirects leave the original site.
   - Enforced `http`/`https`-only redirect schemes with a strict 10-hop cap (`client.rs`) and explicit `\r`/`\n`/`\0` header injection + hop-by-hop header filtering (`http/mod.rs`).
3. **Pure-Rust Safe Archive Extractor (`jenzo-core/src/archive.rs`):**
   - Replaced unbounded ZIP extraction and external `tar` subprocess execution with a unified pure-Rust extractor (`zip`, `tar`, `flate2`, `lzma-rust2`) supporting `.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, and `.txz`.
   - Enforces Zip Slip path canonicalization, rejects symbolic and hard links, caps entry count (`10,000`), path depth (`64`), per-file size (`10 GiB`), total size (`25 GiB` or `80%` free disk space), and compression ratio (`100:1` above `10 MiB`).
4. **Tauri Least-Privilege Capabilities, Command Validation & CSP (`capabilities/`, `commands.rs`, `tauri.conf.json`):**
   - Split wildcard window permissions (`["*"]`) into scoped per-window capabilities (`default.json` for `main`, `dialogs.json` for dialog windows, `overlay.json` for `mini`/`dropzone`) and removed unused `core:webview:allow-create-webview-window`.
   - Scoped `open_file`, `reveal_path`, `open_path`, and `extract_archive` to tracked download/category/temp/data directories; enforced `.torrent` extension and 32 MiB cap on `read_torrent_file`; moved import/export file I/O to `spawn_blocking` with a 16 MiB cap; tightened CSP (removed cleartext `http:` from `img-src`, added `object-src 'none'; base-uri 'self'; frame-ancestors 'none'`).
5. **Loopback IPC & Native Host Hardening (`jenzo-core/src/ipc.rs`, `jenzo-native-host/src/ipc.rs`):**
   - Atomic owner-only file writes (`0o600` on Unix, protected Windows DACL via `SetNamedSecurityInfoW`) for `ipc.json` and data directories.
   - Added `Origin` and `Host` header verification (`403` anti-CSRF/DNS-rebinding), explicit `4 MiB` body limit, `429` auth-failure rate limiting, and `symlink_metadata` validation in `jenzo-native-host`.

### 🗄️ SQLite Resilience & Bug Fixes
- **Schema v2, Auto-Backup & Corruption Recovery (`db.rs`):** Upgraded to `SCHEMA_VERSION = 2` with pre-migration `VACUUM INTO` backups (`.bak-v<old>`), startup `PRAGMA quick_check(1)` with automatic quarantine (`jenzo.db.corrupt-<ts>`) and recovery from rotating backups (`backups/`, max 3), plus `downloads_url` and `downloads_trashed_added` indexes.
- **FFmpeg 7/8 Two-Pass Shrink Fix (`jenzo-video/src/media/shrink.rs`):** Fixed two-pass video shrink failing on FFmpeg 7/8 by scoping `-pass:v` and `-passlogfile:v` to the video stream.

### 📦 Supply Chain, CI & Documentation
- Added `SECURITY.md`, `deny.toml`, `[profile.dist]` (Thin-LTO for CI releases while preserving fast local incremental builds), unified `winreg = "0.56"`, added `cargo fmt --check`, `cargo-deny`, and `npm audit` gates to CI, hardened `release.yml` against overwriting published release assets, aligned MSRV to `Rust 1.88+`, corrected benchmark/disk-I/O documentation, and established the 8-document engineering knowledge base under `docs/engineering/`.

---

## [1.6.1] — 2026-11-26

### 🔧 System Tray & Window-State Deadlock Fix (Critical Stability Update)
1. **Fixed System Tray Freeze After Idle (`main.rs`, `windows.rs`, `tray.rs`):**
   - Resolved a re-entrant main-thread deadlock in `tauri-plugin-window-state` triggered when reopening the main window after it had been hidden in the system tray for >60 seconds (when WebView2 memory is released and the main window is recreated). Calling `save_window_state()` synchronously inside `WindowEvent::Moved`/`Resized` re-entered `WindowStateCache`'s non-re-entrant `Mutex` while `on_window_ready` → `restore_state` was already holding it, freezing the Win32 message loop so tray double-clicks and right-click menus stopped responding.
   - Replaced synchronous window-state writes in `on_window_event` with debounced main-thread persistence (`windows::schedule_save_window_state`), removed the redundant background-thread `restore_state` call in `create_main`, and queued `ensure_window_in_work_area` + `apply_window_material` on the main thread right behind `on_window_ready`.
   - Added a panic-safe `Drop` guard around `CREATING_MAIN`, added `TrayIconEvent::DoubleClick` handling alongside left-click with a 350ms debounce in `restore_from_tray`, and moved tray-menu secondary window creation (`Add URL`, `Mini window`, `Drop zone`) off the Win32 menu callback thread to prevent WebView2 re-entrancy deadlocks.

### 🛠️ Window Geometry, Right-Side Clipping & Visual Audit Fixes
1. **Main Window Right-Edge Clipping & Missing Caption Controls (`—`, `□`, `×`) Fixed (`main.css`, `Toolbar.tsx`, `TitleRow.tsx`):**
   - Added `grid-template-columns: minmax(0, 1fr)` to `.sheet` so CSS Grid never expands `.sheet`'s implicit column width beyond the window frame when the toolbar contains many items (especially in `JTM` mode).
   - Restructured `Toolbar.tsx` into a flexible `.toolbar__actions` container (`flex: 1 1 0%; min-width: 0; overflow-x: auto;`) and a pinned `.toolbar__right` container (`flex: 0 0 auto; margin-inline-start: auto;`) so `Search`, `Settings`, `Minimize to Tray`, `Minimize (—)`, `Maximize / Restore (□)`, and `Close (×)` can **never** be pushed off the right side of the window at any resolution.
   - Wrapped the status filter segmented bar, density toggle, and `Columns` button in `TitleRow.tsx` inside `.titlerow__right` (`flex: 0 0 auto`) so they stay anchored on the right edge without clipping.
2. **Proportional Auto-Fit Table Columns (`columns.ts`, `ui.ts`):**
   - Updated `gridTemplate()` so all non-resized columns (`Name`, `Size`, `Status`, `Progress`, `Speed`, `Time left`, `Added`) use proportional `minmax(minPx, weightFr)` tracks with a compact `686px` minimum row width, ensuring every column through `Time left` and `Added` is 100% visible inside the window on `1366 × 768` displays without horizontal clipping.
   - Added layout schema migration (`layoutV: 2`) in `ui.ts` to reset stale pre-`1.6.1` column widths automatically.
3. **Native Monitor Work-Area Clamping & Default Window Size (`windows.rs`, `main.rs`, `tauri.conf.json`):**
   - Added `windows::ensure_window_in_work_area()` in Rust to automatically clamp the main window and all secondary windows (`capture`, `video`, `batch`, `complete`, `details`, `progress`, `torrent`, `model`, `tools`, `addurl`) inside the active monitor's `work_area()` (excluding the taskbar) on creation, restoration from `.window-state.json`, and tray restore.
   - Updated default main window size to `1160 × 660` (`minWidth: 840`, `minHeight: 500`) and tuned secondary window heights (`model: 610`, `video: 590`, `complete: 580 × 400`) so every window fits comfortably inside `1366 × 720` work areas.
   - Guarded `save_window_state` so minimized windows never overwrite saved window coordinates.
4. **Sidebar Vertical Fit & Section Defaults (`main.css`, `ui.ts`):**
   - Compacted `.sidebar` width (`216px`), `.side-item` height (`30px`), `.side-section` padding, and `.speedcard` height, and defaulted `Tools` and `Grabber` sections to collapsed on first load so top navigation items (`All downloads`, `Unfinished`, `Finished`, `Categories`, `Queues`) never scroll out of view on `768p` screens.
5. **Download Complete 5-Button Row Audit Fix (`windows.css`):**
   - Changed `.idm-complete__btns` from `repeat(4, minmax(0, 1fr))` to `repeat(auto-fit, minmax(84px, 1fr))` so archive completions (`Open`, `Open with...`, `Extract here`, `Open folder`, `Close`) stay on a single clean row instead of wrapping `Close` onto a second line.
6. **What's New Dialog Overhaul (`WhatsNewSheet.tsx`, `locales/*.json`):**
   - Replaced the legacy `NEW IN JDM 1.1.8` (`Lists of links`, `JDM on Linux`, `Dock icon on the Mac`) section and outdated `CHANGES` list with the actual `v1.6.1` and `v1.5.0` JDM & JTM features, fully localized across all 10 language packs.
7. **Official JDM Favicon & Brand Icon Synchronization (`favicon.ico`, `LogoMark.tsx`, `index.html`, `site/`, `assets/brand/`):**
   - Replaced all remaining legacy rainbow-triangle `favicon.ico`, `.png`, and `.svg` files across `source/site/`, `source/app/public/`, and `source/assets/brand/` with the official JDM icon (`source/app/src-tauri/icons/icon.ico`), and updated `LogoMark.tsx` to render the official JDM artwork.

---

## [1.6.0] — 2026-11-14

### ✨ Major New Features (10 Power Upgrades)
1. **BitTorrent (`JTM`) Deep File Selector & Live Progress (`BottomPane.tsx`):**
   - Added a dedicated **Files** tab in the bottom inspector for torrents (`JTM`), showing per-file sizes, individual progress bars, percentage completion, and checkboxes to toggle which files inside a multi-file torrent are downloaded (`torrentSelectFiles`).
2. **BitTorrent (`JTM`) Tracker Manager & One-Click Tracker Booster (`BottomPane.tsx`, `Toolbar.tsx`, `itemMenu.ts`):**
   - Added a **Trackers** tab in the bottom inspector displaying all configured trackers for the selected torrent.
   - Added **Boost Trackers** (`boost_torrent_trackers`) in the toolbar, context menu, and Trackers tab to inject a curated list of 20 high-speed public UDP/HTTP trackers (`ngosang/trackerslist`) into active torrents.
3. **BitTorrent (`JTM`) Seeding Ratio & Upload Speed Limiter (`SettingsSheet.tsx`, `jobs.rs`, `jenzo-torrent`):**
   - Added configurable **Stop seeding when download completes** toggle, **Seed ratio limit** (e.g., `1.0`, `2.0`), and **Max upload speed (KB/s)** limit in **Settings → Speed & queues**.
4. **Optional Auto-Extract Archives (`SettingsSheet.tsx`, `CompleteWindow.tsx`, `capture.rs`):**
   - Added native `.zip` and `.tar.gz` / `.tgz` archive extraction (`extract_archive` command).
   - Made automatic extraction **100% optional** (default `OFF`) via **Settings → Downloads → Auto-extract archives when finished**, and added both an **"Auto-extract archives when finished"** checkbox and an instant **"Extract here"** button directly inside the **Download Complete** dialog whenever an archive is downloaded.
5. **SHA-256 Checksum Verifier & One-Click VirusTotal Lookup (`CompleteWindow.tsx`, `commands.rs`):**
   - Added streaming **Verify SHA-256** computation in the **Download Complete** dialog with one-click **Copy hash** and **VirusTotal** hash lookup.
6. **Smart Download Routing Rules Engine (`SettingsSheet.tsx`, `capture.rs`):**
   - Added customizable domain + extension routing rules (`SmartRouteRule`) in **Settings → Categories** to automatically route matching downloads (e.g., `github.com` + `exe,msi,zip`) to custom target folders.
7. **Live Media Preview / Watch While Downloading (`Toolbar.tsx`, `itemMenu.ts`, `BottomPane.tsx`):**
   - Added **Watch live** (`preview_item`) in the toolbar, right-click menu, and bottom inspector to open in-progress video/audio `.jenzopart` or sequential files in the default media player while downloading.
8. **Bandwidth & Speed Analytics Sheet (`AnalyticsSheet.tsx`, `Toolbar.tsx`):**
   - Added a dedicated **Bandwidth & Speed Analytics** modal (`AnalyticsSheet`) accessible from the toolbar (`chart` icon), displaying **Total Downloaded** (split across `JDM` & `JTM`), **All-Time Peak Speed**, **Average File Size**, **Active Connections**, and a **Category Breakdown** bar chart.
9. **Night Turbo Mode Toggle (`Toolbar.tsx`, `SettingsSheet.tsx`):**
   - Added a one-click **Night Turbo** bolt button in the main toolbar that bypasses global speed limits and boosts parallel queue concurrency to maximum (`8` concurrent jobs).
10. **Live Speed Badge in Floating Dropzone (`DropzoneWindow.tsx`):**
    - Upgraded the floating Always-on-Top **Dropzone** widget to show real-time aggregate download speed (`B/s`, `MB/s`) alongside active job count when downloads are running.

### 🛠️ UX, Window & Visual Bug Fixes
- **Browser Extension Unpacked Loader & Path Fix (`BrowserConnect.tsx`, `integration.rs`):**
  - Fixed a Windows extended-length path bug (`\\?\`) in `extension_folder` so the copied extension directory is always a clean standard Windows path (`D:\...\extension\chromium` or `C:\Program Files\...\extension\chromium`) that can be pasted directly into the Windows folder picker dialog.
  - Promoted the **Load unpacked extension** card to the top of **Settings → Browser integration** (expanded by default) with one-click **Copy folder & open {Browser}** buttons for Chrome, Edge, Brave, Vivaldi, Opera, Chromium, and Firefox (`edge://extensions`, `brave://extensions`, `chrome://extensions`, `about:debugging#/runtime/this-firefox`).
- **Default Window Geometry & Instant Resize Persistence (`tauri.conf.json`, `main.rs`, `windows.rs`, `columns.ts`):**
  - Adjusted default main window dimensions to `1240 × 760` (`minWidth: 880`, `minHeight: 540`) and compacted default table column widths so all columns (`#`, `Name`, `Size`, `Status`, `Progress`, `Speed`, `ETA`, `Added`) fit cleanly without clipping on the right side.
  - Added immediate window state persistence (`tauri_plugin_window_state`) on every `Resized`, `Moved`, and `CloseRequested` event so custom window dimensions and positions are remembered across restarts.
- **Download Complete Dialog Thumbnail Duration Badge Fix (`components.css`, `windows.css`):**
  - Fixed the `:30` / `6:30` video duration badge overflowing to the left of the thumbnail inside the **Download Complete** dialog by setting `.thumb { display: inline-block; position: relative; }` and `.idm-complete__icon { display: grid; place-items: center; overflow: hidden; }`.
- **Sequential Row Numbering (`#`), Bidirectional Title Fix & Auto-Fit Columns (`DownloadTable.tsx`, `TitleRow.tsx`, `columns.ts`, `main.css`):**
  - Added a dedicated sequential `#` index column (`1, 2, 3...`) for both **JDM** (direct downloads) and **JTM** (torrents).
  - Fixed mixed Arabic/English (`RTL`/`LTR`) download titles being truncated prematurely by applying `dir="auto"` and removing forced LTR box clamping.
  - Made all columns (including **Name**) resizable, added **double-click on any column border to auto-fit**, and added **Fit columns to window** + **Reset column widths** in the Columns menu and table header right-click menu.
- **Automated Build Retention Policy (`prune-builds.ps1`, `build.bat`):**
  - Added automatic pruning of old build artifacts so `build/installers`, `build/portable`, and `build/extension` always retain only **the current version (`v1.6.0`) and one previous version (`v1.5.0`)**, keeping the workspace clean and free of temporary files.

---

## [1.5.0] — 2026-11-14

### ✨ Features & Enhancements
- **Glass Transparency Toggle & Opacity Slider (`SettingsSheet.tsx`, `App.tsx`, `tokens.css`):**
  - Added full control over **Liquid Glass** window transparency in **Settings → Appearance** with an ON/OFF toggle and a `20%–100%` opacity slider (`--glass-opacity`).
- **JDM / JTM Mode Switcher Pill (`Sidebar.tsx`, `TitleRow.tsx`, `DownloadTable.tsx`, `tokens.css`):**
  - Added an interactive **JDM / JTM** sliding pill switcher next to the app logo in the sidebar header.
  - Switching between **JDM** (Direct Download Manager) and **JTM** (Jenzo Torrent Manager) dynamically transitions the workspace between direct downloads and BitTorrent jobs, with a dedicated **Emerald-Cyan** accent theme for `JTM`.
- **Collapsible Sidebar Sections (`Sidebar.tsx`, `ui.ts`):**
  - Made `Categories`, `Queues`, `Grabber`, and `Tools` collapsible with smooth chevron animations and persistent state.
- **Neon Glow Accent Presets (`tokens.css`, `SettingsSheet.tsx`):**
  - Added 3 vibrant neon accent themes (**Neon Cyber**, **Neon Laser**, **Neon Matrix**) with glowing hover effects (`--accent-glow`).
- **Liquid Glass Floating Action Pill Fix (`DownloadTable.tsx`, `main.css`):**
  - Fixed text overlap on row hover in the `Added` column by hiding `.added-cell__text` when the floating quick-action pill appears and giving the pill an opaque glass backdrop.
- **Developer Support Card & InstaPay QR (`SettingsSheet.tsx`):**
  - Added developer support card with the official **InstaPay QR Code** and direct support link (`https://ipn.eg/S/jenzo2/instapay/0t6Gvj`) in **About JDM**.

---

## [1.4.0] — 2026-11-08

### ✨ Features & Upgrades
- **Modernized Capture, Progress, Complete & Browser Integration Views:**
  - Redesigned `CaptureWindow.tsx`, `DetailsWindow.tsx`, `CompleteWindow.tsx`, and `BrowserConnect.tsx` with Liquid Glass cards, live 60-second SVG speed sparkline + `Now / Average / Peak` cards, 16-color connection segment bars, and disk free-space telemetry.
- **Synchronized Build Pipeline (`build.bat`):**
  - Unified `build.bat` to build Portable, NSIS Setup Installer, and Browser Extensions (`Chromium` + `Firefox`) in a single pipeline.

---

## [1.3.0] — 2026-11-01

### ✨ Initial Unified Architecture
- Multi-segment work-stealing HTTP/HTTPS/FTP/HLS/DASH engine (`jenzo-engine`), SQLite WAL persistence (`jenzo-core`), self-provisioning `yt-dlp` / `ffmpeg` / `deno` video pipeline (`jenzo-video`), embedded `librqbit` torrent engine (`jenzo-torrent`), and Native Messaging host (`jenzo-native-host`).
