#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

ENGINE_ONLY=0
while [[ $# -gt 0 ]]; do
  case "$1" in
    --engine-only) ENGINE_ONLY=1; shift ;;
    *) tr_die "Unknown argument '$1'. Usage: $0 [--engine-only]" ;;
  esac
done

tr_require_cmd cargo "Rust/Cargo is required."
tr_require_cmd cargo-deny "cargo-deny is required (see .agents/setup.sh)."

MANIFEST="$REPO_ROOT/engine/Cargo.toml"

tr_section "1/6 Rust Format Check (rustfmt)"
cargo fmt --manifest-path "$MANIFEST" --all -- --check

tr_section "2/6 Rust Lint Check (clippy -D warnings)"
cargo clippy --manifest-path "$MANIFEST" --workspace --all-targets -- -D warnings

tr_section "3/6 Dependency License & Advisory Audit (cargo-deny)"
cargo deny --manifest-path "$MANIFEST" check

tr_section "4/6 Architecture & Asset Boundary Guard (check-boundaries.sh)"
"$REPO_ROOT/scripts/check-boundaries.sh"

tr_section "5/6 UniFFI Binding Drift Check (gen-bindings.sh --check)"
"$REPO_ROOT/scripts/gen-bindings.sh" --check

tr_section "6/6 Rust Workspace Unit Tests (cargo test)"
cargo test --manifest-path "$MANIFEST" --workspace

if [[ "$ENGINE_ONLY" -eq 1 ]]; then
  tr_info "check.sh (--engine-only) passed."
  exit 0
fi

if tr_is_macos; then
  tr_section "macOS Swift Format, Design Guard Lint & Unit Tests"
  tr_require_cmd swiftformat "Install swiftformat (brew install swiftformat)."
  tr_require_cmd swiftlint "Install swiftlint (brew install swiftlint)."
  tr_require_cmd swift "Xcode / Swift 6 toolchain is required."

  if [[ -d "$REPO_ROOT/apps/macos/Packages/TableRayApp/Sources" ]]; then
    swiftformat --lint "$REPO_ROOT/apps/macos/TableRayShell" "$REPO_ROOT/apps/macos/Packages/TableRayApp"
    (cd "$REPO_ROOT" && swiftlint lint --strict)
    swift test --package-path "$REPO_ROOT/apps/macos/Packages/TableRayApp"
  else
    tr_die "TableRayApp SwiftPM package not found at apps/macos/Packages/TableRayApp (pending M0-06)."
  fi
  tr_info "check.sh (full Rust + macOS Swift gate) passed."
else
  tr_warn "Host OS is $OS_NAME: SwiftFormat, SwiftLint, and swift test were NOT run (must verify on Apple Silicon macOS 15+)."
  tr_info "check.sh (Rust engine, cargo-deny, DAG boundaries, and UniFFI drift checks) passed."
fi
