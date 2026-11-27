# Implementation Progress Tracker

> Active development branch: `feat/jdm-v2.0-suite-polish` (branched from `feat/jdm-v1.9-ecosystem` at `f946641`; `main` remains at `49ed23a` / `v1.6.1`).

## Phase 0 — Engineering Audit & Baseline
- [x] Full recursive source inspection across all 7 Rust crates, Tauri shell, React 19 UI, MV3 extensions, packaging, and CI workflows.
- [x] Verified defect register separating confirmed issues from existing strengths (`AUDIT_AND_DEFECTS.md`).
- [x] Created isolated dev branch `feat/jdm-v1.7-security-hardening`.
- [x] Established baseline test counts (App: 73/73, Extension: 57/57, Rust: 351+ passing, caught pre-existing FFmpeg 2-pass bug `BUG-01`).
- [x] Established consolidated 8-document engineering knowledge base in `source/docs/engineering/`.

## Phase 1 — Stability & Critical Security Hardening (`v1.7.0`)
- [x] **SEC-01:** Implemented `jenzo-core/src/secrets.rs` (Windows Credential Manager / macOS Keychain / Linux `secret-tool` + Portable DPAPI/session-RAM), redacted `Debug` in `request.rs` & `settings.rs`, transparent legacy DB secret migration, redacted `export_settings()`, lifecycle credential cleanup across `manager/`, `jobs.rs`, and `grab.rs`.
- [x] **SEC-02:** Stripped `Cookie`, `Authorization`, `Proxy-Authorization`, `X-Api-Key`, `X-Auth-Token` and suppressed `AuthState` on cross-origin redirects in `fetcher.rs`; blocked non-HTTP(S) redirect schemes in `client.rs`; added CRLF/NUL guards in `http/mod.rs`.
- [x] **SEC-03:** Built pure-Rust safe archive extractor `jenzo-core/src/archive.rs` (`zip`, `flate2`, `tar`, `lzma-rust2`) replacing external `tar`, with Zip Slip, symlink/hardlink, size, disk-headroom, entry-count, and compression-ratio limits.
- [x] **SEC-04:** Split wildcard Tauri capability into per-window policies (`default.json`, `dialogs.json`, `overlay.json`); removed unused `allow-create-webview-window`; path-scoped `open_file`/`reveal_path`/`open_path`/`extract_archive`; `.torrent` & 32 MiB cap on `read_torrent_file`; `spawn_blocking` + 16 MiB cap on import/export; `Settings::sanitize_imported()`.
- [x] **SEC-05:** Hardened `ipc.rs` with atomic owner-only file writes (`0o600` Unix, protected Windows DACL), `Origin`/`Host` 403 checks, 4 MiB `DefaultBodyLimit`, auth-failure `429` rate limiting, and `symlink_metadata` check in `jenzo-native-host`.
- [x] **SEC-06:** Tightened CSP in `tauri.conf.json`.
- [x] **BUG-01:** Fixed FFmpeg 2-pass stream specifier (`-pass:v`, `-passlogfile:v`) in `jenzo-video/src/media/shrink.rs`.
- [x] **DB-01:** Upgraded `db.rs` to `SCHEMA_VERSION = 2` with pre-migration backups, `PRAGMA quick_check(1)` + corruption quarantine & recovery, rotating `VACUUM INTO` backups, and `url` / `(trashed, added_at)` indexes.
- [x] **CI-01 / DOC-01:** Unified `winreg = "0.56"`, added `[profile.dist]`, `deny.toml`, `SECURITY.md`, CI format & supply-chain audit jobs, immutable release guard in `release.yml`, aligned `README.md` benchmarks/MSRV/terminology, cleaned `CHANGELOG.md`, and bumped branch manifests to `v1.7.0`.
- [x] **Verification & Build (`v1.7.0`):**
  - `cargo fmt --all -- --check` → PASS (0 diffs).
  - `cargo clippy --workspace --all-targets -- -D warnings` → PASS (0 warnings across all 7 crates).
  - `cargo test --workspace --exclude jenzo-app` → **338 passed, 0 failed, 13 ignored** (includes `BUG-01` FFmpeg 2-pass test + all new security, archive, IPC, and DB recovery tests).
  - `app` (`v1.7.0`): `tsc --noEmit` PASS, Vitest **73/73 passed**, `vite build` PASS.
  - `extension` (`v1.7.0`): `tsc --noEmit` PASS, Vitest **57/57 passed**, Chromium + Firefox builds PASS.
  - Windows Portable Build (`x86_64-pc-windows-msvc`): Built `build/portable/Jenzo-1.7.0-portable/` (`jenzo.exe`, `jenzo-native-host.exe`, `WebView2Loader.dll`, `portable.txt`, `extension/`) and `build/portable/Jenzo-1.7.0-windows-x64-portable.zip` (`18,075,617` bytes) while preserving `Jenzo-1.6.1-*` untouched.

