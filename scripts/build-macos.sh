#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

if ! tr_is_macos; then
  tr_die "build-macos.sh requires macOS 15+ (Apple Silicon) with Xcode; cannot build TableRay.app on $OS_NAME."
fi

tr_require_cmd xcodebuild "Xcode 16.2+ is required to build TableRay.app."
tr_require_cmd cargo "Rust/Cargo is required."

usage() {
  cat <<'EOF'
Usage: ./scripts/build-macos.sh [options]

Options:
  --debug               Build Debug configuration (default)
  --beta                Build Beta configuration
  --release             Build Release configuration
  --team <TEAM_ID>      Sign with Apple Development using this 10-char Team ID
  --identity <NAME>     Override CODE_SIGN_IDENTITY (default: Apple Development)
  --unsigned            Force unsigned build (CODE_SIGNING_ALLOWED=NO; used by CI)
  -h, --help            Show this help message

Local signing config:
  Copy apps/macos/TableRayShell/Config/LocalSigning.xcconfig.example to
  apps/macos/TableRayShell/Config/LocalSigning.xcconfig and set DEVELOPMENT_TEAM,
  or export TABLERAY_DEVELOPMENT_TEAM=<TEAM_ID>.
EOF
}

read_xcconfig_value() {
  local file="$1"
  local key="$2"
  [[ -f "$file" ]] || return 0
  awk -F= -v k="$key" '
    {
      line = $0
      sub(/\/\/.*$/, "", line)
      if (match(line, "^[[:space:]]*" k "[[:space:]]*=")) {
        val = substr(line, RSTART + RLENGTH)
        gsub(/^[[:space:]]+|[[:space:]]+$/, "", val)
        gsub(/^"|"$/, "", val)
        last = val
      }
    }
    END { if (last != "") print last }
  ' "$file"
}

