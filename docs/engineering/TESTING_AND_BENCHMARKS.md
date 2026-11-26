# Testing Strategy & Benchmark Ledger

## Automated Test Layers

| Layer | Command (from `source/`) | Coverage |
| :--- | :--- | :--- |
| **Rust Unit & Integration** | `cargo test --workspace --exclude jenzo-app` | Download engine (HTTP/FTP/HLS/DASH, work-stealing, resume, auth, cross-origin cookie/auth stripping), Core manager, DB migrations & corruption recovery, SecretStore & Windows DPAPI/ACL, pure-Rust safe archive extraction (Zip Slip, symlinks, ZIP bombs), IPC boundary & rate limiting, Native Host relay, Video probing/planning/shrink, Torrent layout. |
| **Rust Static Analysis** | `cargo clippy --workspace --all-targets -- -D warnings` & `cargo fmt --all -- --check` | Strict zero-warning lint gate including Tauri shell (`jenzo-app`). |
| **Frontend (React 19)** | `npm run typecheck --prefix app && npm test --prefix app` | TypeScript strict checks + Vitest unit suite (73 tests: i18n RTL/plurals, store, UI logic, media, layers, version, update schedule). |
| **Browser Extension (MV3)** | `npm run typecheck --prefix extension && npm test --prefix extension` | TypeScript strict checks + Vitest unit suite (57 tests: capture cookies, correlator, media sniffer, native bridge, rules, variants). |
| **Supply Chain (CI)** | `cargo deny check` & `npm audit --omit=dev --audit-level=high` | License compliance, CVE advisories, source registry pinning. |

## Benchmark Honesty Standard
- Verified numbers live in [`source/docs/benchmarks.md`](../benchmarks.md) and are reproduced with `scripts/bench.sh`.
- Localhost synthetic scenarios (`A–D` via `jenzo-testserver`) are strictly separated from real-internet runs (`E`).
- Closed-source tools without scripted harness parity (e.g., IDM) are not given estimated throughput figures.
- Disk I/O is accurately described as **Direct Positioned Sparse Writes** (`seek_write` / `write_all_at` + `FSCTL_SET_SPARSE` / `fallocate`), never misrepresented as kernel zero-copy (`splice`/`sendfile`).
- Phase 2 (`v1.8.0`) will add a multi-trial automated Benchmark Lab (`N >= 5`, p50/p95/mean, CPU/RAM/disk telemetry) comparing `[profile.release]` vs `[profile.dist]` and competing open-source CLI/GUI managers under identical hardware conditions.
