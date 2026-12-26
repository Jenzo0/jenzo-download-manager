<p align="center">
  <img src="assets/brand/png/app-icon-256.png" width="128" alt="Jenzo Download Manager (JDM)">
</p>

<h1 align="center">Jenzo Download Manager (JDM & JTM) — v1.1.0</h1>

<p align="center">
  <b>Open-Source IDM &amp; aria2 Alternative — Ultra-Fast 32-Connection Download Accelerator, BitTorrent Client (JTM), 8K Video Grabber, AI Model Hub (Hugging Face &amp; Ollama), CLI &amp; MCP Server.</b><br>
  Built natively in <b>Rust + Tauri v2 + React 19</b> for <b>Windows, macOS &amp; Linux</b> — Zero Bloat · Zero Ads · Zero Telemetry · Instant Startup.
</p>

<p align="center">
  <a href="https://github.com/Jenzo0/jenzo-download-manager/releases/latest"><img alt="Version 1.1.0" src="https://img.shields.io/badge/release-v1.1.0-7c78ff?style=for-the-badge&logo=github"></a>
  <a href="https://github.com/Jenzo0/jenzo-download-manager/releases"><img alt="GitHub Downloads" src="https://img.shields.io/github/downloads/Jenzo0/jenzo-download-manager/total?style=for-the-badge&color=2fcbe6&logo=github"></a>
  <a href="https://github.com/Jenzo0/jenzo-download-manager/releases/latest"><img alt="Platform" src="https://img.shields.io/badge/platform-Windows%20%7C%20macOS%20%7C%20Linux-00e5ff?style=for-the-badge&logo=windows"></a>
  <a href="Cargo.toml"><img alt="Built with Rust & Tauri" src="https://img.shields.io/badge/engine-Rust%20%2B%20Tauri%20v2-ff6b4a?style=for-the-badge&logo=rust"></a>
  <a href="LICENSE"><img alt="MIT License" src="https://img.shields.io/badge/license-MIT-10b981?style=for-the-badge"></a>
</p>

<p align="center">
  <a href="#-quick-install-1-line"><b>⚡ Quick Install</b></a> ·
  <a href="#-download--installation"><b>⬇ Downloads</b></a> ·
  <a href="#-dual-engine-workspace-jdm--jtm"><b>🚀 JDM & JTM Workspace</b></a> ·
  <a href="#-complete-feature-tour--visual-gallery"><b>📸 Feature Tour</b></a> ·
  <a href="#-speed--performance-benchmarks-jdm-vs-competitors"><b>📊 Benchmarks</b></a> ·
  <a href="#-architecture--why-jdm-is-faster"><b>🧠 Architecture</b></a> ·
  <a href="#-build-from-source"><b>🛠 Build</b></a> ·
  <a href="SECURITY.md"><b>🔒 Security</b></a> ·
  <a href="PRIVACY.md"><b>🛡️ Privacy</b></a> ·
  <a href="#-license"><b>📄 License</b></a>
</p>

<!-- Hero Demo Slot: replace src with docs/screenshots/hero-demo.gif once recorded (see docs/RECORDING_GUIDE.md) -->
<p align="center">
  <a href="docs/RECORDING_GUIDE.md">
    <img src="docs/screenshots/jdm-main-window.png" width="960" alt="Jenzo Download Manager (JDM & JTM) — 32-Connection Work-Stealing Engine, BitTorrent Client & Remote ZIP Inspector">
  </a>
  <br>
  <sub><b>JDM ↔ JTM Morphing Switcher · 32-Connection Dynamic Work-Stealing Lanes · Remote <code>.ZIP</code> Inspector · Zero 99% Stitch Freeze</b></sub>
</p>

---

## ⚡ Quick Install (1-Line)