CONFIGURATION="Debug"
BINDING_ARGS=()
CLI_TEAM=""
CLI_IDENTITY=""
FORCE_UNSIGNED=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --release)
      CONFIGURATION="Release"
      BINDING_ARGS+=(--release)
      shift
      ;;
    --beta)
      CONFIGURATION="Beta"
      BINDING_ARGS+=(--release)
      shift
      ;;
    --debug)
      CONFIGURATION="Debug"
      shift
      ;;
    --team)
      [[ $# -ge 2 ]] || tr_die "--team requires a Team ID argument."
      CLI_TEAM="$2"
      shift 2
      ;;
    --identity)
      [[ $# -ge 2 ]] || tr_die "--identity requires a signing identity argument."
      CLI_IDENTITY="$2"
      shift 2
      ;;
    --unsigned)
      FORCE_UNSIGNED=1
      shift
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

PROJECT_PATH="$REPO_ROOT/apps/macos/TableRay.xcodeproj"
if [[ ! -d "$PROJECT_PATH" ]]; then
  tr_die "macOS shell project missing at $PROJECT_PATH (pending M0-06 on Apple Silicon macOS)."
fi

LOCAL_SIGNING_XCCONFIG="$REPO_ROOT/apps/macos/TableRayShell/Config/LocalSigning.xcconfig"
XCCONFIG_TEAM="$(read_xcconfig_value "$LOCAL_SIGNING_XCCONFIG" "DEVELOPMENT_TEAM")"
XCCONFIG_IDENTITY="$(read_xcconfig_value "$LOCAL_SIGNING_XCCONFIG" "CODE_SIGN_IDENTITY")"

if [[ "$FORCE_UNSIGNED" -eq 0 && -z "$CLI_TEAM" && -z "${TABLERAY_DEVELOPMENT_TEAM:-}" && "$XCCONFIG_TEAM" == "YOUR_TEAM_ID" ]]; then
  tr_die "$LOCAL_SIGNING_XCCONFIG still contains placeholder 'YOUR_TEAM_ID'. Replace it with your 10-character Apple Team ID (or pass '--team <TEAM_ID>' / '--unsigned')."
fi
if [[ "$XCCONFIG_TEAM" == "YOUR_TEAM_ID" ]]; then
  XCCONFIG_TEAM=""
fi

TEAM_ID="${CLI_TEAM:-${TABLERAY_DEVELOPMENT_TEAM:-$XCCONFIG_TEAM}}"
EXPLICIT_IDENTITY="${CLI_IDENTITY:-${TABLERAY_CODE_SIGN_IDENTITY:-}}"
SIGN_IDENTITY="${EXPLICIT_IDENTITY:-$XCCONFIG_IDENTITY}"

HAS_CUSTOM_XCCONFIG_IDENTITY=0
if [[ -n "$XCCONFIG_IDENTITY" && "$XCCONFIG_IDENTITY" != "Apple Development" ]]; then
  HAS_CUSTOM_XCCONFIG_IDENTITY=1
fi

SIGN_ARGS=()
SIGNED_BUILD=0

if [[ "$FORCE_UNSIGNED" -eq 1 ]]; then
  SIGN_ARGS+=(CODE_SIGNING_ALLOWED=NO DEVELOPMENT_TEAM="")
  tr_info "Signing mode: disabled (--unsigned)."
elif [[ -n "$TEAM_ID" || -n "$EXPLICIT_IDENTITY" || "$HAS_CUSTOM_XCCONFIG_IDENTITY" -eq 1 ]]; then
  SIGNED_BUILD=1
  EFFECTIVE_IDENTITY="${SIGN_IDENTITY:-Apple Development}"
  if [[ "$EFFECTIVE_IDENTITY" == "Apple Development" ]]; then
    SIGN_ARGS+=(CODE_SIGN_STYLE=Automatic "CODE_SIGN_IDENTITY=$EFFECTIVE_IDENTITY")
  else
    SIGN_ARGS+=(CODE_SIGN_STYLE=Manual "CODE_SIGN_IDENTITY=$EFFECTIVE_IDENTITY")
  fi
  if [[ -n "$TEAM_ID" ]]; then
    SIGN_ARGS+=("DEVELOPMENT_TEAM=$TEAM_ID")
  fi
  tr_info "Signing mode: enabled (identity='$EFFECTIVE_IDENTITY', team='${TEAM_ID:-<auto>}')."
else
  SIGN_ARGS+=(CODE_SIGNING_ALLOWED=NO)
  if [[ -z "${CI:-}" ]]; then
    tr_warn "No DEVELOPMENT_TEAM configured; building unsigned (CODE_SIGNING_ALLOWED=NO)."
    tr_warn "Unsigned local builds trigger repeated macOS Keychain authorization prompts."
    tr_warn "Enable Apple Development signing via apps/macos/TableRayShell/Config/LocalSigning.xcconfig or '--team <TEAM_ID>'."
  fi
fi

tr_section "Refreshing Rust XCFramework & UniFFI Swift bindings ($CONFIGURATION)"
"$REPO_ROOT/scripts/gen-bindings.sh" ${BINDING_ARGS[@]+"${BINDING_ARGS[@]}"}

tr_section "Building TableRay.app ($CONFIGURATION / arm64)"
DERIVED_DATA="$REPO_ROOT/apps/macos/build/DerivedData"
xcodebuild \
  -project "$PROJECT_PATH" \
  -scheme TableRay \
  -configuration "$CONFIGURATION" \
  -arch arm64 \
  -derivedDataPath "$DERIVED_DATA" \
  ${SIGN_ARGS[@]+"${SIGN_ARGS[@]}"} \
  build

APP_PATH="$DERIVED_DATA/Build/Products/$CONFIGURATION/TableRay.app"
if [[ "$SIGNED_BUILD" -eq 1 ]]; then
  tr_section "Verifying TableRay.app Code Signature"
  codesign --verify --deep --strict --verbose=2 "$APP_PATH"
  SIGN_SUMMARY="$(codesign -dv --verbose=2 "$APP_PATH" 2>&1 | grep -E '^(Identifier|Authority|TeamIdentifier)=' || true)"
  if [[ -n "$SIGN_SUMMARY" ]]; then
    printf '%s\n' "$SIGN_SUMMARY"
  fi
fi

tr_info "build-macos.sh ($CONFIGURATION) succeeded -> $APP_PATH"
