#!/usr/bin/env bash
# Measure idle RSS and CPU of a running Ruster process (Linux only).
# Usage: scripts/check-idle.sh [PID]
# Default PID: newest running target/release/ruster process.
set -euo pipefail

if [ "$(uname -s)" != "Linux" ]; then
  echo "check-idle.sh only supports Linux (/proc)." >&2
  exit 1
fi

find_newest_ruster() {
  local newest_pid="" newest_start=0 pid exe start
  for proc in /proc/[0-9]*; do
    pid="${proc#/proc/}"
    [ -r "$proc/stat" ] || continue
    exe="$(readlink "$proc/exe" 2>/dev/null || true)"
    case "$exe" in
      */target/release/ruster)
        if [ -r "$proc/cmdline" ]; then
          start="$(sed 's/.*) //' "$proc/stat" 2>/dev/null | awk '{print $20}')"
          start="${start:-0}"
          if [ -z "$newest_pid" ] || [ "$start" -ge "$newest_start" ]; then
            newest_pid="$pid"
            newest_start="$start"
          fi
        fi
        ;;
    esac
  done
  echo "$newest_pid"
}

PID="${1:-}"
if [ -z "$PID" ]; then
  PID="$(find_newest_ruster)"
  if [ -z "$PID" ]; then
    echo "No running target/release/ruster process found. Pass a PID explicitly." >&2
    exit 1
  fi
fi

if [ ! -r "/proc/$PID/status" ] || [ ! -r "/proc/$PID/stat" ]; then
  echo "Process $PID not found or not readable." >&2
  exit 1
fi

CLK_TCK="$(getconf CLK_TCK 2>/dev/null || echo 100)"

read_rss_kb() {
  awk '/^VmRSS:/ {print $2; found=1} END {if (!found) print 0}' "/proc/$PID/status"
}

read_cpu_ticks() {
  sed 's/.*) //' "/proc/$PID/stat" | awk '{print $12 + $13}'
}

now_ns() {
  date +%s.%N
}

SAMPLE_COUNT=3
SLEEP_SECONDS=2.5

start_time="$(now_ns)"
rss_total=0
rss_peak=0
prev_ticks=""
first_ticks=""
last_ticks=""
samples=0

for ((i = 0; i < SAMPLE_COUNT; i++)); do
  if [ ! -r "/proc/$PID/status" ]; then
    echo "Process $PID exited during sampling." >&2
    exit 1
  fi
  rss="$(read_rss_kb)"
  ticks="$(read_cpu_ticks)"
  rss_total=$((rss_total + rss))
  if [ "$rss" -gt "$rss_peak" ]; then
    rss_peak="$rss"
  fi
  if [ -z "$first_ticks" ]; then
    first_ticks="$ticks"
  fi
  last_ticks="$ticks"
  prev_ticks="$ticks"
  samples=$((samples + 1))
  if [ "$i" -lt $((SAMPLE_COUNT - 1)) ]; then
    sleep "$SLEEP_SECONDS"
  fi
done

end_time="$(now_ns)"

awk -v pid="$PID" -v samples="$samples" -v rss_avg_kb="$rss_total" \
    -v rss_peak_kb="$rss_peak" -v first_ticks="$first_ticks" \
    -v last_ticks="$last_ticks" -v clk="$CLK_TCK" \
    -v t0="$start_time" -v t1="$end_time" '
  BEGIN {
    elapsed = t1 - t0
    if (elapsed <= 0) elapsed = 0.001
    avg_rss_mb = (rss_avg_kb / samples) / 1024.0
    peak_rss_mb = rss_peak_kb / 1024.0
    cpu_seconds = (last_ticks - first_ticks) / clk
    cpu_percent = (cpu_seconds / elapsed) * 100.0
    printf "PID: %s\n", pid
    printf "Samples: %d\n", samples
    printf "Elapsed seconds: %.2f\n", elapsed
    printf "Average RSS: %.2f MB\n", avg_rss_mb
    printf "Peak RSS: %.2f MB\n", peak_rss_mb
    printf "CPU seconds used: %.3f s\n", cpu_seconds
    printf "Idle CPU: %.2f %%\n", cpu_percent
  }
'