Prefer package managers? Ready-to-use manifests live in [`packaging/`](packaging/README.md) alongside direct binaries on **[GitHub Releases](https://github.com/Jenzo0/jenzo-download-manager/releases/latest)**:

```powershell
# Windows (Scoop — portable JDM GUI + jdm CLI)
scoop install https://raw.githubusercontent.com/Jenzo0/jenzo-download-manager/main/packaging/scoop/jenzo.json

# Windows (Winget manifest — after winget-pkgs submission)
winget install Jenzo.JenzoDownloadManager
```

```bash
# macOS (Homebrew Cask template)
brew install --cask packaging/homebrew/jenzo-download-manager.rb

# Arch Linux (AUR PKGBUILD)
makepkg -si -p packaging/aur/PKGBUILD
```

> **Direct Installers:** Grab `.exe`, `.msi`, Portable `.zip`, `.dmg` (Apple Silicon / Intel), `.AppImage`, `.deb`, or `.rpm` directly from **[GitHub Releases](https://github.com/Jenzo0/jenzo-download-manager/releases/latest)** — every asset is covered by `SHA256SUMS.txt`.

---

## 🌟 Overview

**Jenzo Download Manager (`JDM`)** is a next-generation, open-source desktop download suite engineered from the ground up in **Rust** (`tokio`, `reqwest`, `rustls`, `librqbit`, `rusqlite`) paired with a GPU-accelerated **Liquid Glass & Neon** interface powered by **Tauri v2** and **React 19**.

Unlike legacy download managers that freeze while stitching multi-gigabyte temporary parts at 99%, or heavyweight Electron/Java clients that consume 600+ MB of RAM in the background, **JDM** writes segments directly into their final disk offsets (NTFS `FSCTL_SET_SPARSE` / Linux `fallocate` + positioned writes) and integrates two dedicated workspaces in a single ~15 MB native binary:

1. **🚀 `JDM` Mode (Direct, Video, Streams & AI Models):** Splits files across up to **32 concurrent HTTP/HTTPS/FTP connections** with **Dynamic Work-Stealing Segmentation**, captures **8K/HDR videos & audio** from 1,800+ sites (`yt-dlp` + `ffmpeg` + `deno`), slices video chapters/time-ranges before downloading, inspects remote `.zip` archives without downloading them, and pulls **GGUF / Safetensors AI models** directly from Hugging Face.
2. **🧲 `JTM` Mode (Jenzo Torrent Manager):** A full-featured BitTorrent & Magnet engine powered by `librqbit` with DHT, Peer Exchange (PEX), selective multi-file downloading with per-file progress bars, a **One-Click Tracker Booster** (injecting 20 curated high-speed public trackers), configurable seed ratio & upload speed limits, and **Watch Live** sequential media playback while downloading.

---

## ⚡ Dual-Engine Workspace: `JDM` ↔ `JTM`

Switch instantaneously between **JDM (Direct & Video Downloads)** and **JTM (BitTorrent & Magnet Engine)** using the morphing pill switcher in the top-left header. Each mode has its own dedicated workspace, toolbar actions, bottom inspector tabs, and dynamic accent theme.

### 1️⃣ `JDM` Mode — 32-Connection Direct, Video & Stream Manager
<p align="center">
  <img src="docs/screenshots/jdm-main-window.png" width="960" alt="JDM Main Window — Direct & Video Downloads with 16 Active Connections">
</p>

### 2️⃣ `JTM` Mode — BitTorrent & Magnet Engine with File Selector & Tracker Booster
<p align="center">
  <img src="docs/screenshots/jtm-torrent-engine.png" width="960" alt="JTM Main Window — BitTorrent Engine with Per-File Progress & Selection">
</p>
<p align="center">
  <img src="docs/screenshots/jtm-trackers-booster.png" width="960" alt="JTM Trackers Inspector & One-Click Tracker Booster">
</p>

---

## 📸 Complete Feature Tour & Visual Gallery

### 🔥 1. Live 16–32 Connection Inspector & 60-Second Speed Telemetry
Every active download can be inspected in real time—either in the bottom pane or in a dedicated floating **Download Details** window—displaying:
- **16–32 Color-Coded Segment Lanes:** Watch individual connections split remaining byte ranges in real time whenever a fast worker finishes early (**Dynamic Work Stealing**).
- **60-Second SVG Speed Sparkline:** Live throughput curve alongside **Now**, **Average**, and **Peak** speed cards.
- **Per-Download Speed Limiter & Always-on-Top Pinning.**

<p align="center">
  <img src="docs/screenshots/details-window.png" width="820" alt="Live 16-Connection Download & 60-Second Speed Sparkline">
</p>

---

### 📊 2. Bandwidth & Speed Analytics Dashboard + Night Turbo Mode
- **Analytics Dashboard:** Track lifetime bandwidth across **JDM (Direct & Video)** and **JTM (BitTorrent)**, inspect your all-time **Peak Speed Record**, view **Bandwidth by Category** progress bars, and jump to your **Largest Downloads**.
- **Night Turbo Mode (`🌙` Toolbar Button):** One click removes all speed caps, maximizes queue concurrency, starts your queue, and automatically puts your PC to sleep once all downloads finish.

<p align="center">
  <img src="docs/screenshots/analytics-dashboard.png" width="920" alt="Bandwidth & Speed Analytics Dashboard">
</p>

---

### 🎬 3. 8K/HDR Video & Audio Grabber + Precision Time-Range / Chapter Slicing
Hover over any video in your browser or paste a link from **YouTube, Vimeo, SoundCloud, Twitch, X/Twitter, TikTok, or 1,800+ sites**:
- **Resolutions & Codecs:** Choose `2160p60 (4K) / 4320p (8K) HDR AV1 / VP9 / H.264` or extract pure audio (`MP3 320 kbps`, `M4A`, `FLAC`, `Opus`).
- **Download "Only a Part" (Time-Range & Chapter Trimmer):** Drag the visual start/end trim handles or click a video chapter to download *only* that exact clip without wasting bandwidth on the full video.
- **Subtitles, Metadata, Thumbnails, Chapters & SponsorBlock:** Automatically muxed into the output container via self-managed `ffmpeg`.

<p align="center">
  <img src="docs/screenshots/video-dialog.png" width="720" alt="Video Downloader with 4K Quality Picker, Chapter Selection & Time Trimmer">
</p>

---

### 🛡️ 4. Download Complete Dialog: `SHA-256` Checksum, `VirusTotal` & Optional Auto-Extract
When a download finishes, JDM presents a sleek glass completion dialog with powerful post-download tools:
- **Streaming `SHA-256` Verification:** Compute the cryptographic `SHA-256` hash of multi-gigabyte files in seconds, copy the digest, or verify it against **[VirusTotal](https://www.virustotal.com)** in one click.
- **Optional Archive Extraction (`.zip`, `.tar.gz`, `.tgz`, `.7z`):** Click **Extract here** on demand, or toggle **Auto-extract archives** directly in the completion dialog (or in **Settings › Downloads**).
- **Drag-and-Drop File Handle (`🤚`):** Drag the finished file straight from the completion dialog into Discord, Telegram, Slack, Premiere Pro, or an email composer.

<p align="center">
  <img src="docs/screenshots/complete-dialog.png" width="620" alt="Download Complete Dialog with SHA-256 Verification, VirusTotal & Archive Extraction">
</p>

---

### 📥 5. Smart Capture Dialog & Remote `.ZIP` Archive Inspector
Before downloading a file, JDM probes the server for exact file size, `Accept-Ranges` resume support, content category, and available disk space:
- **Remote ZIP Preview (HTTP Range Central Directory Reader):** When a link points to a `.zip` file on a server that supports byte ranges, JDM reads the ZIP central directory in a few kilobytes and displays the full file tree *before* you download—allowing you to extract and download **just a single file** from inside a multi-gigabyte remote archive!

<p align="center">
  <img src="docs/screenshots/download-file-dialog.png" width="640" alt="Download File Capture Dialog with Smart Category Routing">
</p>

---

### 🤖 6. Hugging Face AI Model Downloader (`GGUF` & `Safetensors`)
Designed for local LLM enthusiasts using **LM Studio**, **Ollama**, or **llama.cpp**:
- Search any Hugging Face repository (`Qwen/Qwen3-8B-GGUF`, `meta-llama/...`, etc.) or paste a model URL.
- Inspect quantization tiers (`Q4_K_M`, `Q5_K_M`, `Q6_K`, `Q8_0`, `FP16`) with exact file sizes and RAM/VRAM suitability badges.
- Download model shards across up to **32 parallel connections** with automatic `SHA-256` LFS verification and direct routing to your **LM Studio** models folder.

<p align="center">
  <img src="docs/screenshots/ai-models-window.png" width="760" alt="Hugging Face AI Model Downloader with Quantization Picker">
</p>

---

### 🎨 7. Liquid Glass UI, Live Transparency Slider (`20%–100%`) & Glowing Neon Themes
Customize every visual detail in **Settings › Appearance**:
- **3 Surface Themes:** **Dark Obsidian**, **Liquid Glass** (frosted acrylic blur with high-contrast cards), and **Light**.
- **Window Transparency Toggle & Opacity Slider:** Enable or disable window transparency with a live `20%–100%` opacity slider.
- **11 Accent Palettes (6 Studio + 5 Glowing Neon):** Choose from classic studio accents (**JDM**, **Cyan**, **Emerald**, **Amber**, **Rose**, **Graphite**) or high-voltage **Neon Glow** themes (**Neon Cyber**, **Neon Matrix**, **Neon Magenta**, **Neon Violet**, **Neon Solar**), plus an independent **JTM (Torrent) accent** and **Neon hover glow** toggle.

<p align="center">
  <img src="docs/screenshots/settings-appearance.png" width="920" alt="Appearance Settings — Liquid Glass Opacity Slider & Neon Glow Themes">
</p>

---

### 🌐 8. Cross-Browser Integration & One-Click Unpacked Extension Loader
JDM integrates natively with **Google Chrome, Microsoft Edge, Brave, Opera, Vivaldi, Chromium, Mozilla Firefox, and Zen Browser** via a lightweight Rust Native Messaging host (`jenzo-native-host.exe`):
- **One-Click Unpacked Extension Setup:** In **Settings › Browser integration**, click **Copy folder & open Chrome / Edge / Brave / Firefox**—JDM copies the exact unpacked extension path to your clipboard and opens your browser's extension manager (`chrome://extensions`, `edge://extensions`, `brave://extensions`, or `about:debugging`) so you can load it in seconds.
- **Automatic Download Interception & Floating Video Button:** Intercepts browser downloads in `< 250 ms` (hold `Alt` to bypass) and injects a clean quality-picker button on web videos.

<p align="center">
  <img src="docs/screenshots/browser-integration.png" width="920" alt="Browser Integration & One-Click Unpacked Extension Loader">
</p>

---

### ⏰ 9. Queues, Smart Scheduler, Site Grabber, Media Tools & Mini Window
| Capability | Highlights |
| :--- | :--- |
| **Smart Queue Scheduler** | Schedule queues by time of day and day of week, wake the PC from sleep to start downloading, and automatically **Sleep / Hibernate / Shut down / Quit** when the queue completes. |
| **Smart Folder Routing Rules** | Automatically route downloads to custom directories based on **File Size (`> X MB`)** or **Source Domain (`github.com`, `huggingface.co`, etc.)** in **Settings › Categories**. |
| **Site Grabber (Web Crawler)** | Crawl websites up to a configurable link depth to discover and batch-download all matching videos, audio, PDFs, archives, or images. |
| **Built-in Media Tools (`Convert` & `Make Smaller`)** | Convert local videos, audio, and images (`MP4`, `WebM`, `GIF`, `MP3`, `FLAC`, `WAV`, `PNG`, `JPG`, `WebP`) or compress files to fit **Discord (`10 MB`)**, **Email (`25 MB`)**, or **WhatsApp (`64 MB`)**. |
| **Floating Mini Window & Dropzone** | Compact Always-on-Top mini progress list and a 112×112 desktop drop target showing live aggregate download speed. |

<p align="center">
  <img src="docs/screenshots/scheduler.png" width="880" alt="Smart Queue Scheduler">
</p>
<p align="center">
  <img src="docs/screenshots/mini-window.png" width="400" alt="Always-on-Top Mini Window">
</p>

---

## 📊 Speed & Performance Benchmarks (JDM vs. `curl` & `aria2c`)

How does **Jenzo Download Manager (`JDM` & `JTM`)** perform in reproducible scripted tests?

### 1. Direct Download Speed Benchmark (`JDM` vs. `curl` & `aria2c`)
- **High-Core NVMe Run (2026-10-15, Windows 11, 16 logical CPUs, 61 GB RAM, NVMe SSD, ~200 Mbit/s line):** measured via [`scripts/bench.sh`](scripts/bench.sh) — table below.
- **4-Core Thin-LTO Lab Run (`N = 5` trials, Windows 11, Core i5-3470, SATA/HDD):** measured via [`scripts/benchmark.ps1`](scripts/benchmark.ps1) — enabling Thin-LTO (`opt-level = 3`, `lto = "thin"`, shipped in all CI release builds) improved 8-connection unthrottled localhost throughput by **+19.2%** (`119.3 → 142.2 MiB/s` p50, vs. single-stream `curl` `147.8 MiB/s`, Peak Transfer RAM `102.1 MiB` due to the 64 MiB write budget; 15–30 MiB on throttled transfers) and cut `p95` completion time by **25.9%** (`5.06 s → 3.75 s`). Note: this `+19.2%` measures Thin-LTO compiler optimization, not adaptive-scaling A/B delta.
- Every completed file is verified bit-for-bit by `SHA-256` ([full methodology & both tables](docs/benchmarks.md)). Closed-source tools such as IDM are omitted from timed tables because they cannot run inside the same scripted harness.

| Benchmark Scenario | `curl` (1 conn) | `aria2c` (`-x16 -s16` / `-x8 -s8`) | **Jenzo (`JDM` 8–16 conns)** |
| :--- | :---: | :---: | :---: |
| **A · 1 GiB Localhost (throttled to 4 MiB/s per conn)** | `4.0 MiB/s` (256.06 s) | `61.0 MiB/s` (16.79 s) | **⚡ `60.9 MiB/s` (16.82 s, 0 s stitch)** |
| **B · 2 GiB Unthrottled Localhost (disk/engine efficiency)** | `671.5 MiB/s` (3.05 s) | `323.5 MiB/s` (6.33 s) | **🚀 `1,029.1 MiB/s` (1.99 s — Positioned Sparse Writes)** |
| **C · 256 MiB Localhost Capped at 4 Conns (`HTTP 503` beyond 4)** | `2.0 MiB/s` (128.05 s) | `8.0 MiB/s` (32.11 s) | **⚡ `8.0 MiB/s` (32.14 s — Auto-adapts to 4 conns)** |
| **D · 256 MiB Unstable Localhost (2% chunk drop probability)** | — | ✘ Aborted (`exit 1`) | **✅ `37.7 MiB/s` (6.79 s, 100% SHA-256 verified)** |
| **E · 756 MiB Real Internet (`cdimage.debian.org`, 200 Mbit/s line)** | `25.9 MiB/s` (29.17 s) | `25.2 MiB/s` (30.00 s) | **✅ `25.1 MiB/s` (30.07 s — Line-rate saturated)** |

---

### 2. BitTorrent & Architectural Comparison (`JDM / JTM` vs. `IDM`, `FDM`, `qBittorrent`, `JDownloader 2`)

| Metric / Capability | **Jenzo (`JDM` + `JTM`)** | **IDM (Internet Download Manager)** | **qBittorrent** | **Free Download Manager (FDM)** | **JDownloader 2** |
| :--- | :---: | :---: | :---: | :---: | :---: |
| **Core Architecture** | **Rust (`tokio` + `librqbit`) + Tauri v2** | Win32 C++ | C++ (`libtorrent` + Qt) | C++ / Qt | Java (JVM) |
| **License & Cost** | **Free & Open Source (MIT)** | Paid (\$24.95) / Proprietary | Free (GPL) | Free / Proprietary | Free (Adware in some installers) |
| **Memory Footprint** | **Rust core + tray WebView release (15–102 MiB active transfer peak depending on write budget)** | Win32 native | C++ / Qt | C++ / Qt | JVM (heavier baseline) |
| **Installer / Portable Size** | **~12.5 MB Setup / ~17.0 MB Portable** | ~11 MB | ~38 MB | ~45 MB | ~85+ MB |
| **Max Parallel Connections** | **Up to 32 (Dynamic Work-Stealing)** | Up to 32 | N/A (Torrent only) | Up to 10–16 | Up to 20 |
| **Direct Positioned Disk Writes** | **✅ Yes (0 s post-download stitch)** | ❌ No (Merges temp chunks at 99%) | ✅ Yes | ✅ Yes | ✅ Yes |
| **Built-in BitTorrent (`JTM`)** | **✅ Yes (`librqbit` + 1-Click Tracker Booster)** | ❌ **None (No Torrent Support)** | ✅ Yes | ✅ Yes | ❌ No |
| **8K Video & Audio Grabber** | **✅ Yes (1,800+ sites + Time/Chapter Slicer)** | ⚠️ Basic HTTP/HLS only | ❌ None | ⚠️ Basic | ✅ Yes |
| **Remote `.ZIP` File Preview** | **✅ Yes (Download 1 file from remote ZIP)** | ❌ No | ❌ No | ⚠️ Partial | ❌ No |
| **Hugging Face AI Models** | **✅ Native GGUF Picker + LM Studio Routing** | ❌ No | ❌ No | ❌ No | ❌ No |
| **Built-in Media Converter** | **✅ Convert & Shrink (Discord/Email/WhatsApp)** | ❌ No | ❌ No | ❌ No | ❌ No |
| **SHA-256 + VirusTotal Check** | **✅ Built-in 1-Click in Complete Dialog** | ❌ No | ❌ No | ❌ No | ⚠️ Auto-hash only |

---

## 🧠 Architecture & Why JDM is Faster

```mermaid
flowchart LR
    subgraph Browser["Browser (Chrome / Edge / Brave / Firefox)"]
        EXT["JDM MV3 Extension<br/>(< 250ms Intercept + Video Bar)"]
    end
    subgraph Host["Native Bridge"]
        NH["jenzo-native-host<br/>(Rust Stdio ↔ Local IPC)"]
    end
    subgraph Core["Jenzo Core (Rust + Tokio Async Runtime)"]
        MGR["Download & Queue Manager<br/>(SQLite WAL + Smart Routing)"]
        HTTP["jenzo-engine<br/>(32-Conn Work-Stealing HTTP/HLS/FTP)"]
        VID["jenzo-video<br/>(yt-dlp + ffmpeg + Time Slicer)"]
        TOR["jenzo-torrent (JTM)<br/>(librqbit + DHT/PEX + Tracker Booster)"]
    end
    subgraph Storage["Direct Positioned Disk I/O"]
        DISK["Direct Offset File Writer<br/>(Sparse NTFS / fallocate — 0s Stitch)"]
    end

    EXT --> NH --> MGR
    MGR --> HTTP --> DISK
    MGR --> VID --> DISK
    MGR --> TOR --> DISK
```

1. **Dynamic Work-Stealing Segmentation (`jenzo-engine`):**
   Traditional downloaders divide a file into $N$ static chunks at the start; if one TCP socket hits a congested route, the entire download waits on that single slow tail. In **JDM**, the moment any worker finishes its segment, it inspects all active workers, finds the largest remaining byte range, and **steals the second half of it** via a new `Range: bytes=start-end` request—keeping all 32 connections saturated until the very last millisecond.
2. **Direct Positioned Disk Writes (No 99% Freeze):**
   Legacy managers download each connection into a separate temporary file on disk and then copy/append gigabytes of data together at 99%, freezing disk I/O on large archives. **JDM** pre-allocates the target `.jenzopart` file (using NTFS sparse allocation / Linux `fallocate`) and writes each worker's buffer directly to its exact byte offset (`seek_write` / `write_all_at`), renaming the file in `< 1 ms` upon completion.
3. **Adaptive Per-Host Backoff & `If-Range` Crash Safety:**
   If a server returns `429 Too Many Requests` or `503 Service Unavailable` when opening extra connections, JDM gracefully scales back the connection count for that host without failing the download. Progress metadata is checkpointed to SQLite WAL only *after* file buffers are flushed to disk, and resumes are validated with `ETag` / `Last-Modified` (`If-Range`).
4. **High-Velocity Rust BitTorrent (`jenzo-torrent` / `JTM`):**
   Built on `librqbit` inside the same async `tokio` runtime, **JTM** combines DHT, Peer Exchange (PEX), and uTP/TCP multiplexing with a curated **One-Click Tracker Booster** that injects 20 high-uptime public UDP/HTTP trackers—accelerating peer discovery within seconds.

---

## ✨ Highlights in `v1.1.0`

- Retry failed SQLite saves, serialize download starts and disregard stale job results. Rebuild the window state after missed events.
- Report failed scans and installer launch errors. Limit antivirus concurrency and runtime. Keep detected files under a random quarantine name when the filesystem permits.
- Verify HTTP replacement links against saved transfer metadata. Check completed files for missing entries, size mismatches and SHA-256 duplicates.
- Add model memory hints, opt-in queue prioritization, monthly payload alerts, interface limits and low-resource mode. Use the existing search field for commands.
- Add optional Node tools for encrypted exports, scoped workflows, one-device HTTPS pairing and QR image input.

### Use the new features

Press **Ctrl+K**, type a command beginning with `>`, press Enter and pick a result from the existing menu. Regular searches continue to filter downloads.

| Search input | Action |
|---|---|
| `>connection`, `>scheduler`, `>browser` | Open a settings section or run the guided integration check. A partial word such as `>connection` works. |
| `>check download` | Scan completed regular files and stored HTTP checkpoints. Files are read locally. Directories are skipped. Large libraries may take time. |
| `>recovery` | Show failed items in the current workspace. Pause before using Refresh download address. Size, range and available validators must match for HTTP checkpoints. |
| `>monthly`, `>quota 100` | Show up to 24 local calendar months or notify when payload reaches 100 GiB. Use `>quota 0` to disable alerts. Counts exclude protocol overhead and are estimates, not ISP billing records. |
| `>profile 2048` | Save a 2 MiB/s limit for the interface selected in Connection. Choose an interface first. A bandwidth schedule takes precedence. A value of 0 allows unlimited bandwidth. |
| `>low resource` | Toggle 1 Hz updates and cap new HTTP transfers at four connections. |
| `>smart priority` | Prefer smaller remaining transfers. Waiting items older than 30 minutes get priority in queue order. |
| `>` followed by part of a filename | Open details for a matching item. |

In the model window, hover over a variant or selection size to see local memory estimates at 2K and 8K context. These use file size, runtime overhead and an assumed 128 KiB/token cache. Hardware reporting depends on OS support and GPU tools. The estimate does not guarantee a fit.

The local CLI adds `jdm usage` (read scope) and `jdm library` (admin scope). See the [companion guide](tools/jenzo/README.md) for encrypted backup and restoration of exported JSON, workflows, the Node SDK, phone pairing and QR import. These require Node.js 22+ and explicit setup. LAN operation requires a trusted certificate.

Exported URLs omit credentials, query strings and fragments. Keep original links separately for services requiring signed addresses. API consumers should use item IDs. Review diagnostic files before sharing. A quarantine rename leaves the file on disk and does not provide OS-level isolation.

See [CHANGELOG.md](CHANGELOG.md) for the complete feature list.

---

## ⬇ Download & Installation

Find published packages on the **[GitHub Releases page](https://github.com/Jenzo0/jenzo-download-manager/releases/latest)** — this repository contains **source code only**.
Windows, Linux and macOS packages are built automatically by [GitHub Actions](.github/workflows/release.yml) from this exact source.

| Platform | Package (`v1.1.0`) | Notes |
| :--- | :--- | :--- |
| 🪟 **Windows 10/11 (`x64`)** | `Jenzo.Download.Manager_1.1.0_x64-setup.exe` | **Recommended.** NSIS installer — registers the native browser host, shortcuts and uninstaller. |
| 🪟 **Windows (`x64`)** | `Jenzo.Download.Manager_1.1.0_x64_en-US.msi` | MSI package for managed / enterprise deployment. |
| 🪟 **Windows Portable (`x64`)** | `Jenzo-1.1.0-windows-x64-portable.zip` | **No install** — unzip and run `jenzo.exe` (includes `jdm.exe` CLI & extensions; settings stay in `./data`). |
| 🐧 **Linux (`x86_64`)** | `Jenzo.Download.Manager_1.1.0_amd64.AppImage` | Runs on most distributions: `chmod +x` and launch. |
| 🐧 **Debian / Ubuntu / Mint** | `Jenzo.Download.Manager_1.1.0_amd64.deb` | `sudo apt install ./Jenzo*.deb` (pulls in `ffmpeg`). |
| 🐧 **Fedora / openSUSE / RHEL** | `Jenzo.Download.Manager-1.1.0-1.x86_64.rpm` | `sudo dnf install ./Jenzo*.rpm` |
| 🍎 **macOS 11+ Apple Silicon (M1–M4)** | `Jenzo.Download.Manager_1.1.0_aarch64.dmg` | Drag to *Applications*. The browser extension is inside the DMG. |
| 🍎 **macOS 11+ Intel** | `Jenzo.Download.Manager_1.1.0_x64.dmg` | Same as above, for Intel Macs. |
| 🌐 **Chromium extension** | `jenzo-chromium.zip` | Chrome, Edge, Brave, Opera, Vivaldi, Chromium (Manifest V3). |
| 🦊 **Firefox extension** | `jenzo-firefox.zip` | Firefox & Zen Browser. |
| 📋 **Supply-Chain SBOM & Provenance** | `jenzo-sbom.cdx.json` + `jenzo-sbom-<platform>.cdx.json` | Repo-wide & per-platform CycloneDX JSON SBOMs + SLSA build provenance (`gh attestation verify`) + `SHA256SUMS.txt`. |

Verify any downloaded installer against `SHA256SUMS.txt` on the release page:

```powershell
# Windows (PowerShell)
Get-FileHash .\Jenzo.Download.Manager_*_x64-setup.exe -Algorithm SHA256
```

```bash
# macOS / Linux
shasum -a 256 -c SHA256SUMS.txt --ignore-missing
```

> [!NOTE]
> **Unsigned Open-Source Builds (SmartScreen & Gatekeeper):** Because JDM is free, community-funded open-source software without a paid EV Authenticode or Apple Developer ID certificate, every binary is built transparently from source by GitHub Actions and verified via `SHA256SUMS.txt`.
> - **Windows SmartScreen:** Click **More info → Run anyway** on first launch after verifying the SHA-256 checksum.
> - **macOS Gatekeeper:** The app is ad-hoc signed (not notarized). On first launch, right-click the app → **Open**, or run `xattr -dr com.apple.quarantine "/Applications/Jenzo Download Manager.app"`.

### Installing the Browser Extension in 3 Clicks
1. Open **Jenzo Download Manager (`JDM`)** and go to **Settings (`Ctrl + ,`) → Browser integration**.
2. Under **Load unpacked extension**, click **Copy folder & open Chrome** (or **Edge / Brave / Firefox**).
3. Enable **Developer mode** in the top-right of the browser extensions page, click **Load unpacked**, press `Ctrl + V` in the folder bar, and click **Select Folder**.

---

## 🛠 Build from Source

### Prerequisites
- **Rust** stable toolchain (`1.89+`, Edition 2024) and **Node.js** `20+` (CI uses Node `24`) with `npm`
- **Windows:** Visual Studio C++ Build Tools (MSVC) + WebView2 Runtime
- **Linux:** `libwebkit2gtk-4.1-dev libayatana-appindicator3-dev librsvg2-dev patchelf libxdo-dev`
- **macOS:** Xcode Command Line Tools (`xcode-select --install`)

### Build
```bash
# 1. Install dependencies
npm ci --prefix app
npm ci --prefix extension

# 2. Build the Chromium & Firefox extensions (bundled into the app)
npm run build --prefix extension

# 3. Build the native-messaging sidecar for this machine
node scripts/build-sidecar.mjs

# 4. Build the desktop app + installers for the current OS
cd app
npx tauri build
```

Installers are written to `target/release/bundle/` (or `../build/target/...` with the default `.cargo/config.toml`).
On Windows, `pwsh scripts/make-portable.ps1` packs the portable ZIP. See [BUILD.md](BUILD.md) for details.

### Automated Releases (GitHub Actions)
Branches matching `build/v*` run unsigned package builds without publishing a release. After an official release, synchronize the packaging manifests using `node scripts/update-packaging.mjs --tag v1.1.0` and the published checksums.

Pushing a tag such as `v1.1.0` runs [`release.yml`](.github/workflows/release.yml), which builds Windows, Linux,
macOS (Apple Silicon + Intel) and both extensions, then uploads everything with checksums to the release.
A single platform can be rebuilt from **Actions → Release builds → Run workflow**.

### Repository Structure
```text
jenzo-download-manager/
├── Cargo.toml                   # Rust workspace root
├── CHANGELOG.md                 # Version history
├── app/                         # React + TypeScript UI & Tauri v2 shell (src-tauri/)
├── crates/
│   ├── jenzo-engine/            # Multi-connection work-stealing HTTP/HTTPS/FTP/HLS/DASH engine
│   ├── jenzo-core/              # SQLite WAL persistence, queues, scheduler, site grabber, HF models, IPC
│   ├── jenzo-video/             # yt-dlp / ffmpeg provisioning, video probing, time-slicing & media tools
│   ├── jenzo-torrent/           # BitTorrent & magnet client (librqbit), file selection & tracker booster (JTM)
│   ├── jenzo-native-host/       # Native-messaging relay & browser registration
│   └── jenzo-testserver/        # Deterministic HTTP test & benchmark server
├── extension/                   # Manifest V3 browser extension (Chromium & Firefox)
├── packaging/                   # Windows (NSIS/WiX), Linux (deb/rpm/desktop) and macOS packaging files
├── scripts/                     # Sidecar, portable and release helper scripts
├── docs/                        # Screenshots, benchmarks and guides
└── .github/workflows/           # CI and multi-platform release builds
```

---

## 🔒 Security & Privacy

- **Security Policy & Threat Model:** [SECURITY.md](SECURITY.md) — covers credential isolation (`OS Keyring` / Windows DPAPI / `JDMV1` vault), engine-layer SSRF & DNS-rebinding defenses, safe archive extraction, hardened local IPC, external tool SHA-256 verification, CycloneDX SBOMs, and SLSA build provenance.
- **Privacy Transparency & Network Matrix:** [PRIVACY.md](PRIVACY.md) — documents every local-only store, every default-enabled and opt-in outbound connection (including how to disable each one), why the browser extension requires `<all_urls>` (and its safeguards), and a reproducible Clean-Profile Privacy Verification Protocol.

---

## 📄 License

Released under the **[MIT License](LICENSE)**. Copyright © 2026 **Jenzo**.
