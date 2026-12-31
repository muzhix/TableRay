#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd python3 "Python 3 is required by bump_version.sh."

usage() {
  cat <<'EOF'
Usage:
  ./scripts/bump_version.sh show
  ./scripts/bump_version.sh --check
  ./scripts/bump_version.sh <major|minor|patch|build|X.Y.Z[-prerelease]> [options]

Synchronizes TableRay's version across:
  - engine/Cargo.toml                   ([workspace.package] version, inherited by all 7 crates)
  - engine/Cargo.lock                   (workspace crate lock entries via cargo update --workspace --offline)
  - apps/macos/TableRayShell/Info.plist (CFBundleShortVersionString + CFBundleVersion)

Commands / Targets:
  show                  Print current Rust & macOS versions and exit
  major                 Bump major version (X.Y.Z -> (X+1).0.0)
  minor                 Bump minor version (X.Y.Z -> X.(Y+1).0)
  patch                 Bump patch version (X.Y.Z -> X.Y.(Z+1))
  build                 Increment macOS CFBundleVersion (+1) without changing SemVer
  <X.Y.Z[-pre]>         Set an explicit SemVer version (e.g. 0.4.0, v0.4.0, 0.5.0-beta.1)

Options:
  --pre <LABEL>         Attach SemVer prerelease label (e.g. --pre beta.1 -> 0.5.0-beta.1)
  --build <N>           Set explicit macOS CFBundleVersion (positive integer, e.g. 42)
  --keep-build          Keep current macOS CFBundleVersion unchanged (default: auto +1)
  --no-lock             Skip updating engine/Cargo.lock
  --dry-run             Preview planned changes without modifying any files
  --check               Verify version consistency across Cargo.toml, Cargo.lock, and Info.plist
  -h, --help            Show this help message

Examples:
  ./scripts/bump_version.sh show
  ./scripts/bump_version.sh --check
  ./scripts/bump_version.sh 0.4.0
  ./scripts/bump_version.sh minor --pre beta.1
  ./scripts/bump_version.sh patch --keep-build
  ./scripts/bump_version.sh build
  ./scripts/bump_version.sh 1.0.0 --build 100 --dry-run
EOF
}

TARGET=""
PRE_LABEL=""
HAS_PRE=0
EXPLICIT_BUILD=""
KEEP_BUILD=0
NO_LOCK=0
DRY_RUN=0
CHECK_ONLY=0

while [[ $# -gt 0 ]]; do
  case "$1" in
    --pre)
      [[ $# -ge 2 ]] || tr_die "--pre requires a prerelease label (e.g. beta.1)."
      PRE_LABEL="$2"
      HAS_PRE=1
      shift 2
      ;;
    --build)
      [[ $# -ge 2 ]] || tr_die "--build requires a positive integer build number."
      EXPLICIT_BUILD="$2"
      shift 2
      ;;
    --keep-build)
      KEEP_BUILD=1
      shift
      ;;
    --no-lock)
      NO_LOCK=1
      shift
      ;;
    --dry-run)
      DRY_RUN=1
      shift
      ;;
    --check)
      CHECK_ONLY=1
      shift
      ;;
    -h|--help)
      usage
      exit 0
      ;;
    -*)
      tr_die "Unknown option '$1'. Run '$0 --help' for usage."
      ;;
    *)
      if [[ -n "$TARGET" ]]; then
        tr_die "Unexpected extra argument '$1'. Run '$0 --help' for usage."
      fi
      TARGET="$1"
      shift
      ;;
  esac
done

if [[ "$CHECK_ONLY" -eq 1 && -n "$TARGET" && "$TARGET" != "check" ]]; then
  tr_die "--check cannot be combined with target '$TARGET'."
fi

if [[ "$TARGET" == "check" ]]; then
  CHECK_ONLY=1
  TARGET=""
fi

if [[ "$CHECK_ONLY" -eq 0 && -z "$TARGET" ]]; then
  usage >&2
  exit 1
fi

if [[ "$CHECK_ONLY" -eq 1 || "$TARGET" == "show" ]]; then
  if [[ "$HAS_PRE" -eq 1 || -n "$EXPLICIT_BUILD" || "$KEEP_BUILD" -eq 1 || "$DRY_RUN" -eq 1 || "$NO_LOCK" -eq 1 ]]; then
    tr_die "'show' and '--check' do not accept bump mutation flags (--pre/--build/--keep-build/--dry-run/--no-lock)."
  fi
fi

if [[ -n "$EXPLICIT_BUILD" && "$KEEP_BUILD" -eq 1 ]]; then
  tr_die "--build and --keep-build are mutually exclusive."
