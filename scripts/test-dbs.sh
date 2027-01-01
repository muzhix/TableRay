#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd cargo "Rust/Cargo is required."

TARGET="all"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --all) TARGET="all"; shift ;;
    --mysql) TARGET="mysql"; shift ;;
    --pg|--postgres) TARGET="postgres"; shift ;;
    --d02) TARGET="d02"; shift ;;
    --d04) TARGET="d04"; shift ;;
    --d07) TARGET="d07"; shift ;;
    --m2) TARGET="m2"; shift ;;
    --m5) TARGET="m5"; shift ;;
    *) tr_die "Unknown option '$1'. Usage: $0 [--all|--mysql|--pg|--d02|--d04|--d07|--m2|--m5]" ;;
  esac
done

export TABLERAY_TEST_MYSQL_PORT="${TABLERAY_TEST_MYSQL_PORT:-13306}"
export TABLERAY_TEST_PG_PORT="${TABLERAY_TEST_PG_PORT:-15432}"
export TABLERAY_TEST_CERT_DIR="${TABLERAY_TEST_CERT_DIR:-$REPO_ROOT/fixtures/.generated/certs}"

if [[ ! -f "$TABLERAY_TEST_CERT_DIR/ca.crt" ]]; then
  tr_die "Missing test TLS certificates at $TABLERAY_TEST_CERT_DIR. Run './scripts/dev-dbs.sh up' first."
fi

tr_section "Running Real Dual-Engine Acceptance Suite (target=$TARGET)"
cargo run --manifest-path "$REPO_ROOT/engine/Cargo.toml" -p tableray-acceptance -- --suite "$TARGET"
