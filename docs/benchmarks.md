# Benchmarks & Reproducible Test Methodology

Jenzo's engine (`jenzo-get`, the engine's CLI example — the desktop app and `jdm` CLI use the exact same engine) benchmarked against **aria2c 1.37.0** and **curl** on identical downloads. Every completed file is verified bit-for-bit by `SHA-256` against the server's content.

## Reproduce Locally

- **Windows (multi-trial lab measuring wall-clock time, MB/s, Peak RSS RAM & CPU):**
  ```powershell
  powershell -NoProfile -ExecutionPolicy Bypass -File scripts/benchmark.ps1 -Trials 5 -Quick -CompareDist
  ```
- **Linux / macOS:**
  ```bash
  ARIA2C=/path/to/aria2c bash scripts/bench.sh --internet      # BENCH_ONLY="A B" to pick scenarios
  ```

## Test Methodology
- **Test server (Scenarios A–D):** Local `jenzo-testserver` on `127.0.0.1` serving deterministic content with controlled per-connection throttling, connection caps (`HTTP 503`), and random chunk-drop fault injection.
- **Real-internet test (Scenario E):** Public mirror (`cdimage.debian.org`, 756 MiB ISO) separated strictly from synthetic localhost scenarios.
- **Warm vs. cold & trials:** Multi-trial lab (`scripts/benchmark.ps1`) runs `N = 5` consecutive trials per tool/scenario and reports `p50`, `mean`, `p95`, `min–max`, Peak RSS memory, and `SHA-256` pass rate.
- **Closed-source fairness:** Closed-source tools such as IDM are intentionally omitted from timed tables because they cannot execute inside the same scripted harness. Measurements from a licensed copy are welcome via GitHub Issues.

---

## Multi-Trial Lab Results (`v1.0.0+`, `[profile.dist]` Thin-LTO vs. `[profile.release]`, `N = 5`)

- **Machine:** Windows 11 Pro (`10.0.26300`), Intel Core i5-3470 @ 3.20 GHz (4 logical CPUs), 14.5 GiB RAM
- **Verification:** `45/45` trials bit-for-bit `SHA-256` verified.
- **CI Release Builds:** `.github/workflows/release.yml` ships all release binaries with the `[profile.dist]` optimization flags (`opt-level = 3`, `lto = "thin"`, `codegen-units = 1`).

| Scenario | Tool | Verified | Mean Time | p95 Time | p50 Speed | Mean Speed | p95 Peak RAM |
| :--- | :--- | :---: | :---: | :---: | :---: | :---: | :---: |
| **A · 256 MiB localhost (4 MiB/s per-conn throttle)** | `jenzo-dist-16` (Thin-LTO) | 5/5 | 5.38 s | 5.67 s | **46.4 MiB/s** | 47.8 MiB/s | 29.5 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `jenzo-release-8` | 5/5 | 4.31 s | 5.06 s | 119.3 MiB/s | 120.9 MiB/s | 101.9 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `jenzo-dist-8` (Thin-LTO) | 5/5 | 3.62 s | 3.75 s | **142.2 MiB/s (+19.2%)** | 141.6 MiB/s | 102.1 MiB |
| **B · 512 MiB unthrottled localhost (engine + disk)** | `curl` (1 conn) | 5/5 | 3.46 s | 3.59 s | 147.8 MiB/s | 148.0 MiB/s | 6.1 MiB |
| **C · 128 MiB localhost (max 4 conns, HTTP 503)** | `jenzo-dist-16` | 5/5 | 12.04 s | 15.26 s | **11.5 MiB/s** | 11.1 MiB | 14.9 MiB |
| **D · 128 MiB unstable localhost (2% chunk drop)** | `jenzo-dist-16` | 5/5 | 5.38 s | 8.31 s | **28.9 MiB/s** | 26.0 MiB/s | 26.3 MiB |

---

## High-Core NVMe Comparison (`JDM` vs. `aria2c 1.37.0` & `curl`, 2026-10-15)

