# Changelog — Jenzo Download Manager (JDM & JTM)

All notable features and changes for **Jenzo Download Manager** are documented in this file.

---

## [1.1.0] — 2026-12-26

- Retry failed SQLite saves, serialize download starts and disregard stale job results. Rebuild the window state after missed events.
- Report failed scans and installer launch errors. Limit antivirus concurrency and runtime. Keep detected files under a random quarantine name when the filesystem permits.
- Verify HTTP replacement links against saved transfer metadata. Check completed files for missing entries, size mismatches and SHA-256 duplicates.
- Add model memory hints, opt-in queue prioritization, monthly payload alerts, interface limits and low-resource mode. Use the existing search field for commands.
- Add optional Node tools for encrypted exports, scoped workflows, one-device HTTPS pairing and QR image input.

## [1.0.3] — 2026-12-13

### 🔒 Supply-Chain & Dependency Remediation
- **Rust Security & Yanked Crate Fixes (`Cargo.lock`):** Updated `serde_json` (`1.0.154` → `1.0.157`, resolving `RUSTSEC-2026-0649` and `RUSTSEC-2026-0650`), `pin-project-lite` (`0.2.17` → `0.2.19`), and `serde`/`serde_core`/`serde_derive` (`1.0.229` → `1.0.230`) so `cargo-deny check --all-features` passes cleanly across all targets.
- **Per-Platform CycloneDX SBOMs & SLSA Build Provenance (`.github/workflows/release.yml`, `deny.toml`):** Generated per-OS `jenzo-sbom-<platform>.cdx.json` files alongside the repo-wide `jenzo-sbom.cdx.json`, added `actions/attest-build-provenance` attestations covering release assets and `SHA256SUMS.txt`, documented `deny.toml` review cadence (`2026-12-13`), and documented on-demand external media tools (`yt-dlp`, `ffmpeg`, `deno`) separation in `SECURITY.md` and `docs/engineering/RELEASE_AND_ROLLBACK.md`.

### 🔄 Auto-Updater Pipeline & Release Reliability
- **Multi-Platform `latest.json` Generator (`scripts/make-latest-json.py`, `scripts/test_make_latest_json.py`, `.github/workflows/release.yml`):** Fixed asset prefix matching (`Jenzo Download Manager_*`, `Jenzo.Download.Manager_*`, `Jenzo_*`), `.sig` normalization, case-insensitive `## What's New` parsing, `--require-platforms` and `--out-dir` validation, and removed silent manifest-failure fallback in `release.yml`.
- **In-App GitHub Releases Fallback (`app/src-tauri/src/updates.rs`, `app/src/views/UpdateBanner.tsx`):** Preserved signed Tauri in-app updates when available and added a fallback check against `releases/latest` (skipping drafts/prereleases) that surfaces **"Get the update"** linking directly to `releases/tag/v<version>` when `latest.json` is unavailable or on portable/package-manager installs.

### 🧪 Browser E2E Gate & Privacy Verification
- **Browser Extension Auto-Launch E2E & CI Gate (`extension/e2e/run.mjs`, `smoke-real-app.mjs`, `.github/workflows/{ci,release}.yml`):** Added real `jenzo-native-host` auto-launch-on-first-capture testing without duplicate downloads, added `npm run e2e:real` for real desktop/Firefox smoke checks, and gated both CI and release builds on Windows Chromium E2E.
- **Privacy Matrix & Automated Invariants (`PRIVACY.md`, `crates/jenzo-core/src/settings.rs`, `extension/test/privacy.test.ts`):** Published an explicit local-only vs. outbound-network matrix, documented `<all_urls>` safeguards, and added unit tests verifying safe `Settings::default()` flags and zero external telemetry endpoints in extension builds.

---

## [1.0.2] — 2026-11-28

