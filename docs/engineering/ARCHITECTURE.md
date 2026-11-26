# System Architecture Map (JDM & JTM)

## Workspace Crates & Responsibilities

| Crate / Package | Role | Key Modules |
| :--- | :--- | :--- |
| `crates/jenzo-engine` | UI- and DB-free async download engine (Tokio, Reqwest 0.13, Rustls/aws-lc-rs, suppaftp, m3u8-rs, dash-mpd-core) | `segmented/{supervisor,table,worker,writer}`, `http/{client,fetcher,download,auth,remote}`, `storage`, `filename`, `limiter`, `hostlimits`, `resume`, `checksum`, `ftp`, `media/{hls,dash,remux}` |
| `crates/jenzo-core` | Headless application core | `manager/{mod,capture,jobs,queues,grab,peek}`, `db`, `secrets`, `archive`, `ipc`, `settings`, `categories`, `scheduler`, `huggingface`, `grabber`, `media`, `zipdir`, `antivirus`, `clipboard`, `platform`, `paths` |
| `crates/jenzo-video` | Managed `yt-dlp`, `ffmpeg`, `deno` provisioning, probing, slicing & media conversion | `tools`, `probe`, `choices`, `plan`, `ffmpeg`, `process`, `sponsorblock`, `media/{convert,shrink,pack,probe}` |
| `crates/jenzo-torrent` | Embedded BitTorrent / Magnet client (`librqbit` v9) for `JTM` mode | `lib.rs` (`TorrentEngine`, fast-resume, selective files, limits) |
| `crates/jenzo-native-host` | Stateless browser Native Messaging stdio ↔ loopback HTTP relay & registry installer | `host`, `ipc`, `framing`, `protocol`, `registration`, `paths` |
| `crates/jenzo-testserver` | Deterministic local HTTP/1.1 + FTP + HLS/DASH fault-injection server | `server`, `content`, `ftp`, `media`, `options` |
| `app/src-tauri` (`jenzo-app`) | Tauri v2 desktop shell, tray, per-window capabilities, validated commands, updater | `main`, `commands`, `windows`, `tray`, `integration`, `updates`, `sound`, `i18n` |
| `app/` | React 19 + TypeScript + Vite 8 + Zustand + Motion + `@tanstack/react-virtual` UI | `views/`, `windows/` (11 standalone windows), `design/` (Liquid Glass tokens), `locales/` (10 languages incl. Arabic RTL) |
| `extension/` | MV3 cross-browser extension (Chromium + Firefox) built with esbuild | `src/background/`, `src/content/video-button.ts`, `src/popup/`, `src/options/`, `src/shared/` |

## Data Flow & Concurrency Model
- **`jenzo-core`:** Single `parking_lot::Mutex<State>` never held across `.await`; background tasks run progress ticks (4 Hz), resume checkpoints (2 s, fsync-before-persist), and queue/schedule evaluation (1 s).
- **`jenzo-engine`:** 1-RTT `GET Range: bytes=0-` probe becomes worker #0's stream; up to 32 workers each own a dedicated `reqwest::Client` (HTTP/1.1 multi-socket by default) sharing a `rustls::ClientConfig` TLS session cache; writes go straight to `<final>.jenzopart` via positioned sparse I/O (`seek_write`/`write_all_at`) from a blocking writer pool.
- **IPC Bridge:** Extension ↔ `jenzo-native-host` (32-bit LE length-prefixed JSON over stdio) ↔ `jenzo-core::ipc` (Axum on `127.0.0.1:<ephemeral>`, 256-bit Bearer token in owner-only `ipc.json`, `Origin`/`Host` validation, 4 MiB body limit, auth-failure rate limit).