**Machine:** Windows 11, 16 logical CPUs, 61 GB RAM, NVMe SSD; internet line ≈ 200 Mbit/s.

| Scenario | Tool | Time | Average | Verified |
|---|---|---|---|---|
| A · 1 GiB, 4 MiB/s per connection | curl | 256.06 s | 4.0 MiB/s | ✔ |
| A · 1 GiB, 4 MiB/s per connection | aria2c -x16 -s16 | 16.79 s | 61.0 MiB/s | ✔ |
| A · 1 GiB, 4 MiB/s per connection | **Jenzo, 16 conns** | 16.82 s | 60.9 MiB/s | ✔ |
| B · 2 GiB, unthrottled localhost | curl | 3.05 s | 671.5 MiB/s | ✔ |
| B · 2 GiB, unthrottled localhost | aria2c -x8 -s8 | 6.33 s | 323.5 MiB/s | ✔ |
| B · 2 GiB, unthrottled localhost | **Jenzo, 8 conns** | 1.99 s | **1029.1 MiB/s** | ✔ |
| C · 256 MiB, server allows 4 connections (503 beyond), 2 MiB/s each | curl | 128.05 s | 2.0 MiB/s | ✔ |
| C · same | aria2c -x16 | 32.11 s | 8.0 MiB/s | ✔ |
| C · same | **Jenzo, 16 conns** | 32.14 s | 8.0 MiB/s (= theoretical max) | ✔ |
| D · 256 MiB, 2 % chance per chunk that a connection drops | aria2c -x16 | — | — | ✘ gave up (exit 1) |
| D · same | **Jenzo, 16 conns** | 6.79 s | 37.7 MiB/s | ✔ completed |
| E · Debian 13.7 netinst ISO, 756 MiB, cdimage.debian.org | curl | 29.17 s | 25.9 MiB/s | ✔ |
| E · same | aria2c -x16 | 30.00 s | 25.2 MiB/s | ✔ |
| E · same | **Jenzo, 16 conns** | 30.07 s | 25.1 MiB/s | ✔ |

## Reading the numbers

* **A — per-connection throttling** (what most CDNs and mirrors do): segmentation is the whole
  game; Jenzo reaches 95 % of the theoretical 64 MiB/s, on par with aria2 and 15× faster than
  a single connection.
* **B — raw efficiency:** with no network bottleneck Jenzo writes 2 GiB in 2.0 s
  (1029 MiB/s): positioned writes into the final file, no assembly copy, large buffers. It is
  3.2× faster than aria2c and 1.5× faster than single-stream curl.
* **C — servers that limit connections:** Jenzo detects the limit (503 on extra
  connections), settles on 4 connections without failing and hits the theoretical maximum.
* **D — very unreliable server** (on average a drop every ~50 chunks per connection): aria2c
  aborts; Jenzo retries every dropped range immediately, keeps all connections busy and
  finishes with a correct file.
* **E — real internet:** all tools saturate the ~200 Mbit/s line; segmentation can't beat the
  line itself. On servers that throttle per connection (scenario A) the difference is 15×.

## In-app measurements (real Jenzo app, Windows)

| Download | Result |
|---|---|
| 64 MiB from a 4 MiB/s-per-connection server via the UI | 29.3 MiB/s average incl. probe and start, SHA-256 ✔ |
| 2 GiB, 16 connections × 1.5 MiB/s, with a live 2 MiB/s limit, pause and resume | 23.4 MiB/s unlimited, 2.0 MiB/s limited, SHA-256 ✔ after pause/resume |
| Browser click (Chromium + extension) → Jenzo "Download File" window | 257 ms, file SHA-256 ✔ |
| YouTube 720p60 (Big Buck Bunny) via the accelerated path | 181 MB, H.264 + AAC + cover + metadata, muxed by ffmpeg ✔ |
| BitTorrent: Debian 13.7 netinst (793 MB) | < 40 s, SHA-256 matches Debian's SHA256SUMS ✔ |