### 🔒 Security, Privacy & Supply-Chain Hardening
- **Engine-Layer SSRF & DNS-Rebinding Defense (`jenzo-engine::ssrf`, `jenzo-core`):** Introduced `SsrfPolicy` (`NoCrossOriginToPrivate` default / `StrictPublic` / `AllowAll`) and `SsrfGuardResolver` (custom `reqwest::dns::Resolve`) validating resolved IP addresses at TCP connect time and across every HTTP redirect hop — eliminating DNS-rebinding TOCTOU windows. Enforced `SsrfPolicy` across direct HTTP downloads, mirrors, HLS/DASH playlists and AES-128 key URIs (`media/mod.rs`), Ollama/AI model registry lookups (`models.rs`), Local API (`/api/v1/*`), MCP (`jdm mcp`), and RSS/Atom polling (now controlled by a dedicated `automation.allowPrivateRss` opt-in flag, default `false`), while keeping manual GUI LAN/NAS downloads intact.
- **Portable Vault & SQLite Recovery Hardening (`secrets.rs`, `db.rs`):** Legacy plaintext portable vaults on macOS/Linux now immediately re-encrypt to authenticated `JDMV1` on first startup; headless machine-key fallbacks expose an explicit diagnostic warning in `backend_name()`; SQLite corruption quarantine now preserves companion `-wal`/`-shm` files alongside `.db.corrupt-*` and logs backup-restore copy failures explicitly.
- **Privacy Hygiene:** Completely removed the bundled personal payment QR asset and related donation UI/README references, and purged the image from repository history.
- **Supply-Chain, CI & Release Hardening (`.github/`, `deny.toml`):**
  - Pinned every GitHub Action across `ci.yml`, `release.yml`, `pages.yml`, and `badge-refresh.yml` to immutable 40-character commit SHAs.
  - Added `.github/dependabot.yml` (weekly updates for Cargo, npm `/app` & `/extension`, and GitHub Actions).
  - Generated and uploaded a real **CycloneDX SBOM** (`jenzo-sbom.cdx.json`) alongside `SHA256SUMS.txt` on every release, and fixed the release publish condition so partial builds never publish an incomplete release (`needs.build.result == 'success'`).
  - Added a `cargo-llvm-cov` coverage gate (`--fail-under-lines 35`) in CI and hardened `deny.toml` (`unmaintained = "all"`, `yanked = "deny"`).

### 🧪 Testing, UI Craft & Documentation
- **New Integration Test Suites:** Added `crates/jenzo-engine/tests/ssrf.rs`, `crates/jenzo-cli/tests/cli_mcp.rs` (end-to-end `jdm mcp` JSON-RPC stdio contract), `crates/jenzo-torrent/tests/session.rs`, Ollama SSRF unit tests in `models.rs`, and an untranslated-English guard in `app/src/lib/i18n.test.tsx`.
- **Self-Hosted Arabic Font & Cleaner Production Bundle:** Bundled **Noto Sans Arabic Variable** (SIL OFL 1.1) locally alongside Inter and JetBrains Mono for crisp offline Arabic RTL rendering; gated `app/src/lib/mock.ts` behind `import.meta.env.DEV` so mock fixtures are excluded from production Tauri builds; strengthened `ToastHost` ARIA landmarks (`role="region"`, `aria-atomic="true"`).
- **Documentation Accuracy:** Synchronized `ARCHITECTURE.md`, `crates/jenzo-engine/README.md`, `README.md`, `SECURITY.md`, `THIRD_PARTY.md`, `docs/engineering/TESTING_AND_BENCHMARKS.md`, and `docs/engineering/AUDIT_AND_DEFECTS.md` with exact code constants and verified test metrics.

---

## [1.0.1] — 2026-11-27

### 🔒 Security & Privacy Hardening
- **Local API Symlink & Path-Traversal Fix (`api.rs`):** `validate_managed_dir` now canonicalizes target prefixes and rejects symbolic-link components outside managed folders.
- **SSRF Protection Across Automated Surfaces (`automation.rs`, `api.rs`, `manager`):** Local API (`/api/v1/downloads`, Metalink), MCP (`jdm mcp`), and RSS/Atom feed polling now block cloud metadata (`169.254.169.254`), loopback, link-local, CGNAT, and RFC1918 private IPs by default (with opt-in `localApi.allowPrivateNetwork` while preserving full manual GUI LAN/NAS downloads).
- **Encrypted Portable Vault on macOS & Linux (`secrets.rs`):** Replaced plaintext non-Windows portable vault storage with authenticated `JDMV1` encryption (BLAKE3 keyed stream + Encrypt-then-MAC) backed by a 256-bit OS-keyring master key (with machine-scoped fallback and `0o600` permissions on headless hosts), plus seamless migration from legacy vaults.
- **Keychain & Header Hardening (`secrets.rs`):** Escaped and sanitized account identifiers passed to macOS `security -i`, and expanded sensitive header stripping (`X-Access-Token`, `Api-Key`, `X-Session-Token`).
- **Clipboard Privacy (`clipboard.rs`):** Skips reading the OS clipboard entirely when monitoring is disabled and stores only a `SHA-256` digest in memory instead of raw clipboard text.

