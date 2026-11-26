# Jenzo Download Manager (JDM & JTM) — Master Engineering Plan

> **Codename:** JENZO DOWNLOAD SUITE — ULTIMATE ENGINEERING INITIATIVE
> **Product Identity (Preserved 100%):** `Jenzo Download Manager` (`JDM` & `JTM`) · Developer: `Jenzo` · License: `MIT`

## Roadmap Overview

| Phase | Target Release | Focus | Status |
| :--- | :---: | :--- | :---: |
| **Phase 0** | Baseline (`v1.6.1`) | Complete read-only audit, safe dev branch, baseline test suite, living engineering KB | ✅ Complete |
| **Phase 1** | **`v1.7.0`** | Critical security hardening (SEC-01..SEC-06), FFmpeg 2-pass fix, SQLite resilience (DB-01), CI/release supply-chain gates, honest documentation | ✅ Implemented & Verified |
| **Phase 2** | `v1.8.0` | Adaptive connection controller, latency/throughput-ranked smart mirrors, Metalink v3/v4, BLAKE3/SHA-512 checksums, reproducible Benchmark Lab, `[profile.dist]` evaluation | ⏳ Planned |
| **Phase 3** | `v1.9.0` | Expanded AI Model Center (HF + Ollama + GitHub Releases), `jenzo-cli`, versioned scoped localhost API (`127.0.0.1`), Automation Center, safe MCP bridge | ⏳ Planned |
| **Phase 4** | `v2.0.0` | AMOLED theme, Diagnostics Center UI, JTM real peer/file telemetry, Browser Extension store readiness, Winget/Scoop/Homebrew/Linux packaging | ⏳ Planned |

## Architectural Guardrails (What We Do & Do Not Do)
- **Preserve brand & identifiers:** `Jenzo Download Manager`, `JDM`, `JTM`, `Jenzo`, `jenzo.exe`, `jenzo-native-host`, `dev.jenzo.manager`, `dev.jenzo.host`, `jenzo@jenzo.dev`, `.jenzopart`, `jenzo.db`, and Chromium ID `gkjhkpplhodplkeeefopddeaggdlcile` never change.
- **No big-bang UI rewrite:** Preserve the lightweight (~12.5 MB installer, ~20–45 MB idle RAM) Liquid Glass architecture and 11 focused IDM-style windows.
- **Evidence before claims:** Never publish unverified competitor numbers or describe positioned sparse writes as true zero-copy.
- **Deferred until post-v1.9:** Multi-NIC bandwidth aggregation, SFTP/WebDAV, LAN/Mobile remote dashboard (`0.0.0.0`), and sandboxed WASM Plugin SDK.
