#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

if ! tr_is_macos; then
  tr_die "dev-macos.sh requires macOS 15+ (Apple Silicon) with Xcode."
fi

tr_require_cmd python3 "Python 3 is required."

usage() {
  cat <<'EOF'
Usage: ./scripts/dev-macos.sh [options]

Fast local macOS development loop: incremental build (auto-skipping Rust when
unchanged) + clean relaunch of TableRay.app, with optional --watch hot-restart.

Options:
  -w, --watch           Watch Swift/Rust source files and auto-rebuild & relaunch on save
  --swift-only          In --watch mode, only watch apps/macos & icon (ignore engine/ changes)
  --force-rust          Always run gen-bindings.sh on initial build
  --skip-rust           Never run gen-bindings.sh (requires existing XCFramework)
  --no-activate         Relaunch TableRay.app in background without stealing editor focus (open -g)
  --debug               Build Debug configuration (default; fastest incremental loop)
  --beta                Build Beta configuration
  --release             Build Release configuration
  --team <TEAM_ID>      Forward --team to build-macos.sh
  --identity <NAME>     Forward --identity to build-macos.sh
  --unsigned            Forward --unsigned to build-macos.sh
  -h, --help            Show this help message

Examples:
  ./scripts/dev-macos.sh                 # Fast incremental Debug build & relaunch
  ./scripts/dev-macos.sh --watch         # Auto-rebuild & relaunch on file save
  ./scripts/dev-macos.sh -w --no-activate
EOF
}

CONFIGURATION="Debug"
WATCH_MODE=0
SWIFT_ONLY=0
RUST_FLAG="--auto-rust"
NO_ACTIVATE=0
BUILD_EXTRA_ARGS=()