### ⚡ Reliability, CI/Release & Packaging
- **Selective SQLite Corruption Recovery (`db.rs`):** Restricted automatic database quarantine strictly to genuine SQLite corruption errors (`DatabaseCorrupt` / `NotADatabase`), preventing transient lock or permission errors from quarantining healthy databases.
- **Lock-Poison-Free Engine & Sidecar Isolation (`jenzo-engine`, `jenzo-video`):** Migrated all `jenzo-engine` locks to `parking_lot::{Mutex, RwLock}` and removed remaining pipe `.expect()` calls in `jenzo-video`.
- **CI & Optimized Release Builds (`.github/workflows/`):** Added `push` triggers on `main`, PR Conventional Commits validation, a pre-release `verify` test/Clippy/`cargo-deny` gate before building release artifacts, `jdm.exe` CLI bundling in the Windows portable zip, and Thin-LTO (`[profile.dist]` optimization flags) on all CI release builds.
- **Package Manager Manifests (`packaging/`):** Fixed Winget and Homebrew Cask release asset filenames, added Arch Linux AUR `PKGBUILD`, Scoop `SHA256SUMS.txt` hash autoupdate, and `scripts/update-packaging.mjs` checksum sync automation.
- **Focused Bilingual UI (English & Arabic RTL):** Streamlined localization exclusively to **English (`en`)** and **Arabic (`ar` — full RTL)** with 100% translation coverage.
- **Benchmarks & Repository Hygiene:** Added top-level `scripts/benchmark.ps1`, expanded `docs/benchmarks.md` with full methodology and Thin-LTO lab results, added `docs/RECORDING_GUIDE.md`, configured `.gitattributes` (Git LFS + `export-ignore`), and added Quick Install + SmartScreen/Gatekeeper checksum guides in `README.md`.

---

## [1.0.0] — 2026-11-27

### 🚀 Initial Stable Release — Unified `JDM` & `JTM` Download Suite

#### ⚡ High-Speed Download Engine (`jenzo-engine`)
- **Multi-Connection Work-Stealing Engine:** Splits HTTP/HTTPS/FTP transfers across up to 32 concurrent connections with dynamic range stealing so slow sockets never stall completion.
- **Deterministic Adaptive Connection Controller:** Automatically scales connections based on throughput gradient, latency, server throttling, disk write pressure, and zero-progress error bursts, and replaces lagging sockets (`Connection.adaptive_connections`).
- **Direct Positioned Disk Writes:** Pre-allocates `.jenzopart` sparse files and writes directly to final offsets (`seek_write` / `write_all_at`) with adaptive coalescing on slow drives — zero temp-chunk merge freeze at 99%.
- **EWMA Smart Mirrors & Metalink v3/v4:** Parallel mirror verification (size, ETag, byte-0 parity, TTFB), EWMA latency/throughput weighted source ranking with automatic failover, and pure-Rust Metalink v3/v4 XML import.
- **Cryptographic Integrity Verification:** Built-in streaming verification for **BLAKE3**, **SHA-512**, and **SHA-256** (plus legacy SHA-1/MD5 compatibility).
- **Optional Network Interface Binding:** Bind outbound connections to a chosen network adapter (respecting OS routing tables).
- **Reproducible Benchmark Lab (`scripts/bench-lab/`):** Cross-platform multi-trial benchmark harness with SHA-256 verification and p50/p95/RAM reporting.

