#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd cargo "Rust/Cargo is required."

RUN_EXPORT=0
RUN_WIDE=0
RUN_COLD=0

if [[ $# -eq 0 ]]; then
  RUN_EXPORT=1
  RUN_WIDE=1
  if tr_is_macos; then
    RUN_COLD=1
  fi
fi

while [[ $# -gt 0 ]]; do
  case "$1" in
    --all) RUN_EXPORT=1; RUN_WIDE=1; RUN_COLD=1; shift ;;
    --export-1m) RUN_EXPORT=1; shift ;;
    --wide-table) RUN_WIDE=1; shift ;;
    --cold-start) RUN_COLD=1; shift ;;
    *) tr_die "Unknown option '$1'. Usage: $0 [--all|--export-1m|--wide-table|--cold-start]" ;;
  esac
done

export TABLERAY_TEST_MYSQL_PORT="${TABLERAY_TEST_MYSQL_PORT:-13306}"
export TABLERAY_TEST_PG_PORT="${TABLERAY_TEST_PG_PORT:-15432}"
export TABLERAY_TEST_CERT_DIR="${TABLERAY_TEST_CERT_DIR:-$REPO_ROOT/fixtures/.generated/certs}"

MANIFEST="$REPO_ROOT/engine/Cargo.toml"
ACC_BIN="$REPO_ROOT/engine/target/release/tableray-acceptance"

measure_rss_and_run() {
  local label="$1"
  shift
  local time_log
  time_log="$(mktemp)"

  if tr_is_macos; then
    if ! /usr/bin/time -l "$@" 2>"$time_log"; then
      cat "$time_log" >&2
      rm -f "$time_log"
      tr_die "[$label] Benchmark command failed."
    fi
    local max_rss_bytes
    max_rss_bytes="$(awk '/maximum resident set size/ {print $1}' "$time_log" | tail -n 1)"
    rm -f "$time_log"
    if [[ -z "$max_rss_bytes" ]]; then
      tr_die "[$label] Failed to parse maximum resident set size from /usr/bin/time -l."
    fi
    local max_rss_mib
    max_rss_mib="$(python3 -c "print(f'{int($max_rss_bytes) / (1024*1024):.2f}')")"
    echo "  [$label] Peak Process RSS = ${max_rss_mib} MiB (budget <= 128.00 MiB)"
    python3 -c "import sys; sys.exit(0 if int($max_rss_bytes) <= 128 * 1024 * 1024 else 1)" \
      || tr_die "[$label] Peak RSS ${max_rss_mib} MiB exceeded 128 MiB budget!"
  else
    if ! /usr/bin/time -v "$@" 2>"$time_log"; then
      cat "$time_log" >&2
      rm -f "$time_log"
      tr_die "[$label] Benchmark command failed."
    fi
    local max_rss_kib
    max_rss_kib="$(awk '/Maximum resident set size/ {print $NF}' "$time_log" | tail -n 1)"
    rm -f "$time_log"
    if [[ -z "$max_rss_kib" ]]; then
      tr_die "[$label] Failed to parse Maximum resident set size from /usr/bin/time -v."
    fi
    local max_rss_mib
    max_rss_mib="$(python3 -c "print(f'{int($max_rss_kib) / 1024:.2f}')")"
    echo "  [$label] Peak Process RSS = ${max_rss_mib} MiB (budget <= 128.00 MiB)"
    python3 -c "import sys; sys.exit(0 if int($max_rss_kib) <= 128 * 1024 else 1)" \
      || tr_die "[$label] Peak RSS ${max_rss_mib} MiB exceeded 128 MiB budget!"
  fi
}

if [[ "$RUN_EXPORT" -eq 1 || "$RUN_WIDE" -eq 1 ]]; then
  if [[ ! -f "$TABLERAY_TEST_CERT_DIR/ca.crt" ]]; then
    tr_die "Missing test TLS certificates at $TABLERAY_TEST_CERT_DIR. Run './scripts/dev-dbs.sh up' first."
  fi
  tr_section "Building Release tableray-acceptance Binary"
  cargo build --manifest-path "$MANIFEST" --release -p tableray-acceptance
fi

if [[ "$RUN_EXPORT" -eq 1 ]]; then
  tr_section "D05 · 1,000,000-Row Streaming CSV Export Benchmark (MySQL 8.4.4 & PostgreSQL 17.2)"
  measure_rss_and_run "D05-MySQL-1M" "$ACC_BIN" --suite d05-export-1m-mysql
  measure_rss_and_run "D05-Postgres-1M" "$ACC_BIN" --suite d05-export-1m-pg
fi

if [[ "$RUN_WIDE" -eq 1 ]]; then
  tr_section "D05 · 200-Column Wide Table & 100k x 20 Batch Benchmark"
  "$ACC_BIN" --suite s2-rust
  "$ACC_BIN" --suite d05-wide
fi

if [[ "$RUN_COLD" -eq 1 ]]; then
  if ! tr_is_macos; then
    tr_die "--cold-start requires Apple Silicon macOS 15+."
  fi
  tr_section "D05 · Cold Start Latency & Idle RSS Benchmark (10 Rounds, Release TableRay.app)"
  APP_BIN="$REPO_ROOT/apps/macos/build/DerivedData/Build/Products/Release/TableRay.app/Contents/MacOS/TableRay"
  if [[ ! -x "$APP_BIN" ]]; then
    tr_die "Release TableRay.app binary not found at $APP_BIN. Run './scripts/build-macos.sh --release' first."
  fi

  python3 - "$APP_BIN" <<'PY'
import statistics
import subprocess
import sys
import time

app_bin = sys.argv[1]
times_ms = []
rss_mib = []

for i in range(1, 11):
    t0 = time.perf_counter()
    proc = subprocess.run(
        [app_bin, "--benchmark-cold-start"],
        capture_output=True,
        text=True,
        timeout=15,
        check=True,
    )
    elapsed_ms = (time.perf_counter() - t0) * 1000.0
    reported_ms = elapsed_ms
    reported_rss = None
    for line in proc.stdout.splitlines():
        if line.startswith("COLD_START_MS="):
            reported_ms = float(line.split("=", 1)[1].strip())
        elif line.startswith("IDLE_RSS_MIB="):
            reported_rss = float(line.split("=", 1)[1].strip())
    times_ms.append(reported_ms)
    if reported_rss is not None:
        rss_mib.append(reported_rss)

median_ms = statistics.median(times_ms)
max_ms = max(times_ms)
median_rss = statistics.median(rss_mib) if rss_mib else -1.0
print(f"  [Cold-Start] 10 rounds: median={median_ms:.1f}ms (budget <= 1500ms), max={max_ms:.1f}ms | idle RSS median={median_rss:.1f} MiB (budget <= 180 MiB)")
if median_ms > 1500.0:
    sys.exit(f"Cold start median {median_ms:.1f}ms exceeded 1500ms budget")
if median_rss > 180.0:
    sys.exit(f"Idle RSS median {median_rss:.1f} MiB exceeded 180 MiB budget")
PY
fi

tr_info "bench-results.sh completed successfully."
