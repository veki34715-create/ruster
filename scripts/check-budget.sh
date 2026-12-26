#!/usr/bin/env bash
# Large-library resource budget check (Linux only).
# Builds a 5,000-game folder fixture, imports it into a fresh Ruster engine, then checks:
#   - resident memory stays under the budget
#   - a full state request stays fast with every game in the index
#   - idle CPU stays near zero once the import is done
# Usage: scripts/check-budget.sh [path-to-ruster-binary]
# Override budgets with RUSTER_RSS_BUDGET_MB, RUSTER_STATE_BUDGET_MS, RUSTER_IDLE_CPU_BUDGET.
set -euo pipefail

if [ "$(uname -s)" != "Linux" ]; then
  echo "check-budget.sh only supports Linux (/proc)." >&2
  exit 1
fi

BIN="${1:-target/release/ruster}"
if [ ! -x "$BIN" ]; then
  echo "Ruster binary not found at $BIN. Run: cargo build --release --locked" >&2
  exit 1
fi
BIN="$(cd "$(dirname "$BIN")" && pwd)/$(basename "$BIN")"

GAMES="${RUSTER_BUDGET_GAMES:-5000}"
RSS_BUDGET_MB="${RUSTER_RSS_BUDGET_MB:-24}"
STATE_BUDGET_MS="${RUSTER_STATE_BUDGET_MS:-150}"
IDLE_CPU_BUDGET="${RUSTER_IDLE_CPU_BUDGET:-1.0}"
STATE_SAMPLES="${RUSTER_STATE_SAMPLES:-12}"

ROOT="$(mktemp -d "${TMPDIR:-/tmp}/ruster-budget.XXXXXX")"
PID=""
cleanup() {
  if [ -n "$PID" ] && kill -0 "$PID" 2>/dev/null; then
    kill "$PID" 2>/dev/null || true
    wait "$PID" 2>/dev/null || true
  fi
  rm -rf "$ROOT"
}
trap cleanup EXIT

LIB="$ROOT/library"
mkdir -p "$LIB"
python3 - "$LIB" "$GAMES" <<'PY'
import os, sys
lib, count = sys.argv[1], int(sys.argv[2])
for index in range(count):
    name = f"Budget Game {index:04d}"
    folder = os.path.join(lib, name)
    os.makedirs(folder, exist_ok=True)
    exe = os.path.join(folder, f"Game{index:04d}.sh")
    with open(exe, "w") as handle:
        handle.write("#!/bin/sh\nexit 0\n")
    os.chmod(exe, 0o755)
PY

PORT="$(python3 -c 'import socket; s=socket.socket(); s.bind(("127.0.0.1", 0)); print(s.getsockname()[1]); s.close()')"
mkdir -p "$ROOT/home" "$ROOT/data"
env HOME="$ROOT/home" RUSTER_HOME="$ROOT/data" XDG_CONFIG_HOME="$ROOT/home/.config" \
    XDG_DATA_HOME="$ROOT/home/.local/share" PROGRAMDATA="$ROOT/home/.local/share" \
    "$BIN" --no-window --no-open --port "$PORT" >"$ROOT/engine.log" 2>&1 &
PID=$!

ready=0
for _ in $(seq 1 100); do
  if curl -fsS -o /dev/null "http://127.0.0.1:$PORT/healthz" 2>/dev/null; then
    ready=1
    break
  fi
  if ! kill -0 "$PID" 2>/dev/null; then
    break
  fi
  sleep 0.1
done
if [ "$ready" -ne 1 ]; then
  echo "Ruster did not start. Engine log:" >&2
  cat "$ROOT/engine.log" >&2 || true
  exit 1
fi

IMPORT_SECONDS="$(curl -sS -o "$ROOT/import.json" -w '%{time_total}' -X POST \
  -H 'Content-Type: application/json' \
  --data-binary "$(python3 -c 'import json, sys; print(json.dumps({"path": sys.argv[1]}))' "$LIB")" \
  "http://127.0.0.1:$PORT/api/roots")"