while [[ $# -gt 0 ]]; do
  case "$1" in
    -w|--watch)
      WATCH_MODE=1
      shift
      ;;
    --swift-only)
      SWIFT_ONLY=1
      shift
      ;;
    --force-rust)
      RUST_FLAG=""
      shift
      ;;
    --skip-rust)
      RUST_FLAG="--skip-rust"
      shift
      ;;
    --no-activate)
      NO_ACTIVATE=1
      shift
      ;;
    --debug)
      CONFIGURATION="Debug"
      BUILD_EXTRA_ARGS+=(--debug)
      shift
      ;;
    --beta)
      CONFIGURATION="Beta"
      BUILD_EXTRA_ARGS+=(--beta)
      shift
      ;;
    --release)
      CONFIGURATION="Release"
      BUILD_EXTRA_ARGS+=(--release)
      shift
      ;;
    --team)
      [[ $# -ge 2 ]] || tr_die "--team requires a Team ID argument."
      BUILD_EXTRA_ARGS+=(--team "$2")
      shift 2
      ;;
    --identity)
      [[ $# -ge 2 ]] || tr_die "--identity requires a signing identity argument."
      BUILD_EXTRA_ARGS+=(--identity "$2")
      shift 2
      ;;
    --unsigned)
      BUILD_EXTRA_ARGS+=(--unsigned)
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

DERIVED_DATA="$REPO_ROOT/apps/macos/build/DerivedData"
APP_PATH="$DERIVED_DATA/Build/Products/$CONFIGURATION/TableRay.app"
APP_EXEC="$APP_PATH/Contents/MacOS/TableRay"

stop_existing_app() {
  local pids
  pids="$(pgrep -f "$APP_EXEC" 2>/dev/null || true)"
  if [[ -z "$pids" ]]; then
    return 0
  fi

  tr_info "Stopping running $CONFIGURATION TableRay.app (PID: $(echo "$pids" | tr '\n' ' '))..."
  # Send SIGTERM first, then SIGKILL after a short grace period so dev reloads never hang on modals.
  for pid in $pids; do
    kill -TERM "$pid" 2>/dev/null || true
  done

  local waited=0
  while [[ "$waited" -lt 15 ]]; do
    if ! pgrep -f "$APP_EXEC" >/dev/null 2>&1; then
      return 0
    fi
    sleep 0.1
    waited=$((waited + 1))
  done

  pids="$(pgrep -f "$APP_EXEC" 2>/dev/null || true)"
  for pid in $pids; do
    kill -KILL "$pid" 2>/dev/null || true
  done
  sleep 0.1
}

launch_app() {
  if [[ ! -d "$APP_PATH" ]]; then
    tr_die "Built app not found at $APP_PATH"
  fi
  if [[ "$NO_ACTIVATE" -eq 1 ]]; then
    open -g "$APP_PATH"
  else
    open "$APP_PATH"
  fi
}

build_and_relaunch() {
  local rust_mode_arg="${1:-}"
  local start_ts end_ts elapsed
  start_ts="$(python3 -c 'import time; print(f"{time.monotonic():.3f}")')"

  local args=()
  if [[ ${#BUILD_EXTRA_ARGS[@]} -gt 0 ]]; then
    args+=("${BUILD_EXTRA_ARGS[@]}")
  fi
  if [[ -n "$rust_mode_arg" ]]; then
    args+=("$rust_mode_arg")
  fi

  if "$REPO_ROOT/scripts/build-macos.sh" ${args[@]+"${args[@]}"}; then
    stop_existing_app
    launch_app
    end_ts="$(python3 -c 'import time; print(f"{time.monotonic():.3f}")')"
    elapsed="$(python3 -c "print(f'{float($end_ts) - float($start_ts):.1f}')")"
    tr_info "Ready: $APP_PATH (rebuilt & relaunched in ${elapsed}s)"
    return 0
  else
    tr_error "Build failed; keeping previous app state. Fix the error and save to retry."
    return 1
  fi
}

if [[ "$WATCH_MODE" -eq 0 ]]; then
  build_and_relaunch "$RUST_FLAG"
  exit $?
fi

tr_section "Starting TableRay macOS Watch Loop ($CONFIGURATION)"
if [[ "$SWIFT_ONLY" -eq 1 ]]; then
  tr_info "Watching Swift & icon sources only (--swift-only). Press Ctrl+C to stop."
else
  tr_info "Watching Swift, icon, Rust engine & bindings sources. Press Ctrl+C to stop."
fi

# Initial build & launch (do not exit watch mode if initial build fails)
build_and_relaunch "$RUST_FLAG" || true

watch_for_change() {
  python3 - "$REPO_ROOT" "$SWIFT_ONLY" <<'PY'
import os
import pathlib
import sys
import time

repo_root = pathlib.Path(sys.argv[1])
swift_only = sys.argv[2] == "1"

watch_roots = [
    repo_root / "apps" / "macos" / "TableRayShell",
    repo_root / "apps" / "macos" / "Packages" / "TableRayApp" / "Sources",
    repo_root / "apps" / "macos" / "Packages" / "TableRayApp" / "Package.swift",
    repo_root / "apps" / "macos" / "TableRay.xcodeproj" / "project.pbxproj",
    repo_root / "icon",
]
if not swift_only:
    watch_roots.extend([
        repo_root / "engine" / "crates",
        repo_root / "engine" / "Cargo.toml",
        repo_root / "engine" / "Cargo.lock",
        repo_root / "bindings",
    ])

ignored_dirs = {".build", "build", "DerivedData", "target", "Generated", "Binaries", ".git", "xcuserdata"}
ignored_suffixes = {".xcuserstate", ".swp", ".tmp", "~"}

def snapshot():
    state = {}
    for root in watch_roots:
        if not root.exists():
            continue
        if root.is_file():
            try:
                st = root.stat()
                state[root] = (st.st_mtime_ns, st.st_size)
            except OSError:
                pass
            continue
        for dirpath, dirnames, filenames in os.walk(root):
            dirnames[:] = [d for d in dirnames if d not in ignored_dirs]
            for name in filenames:
                if name == ".DS_Store" or any(name.endswith(s) for s in ignored_suffixes):
                    continue
                p = pathlib.Path(dirpath) / name
                try:
                    st = p.stat()
                    state[p] = (st.st_mtime_ns, st.st_size)
                except OSError:
                    pass
    return state

prev = snapshot()
try:
    while True:
        time.sleep(0.4)
        curr = snapshot()
        if curr != prev:
            # Debounce rapid editor saves (e.g. format-on-save / atomic writes)
            time.sleep(0.3)
            curr = snapshot()
            changed = set(curr.keys()) ^ set(prev.keys())
            for k in set(curr.keys()) & set(prev.keys()):
                if curr[k] != prev[k]:
                    changed.add(k)
            rels = sorted(p.relative_to(repo_root).as_posix() for p in changed)
            rust_changed = any(r.startswith("engine/") or r.startswith("bindings/") for r in rels)
            kind = "rust" if rust_changed else "swift"
            preview = ", ".join(rels[:5])
            if len(rels) > 5:
                preview += f" (+{len(rels) - 5} more)"
            print(f"{kind}\t{preview}")
            sys.exit(0)
except KeyboardInterrupt:
    sys.exit(130)
PY
}

trap 'printf "\n"; tr_info "Watch loop stopped."; exit 0' INT TERM

while true; do
  tr_info "Waiting for file changes..."
  if ! change_info="$(watch_for_change)"; then
    status=$?
    if [[ "$status" -eq 130 ]]; then
      printf '\n'
      tr_info "Watch loop stopped."
      exit 0
    fi
    exit "$status"
  fi

  change_kind="${change_info%%$'\t'*}"
  change_files="${change_info#*$'\t'}"
  tr_section "Change detected ($change_kind): $change_files"

  if [[ "$RUST_FLAG" == "--skip-rust" ]]; then
    build_and_relaunch "--skip-rust" || true
  elif [[ "$change_kind" == "swift" ]]; then
    build_and_relaunch "--skip-rust" || true
  else
    build_and_relaunch "--auto-rust" || true
  fi
done
