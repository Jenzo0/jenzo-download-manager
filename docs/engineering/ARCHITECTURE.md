# System Architecture Map (JDM & JTM)

## Workspace Crates & Responsibilities

| Crate / Package | Role | Key Modules |
| :--- | :--- | :--- |
| `crates/jenzo-engine` | UI- and DB-free async download engine (Tokio, Reqwest 0.13, Rustls/aws-lc-rs, blake3, quick-xml, network-interface, suppaftp, m3u8-rs, dash-mpd-core) | `segmented/{adaptive,supervisor,table,worker,writer}`, `http/{client,fetcher,download,auth,remote}`, `metalink`, `netif`, `storage`, `filename`, `limiter`, `hostlimits`, `resume`, `checksum`, `ftp`, `media/{hls,dash,remux}` |
| `crates/jenzo-core` | Headless application core | `manager/{mod,capture,jobs,queues,grab,peek}`, `db`, `secrets`, `archive`, `ipc`, `api`, `automation`, `models`, `settings`, `categories`, `scheduler`, `huggingface`, `grabber`, `media`, `zipdir`, `antivirus`, `clipboard`, `platform`, `paths` |
| `crates/jenzo-cli` | Standalone `jdm` CLI & opt-in MCP JSON-RPC 2.0 stdio server (`jdm mcp`) | `main`, `client` (symlink-safe loopback discovery), `mcp` (8 scoped read/download/model tools) |
| `crates/jenzo-video` | Managed `yt-dlp`, `ffmpeg`, `deno` provisioning, probing, slicing & media conversion | `tools`, `probe`, `choices`, `plan`, `ffmpeg`, `process`, `sponsorblock`, `media/{convert,shrink,pack,probe}` |
| `crates/jenzo-torrent` | Embedded BitTorrent / Magnet client (`librqbit` v9) for `JTM` mode | `lib.rs` (`TorrentEngine`, fast-resume, selective files, limits) |
| `crates/jenzo-native-host` | Stateless browser Native Messaging stdio ↔ loopback HTTP relay & registry installer | `host`, `ipc`, `framing`, `protocol`, `registration`, `paths` |
| `crates/jenzo-testserver` | Deterministic local HTTP/1.1 + FTP + HLS/DASH fault-injection server | `server`, `content`, `ftp`, `media`, `options` |
| `app/src-tauri` (`jenzo-app`) | Tauri v2 desktop shell, tray, per-window capabilities, validated commands, updater | `main`, `commands`, `windows`, `tray`, `integration`, `updates`, `sound`, `i18n` |
| `app/` | React 19 + TypeScript + Vite 8 + Zustand + Motion + `@tanstack/react-virtual` UI | `views/`, `windows/` (11 standalone windows), `design/` (Liquid Glass tokens), `locales/` (10 languages incl. Arabic RTL) |
| `extension/` | MV3 cross-browser extension (Chromium + Firefox) built with esbuild | `src/background/`, `src/content/video-button.ts`, `src/popup/`, `src/options/`, `src/shared/` |

## Data Flow & Concurrency Model
- **`jenzo-core`:** Single `parking_lot::Mutex<State>` never held across `.await`; background tasks run progress ticks (4 Hz), resume checkpoints (2 s, fsync-before-persist), and queue/schedule evaluation (1 s).
- **`jenzo-engine`:** 1-RTT `GET Range: bytes=0-` probe becomes worker #0's stream; up to 32 workers each own a dedicated `reqwest::Client` (HTTP/1.1 multi-socket by default) sharing a `rustls::ClientConfig` TLS session cache. A deterministic slow-start/AIMD controller (`adaptive.rs`) scales connections using aggregate throughput gradients, disk writer saturation telemetry (`writer.rs`), and consecutive zero-progress error bursts, while `Sources` (`http/mod.rs`) routes workers across parallel-validated mirrors (size + ETag + byte-0 parity) using EWMA latency/throughput ranking. Optional `local_address` binding (`netif.rs`) sets outgoing HTTP socket source IPs while remaining subject to OS routing tables and VPN policies (no multi-NIC bandwidth aggregation is claimed). Writes go straight to `<final>.jenzopart` via positioned sparse I/O (`seek_write`/`write_all_at`) from a dedicated writer thread with adaptive HDD/USB coalescing.
- **IPC Bridge:** Extension ↔ `jenzo-native-host` (32-bit LE length-prefixed JSON over stdio) ↔ `jenzo-core::ipc` (Axum on `127.0.0.1:<ephemeral>`, 256-bit Bearer token in owner-only `ipc.json`, `Origin`/`Host` validation, 4 MiB body limit, auth-failure rate limit).
