# Privacy & Network Transparency — Jenzo Download Manager (JDM & JTM)

Jenzo Download Manager (`JDM` & `JTM`) is local-first software with **zero telemetry, zero analytics, zero crash-reporting uploads, and zero advertisements**. All state stays on your device unless you trigger a download or leave an explicitly documented network-facing feature (such as update checks) enabled.

This document is verified directly against the Rust core (`crates/jenzo-core/src/settings.rs`, `secrets.rs`, `clipboard.rs`, `ipc.rs`, `api.rs`, `automation.rs`, `huggingface.rs`, `models.rs`), `crates/jenzo-video/src/tools.rs`, `crates/jenzo-torrent/src/lib.rs`, `app/src-tauri/`, and `extension/`.

---

## 1. Local-Only Data Inventory

| Data Store / Artifact | Location | What Is Stored & Security Controls |
| :--- | :--- | :--- |
| **SQLite WAL Database** (`jenzo.db`, `-wal`, `-shm`) & Rotating Backups | `<data_dir>/jenzo.db` and `<data_dir>/backups/jenzo-*.db` (up to `3` `VACUUM INTO` snapshots) | Download list (`url`, `final_url`, `file_name`, `save_dir`, `category`, `status`, `size`, `downloaded`, `checksum`, `resume` byte ranges/`ETag`), queues, schedules, categories, grabber configs, and `Settings` JSON via `Settings::redacted_for_storage()` (strips `hugging_face.token` and `proxy.password`). `<data_dir>` defaults to `%APPDATA%\Jenzo` (Windows), `$XDG_DATA_HOME/jenzo` or `~/.local/share/jenzo` (Linux), `~/Library/Application Support/Jenzo` (macOS), or `./data` in Portable mode (`portable.txt`). Owner-only permissions (`0o700` dir / `0o600` files on Unix; protected current-user DACL on Windows). |
| **OS Keyring / Encrypted Portable Vault** (`SecretStore`) | **Installed:** Windows Credential Manager, macOS Keychain, or Linux Secret Service (scoped by SHA-256 of canonical `<data_dir>`). **Portable:** `<data_dir>/vault.dpapi`. | Persists only long-lived credentials (`settings:hugging_face:token`, `settings:proxy:password`). On Windows Portable, encrypted with DPAPI (`CryptProtectData`). On macOS/Linux Portable, encrypted with authenticated `JDMV1` (BLAKE3 keyed XOF stream + Encrypt-then-MAC) backed by a 256-bit OS-keyring master key (headless hosts fall back to a machine-scoped key with `0o600` permissions and report `portable-machine-fallback` in Diagnostics). |
| **RAM-Only Session Credentials** (`ItemSecrets`, `GrabberSecrets`) | Process memory (`SecretStore::cache` / active job state) | Per-download HTTP Basic/Digest passwords, `Cookie` headers, sensitive headers (`Authorization`, `Proxy-Authorization`, `Cookie`, `Set-Cookie`, `X-Api-Key`, `Api-Key`, `X-Auth-Token`, `X-Access-Token`, `X-Session-Token`), video cookies/headers, and grabber login credentials are stripped before any SQLite write (`extract_request_secrets` / `extract_grabber_secrets`), never written to `vault.dpapi` in Portable mode, never exposed in `bootstrap()`, `export_settings()`, `export_diagnostics()`, or Local API `PublicDownloadItem`, and scrubbed on completion (`forget_credentials`). |
| **Clipboard Monitor** (`clipboard.rs`) | RAM-only (`last_hash: Option<[u8; 32]>`) | **Enabled by default** (`clipboard.monitor = true`, `clipboard.ask = true`). When disabled (`monitor = false`), JDM never reads the OS clipboard. When enabled, JDM only reads after the OS clipboard sequence/change counter increments, skips items flagged as concealed by password managers (`ExcludeClipboardContentFromMonitorProcessing` on Windows; `org.nspasteboard.ConcealedType` and `org.nspasteboard.TransientType` on macOS), computes a `SHA-256` digest in RAM (`last_hash`), extracts matching download/magnet URLs, and immediately drops the raw clipboard string (`drop(text)`). Raw clipboard contents are never written to disk or transmitted externally unless you confirm a captured URL. |
| **Loopback IPC & Local API** (`ipc.json`, `api.json`) | `<data_dir>/ipc.json` (while app runs) and `<data_dir>/api.json` (only when a CLI discovery token is created) | **Browser IPC** binds strictly to `127.0.0.1:<ephemeral_port>` with a 256-bit OS-random Bearer token (`0o600` / Windows user DACL), constant-time comparison, symlink check in `jenzo-native-host`, `Origin` / non-loopback `Host` `403` rejection, `4 MiB` body cap, and auth-failure rate limiting (`20` failures / `10 s` -> `429`). **Opt-in Local API** (`localApi.enabled = false` by default) also binds strictly to `127.0.0.1` and stores only lowercase hex `SHA-256` token hashes in `Settings`. |
| **BitTorrent State & Logs** | `<data_dir>/torrent-session/` & `<data_dir>/logs/` | `librqbit` fast-resume JSON metadata (created lazily only when JTM starts). Rolling logs have `Authorization`/`Cookie`/`Bearer`/`jdm_`/`hf_` secrets redacted by `redact_log_line` in Diagnostics Center. |