## Phase 2 — HyperSpeed Engine & Verified Benchmark Lab (`v1.8.0`)
- [x] **Adaptive Connection Controller (`jenzo-engine/src/segmented/adaptive.rs`, `supervisor.rs`, `worker.rs`):** Deterministic slow-start/AIMD throughput-gradient controller with disk-saturation & zero-progress error-burst backoff, slow-connection replacement, and `Connection.adaptive_connections` setting.
- [x] **EWMA Smart Mirrors & Metalink v3/v4 (`jenzo-engine/src/metalink.rs`, `http/mod.rs`, `http/download.rs`, `http/fetcher.rs`):** Parallel mirror validation (size + same-origin strong ETag + byte-0 parity + TTFB latency), EWMA latency/throughput load-balanced ranking with exponential benching and primary degradation failover, plus pure-Rust Metalink v3/v4 parser (`quick-xml`) wired into `Core::add_metalink_bytes`, `import_metalink` Tauri command, and `jenzo-get --metalink`.
- [x] **Expanded Integrity Checksums (`checksum.rs`, `request.rs`, `jobs.rs`, `commands.rs`):** Added streaming `BLAKE3` (`blake3 = "1.8"`) and `SHA-512` (`sha2::Sha512`) alongside `SHA-256` (marking `SHA-1`/`MD5` legacy), exposed via `Core::compute_file_checksum` and path-scoped `compute_file_checksum` Tauri command.
- [x] **Storage & Writer Telemetry (`segmented/writer.rs`):** Added lock-free atomic pending-bytes, EWMA write-latency, and budget-pressure telemetry plus adaptive 2× write coalescing for slow/seek-heavy drives.
- [x] **Optional Network Interface Binding (`netif.rs`, `http/client.rs`, `settings.rs`, `commands.rs`):** Added `list_network_interfaces`, `resolve_local_address`, `DownloadRequest::local_address`, `Connection.bind_interface`, and honest OS-routing limitation docs.
- [x] **Reproducible Multi-Trial Benchmark Lab (`scripts/bench-lab/`):** Built cross-platform `run-bench.ps1` + `run-bench.sh` (`N >= 5` trials, SHA-256 verified, CSV/JSON/Markdown output with p50/p95/mean/peak RAM); executed 5-trial `release` vs `dist` (Thin-LTO) + `curl` run confirming `+19.2%` p50 unthrottled throughput (`142.2 MiB/s`) and `-25.9%` p95 latency in `[profile.dist]`.

## Phase 3 — AI Model Center 2.0, CLI, Local API, Automation & Safe MCP (`v1.9.0`)
- [x] **AI Model Center 2.0 (`jenzo-core/src/models.rs`):** Ollama Registry OCI v2 manifest/blob inspector, GitHub Releases model asset discovery, read-only local model library scanner (`BLAKE3` duplicate detection), numeric RAM/VRAM fit estimation, and disk-space preflight.
- [x] **Unified Automation Engine (`jenzo-core/src/automation.rs`):** Multi-condition download rules (domain, extension, safe size-capped filename regex, size), overnight bandwidth schedules, pure-Rust RSS 2.0/Atom feed poller with GUID deduplication, SSRF-hardened post-download webhooks (DNS + private/metadata IP block), and bounded execution history log.
- [x] **Versioned Scoped Local API (`jenzo-core/src/api.rs`):** Opt-in localhost-only (`127.0.0.1`) `/api/v1/*` REST + sanitized SSE stream + OpenAPI 3.1.0 spec with SHA-256-hashed scoped tokens (`read`, `downloads:write`, `models`, `admin`), anti-CSRF `Origin`/`Host` checks, `429` rate limiting, managed-dir scoping, and zero-secret DTOs.
- [x] **Official CLI (`jdm`) & Safe Opt-In MCP Server (`crates/jenzo-cli`):** Standalone lightweight binary controlling JDM over the Scoped Local API plus `jdm mcp` (JSON-RPC 2.0 stdio server exposing 8 strictly safe tools with zero credential/shell/settings access).
- [x] **Tauri & Security Integration:** Wired 9 new Tauri commands (`commands.rs`, `main.rs`) and hardened `Settings::sanitize_imported()` to strip imported Local API tokens and private webhook URLs.
- [x] **Verification (`v1.9.0`, commit `f946641`):** `358/358` Rust workspace tests, `73/73` App, `57/57` Extension, `0` Clippy warnings, `jdm.exe` (`1.9.0`) release build & live `jdm mcp` stdio handshake verified.

## Phase 4 — Jenzo Download Suite Polish & Distribution (`v2.0.0`)
- [x] **JTM BitTorrent Telemetry & Controls (`jenzo-torrent`, `jenzo-core`, `BottomPane.tsx`, `SettingsSheet.tsx`):** Fixed `TorrentProgress` JSON contract mismatch, exposed real `librqbit` v9 peer breakdown (`live`, `seen`, `connecting`, `queued`, `dead`, `tcp`, `utp`), per-file `fileProgress` bars, `TorrentSessionConfig` (Listen port, UPnP, DHT), `update_torrent_files`, and RSS `magnet:` auto-routing into JTM.
- [x] **AMOLED Theme, Diagnostics Center & v1.8–v1.9 Settings UI (`tokens.css`, `sheets.css`, `SettingsSheet.tsx`, `Onboarding.tsx`, all 10 locales):** True `#000000` AMOLED theme, zero-secret in-app Diagnostics Center (`diagnostics_snapshot` with defensively redacted log tail), adaptive connections & network interface controls, Local API & CLI opt-in token manager, and full 10-language coverage (including Arabic RTL).
- [x] **Browser Extension 2.0 Privacy & Store Readiness (`extension/`):** Added configurable `cookieTransferMode` (`all` / `allowlist` / `off`) + `cookieAllowedDomains` in Extension Options with unit tests, plus `extension/STORE_SUBMISSION.md`.
- [x] **Packaging & Release Artifacts (`packaging/`, `make-portable.ps1`, `site/index.html`):** Added Winget, Scoop, and Homebrew Cask manifests + `packaging/README.md`, bundled `jdm.exe` into Windows Portable builds, aligned `site/index.html` benchmark references, and bumped suite manifests to `2.0.0`.