#### 🧲 BitTorrent & Magnet Engine (`jenzo-torrent` / `JTM`)
- **Dual-Workspace `JDM` ↔ `JTM` Switcher:** Dedicated BitTorrent & Magnet workspace powered by `librqbit` with fast-resume persistence, DHT, Peer Exchange (PEX), and Local Service Discovery.
- **Live Swarm Telemetry & Per-File Controls:** Real-time peer breakdown (`live`, `seen`, `connecting`, `TCP/uTP`), verified piece stats, per-file progress bars, selective file downloads, one-click **Tracker Booster**, configurable listen port, UPnP port forwarding, upload limits, and target seed ratios.

#### 🎬 Video, Media & AI Model Hub (`jenzo-video`, `jenzo-core`)
- **8K/HDR Video & Stream Grabber:** Managed `yt-dlp`, `ffmpeg`, and `deno` provisioning (SHA-256 verified), HLS/DASH support, chapter/time-range slicing, and built-in media converter/compressor tools.
- **AI Model Center:** Native downloads and integrity verification for **Hugging Face** (gated/private token support + mirrors), **Ollama Registry** (OCI v2 manifests & SHA-256 blobs), and **GitHub Releases** (`.gguf`, `.safetensors`, `.onnx`), plus read-only local model library scanning with `BLAKE3` duplicate detection and RAM/VRAM fit estimation.

#### 🤖 Automation, Local API, Official CLI (`jdm`) & Safe MCP (`jenzo-cli`)
- **Unified Automation Engine:** Multi-condition routing rules (domain, extension, size, filename regex), overnight bandwidth schedules, RSS 2.0 / Atom polling (including automatic JTM magnet routing), SSRF-hardened post-download webhooks, and execution history logs.
- **Opt-In Scoped Local API (`127.0.0.1`):** Versioned `/api/v1/*` REST API, sanitized SSE events, and OpenAPI 3.1.0 spec protected by SHA-256-hashed scoped Bearer tokens, anti-CSRF `Origin`/`Host` checks, and rate limiting.
- **Official `jdm` CLI & Safe `jdm mcp` Server:** Standalone CLI for scripting and terminal control, plus an opt-in Model Context Protocol (`2024-11-05` JSON-RPC 2.0 stdio) server exposing 8 strictly safe tools with zero credential, cookie, settings, or shell access.

#### 🔒 Security-by-Design & Crash Resilience
- **OS Credential Vault & Portable DPAPI:** Never stores passwords, tokens, or session cookies in plaintext SQLite or exported settings. Uses Windows Credential Manager / macOS Keychain / Linux Secret Service in installed mode, and Windows DPAPI (`vault.dpapi`) + RAM-only session secrets in Portable mode.
- **Cross-Origin Redirect & Archive Hardening:** Strips credentials/cookies on cross-origin redirects, blocks non-HTTP(S) redirects, and uses a pure-Rust archive extractor (`.zip`, `.tar`, `.tar.gz`, `.tgz`, `.tar.xz`, `.txz`) with Zip Slip, symlink, size, and decompression-bomb limits.
- **Hardened Local IPC & Tauri Capabilities:** Per-window least-privilege capabilities, strict CSP, path-scoped filesystem commands, owner-only `0o600`/Windows DACL IPC tokens, and SQLite WAL with startup integrity checks, automatic quarantine, and rotating `VACUUM INTO` backups.

#### 🎨 Modern Desktop UI, Browser Extensions & Distribution
- **Liquid Glass, Dark, Light & True AMOLED Themes:** GPU-accelerated React 19 + Tauri v2 desktop UI with live transparency slider, neon accent modes, responsive auto-fit table columns, monitor work-area clamping, Bandwidth & Speed Analytics, Night Turbo mode, in-app **Diagnostics Center** (redacted, zero secrets), and full localization across **10 languages** (including Arabic RTL).
- **Manifest V3 Browser Extensions (Chromium & Firefox):** Fail-open download capture, SameSite-safe cookie hand-off with configurable domain allowlist / opt-out privacy policy, floating video button, batch link grabbing, and store submission documentation.
- **Cross-Platform Packaging:** Windows NSIS/MSI/Portable (bundling `jenzo.exe`, `jdm.exe`, `jenzo-native-host.exe`, and extensions), Linux AppImage/DEB/RPM, macOS Apple Silicon & Intel DMG, plus Winget, Scoop, and Homebrew Cask manifest templates.
