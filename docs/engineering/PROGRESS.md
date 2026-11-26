# Implementation Progress Tracker

> Active development branch: `feat/jdm-v1.7-security-hardening` (branched from `main` at `49ed23a` / `v1.6.1`).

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
- [x] **CI-01 / DOC-01:** Unified `winreg = "0.56"`, added `[profile.dist]`, `deny.toml`, `SECURITY.md`, CI format & supply-chain audit jobs, immutable release guard in `release.yml`, aligned `README.md` benchmarks/MSRV/terminology, removed legacy `prism` reference from `CHANGELOG.md`, and bumped branch manifests to `v1.7.0`.
- [x] **Verification & Build (`v1.7.0`):**
  - `cargo fmt --all -- --check` → PASS (0 diffs).
  - `cargo clippy --workspace --all-targets -- -D warnings` → PASS (0 warnings across all 7 crates).
  - `cargo test --workspace --exclude jenzo-app` → **338 passed, 0 failed, 13 ignored** (includes `BUG-01` FFmpeg 2-pass test + all new security, archive, IPC, and DB recovery tests).
  - `app` (`v1.7.0`): `tsc --noEmit` PASS, Vitest **73/73 passed**, `vite build` PASS.
  - `extension` (`v1.7.0`): `tsc --noEmit` PASS, Vitest **57/57 passed**, Chromium + Firefox builds PASS.
  - Windows Portable Build (`x86_64-pc-windows-msvc`): Built `build/portable/Jenzo-1.7.0-portable/` (`jenzo.exe`, `jenzo-native-host.exe`, `WebView2Loader.dll`, `portable.txt`, `extension/`) and `build/portable/Jenzo-1.7.0-windows-x64-portable.zip` (`18,075,617` bytes) while preserving `Jenzo-1.6.1-*` untouched.

## Upcoming Phases
- [ ] **Phase 2 (`v1.8.0`):** Adaptive connection controller, ranked smart mirrors, Metalink v3/v4, BLAKE3/SHA-512, multi-trial Benchmark Lab.
- [ ] **Phase 3 (`v1.9.0`):** AI Model Center (Ollama + GitHub Releases + local library), `jenzo-cli`, scoped localhost API, Automation Center, safe MCP bridge.
- [ ] **Phase 4 (`v2.0.0`):** AMOLED theme, Diagnostics Center UI, JTM real telemetry, store-ready extensions, Winget/Scoop/Homebrew/Linux packaging.