fi

if [[ "$TARGET" == "build" && "$KEEP_BUILD" -eq 1 ]]; then
  tr_die "Target 'build' cannot be combined with --keep-build."
fi

if [[ "$TARGET" == "build" && "$HAS_PRE" -eq 1 ]]; then
  tr_die "Target 'build' cannot be combined with --pre."
fi

MODE="bump"
if [[ "$CHECK_ONLY" -eq 1 ]]; then
  MODE="check"
elif [[ "$TARGET" == "show" ]]; then
  MODE="show"
fi

if [[ "$MODE" == "bump" && "$DRY_RUN" -eq 0 && "$NO_LOCK" -eq 0 ]]; then
  tr_require_cmd cargo "Rust/Cargo is required to update engine/Cargo.lock (or pass --no-lock)."
fi

python3 - \
  "$REPO_ROOT" \
  "$MODE" \
  "$TARGET" \
  "$HAS_PRE" \
  "$PRE_LABEL" \
  "$EXPLICIT_BUILD" \
  "$KEEP_BUILD" \
  "$DRY_RUN" \
  "$NO_LOCK" <<'PY'
from __future__ import annotations

import pathlib
import plistlib
import re
import subprocess
import sys

repo_root = pathlib.Path(sys.argv[1])
mode = sys.argv[2]
target = sys.argv[3]
has_pre = sys.argv[4] == "1"
pre_label = sys.argv[5]
explicit_build = sys.argv[6]
keep_build = sys.argv[7] == "1"
dry_run = sys.argv[8] == "1"
no_lock = sys.argv[9] == "1"

cargo_toml_path = repo_root / "engine" / "Cargo.toml"
cargo_lock_path = repo_root / "engine" / "Cargo.lock"
info_plist_path = repo_root / "apps" / "macos" / "TableRayShell" / "Info.plist"
crates_dir = repo_root / "engine" / "crates"

SEMVER_RE = re.compile(
    r"^(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)\.(0|[1-9][0-9]*)"
    r"(?:-((?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
    r"(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*))?$"
)
PRERELEASE_RE = re.compile(
    r"^(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*)"
    r"(?:\.(?:0|[1-9][0-9]*|[0-9]*[A-Za-z-][0-9A-Za-z-]*))*$"
)
BUILD_NUM_RE = re.compile(r"^[1-9][0-9]*$")
SECTION_RE = re.compile(r"^\s*\[([^\]]+)\]\s*(?:#.*)?$")
VERSION_LINE_RE = re.compile(r'^(\s*version\s*=\s*")([^"]+)(".*)$')
WORKSPACE_VER_RE = re.compile(r"^\s*version\.workspace\s*=\s*true\s*(?:#.*)?$")
NAME_LINE_RE = re.compile(r'^\s*name\s*=\s*"([^"]+)"\s*(?:#.*)?$')


def die(msg: str) -> None:
    print(f"[tableray][ERROR] {msg}", file=sys.stderr)
    sys.exit(1)


def info(msg: str) -> None:
    print(f"[tableray][INFO] {msg}")


def parse_semver(raw: str) -> tuple[int, int, int, str | None]:
    normalized = raw[1:] if raw.startswith("v") else raw
    m = SEMVER_RE.match(normalized)
    if not m:
        die(
            f"Invalid SemVer '{raw}'. Expected MAJOR.MINOR.PATCH[-prerelease] "
            f"(e.g. 0.4.0 or 0.5.0-beta.1)."
        )
    return int(m.group(1)), int(m.group(2)), int(m.group(3)), m.group(4)


def format_semver(major: int, minor: int, patch: int, pre: str | None) -> str:
    core = f"{major}.{minor}.{patch}"
    return f"{core}-{pre}" if pre else core


def read_workspace_cargo_version(path: pathlib.Path) -> str:
    if not path.is_file():
        die(f"Missing {path}")
    section = None
    matches: list[str] = []
    for line in path.read_text(encoding="utf-8").splitlines():
        sec = SECTION_RE.match(line)
        if sec:
            section = sec.group(1).strip()
            continue
        if section == "workspace.package":
            vm = VERSION_LINE_RE.match(line)
            if vm:
                matches.append(vm.group(2))
    if len(matches) != 1:
        die(
            f"Expected exactly 1 version field under [workspace.package] in {path}, "
            f"found {len(matches)}."
        )
    return matches[0]


