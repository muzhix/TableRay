#!/usr/bin/env bash
set -euo pipefail

RUST_VERSION="1.101.0"
CARGO_DENY_VERSION="0.22.3"
DOCKER_DB_IMAGES=("mysql:8.4.4" "postgres:17.2")

OS="$(uname -s)"
ARCH="$(uname -m)"
CARGO_BIN="${CARGO_HOME:-$HOME/.cargo}/bin"

# Ensure non-interactive bash shells source ~/.bashrc PATH exports on Linux.
if [ "$OS" = "Linux" ] && [ -f "$HOME/.bashrc" ]; then
  sed -i '/case \$- in/,/esac/d' "$HOME/.bashrc" 2>/dev/null || true
  PATH_EXPORT="export PATH=\"${CARGO_BIN}:\$PATH\""
  grep -qxF "$PATH_EXPORT" "$HOME/.bashrc" || echo "$PATH_EXPORT" >> "$HOME/.bashrc"
fi
export PATH="${CARGO_BIN}:$PATH"

# 1. Install and activate pinned Rust toolchain (Edition 2024) with rustfmt and clippy.
if ! command -v rustup >/dev/null 2>&1; then
  echo "rustup is required; please install rustup first (https://rustup.rs)." >&2
  exit 1
fi

if ! rustup toolchain list | grep -q "^${RUST_VERSION}"; then
  rustup toolchain install "$RUST_VERSION" --profile minimal --component rustfmt --component clippy
else
  rustup component add --toolchain "$RUST_VERSION" rustfmt clippy
fi
rustup default "$RUST_VERSION"

# 2. Install pinned cargo-deny for license and advisory audits (scripts/check.sh).
if [ "$(cargo-deny --version 2>/dev/null || true)" != "cargo-deny ${CARGO_DENY_VERSION}" ]; then
  TARGET=""
  case "${OS}:${ARCH}" in
    Linux:x86_64) TARGET="x86_64-unknown-linux-musl" ;;
    Linux:aarch64) TARGET="aarch64-unknown-linux-musl" ;;
    Darwin:arm64) TARGET="aarch64-apple-darwin" ;;
  esac

  if [ -n "$TARGET" ]; then
    TMPDIR="$(mktemp -d)"
    trap 'rm -rf "$TMPDIR"' EXIT
    URL="https://github.com/EmbarkStudios/cargo-deny/releases/download/${CARGO_DENY_VERSION}/cargo-deny-${CARGO_DENY_VERSION}-${TARGET}.tar.gz"
    curl -fsSL "$URL" | tar -xz -C "$TMPDIR"
    mkdir -p "$CARGO_BIN"
    install -m 0755 "$TMPDIR/cargo-deny-${CARGO_DENY_VERSION}-${TARGET}/cargo-deny" "$CARGO_BIN/cargo-deny"
    rm -rf "$TMPDIR"
    trap - EXIT
  else
    cargo install --locked cargo-deny --version "$CARGO_DENY_VERSION"
  fi
fi

# 3. Pre-pull fixed dual-engine Docker images if Docker daemon is reachable.
if command -v docker >/dev/null 2>&1 && docker info >/dev/null 2>&1; then
  for img in "${DOCKER_DB_IMAGES[@]}"; do
    if ! docker image inspect "$img" >/dev/null 2>&1; then
      docker pull "$img"
    fi
  done
fi

# 4. Warm Cargo dependency cache once the Rust workspace is present.
if [ -f "engine/Cargo.toml" ]; then
  cargo fetch --manifest-path engine/Cargo.toml
fi
