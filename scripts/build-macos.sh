#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

if ! tr_is_macos; then
  tr_die "build-macos.sh requires macOS 15+ (Apple Silicon) with Xcode; cannot build TableRay.app on $OS_NAME."
fi

tr_require_cmd xcodebuild "Xcode 16.2+ is required to build TableRay.app."
tr_require_cmd cargo "Rust/Cargo is required."

CONFIGURATION="Debug"
BINDING_ARGS=()
while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      CONFIGURATION="Release"
      BINDING_ARGS+=(--release)
      shift
      ;;
    --debug)
      CONFIGURATION="Debug"
      shift
      ;;
    *)
      tr_die "Unknown argument '$1'. Usage: $0 [--debug|--release]"
      ;;
  esac
done

PROJECT_PATH="$REPO_ROOT/apps/macos/TableRay.xcodeproj"
if [[ ! -d "$PROJECT_PATH" ]]; then
  tr_die "macOS shell project missing at $PROJECT_PATH (pending M0-06 on Apple Silicon macOS)."
fi

tr_section "Refreshing Rust XCFramework & UniFFI Swift bindings ($CONFIGURATION)"
"$REPO_ROOT/scripts/gen-bindings.sh" "${BINDING_ARGS[@]}"

tr_section "Building TableRay.app ($CONFIGURATION / arm64)"
DERIVED_DATA="$REPO_ROOT/apps/macos/build/DerivedData"
xcodebuild \
  -project "$PROJECT_PATH" \
  -scheme TableRay \
  -configuration "$CONFIGURATION" \
  -arch arm64 \
  -derivedDataPath "$DERIVED_DATA" \
  CODE_SIGNING_ALLOWED=NO \
  build

tr_info "build-macos.sh ($CONFIGURATION) succeeded."
