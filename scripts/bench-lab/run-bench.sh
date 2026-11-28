#!/usr/bin/env bash
# Jenzo Download Manager (JDM) — Multi-Trial Reproducible Benchmark Laboratory (Linux/macOS)
#
# Usage:
#   bash scripts/bench-lab/run-bench.sh [--trials 5] [--quick] [--compare-dist] [--out ../build/bench-lab]
#
# Runs N repeated trials against `jenzo-testserver` with SHA-256 verification on every trial,
# outputting `results.csv`, `results.json`, and `summary.md` with p50/p95/mean statistics.
set -euo pipefail

TRIALS=5
QUICK=0
COMPARE_DIST=0
OUT_DIR=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --trials) TRIALS="$2"; shift 2 ;;
    --quick) QUICK=1; shift ;;
    --compare-dist) COMPARE_DIST=1; shift ;;
    --out) OUT_DIR="$2"; shift 2 ;;
    *) echo "Unknown arg: $1" >&2; exit 2 ;;
  esac
done

SOURCE_ROOT="$(cd "$(dirname "$0")/../.." && pwd)"
JDM_ROOT="$(dirname "$SOURCE_ROOT")"
OUT_DIR="${OUT_DIR:-$JDM_ROOT/build/bench-lab}"
mkdir -p "$OUT_DIR"

TARGET_DIR="${CARGO_TARGET_DIR:-$JDM_ROOT/build/target}"
[[ -d "$TARGET_DIR" ]] || TARGET_DIR="$SOURCE_ROOT/target"

cd "$SOURCE_ROOT"
cargo build --release -p jenzo-testserver --bin jenzo-testserver
cargo build --release -p jenzo-engine --example jenzo-get
if [[ "$COMPARE_DIST" == "1" ]]; then
  cargo build --profile dist -p jenzo-engine --example jenzo-get
fi

SERVER="$TARGET_DIR/release/jenzo-testserver"
JENZO_REL="$TARGET_DIR/release/examples/jenzo-get"
JENZO_DIST="$TARGET_DIR/dist/examples/jenzo-get"
TMP="$(mktemp -d)"
SRV_PID=""
PORT=19200
CSV="$OUT_DIR/results.csv"

cleanup() {
  [[ -n "$SRV_PID" ]] && kill "$SRV_PID" 2>/dev/null || true
  rm -rf "$TMP"
}
trap cleanup EXIT

echo "ScenarioId,ScenarioLabel,Tool,Trial,SizeBytes,ElapsedSec,ThroughputMiB,ExitCode,Verified" > "$CSV"

start_server() {
  if [[ -n "$SRV_PID" ]]; then kill "$SRV_PID" 2>/dev/null || true; wait "$SRV_PID" 2>/dev/null || true; fi
  PORT=$((PORT + 1))
  "$SERVER" --port "$PORT" "$@" >/dev/null 2>&1 &
  SRV_PID=$!
  for _ in $(seq 50); do
    curl -s -o /dev/null "http://127.0.0.1:$PORT/status/200" && return
    sleep 0.1
  done
  echo "jenzo-testserver failed to start" >&2
  exit 1
}

run_trial() {
  local sid="$1" label="$2" tool="$3" trial="$4" url="$5" size="$6" want="$7"
  local dir="$TMP/run-$RANDOM-$trial"
  mkdir -p "$dir"
  local t0 t1 rc=0
  t0="$(python3 -c 'import time; print(time.perf_counter())')"
  case "$tool" in
    curl) curl -sS -L -o "$dir/out.bin" "$url" || rc=$? ;;
    aria2c-16) aria2c -q -x16 -s16 -k1M --file-allocation=none --allow-overwrite=true -d "$dir" -o out.bin "$url" || rc=$? ;;
    aria2c-8) aria2c -q -x8 -s8 -k1M --file-allocation=none --allow-overwrite=true -d "$dir" -o out.bin "$url" || rc=$? ;;
    jenzo-release-16) "$JENZO_REL" "$url" -c 16 -o "$dir" --json >/dev/null || rc=$? ;;
    jenzo-release-8) "$JENZO_REL" "$url" -c 8 -o "$dir" --json >/dev/null || rc=$? ;;
    jenzo-dist-16) "$JENZO_DIST" "$url" -c 16 -o "$dir" --json >/dev/null || rc=$? ;;
    jenzo-dist-8) "$JENZO_DIST" "$url" -c 8 -o "$dir" --json >/dev/null || rc=$? ;;
  esac
  t1="$(python3 -c 'import time; print(time.perf_counter())')"
  local f got verified="False"
  f="$(find "$dir" -maxdepth 1 -type f ! -name '*.jenzopart' ! -name '*.aria2' | head -1)"
  got=""
  if [[ -n "$f" ]]; then
    got="$(sha256sum "$f" | cut -c1-64)"
  fi
  if [[ "$rc" -eq 0 && "$got" == "$want" ]]; then verified="True"; fi
  local secs rate
  secs="$(python3 -c "print(f'{($t1 - $t0):.4f}')")"
  rate="$(python3 -c "s=max($t1-$t0, 1e-6); print(f'{($size/1048576.0)/s:.2f}')")"
  printf '"%s","%s","%s",%d,%d,%s,%s,%d,%s\n' "$sid" "$label" "$tool" "$trial" "$size" "$secs" "$rate" "$rc" "$verified" >> "$CSV"
  rm -rf "$dir"
}

SZ_A=$(( QUICK == 1 ? 256 * 1048576 : 1024 * 1048576 ))
SZ_B=$(( QUICK == 1 ? 512 * 1048576 : 2048 * 1048576 ))
SZ_C=$(( QUICK == 1 ? 128 * 1048576 : 256 * 1048576 ))
SZ_D=$(( QUICK == 1 ? 128 * 1048576 : 256 * 1048576 ))

