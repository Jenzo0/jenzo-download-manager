# Testing Strategy & Benchmark Ledger

## Automated Test Layers

| Layer | Command (from `source/`) | Coverage |
| :--- | :--- | :--- |
| **Rust Unit & Integration** | `cargo test --workspace --exclude jenzo-app` | 374 passing tests: Download engine (HTTP/FTP/HLS/DASH, engine-layer `SsrfPolicy` & `SsrfGuardResolver` redirect/DNS-rebinding defense, adaptive slow-start/AIMD controller, EWMA smart mirrors, Metalink v3/v4, BLAKE3/SHA-512/SHA-256/SHA-1/MD5, writer I/O telemetry, optional local IP binding, work-stealing, resume, auth, cross-origin cookie/auth stripping), Core manager, DB migrations & corruption recovery, SecretStore & Windows DPAPI/ACL, Ollama/AI model SSRF checks, pure-Rust safe archive extraction, IPC boundary & rate limiting, Native Host relay, `jdm` CLI & `jdm mcp` stdio JSON-RPC integration, Video probing/planning/shrink, Torrent offline session & layout. |
| **Rust Static Analysis** | `cargo clippy --workspace --all-targets -- -D warnings` & `cargo fmt --all -- --check` | Strict zero-warning lint gate including Tauri shell (`jenzo-app`). |
| **Frontend (React 19)** | `npm run typecheck --prefix app && npm test --prefix app` | TypeScript strict checks + Vitest unit suite (61 tests across 11 files: EN/AR RTL & untranslated-value guard, store, UI logic, media, layers, version, update schedule). |
| **Browser Extension (MV3)** | `npm run typecheck --prefix extension && npm test --prefix extension` | TypeScript strict checks + Vitest unit suite (58 tests across 7 files: capture cookies, correlator, media sniffer, native bridge, rules, variants). |
| **Extension Browser E2E (CI & Release Gate)** | `npm run e2e --prefix extension` | Real Playwright Chromium + unpacked MV3 extension + real `jenzo-native-host` + `mock-app.mjs`: auto-launch on first capture (`JENZO_APP_PATH` stub), `hello`, link capture + zero duplicate download, Alt+click bypass, `SameSite=Strict` cookie guard, video button (`mp4`/HLS/`probeVideo`), synthetic-click defense, batch collection, popup states, and fail-open (`app_unreachable`). Runs in `ci.yml` (`extension-e2e`) and gates `release.yml` (`verify-extension-e2e`) on `windows-latest`. |
| **Supply Chain (CI)** | `cargo deny check` & `npm audit --omit=dev --audit-level=high` | License compliance, CVE advisories, source registry pinning. |

## Browser Integration E2E vs. Real-App / Installer Smoke Tests

Browser integration verification is intentionally split into two tiers:

1. **Deterministic Mock CI E2E (`extension/e2e/run.mjs`, `npm run e2e --prefix extension`):**
   - Runs automatically on `windows-latest` in both `ci.yml` (`extension-e2e`) and `release.yml` (`verify-extension-e2e`, blocking `build` and `publish`).
   - Exercises real Chromium + the built unpacked extension + the real compiled `jenzo-native-host` binary against `extension/e2e/site.mjs` and `extension/e2e/mock-app.mjs`.
   - Step `(0)` verifies **auto-launch on first capture** without a pre-started app: `ipc.json` does not exist, `hello` (`noLaunch: true`) leaves the app closed, clicking `#zip` causes `jenzo-native-host` to execute the `JENZO_APP_PATH` stub with `--background`, `ipc.json` is written, the download is handed off, and the browser download is cancelled/erased with zero files left in `dlDir`.
2. **Real-App & Installer Smoke (`extension/e2e/smoke-real-app.mjs`, `npm run e2e:real --prefix extension`):**
   - Separated from fast headless CI so release engineers can verify an actual built or installed desktop binary (`jenzo.exe` from NSIS/MSI/portable or `target/release/jenzo.exe`) + `jenzo-native-host` across **Chromium** and **Firefox** in an isolated temporary `JENZO_DATA_DIR` and browser profile (restoring Windows `HKCU\Software\*\NativeMessagingHosts\dev.jenzo.host` keys on exit).
   - Run `npm run e2e:real --prefix extension -- --help` for full CLI flags (`--app`, `--host`, `--browser chromium|firefox`, `--headed`, `--keep-temp`). Quit any already-running Jenzo desktop instance before running `e2e:real` so `tauri-plugin-single-instance` allows the isolated test instance to bind `ipc.json` in the temporary `JENZO_DATA_DIR`.
   - For full WebView2 capture-dialog + engine SHA-256 download completion against `jenzo-testserver`, use `node extension/e2e/real-app.mjs` (Windows CDP); on Linux, use `bash scripts/linux-smoke.sh`.

### Pre-Release Browser Smoke Matrix (Windows Chromium & Firefox)