def write_workspace_cargo_version(path: pathlib.Path, new_version: str) -> None:
    raw = path.read_text(encoding="utf-8")
    lines = raw.splitlines(keepends=True)
    section = None
    replaced = 0
    out_lines: list[str] = []
    for line in lines:
        stripped = line.rstrip("\r\n")
        eol = line[len(stripped):]
        sec = SECTION_RE.match(stripped)
        if sec:
            section = sec.group(1).strip()
            out_lines.append(line)
            continue
        if section == "workspace.package":
            vm = VERSION_LINE_RE.match(stripped)
            if vm:
                out_lines.append(f"{vm.group(1)}{new_version}{vm.group(3)}{eol}")
                replaced += 1
                continue
        out_lines.append(line)
    if replaced != 1:
        die(f"Failed to update [workspace.package] version in {path} (replaced={replaced}).")
    path.write_text("".join(out_lines), encoding="utf-8")


def inspect_workspace_crates() -> tuple[list[str], list[str]]:
    names: list[str] = []
    errors: list[str] = []
    if not crates_dir.is_dir():
        return names, [f"Missing workspace crates directory: {crates_dir}"]
    for manifest in sorted(crates_dir.glob("*/Cargo.toml")):
        section = None
        crate_name = None
        uses_workspace_version = False
        hardcoded_version = None
        for line in manifest.read_text(encoding="utf-8").splitlines():
            sec = SECTION_RE.match(line)
            if sec:
                section = sec.group(1).strip()
                continue
            if section == "package":
                nm = NAME_LINE_RE.match(line)
                if nm:
                    crate_name = nm.group(1)
                elif WORKSPACE_VER_RE.match(line):
                    uses_workspace_version = True
                else:
                    vm = VERSION_LINE_RE.match(line)
                    if vm:
                        hardcoded_version = vm.group(2)
        rel = manifest.relative_to(repo_root).as_posix()
        if not crate_name:
            errors.append(f"{rel}: missing [package] name")
        else:
            names.append(crate_name)
        if hardcoded_version is not None:
            errors.append(
                f"{rel}: hardcodes version = \"{hardcoded_version}\" instead of version.workspace = true"
            )
        elif not uses_workspace_version:
            errors.append(f"{rel}: missing version.workspace = true under [package]")
    return names, errors


def read_lockfile_workspace_versions(
    path: pathlib.Path, crate_names: list[str]
) -> dict[str, str]:
    if not path.is_file():
        return {}
    wanted = set(crate_names)
    found: dict[str, str] = {}
    in_pkg = False
    cur_name: str | None = None
    cur_ver: str | None = None

    def flush() -> None:
        if cur_name in wanted and cur_ver is not None:
            found[cur_name] = cur_ver

    for line in path.read_text(encoding="utf-8").splitlines():
        s = line.strip()
        if s == "[[package]]":
            flush()
            in_pkg = True
            cur_name = None
            cur_ver = None
            continue
        if s.startswith("[") and s != "[[package]]":
            flush()
            in_pkg = False
            cur_name = None
            cur_ver = None
            continue
        if in_pkg:
            nm = NAME_LINE_RE.match(line)
            if nm:
                cur_name = nm.group(1)
            vm = VERSION_LINE_RE.match(line)
            if vm:
                cur_ver = vm.group(2)
    flush()
    return found


def read_info_plist_versions(path: pathlib.Path) -> tuple[str, str]:
    if not path.is_file():
        die(f"Missing {path}")
    data = plistlib.loads(path.read_bytes())
    short_ver = data.get("CFBundleShortVersionString")
    build_ver = data.get("CFBundleVersion")
    if not isinstance(short_ver, str) or not short_ver:
        die(f"CFBundleShortVersionString missing or invalid in {path}")
    if not isinstance(build_ver, str) or not build_ver:
        die(f"CFBundleVersion missing or invalid in {path}")
    return short_ver, build_ver


def replace_plist_string_key(xml_text: str, key: str, new_val: str) -> str:
    pattern = re.compile(
        rf"(<key>{re.escape(key)}</key>\s*<string>)([^<]*)(</string>)",
        re.MULTILINE,
    )
    updated, count = pattern.subn(rf"\g<1>{new_val}\g<3>", xml_text)
    if count != 1:
        die(f"Expected exactly 1 '{key}' entry in {info_plist_path}, found {count}.")
    return updated


