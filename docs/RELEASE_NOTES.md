# Jenzo Download Manager (JDM & JTM) v1.0.0

Fast, open-source multi-connection download manager (**JDM**), BitTorrent client (**JTM**), 8K video grabber, AI model hub, and CLI/MCP suite for Windows, Linux, and macOS — built natively in **Rust + Tauri v2 + React 19** by **Jenzo**.

## Highlights in v1.0.0

- **⚡ Adaptive 32-Connection Download Engine:** Dynamic work-stealing segmentation, deterministic throughput-gradient connection scaling, direct positioned sparse disk writes (no 99% merge freeze), EWMA-ranked smart mirrors, Metalink v3/v4 XML import, optional network interface binding, and streaming **BLAKE3 / SHA-512 / SHA-256** verification.
- **🧲 Full BitTorrent & Magnet Client (`JTM`):** Powered by `librqbit` with fast-resume, live peer/swarm telemetry (`live`/`seen`/`connecting`/`TCP`/`uTP`), per-file progress bars and selective downloads, one-click Tracker Booster, configurable listen port, UPnP port forwarding, DHT, and seed ratio/upload controls.
- **🎬 Video, Streams & AI Model Center:** 8K/HDR video downloading (`yt-dlp` + `ffmpeg` + `deno`), video slicing & media conversion tools, plus native AI model downloads from **Hugging Face**, **Ollama Registry**, and **GitHub Releases** with local library scanning and RAM/VRAM fit estimation.
- **🤖 Automation, Local API, `jdm` CLI & Safe MCP:** Routing rules, overnight bandwidth schedules, RSS/Atom auto-downloads (including JTM magnets), SSRF-hardened webhooks, opt-in localhost REST/SSE/OpenAPI 3.1 API with scoped tokens, standalone `jdm` CLI, and safe `jdm mcp` stdio server.
- **🔒 Hardened Security & Resilience:** OS Credential Manager / Keychain / Secret Service + Portable Windows DPAPI vault, cross-origin redirect credential stripping, pure-Rust safe archive extraction (Zip Slip & bomb protection), owner-only IPC ACLs, least-privilege Tauri capabilities, and self-healing SQLite WAL with rotating backups.
- **🎨 Liquid Glass, Dark, Light & True AMOLED UI:** 10 full languages (including Arabic RTL), in-app zero-secret **Diagnostics Center**, Bandwidth Analytics, Night Turbo mode, and Manifest V3 Chromium & Firefox extensions with domain-level cookie privacy controls.

See [CHANGELOG.md](https://github.com/Jenzo0/jenzo-download-manager/blob/main/CHANGELOG.md) for the complete feature breakdown.
