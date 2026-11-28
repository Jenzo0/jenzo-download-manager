# Jenzo Download Manager — Reproducible Benchmark Laboratory

Automated, multi-trial (`N >= 5`) benchmark harness verifying **Jenzo Download Manager (`jenzo-engine`)** against local tools (`curl`, `aria2c`) on deterministic workloads served by `jenzo-testserver`.

## Guarantees
1. **Zero fabricated numbers:** Every trial downloads a deterministic payload and verifies its full `SHA-256` digest on disk.
2. **Repeated trials with distribution stats:** Reports `min`, `p50`, `mean`, `p95`, `max`, verification pass rate, and peak working-set RAM rather than cherry-picking a single run.
3. **Profile comparison:** Supports comparing fast local `[profile.release]` against CI Thin-LTO `[profile.dist]` via `-CompareDist` / `--compare-dist`.
4. **Honest labels:** Localhost synthetic tests (`A`–`D`) are separated strictly from real internet transfers (`E`).

## Running on Windows (PowerShell)
```powershell
# Quick 5-trial smoke comparison (release vs dist + curl/aria2c if installed)
powershell -NoProfile -ExecutionPolicy Bypass -File source/scripts/bench-lab/run-bench.ps1 -Trials 5 -Quick -CompareDist

# Full-size suite (1 GiB / 2 GiB workloads)
powershell -NoProfile -ExecutionPolicy Bypass -File source/scripts/bench-lab/run-bench.ps1 -Trials 5 -CompareDist
```

## Running on Linux / macOS
```bash
bash source/scripts/bench-lab/run-bench.sh --trials 5 --compare-dist
```

Outputs are written to `build/bench-lab/` (`results.csv`, `results.json`, `summary.md`).