IMPORTED="$(python3 -c 'import json, sys; data = json.load(open(sys.argv[1])); print(len(data.get("games", [])))' "$ROOT/import.json")"
if [ "$IMPORTED" -ne "$GAMES" ]; then
  echo "Import found $IMPORTED games, expected $GAMES. Response:" >&2
  head -c 600 "$ROOT/import.json" >&2 || true
  echo >&2
  exit 1
fi

CLK_TCK="$(getconf CLK_TCK 2>/dev/null || echo 100)"
read_rss_kb() {
  awk '/^VmRSS:/ {print $2; found=1} END {if (!found) print 0}' "/proc/$PID/status"
}
read_cpu_ticks() {
  sed 's/.*) //' "/proc/$PID/stat" | awk '{print $12 + $13}'
}

rss_peak_kb="$(read_rss_kb)"
: >"$ROOT/state-times.txt"
for _ in $(seq 1 "$STATE_SAMPLES"); do
  curl -sS -o /dev/null -w '%{time_total}\n' "http://127.0.0.1:$PORT/api/state" >>"$ROOT/state-times.txt"
  rss="$(read_rss_kb)"
  if [ "$rss" -gt "$rss_peak_kb" ]; then
    rss_peak_kb="$rss"
  fi
done

idle_start="$(date +%s.%N)"
ticks_start="$(read_cpu_ticks)"
sleep 3
idle_end="$(date +%s.%N)"
ticks_end="$(read_cpu_ticks)"
rss_after_idle="$(read_rss_kb)"
if [ "$rss_after_idle" -gt "$rss_peak_kb" ]; then
  rss_peak_kb="$rss_after_idle"
fi

python3 - "$ROOT/state-times.txt" "$rss_peak_kb" "$ticks_start" "$ticks_end" "$idle_start" "$idle_end" \
    "$CLK_TCK" "$IMPORT_SECONDS" "$GAMES" "$RSS_BUDGET_MB" "$STATE_BUDGET_MS" "$IDLE_CPU_BUDGET" <<'PY'
import sys

times_path, rss_kb, t0, t1, i0, i1, clk, import_s, games, rss_budget, state_budget, cpu_budget = sys.argv[1:]
times = [float(line.strip()) * 1000.0 for line in open(times_path) if line.strip()]
rss_mb = int(rss_kb) / 1024.0
import_seconds = float(import_s)
idle_cpu = ((int(t1) - int(t0)) / float(clk)) / (float(i1) - float(i0)) * 100.0
avg_ms = sum(times) / len(times) if times else 0.0
max_ms = max(times) if times else 0.0
state_budget = float(state_budget)
cpu_budget = float(cpu_budget)
rss_budget = float(rss_budget)

print(f"Games indexed: {games}")
print(f"Import time: {import_seconds:.2f} s")
print(f"Peak RSS: {rss_mb:.2f} MB (budget {rss_budget:.0f} MB)")
print(f"State request: avg {avg_ms:.1f} ms, max {max_ms:.1f} ms (budget {state_budget:.0f} ms)")
print(f"Idle CPU: {idle_cpu:.2f} % (budget {cpu_budget:.1f} %)")

breaches = []
if rss_mb > rss_budget:
    breaches.append(f"RSS {rss_mb:.2f} MB is over the {rss_budget:.0f} MB budget")
if max_ms > state_budget:
    breaches.append(f"state request max {max_ms:.1f} ms is over the {state_budget:.0f} ms budget")
if idle_cpu > cpu_budget:
    breaches.append(f"idle CPU {idle_cpu:.2f} % is over the {cpu_budget:.1f} % budget")
for breach in breaches:
    print(f"BUDGET BREACH: {breach}")
sys.exit(1 if breaches else 0)
PY