---

## 2. Outbound Network Activity Matrix

Every network connection JDM can initiate is listed below with its **exact default state** from `Settings::default()` (`crates/jenzo-core/src/settings.rs`) and `app/src-tauri/src/`:

| Feature | Default State | Destination(s) | Data Sent | How to Disable |
| :--- | :--- | :--- | :--- | :--- |
| **Manual & Browser-Captured Downloads** (`jenzo-engine`) | **On user action** (`capture.enabled = true`, `showCaptureDialog = true`) | User-selected URL(s), redirect targets, HLS/DASH segments & key URIs | HTTP/FTP request headers (`User-Agent`, `Range`, `If-Range`, optional `Referer`/`Origin`/forwarded browser cookies; sensitive headers & auth stripped on cross-origin redirects) | Do not start downloads; toggle **Settings › File types & capture › Take over downloads from the browser** (`capture.enabled = false`) |
| **App Update Checks** (`updates.rs`, `UpdateBanner.tsx`) | **Enabled (`general.checkUpdates = true`)** | `https://github.com/Jenzo0/jenzo-download-manager/releases/latest/download/latest.json` (+ release bundle if user confirms update; manual *What's new*/*Get the update* opens GitHub Releases / `jenzo.dev`) | Standard HTTPS `GET` (`5 s` after startup, every `60 min`, on window return after `>= 30 min`, or manual check); zero telemetry or user identifiers | Disable **Settings › General › Check for updates automatically** (`general.checkUpdates = false`) |
| **On-Demand Video Tools** (`yt-dlp`, `ffmpeg`/`ffprobe`, `deno` in `jenzo-video`) | **Auto-check enabled (`video.autoUpdate = true`)** | `github.com/yt-dlp/yt-dlp-nightly-builds` (default `Nightly` channel) or `yt-dlp/yt-dlp`, `github.com/denoland/deno`, `github.com/BtbN/FFmpeg-Builds` (Win/Linux), `ffmpeg.martin-riedl.de` (macOS) | `User-Agent: Jenzo/<version> (jenzo-video)`; resolves latest tag, fetches upstream SHA-256 checksum manifest and missing/outdated binary. Video probing/downloading also contacts the target video site (`video.cookiesFromBrowser` defaults to `""` / none; `video.sponsorblock` defaults to `Off`, and when enabled queries `sponsor.ajay.app` using only a 4-hex-char `SHA-256` video-ID prefix). | Disable **Settings › Video & streams › Keep yt-dlp updated automatically** (`video.autoUpdate = false`), optionally configure local binary paths (`video.ytdlpPath`, `video.ffmpegPath`), and keep `SponsorBlock = Off` |
| **BitTorrent (`JTM` / `librqbit`)** | **Lazy session (`OnceCell` inactive until a torrent is inspected/added or exists in DB)**; within torrent defaults: `torrentEnableDht = true`, `torrentEnableUpnp = true`, `stopSeedingOnComplete = true`, `enable_lsd = true` | Mainline DHT UDP nodes, router UPnP IGD & LAN LSD multicast, trackers in `.torrent`/magnet (plus curated `PUBLIC_TRACKERS` only on explicit **Tracker Booster** click), swarm peers | BitTorrent info-hash, peer ID (`Jenzo/<version>`), announce/exchange metadata (standard BitTorrent protocol; exposes your IP to swarm peers/trackers when active) | Do not add torrents; disable **DHT peer discovery** (`downloads.torrentEnableDht = false`) and **UPnP port forwarding** (`downloads.torrentEnableUpnp = false`) under **Settings › Speed & queues** |
| **AI Model Center** (`huggingface.rs`, `models.rs`) | **On demand only** (zero background calls until AI Models window / CLI `models` / Local API `/api/v1/models/*` is invoked) | `https://huggingface.co` (or `HF_ENDPOINT` / `huggingFace.endpoint`), `https://registry.ollama.ai`, `https://api.github.com` | Search query or model/repo ID; `Authorization: Bearer <hf_token>` sent **only** to the configured Hugging Face hub origin (never forwarded across CDN redirects) | Do not open AI Models window or call model CLI/API commands; leave `huggingFace.token` unset |
| **Automation: RSS/Atom Feeds & Webhooks** (`automation.rs`) | **Disabled / empty (`rssFeeds = []`, `defaultWebhookUrl = ""`, `allowPrivateRss = false`, `allowPrivateWebhooks = false`)** | User-configured public HTTP(S) RSS/Atom feeds (`Jenzo-RSS/<version>`) and HTTPS webhook URLs (`Jenzo-Webhook/<version>`, redirects disabled) | RSS fetches feed URL; webhooks POST sanitized `WebhookPayload` (`event`, `itemId`, `fileName`, `status`, `size`, `category`, `timestampMs` — no URLs, cookies, or secrets) | Leave RSS feeds and webhook URLs empty (default) |
| **Browser Extension** (`extension/`) | **Opt-in install; zero external telemetry** (`data_collection_permissions.required = ["none"]`) | **Loopback only** (`127.0.0.1` via `jenzo-native-host` Native Messaging) | Extension version/browser on `hello`; download URL, filename, MIME, size, referrer, User-Agent, and filtered cookies only when capturing or user-triggered | Uninstall/disable extension, toggle pause in popup, disable capture (`capture.enabled = false`), or set `cookieTransferMode = "off"` / `"allowlist"` |
| **Local HTTP API & MCP** (`api.rs`, `mcp.rs`) | **Disabled (`localApi.enabled = false`, `allowPrivateNetwork = false`)** | Strictly `127.0.0.1:<port>` (and `jdm mcp` over stdio -> `127.0.0.1`) | Sanitized `PublicDownloadItem` DTOs only (no cookies, passwords, or auth headers) | Keep **Settings › Advanced › Enable localhost API** turned off |
| **VirusTotal Hash Check** (`CompleteWindow.tsx`) | **On explicit user click only** | Opens `https://www.virustotal.com/gui/search/<sha256>` in the system browser | Only the local file's `SHA-256` digest in the URL path (never uploads the file) | Do not click the **VirusTotal** button |

---

## 3. Browser Extension Permissions (`<all_urls>`) & Safeguards

Both Chromium and Firefox Manifest V3 builds intentionally declare `host_permissions: ["<all_urls>"]` and `content_scripts` matching `<all_urls>` in [`extension/build.mjs`](extension/build.mjs). This is an explicit architectural decision:

- **Why `<all_urls>` is required:**
  1. Download links frequently originate on any website and redirect across third-party CDN domains (`finalUrl`), requiring `webRequest.onSendHeaders` (`extraHeaders`) / `downloads.onDeterminingFilename` (Chromium) or blocking `webRequest.onHeadersReceived` (Firefox) across arbitrary origins so downloads can be handed off before a Save-As prompt.
  2. The `Alt` (or configurable modifier) click-bypass detector (`content/bypass.ts`) and floating video detection button (`content/video-button.ts`) must run in page frames across arbitrary sites and embedded players.
  3. Batch collection ("Download all links / images / videos") inspects frame DOMs on demand via `scripting.executeScript`.
- **Enforced technical safeguards:**
  1. **Loopback IPC with 256-bit Bearer authentication:** The extension makes zero outbound HTTP requests to any remote server; all messages pass through browser Native Messaging (`dev.jenzo.host`) to `jenzo-native-host`, which authenticates to `http://127.0.0.1:<port>/v1/message` using a 256-bit OS-random Bearer token stored in `ipc.json` (`0o600` / Windows current-user DACL, symlink checks, `Origin`/`Host` `403` guards).
  2. **`SameSite=Strict` cross-site cookie filtering & transfer policy:** [`storeCookiesToAdd`](extension/src/shared/cookies.ts) refuses to forward stored `SameSite=Strict` cookies whenever a download was initiated by a different scheme/host or an unknown initiator. Users can additionally enforce `cookieTransferMode` (`all`, `allowlist` with `cookieAllowedDomains`, or `off`) and `excludedSites` (defaulting to `["*.update.microsoft.com", "*.windowsupdate.com", "accounts.google.com"]`).
  3. **Zero telemetry & automated verification:** Firefox's manifest sets `data_collection_permissions.required: ["none"]`, and [`extension/test/privacy.test.ts`](extension/test/privacy.test.ts) fails the build if manifests request unexpected permissions or if any built extension bundle contains external analytics/telemetry URLs.

---

## 4. Clean-Profile Privacy Verification Protocol

Anyone can independently reproduce JDM's privacy guarantees on a fresh profile:

1. **Create an isolated clean profile:**
   - **Installed/Dev binary:** Point `JENZO_DATA_DIR` to an empty temporary directory (e.g., `mkdir /tmp/jdm-clean && JENZO_DATA_DIR=/tmp/jdm-clean`).
   - **Portable build:** Unzip into an empty directory containing `portable.txt` and ensure `./data/` does not exist yet.
2. **Packet-capture verification (default vs. offline-baseline):**
   - Start a packet capture (`tshark` / Wireshark / `tcpdump`) filtered to outbound non-loopback traffic from the host.
   - **Default settings check:** Launch JDM and leave it idle for 2 minutes. Verify that outbound traffic consists **only** of:
     - GitHub release manifest check (`latest.json`, because `general.checkUpdates = true`), and
     - Video tool release/checksum checks (`yt-dlp`, `deno`, `ffmpeg` if missing from `<data_dir>/tools` and `PATH`, because `video.autoUpdate = true`).
     - Confirm **zero** analytics/telemetry beacons, **zero** BitTorrent DHT/tracker packets, **zero** AI registry requests, and **zero** RSS/webhook traffic.
   - **Zero-network baseline check:** Disable `general.checkUpdates` (`false`) and `video.autoUpdate` (`false`) in **Settings**, restart JDM against the same profile, and confirm **0 non-loopback outbound packets** over a 2-minute idle capture.
3. **Synthetic credential isolation check:**
   - Start a local HTTP server requiring Basic Auth + cookies, queue a download with synthetic credentials (`http_basic_secret_pw_555555`, `sessionid=cookie_super_secret_888888`) and configure synthetic `huggingFace.token` / `proxy.password`.
   - Inspect `<data_dir>/jenzo.db` (and `-wal`), `<data_dir>/logs/*`, exported settings JSON, and exported diagnostics ZIP: confirm **zero** occurrences of any synthetic secret string in plaintext.
4. **Automated privacy invariant suites:**
   ```bash
   cargo test -p jenzo-core
   npm ci --prefix extension && npm run build --prefix extension && npm test --prefix extension
   ```

## Optional companion and local history

JDM stores monthly payload totals for up to 24 months. The manual library scan reads local regular files to calculate SHA-256. The desktop Local API stays on loopback. The separate Node companion can explicitly serve a short-lived HTTPS phone session on a selected private IPv4 address. A paired phone sees file names, sizes, progress and status, and can submit links. See [the companion guide](tools/jenzo/README.md) for permissions, certificate requirements and shutdown.
