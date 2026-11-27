# Changelog — Jenzo Download Manager (JDM & JTM)

All notable features and changes for **Jenzo Download Manager** are documented in this file.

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