def write_info_plist_versions(
    path: pathlib.Path, short_ver: str, build_ver: str
) -> None:
    xml_text = path.read_text(encoding="utf-8")
    xml_text = replace_plist_string_key(
        xml_text, "CFBundleShortVersionString", short_ver
    )
    xml_text = replace_plist_string_key(xml_text, "CFBundleVersion", build_ver)
    # Validate resulting XML plist before writing
    parsed = plistlib.loads(xml_text.encode("utf-8"))
    if parsed.get("CFBundleShortVersionString") != short_ver:
        die("Internal verification failed for CFBundleShortVersionString after edit.")
    if parsed.get("CFBundleVersion") != build_ver:
        die("Internal verification failed for CFBundleVersion after edit.")
    path.write_text(xml_text, encoding="utf-8")


cur_cargo_ver = read_workspace_cargo_version(cargo_toml_path)
cur_major, cur_minor, cur_patch, cur_pre = parse_semver(cur_cargo_ver)
cur_core = f"{cur_major}.{cur_minor}.{cur_patch}"
cur_plist_short, cur_plist_build = read_info_plist_versions(info_plist_path)
crate_names, crate_errors = inspect_workspace_crates()
lock_versions = read_lockfile_workspace_versions(cargo_lock_path, crate_names)

if mode == "show":
    print(f"Rust workspace (engine/Cargo.toml):       {cur_cargo_ver}")
    print(f"macOS marketing (Info.plist):             {cur_plist_short}")
    print(f"macOS build (Info.plist CFBundleVersion): {cur_plist_build}")
    if crate_names:
        lock_unique = sorted(set(lock_versions.values()))
        lock_summary = ", ".join(lock_unique) if lock_unique else "<missing>"
        print(
            f"Rust lockfile (engine/Cargo.lock):        {lock_summary} "
            f"({len(lock_versions)}/{len(crate_names)} workspace crates)"
        )
    sys.exit(0)

if mode == "check":
    errors: list[str] = list(crate_errors)
    if cur_plist_short != cur_core:
        errors.append(
            f"Info.plist CFBundleShortVersionString '{cur_plist_short}' does not match "
            f"engine/Cargo.toml core version '{cur_core}' (full: '{cur_cargo_ver}')."
        )
    if not BUILD_NUM_RE.match(cur_plist_build):
        errors.append(
            f"Info.plist CFBundleVersion '{cur_plist_build}' must be a positive integer."
        )
    if not cargo_lock_path.is_file():
        errors.append("Missing engine/Cargo.lock.")
    else:
        for name in crate_names:
            lv = lock_versions.get(name)
            if lv != cur_cargo_ver:
                errors.append(
                    f"engine/Cargo.lock package '{name}' has version '{lv}', "
                    f"expected '{cur_cargo_ver}'."
                )

    pbxproj = repo_root / "apps" / "macos" / "TableRay.xcodeproj" / "project.pbxproj"
    if pbxproj.is_file():
        pbx_text = pbxproj.read_text(encoding="utf-8", errors="ignore")
        for key in ("MARKETING_VERSION", "CURRENT_PROJECT_VERSION"):
            if re.search(rf"\b{key}\s*=", pbx_text):
                errors.append(
                    f"apps/macos/TableRay.xcodeproj/project.pbxproj defines {key}, "
                    f"which may override Info.plist and is not managed by bump_version.sh."
                )

    if errors:
        for err in errors:
            print(f"[VERSION DRIFT] {err}", file=sys.stderr)
        sys.exit(1)

    info(
        f"All project versions are in sync: "
        f"engine={cur_cargo_ver}, macOS={cur_plist_short} (build {cur_plist_build}), "
        f"Cargo.lock={len(lock_versions)}/{len(crate_names)} crates."
    )
    sys.exit(0)

# --- Compute target versions (mode == "bump") ---
if crate_errors:
    for err in crate_errors:
        print(f"[WORKSPACE ERROR] {err}", file=sys.stderr)
    die("Fix workspace crate version inheritance before bumping.")

clean_pre: str | None = None
if has_pre:
    stripped_pre = pre_label[1:] if pre_label.startswith("-") else pre_label
    if not stripped_pre or not PRERELEASE_RE.match(stripped_pre):
        die(
            f"Invalid --pre label '{pre_label}'. Expected SemVer prerelease identifier "
            f"(e.g. beta.1, rc.1, m4)."
        )
    clean_pre = stripped_pre

if target == "major":
    new_major, new_minor, new_patch = cur_major + 1, 0, 0
    new_pre = clean_pre
elif target == "minor":
    new_major, new_minor, new_patch = cur_major, cur_minor + 1, 0
    new_pre = clean_pre
elif target == "patch":
    new_major, new_minor, new_patch = cur_major, cur_minor, cur_patch + 1
    new_pre = clean_pre
