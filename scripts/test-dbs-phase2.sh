#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd cargo "Rust/Cargo is required."

MODE="sqlite"
while [[ $# -gt 0 ]]; do
  case "$1" in
    --sqlite) MODE="sqlite"; shift ;;
    --all-features) MODE="all-features"; shift ;;
    --docker-matrix) MODE="docker-matrix"; shift ;;
    *) tr_die "Unknown option '$1'. Usage: $0 [--sqlite|--all-features|--docker-matrix]" ;;
  esac
done

MANIFEST="$REPO_ROOT/engine/Cargo.toml"

if [[ "$MODE" == "sqlite" ]]; then
  tr_section "Running ME2 Zero-Docker SQLite Headless Acceptance"
  cargo test --manifest-path "$MANIFEST" -p tableray-sqlite
  cargo run --manifest-path "$MANIFEST" -p tableray-acceptance -- --suite me2-sqlite
  tr_info "test-dbs-phase2.sh (--sqlite) passed."
  exit 0
fi

if [[ "$MODE" == "all-features" ]]; then
  tr_section "Running ME2 All-Features Workspace Verification (SQLite + MariaDB + CRDB + Redshift + ClickHouse + LibSQL)"
  cargo clippy --manifest-path "$MANIFEST" --workspace --all-targets --all-features -- -D warnings
  cargo test --manifest-path "$MANIFEST" --workspace --all-features
  cargo run --manifest-path "$MANIFEST" -p tableray-acceptance -- --suite me2-sqlite
  tr_info "test-dbs-phase2.sh (--all-features) passed."
  exit 0
fi

if [[ "$MODE" == "docker-matrix" ]]; then
  tr_require_cmd docker "Docker is required for --docker-matrix."
  if ! docker info >/dev/null 2>&1; then
    tr_die "Docker daemon is not running. Start Docker Desktop / OrbStack and retry."
  fi
  tr_section "Running ME2 Containerized Engine Matrix (MariaDB 10.11 / 11.4)"
  "$REPO_ROOT/scripts/test-dbs-matrix.sh" --image mariadb:10.11
  "$REPO_ROOT/scripts/test-dbs-matrix.sh" --image mariadb:11.4
  tr_info "test-dbs-phase2.sh (--docker-matrix) passed."
fi