# Scenario A
start_server --throttle 4M
URL="http://127.0.0.1:$PORT/file/a.bin?size=$SZ_A&seed=101"
WANT="$(curl -s "http://127.0.0.1:$PORT/file/a.bin?size=$SZ_A&seed=101&throttle=0" | sha256sum | cut -c1-64)"
for t in $(seq 1 "$TRIALS"); do
  run_trial A "A · $((SZ_A/1048576)) MiB localhost (4 MiB/s throttle)" jenzo-release-16 "$t" "$URL" "$SZ_A" "$WANT"
  [[ "$COMPARE_DIST" == "1" ]] && run_trial A "A · $((SZ_A/1048576)) MiB localhost (4 MiB/s throttle)" jenzo-dist-16 "$t" "$URL" "$SZ_A" "$WANT"
  command -v aria2c >/dev/null && run_trial A "A · $((SZ_A/1048576)) MiB localhost (4 MiB/s throttle)" aria2c-16 "$t" "$URL" "$SZ_A" "$WANT"
done

# Scenario B
start_server
URL="http://127.0.0.1:$PORT/file/b.bin?size=$SZ_B&seed=202"
WANT="$(curl -s "$URL" | sha256sum | cut -c1-64)"
for t in $(seq 1 "$TRIALS"); do
  run_trial B "B · $((SZ_B/1048576)) MiB unthrottled localhost" jenzo-release-8 "$t" "$URL" "$SZ_B" "$WANT"
  [[ "$COMPARE_DIST" == "1" ]] && run_trial B "B · $((SZ_B/1048576)) MiB unthrottled localhost" jenzo-dist-8 "$t" "$URL" "$SZ_B" "$WANT"
  run_trial B "B · $((SZ_B/1048576)) MiB unthrottled localhost" curl "$t" "$URL" "$SZ_B" "$WANT"
  command -v aria2c >/dev/null && run_trial B "B · $((SZ_B/1048576)) MiB unthrottled localhost" aria2c-8 "$t" "$URL" "$SZ_B" "$WANT"
done

# Scenario C
start_server --throttle 4M --max-conn 4 --limit-mode 503
URL="http://127.0.0.1:$PORT/file/c.bin?size=$SZ_C&seed=303"
WANT="$(curl -s "http://127.0.0.1:$PORT/file/c.bin?size=$SZ_C&seed=303&throttle=0" | sha256sum | cut -c1-64)"
for t in $(seq 1 "$TRIALS"); do
  run_trial C "C · $((SZ_C/1048576)) MiB server max 4 conns (503)" jenzo-release-16 "$t" "$URL" "$SZ_C" "$WANT"
done

# Scenario D
start_server --throttle 4M --drop-prob 0.02
URL="http://127.0.0.1:$PORT/file/d.bin?size=$SZ_D&seed=404"
WANT="$(curl -s "http://127.0.0.1:$PORT/file/d.bin?size=$SZ_D&seed=404&throttle=0&drop_prob=0" | sha256sum | cut -c1-64)"
for t in $(seq 1 "$TRIALS"); do
  run_trial D "D · $((SZ_D/1048576)) MiB unstable server (2% drop)" jenzo-release-16 "$t" "$URL" "$SZ_D" "$WANT"
done

python3 - "$CSV" "$OUT_DIR/results.json" "$OUT_DIR/summary.md" <<'PY'
import csv, json, statistics, sys
from collections import defaultdict

csv_path, json_path, md_path = sys.argv[1:4]
rows = list(csv.DictReader(open(csv_path, encoding="utf-8")))
groups = defaultdict(list)
for r in rows:
    groups[(r["ScenarioId"], r["ScenarioLabel"], r["Tool"])].append(r)

def pct(vals, p):
    if not vals: return 0.0
    s = sorted(vals)
    k = (p / 100.0) * (len(s) - 1)
    lo, hi = int(k), min(int(k) + 1, len(s) - 1)
    return s[lo] + (s[hi] - s[lo]) * (k - lo)

summary = []
lines = [
    "# Jenzo Download Manager — Benchmark Lab Results",
    "",
    "| Scenario | Tool | Verified | Mean Time | p95 Time | p50 Speed | Mean Speed |",
    "| :--- | :--- | :---: | :---: | :---: | :---: | :---: |",
]
for (sid, label, tool), items in sorted(groups.items()):
    ok = [x for x in items if x["Verified"] == "True"]
    speeds = [float(x["ThroughputMiB"]) for x in ok]
    times = [float(x["ElapsedSec"]) for x in ok]
    entry = {
        "scenario_id": sid,
        "scenario_label": label,
        "tool": tool,
        "verified": f"{len(ok)}/{len(items)}",
        "mean_sec": round(statistics.mean(times), 2) if times else 0.0,
        "p95_sec": round(pct(times, 95), 2) if times else 0.0,
        "p50_mib_s": round(pct(speeds, 50), 1) if speeds else 0.0,
        "mean_mib_s": round(statistics.mean(speeds), 1) if speeds else 0.0,
    }
    summary.append(entry)
    lines.append(
        f"| {label} | `{tool}` | {entry['verified']} | {entry['mean_sec']} s | {entry['p95_sec']} s | **{entry['p50_mib_s']} MiB/s** | {entry['mean_mib_s']} MiB/s |"
    )

json.dump({"summary": summary, "trials": rows}, open(json_path, "w", encoding="utf-8"), indent=2)
open(md_path, "w", encoding="utf-8").write("\n".join(lines) + "\n")
print("\n".join(lines))
PY