elif target == "build":
    new_major, new_minor, new_patch, new_pre = cur_major, cur_minor, cur_patch, cur_pre
else:
    new_major, new_minor, new_patch, explicit_pre = parse_semver(target)
    if explicit_pre is not None and clean_pre is not None:
        die(
            f"Cannot specify both prerelease in '{target}' and '--pre {pre_label}'."
        )
    new_pre = explicit_pre if explicit_pre is not None else clean_pre

new_cargo_ver = format_semver(new_major, new_minor, new_patch, new_pre)
new_plist_short = f"{new_major}.{new_minor}.{new_patch}"

if explicit_build:
    if not BUILD_NUM_RE.match(explicit_build):
        die(f"Invalid --build value '{explicit_build}'. Must be a positive integer (e.g. 42).")
    new_plist_build = explicit_build
elif keep_build:
    if not BUILD_NUM_RE.match(cur_plist_build):
        die(f"Current CFBundleVersion '{cur_plist_build}' is not a positive integer.")
    new_plist_build = cur_plist_build
else:
    if not BUILD_NUM_RE.match(cur_plist_build):
        die(
            f"Current CFBundleVersion '{cur_plist_build}' is not a positive integer; "
            f"pass --build <N> explicitly."
        )
    new_plist_build = str(int(cur_plist_build) + 1)

print("=== Planned Version Update ===")
print(f"  engine/Cargo.toml:       {cur_cargo_ver} -> {new_cargo_ver}")
print(f"  Info.plist ShortVersion: {cur_plist_short} -> {new_plist_short}")
print(f"  Info.plist BuildVersion: {cur_plist_build} -> {new_plist_build}")
if no_lock:
    print("  engine/Cargo.lock:       skipped (--no-lock)")
elif cargo_lock_path.is_file():
    print(f"  engine/Cargo.lock:       sync {len(crate_names)} workspace crates -> {new_cargo_ver}")

if dry_run:
    info("Dry run complete; no files were modified.")
    sys.exit(0)

cargo_changed = cur_cargo_ver != new_cargo_ver
plist_changed = (cur_plist_short != new_plist_short) or (cur_plist_build != new_plist_build)

if cargo_changed:
    write_workspace_cargo_version(cargo_toml_path, new_cargo_ver)
    info(f"Updated engine/Cargo.toml -> {new_cargo_ver}")
else:
    info(f"engine/Cargo.toml already at {new_cargo_ver}")

if plist_changed:
    write_info_plist_versions(info_plist_path, new_plist_short, new_plist_build)
    info(
        f"Updated apps/macos/TableRayShell/Info.plist -> "
        f"{new_plist_short} (build {new_plist_build})"
    )
else:
    info(
        f"apps/macos/TableRayShell/Info.plist already at "
        f"{new_plist_short} (build {new_plist_build})"
    )

if not no_lock and cargo_lock_path.is_file():
    need_lock_sync = any(lock_versions.get(name) != new_cargo_ver for name in crate_names)
    if cargo_changed or need_lock_sync:
        info("Syncing engine/Cargo.lock workspace entries (offline)...")
        proc = subprocess.run(
            [
                "cargo",
                "update",
                "--manifest-path",
                str(cargo_toml_path),
                "--workspace",
                "--offline",
            ],
            capture_output=True,
            text=True,
        )
        if proc.returncode != 0:
            if proc.stdout:
                print(proc.stdout, file=sys.stderr, end="")
            if proc.stderr:
                print(proc.stderr, file=sys.stderr, end="")
            die("Failed to update engine/Cargo.lock via cargo update --workspace --offline.")
        updated_lock = read_lockfile_workspace_versions(cargo_lock_path, crate_names)
        mismatches = [
            f"{name}={updated_lock.get(name)}"
            for name in crate_names
            if updated_lock.get(name) != new_cargo_ver
        ]
        if mismatches:
            die(
                f"engine/Cargo.lock verification failed after update: {', '.join(mismatches)}"
            )
        info(f"Synced engine/Cargo.lock ({len(crate_names)} workspace crates -> {new_cargo_ver})")
    else:
        info(f"engine/Cargo.lock already synced at {new_cargo_ver}")

info("Version bump complete.")
print("Next steps:")
print("  1. Review changes:  git diff engine/Cargo.toml engine/Cargo.lock apps/macos/TableRayShell/Info.plist")
print("  2. Verify sync:     ./scripts/bump_version.sh --check")
print("  3. Run full gate:   ./scripts/check.sh")
print("  4. Rebuild app:     ./scripts/build-macos.sh --release   (auto-refreshes embedded Rust engine_version)")
PY