| Scenario | Chromium (`--browser chromium`) | Firefox (`--browser firefox`) | Expected Result |
| :--- | :--- | :--- | :--- |
| **Launch on first capture** | Unpacked `build/chromium` + `HKCU\Software\Chromium\NativeMessagingHosts\dev.jenzo.host` | Temporary add-on `build/firefox` (`jenzo@jenzo.dev`) via RDP + `HKCU\Software\Mozilla\NativeMessagingHosts\dev.jenzo.host` | `ipc.json` absent initially; clicking `#zip` spawns real `jenzo.exe --background` via `jenzo-native-host`, creates `ipc.json`, `/v1/health` returns `200`, handoff succeeds. |
| **Normal queue handoff** | Click `#sel-link` with real `jenzo.exe` already running | Click `#sel-link` with real `jenzo.exe` already running | Request relayed to existing `ipc.json` PID without relaunch; popup reports `Connected` (Chromium). |
| **Fail-open when host absent** | Unregister host (`hostExe unregister`) in fresh browser context, click `#zip` | Unregister host (`hostExe unregister`) in fresh Firefox profile, click `#zip` | Extension detects `host_missing` / disconnect and lets the browser complete `test.zip` locally. |
| **Zero duplicate download** | Inspect Playwright Chromium `dlDir` after captured handoffs | Inspect Firefox profile `dlDir` after captured handoffs | Browser download is cancelled/erased; `dlDir` contains `0` files on every captured handoff. |

## Benchmark Honesty Standard
- Verified numbers live in [`docs/benchmarks.md`](../benchmarks.md) and are reproduced with `scripts/benchmark.ps1` (Windows) or `scripts/bench.sh` (Linux/macOS).
- Localhost synthetic scenarios (`A–D` via `jenzo-testserver`) are strictly separated from real-internet runs (`E`).
- Closed-source tools without scripted harness parity (e.g., IDM) are not given estimated throughput figures.
- Disk I/O is accurately described as **Direct Positioned Sparse Writes** (`seek_write` / `write_all_at` + `FSCTL_SET_SPARSE` / `fallocate`), never misrepresented as kernel zero-copy (`splice`/`sendfile`).
- Multi-trial automated Benchmark Lab lives in [`scripts/bench-lab/`](../../scripts/bench-lab/README.md) (`run-bench.ps1` for Windows, `run-bench.sh` for Linux/macOS), outputting raw CSV, raw JSON, and statistical Markdown (`min`, `p50`, `mean`, `p95`, `max`, peak RAM, SHA-256 verification rate).

## Recorded `v1.0.0` Benchmark Lab Run (`N = 5` Trials, Quick Profile)

- **Timestamp (UTC):** `2026-11-27T00:44:23Z`
- **Hardware:** Windows 11 Pro (`10.0.26300`), Intel Core i5-3470 @ 3.20 GHz (4 logical CPUs), 14.5 GiB RAM
- **Command:** `powershell -NoProfile -ExecutionPolicy Bypass -File scripts/bench-lab/run-bench.ps1 -Trials 5 -Quick -CompareDist`
- **Verification:** `45/45` trials verified bit-for-bit via `SHA-256`.

| Scenario | Tool | Verified | Mean Time | p95 Time | p50 Speed | Mean Speed | Min–Max Speed | p95 Peak RAM |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: | :---: |
| **A · 256 MiB localhost (4 MiB/s per-conn throttle)** | `jenzo-release-16` | 5/5 | 5.65 s | 5.81 s | **45.6 MiB/s** | 45.3 MiB/s | 43.9 – 46.2 MiB/s | 29.1 MiB |
| **A · 256 MiB localhost (4 MiB/s per-conn throttle)** | `jenzo-dist-16` | 5/5 | 5.38 s | 5.67 s | **46.4 MiB/s** | 47.8 MiB/s | 45.0 – 55.5 MiB/s | 29.5 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `jenzo-release-8` | 5/5 | 4.31 s | 5.06 s | **119.3 MiB/s** | 120.9 MiB/s | 99.4 – 145.6 MiB/s | 101.9 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `jenzo-dist-8` (Thin-LTO) | 5/5 | 3.62 s | 3.75 s | **142.2 MiB/s** | 141.6 MiB/s | 136.3 – 147.7 MiB/s | 102.1 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `curl` (1 conn) | 5/5 | 3.46 s | 3.59 s | **147.8 MiB/s** | 148.0 MiB/s | 141.5 – 151.8 MiB/s | 6.1 MiB |
| **C · 128 MiB localhost (max 4 conns, HTTP 503)** | `jenzo-release-16` | 5/5 | 11.63 s | 14.85 s | **11.4 MiB/s** | 11.4 MiB/s | 8.2 – 14.9 MiB/s | 15.4 MiB |
| **C · 128 MiB localhost (max 4 conns, HTTP 503)** | `jenzo-dist-16` | 5/5 | 12.04 s | 15.26 s | **11.5 MiB/s** | 11.1 MiB/s | 8.2 – 14.8 MiB/s | 14.9 MiB |
| **D · 128 MiB unstable localhost (2% chunk drop)** | `jenzo-release-16` | 5/5 | 4.87 s | 6.23 s | **26.8 MiB/s** | 27.4 MiB/s | 19.7 – 36.9 MiB/s | 26.0 MiB |
| **D · 128 MiB unstable localhost (2% chunk drop)** | `jenzo-dist-16` | 5/5 | 5.38 s | 8.31 s | **28.9 MiB/s** | 26.0 MiB/s | 14.0 – 31.6 MiB/s | 26.3 MiB |

**Key Evidence:** Enabling `[profile.dist]` (Thin-LTO + `opt-level = 3` + `codegen-units = 1`) improved unthrottled 8-connection throughput on this 4-core Windows machine by **+19.2%** (`119.3 → 142.2 MiB/s` p50) and cut `p95` completion time by **25.9%** (`5.06 s → 3.75 s`) while preserving sub-minute incremental `[profile.release]` builds for local development.
