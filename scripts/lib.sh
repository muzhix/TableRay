#!/usr/bin/env bash
# Shared helper library for TableRay scripts.
# All scripts must set -euo pipefail before sourcing this file.

if [[ -n "${TABLERAY_LIB_SH_LOADED:-}" ]]; then
  return 0
fi
TABLERAY_LIB_SH_LOADED=1

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
export REPO_ROOT

OS_NAME="$(uname -s)"
ARCH_NAME="$(uname -m)"
export OS_NAME ARCH_NAME

tr_info() {
  printf '[tableray][INFO] %s\n' "$*"
}

tr_warn() {
  printf '[tableray][WARN] %s\n' "$*" >&2
}

tr_error() {
  printf '[tableray][ERROR] %s\n' "$*" >&2
}

tr_die() {
  tr_error "$*"
  exit 1
}

tr_section() {
  printf '\n=== %s ===\n' "$*"
}

tr_has_cmd() {
  command -v "$1" >/dev/null 2>&1
}

tr_require_cmd() {
  local cmd="$1"
  local hint="${2:-Please install $cmd and re-run.}"
  if ! tr_has_cmd "$cmd"; then
    tr_die "Missing required command '$cmd'. $hint"
  fi
}

tr_is_macos() {
  [[ "$OS_NAME" == "Darwin" ]]
}

tr_is_linux() {
  [[ "$OS_NAME" == "Linux" ]]
}

# Ensure cargo bin directory is in PATH if present.
if [[ -d "${CARGO_HOME:-$HOME/.cargo}/bin" ]]; then
  case ":$PATH:" in
    *":${CARGO_HOME:-$HOME/.cargo}/bin:"*) ;;
    *) export PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH" ;;
  esac
fi
