#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

if ! tr_is_macos; then
  tr_die "package-dmg.sh requires macOS 15+ (Apple Silicon) with Xcode and hdiutil."
fi

tr_require_cmd hdiutil "hdiutil is required to create a macOS DMG."
tr_require_cmd ditto "ditto is required to copy TableRay.app into the DMG staging folder."
tr_require_cmd python3 "Python 3 is required to read Info.plist versions."

usage() {
  cat <<'EOF'
Usage: ./scripts/package-dmg.sh [options]

Build a Release TableRay.app (unless --skip-build) and package it as:
  dist/TableRay-<version>-macOS.dmg

Options:
  --skip-build          Package an existing Release TableRay.app
  --unsigned            Force unsigned build (passed through to build-macos.sh)
  --app <PATH>          Use this .app bundle instead of the default Release product
  --output-dir <DIR>    Output directory (default: <repo>/dist)
  --version <X.Y.Z>     Require Info.plist CFBundleShortVersionString to match
  -h, --help            Show this help message
EOF
}

SKIP_BUILD=0
FORCE_UNSIGNED=0
APP_PATH=""
OUTPUT_DIR="$REPO_ROOT/dist"
EXPECTED_VERSION=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --skip-build)
      SKIP_BUILD=1
      shift
      ;;
    --unsigned)
      FORCE_UNSIGNED=1
      shift
      ;;
    --app)
      [[ $# -ge 2 ]] || tr_die "--app requires a path to TableRay.app."
      APP_PATH="$2"
      shift 2
      ;;
    --output-dir)
      [[ $# -ge 2 ]] || tr_die "--output-dir requires a directory path."
      OUTPUT_DIR="$2"
      shift 2
      ;;
    --version)
      [[ $# -ge 2 ]] || tr_die "--version requires an X.Y.Z value."
      EXPECTED_VERSION="$2"
      shift 2
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    *)
      tr_die "Unknown argument '$1'. Run '$0 --help' for usage."
      ;;
  esac
done

if [[ -n "$EXPECTED_VERSION" && ! "$EXPECTED_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  tr_die "Invalid --version '$EXPECTED_VERSION'. Expected X.Y.Z (e.g. 0.1.0)."
fi

if [[ -n "$APP_PATH" ]]; then
  SKIP_BUILD=1
fi

DEFAULT_APP_PATH="$REPO_ROOT/apps/macos/build/DerivedData/Build/Products/Release/TableRay.app"
if [[ -z "$APP_PATH" ]]; then
  APP_PATH="$DEFAULT_APP_PATH"
fi

if [[ "$SKIP_BUILD" -eq 0 ]]; then
  BUILD_ARGS=(--release)
  if [[ "$FORCE_UNSIGNED" -eq 1 ]]; then
    BUILD_ARGS+=(--unsigned)
  fi
  tr_section "Building TableRay.app (Release)"
  "$REPO_ROOT/scripts/build-macos.sh" "${BUILD_ARGS[@]}"
fi

if [[ ! -d "$APP_PATH" ]]; then
  tr_die "TableRay.app not found at $APP_PATH. Run ./scripts/build-macos.sh --release first, or omit --skip-build."
fi

INFO_PLIST="$APP_PATH/Contents/Info.plist"
if [[ ! -f "$INFO_PLIST" ]]; then
  tr_die "Missing Info.plist inside $APP_PATH."
fi

APP_VERSION="$(python3 - "$INFO_PLIST" <<'PY'
import plistlib
import sys

with open(sys.argv[1], "rb") as fh:
    data = plistlib.load(fh)
version = data.get("CFBundleShortVersionString")
if not isinstance(version, str) or not version:
    raise SystemExit("CFBundleShortVersionString missing or invalid")
print(version)
PY
)"

if [[ ! "$APP_VERSION" =~ ^[0-9]+\.[0-9]+\.[0-9]+$ ]]; then
  tr_die "App CFBundleShortVersionString '$APP_VERSION' is not X.Y.Z."
fi

if [[ -n "$EXPECTED_VERSION" && "$APP_VERSION" != "$EXPECTED_VERSION" ]]; then
  tr_die "App version '$APP_VERSION' does not match required --version '$EXPECTED_VERSION'."
fi

mkdir -p "$OUTPUT_DIR"
DMG_NAME="TableRay-${APP_VERSION}-macOS.dmg"
DMG_PATH="$OUTPUT_DIR/$DMG_NAME"
STAGE_DIR="$(mktemp -d "${TMPDIR:-/tmp}/tableray-dmg.XXXXXX")"
cleanup() {
  rm -rf "$STAGE_DIR"
}
trap cleanup EXIT

tr_section "Packaging $DMG_NAME"
ditto "$APP_PATH" "$STAGE_DIR/TableRay.app"
ln -s /Applications "$STAGE_DIR/Applications"

rm -f "$DMG_PATH"
hdiutil create \
  -volname "TableRay ${APP_VERSION}" \
  -srcfolder "$STAGE_DIR" \
  -ov \
  -format UDZO \
  "$DMG_PATH"

if [[ ! -f "$DMG_PATH" ]]; then
  tr_die "hdiutil did not produce $DMG_PATH."
fi

tr_info "package-dmg.sh succeeded -> $DMG_PATH"
printf '%s\n' "$DMG_PATH"
