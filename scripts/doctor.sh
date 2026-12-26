#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

FAILURES=0

check_pass() {
  printf '  [OK]   %s\n' "$*"
}

check_warn() {
  printf '  [WARN] %s\n' "$*"
}

check_fail() {
  printf '  [FAIL] %s\n' "$*" >&2
  FAILURES=$((FAILURES + 1))
}

tr_section "Host & OS"
printf '  OS:   %s\n' "$OS_NAME"
printf '  Arch: %s\n' "$ARCH_NAME"
if tr_is_macos; then
  printf '  macOS: %s\n' "$(sw_vers -productVersion 2>/dev/null || echo unknown)"
  if [[ "$ARCH_NAME" != "arm64" ]]; then
    check_warn "TableRay 1.0 targets Apple Silicon (arm64); current arch is $ARCH_NAME"
  else
    check_pass "Apple Silicon arm64 host detected"
  fi
elif tr_is_linux; then
  check_pass "Linux engine verification host detected (macOS/Xcode checks marked N/A)"
else
  check_warn "Unsupported host OS: $OS_NAME"
fi

tr_section "Rust Toolchain (Pinned 1.101.0 / Edition 2024)"
if tr_has_cmd rustc && tr_has_cmd cargo; then
  RUSTC_VER="$(rustc --version)"
  CARGO_VER="$(cargo --version)"
  printf '  rustc: %s\n' "$RUSTC_VER"
  printf '  cargo: %s\n' "$CARGO_VER"
  if [[ "$RUSTC_VER" == *"1.101.0"* ]]; then
    check_pass "Pinned Rust 1.101.0 active"
  else
    check_fail "Expected Rust 1.101.0 (rust-toolchain.toml), found: $RUSTC_VER"
  fi
else
  check_fail "rustc/cargo not found"
fi

if tr_has_cmd rustup; then
  COMPONENTS="$(rustup component list --installed 2>/dev/null || true)"
  if printf '%s\n' "$COMPONENTS" | grep -q '^rustfmt'; then
    check_pass "rustfmt component installed"
  else
    check_fail "rustfmt component missing (run: rustup component add rustfmt)"
  fi
  if printf '%s\n' "$COMPONENTS" | grep -q '^clippy'; then
    check_pass "clippy component installed"
  else
    check_fail "clippy component missing (run: rustup component add clippy)"
  fi
  if tr_is_macos; then
    TARGETS="$(rustup target list --installed 2>/dev/null || true)"
    if printf '%s\n' "$TARGETS" | grep -q '^aarch64-apple-darwin$'; then
      check_pass "aarch64-apple-darwin target installed"
    else
      check_fail "aarch64-apple-darwin target missing (run: rustup target add aarch64-apple-darwin)"
    fi
  fi
else
  check_fail "rustup not found"
fi

if tr_has_cmd cargo-deny; then
  check_pass "cargo-deny installed ($(cargo-deny --version))"
else
  check_fail "cargo-deny missing (required by scripts/check.sh)"
fi

tr_section "macOS / Swift Toolchain"
if tr_is_macos; then
  if tr_has_cmd xcodebuild; then
    XCODE_VER="$(xcodebuild -version | tr '\n' ' ' | sed 's/ $//')"
    XCODE_MAJOR="$(xcodebuild -version | awk '/^Xcode /{split($2,a,"."); print a[1]}')"
    printf '  Xcode: %s\n' "$XCODE_VER"
    if [[ -n "$XCODE_MAJOR" && "$XCODE_MAJOR" -ge 26 ]]; then
      check_pass "Xcode $XCODE_MAJOR+ detected — S1 recommends testing icon/TableRay.icon first"
    elif [[ -n "$XCODE_MAJOR" && "$XCODE_MAJOR" -ge 16 ]]; then
      check_warn "Xcode $XCODE_MAJOR detected (<26) — S1 must test icon/TableRay.icon and prepare Classic.xcassets fallback"
    else
      check_fail "Xcode 16.2+ required, found: $XCODE_VER"
    fi
  else
    check_fail "xcodebuild not found"
  fi

  if tr_has_cmd swift; then
    check_pass "Swift installed ($(swift --version | head -n 1))"
  else
    check_fail "swift not found"
  fi

  if tr_has_cmd swiftformat; then
    check_pass "swiftformat installed ($(swiftformat --version))"
  else
    check_fail "swiftformat missing (brew install swiftformat)"
  fi

  if tr_has_cmd swiftlint; then
    check_pass "swiftlint installed ($(swiftlint version))"
  else
    check_fail "swiftlint missing (brew install swiftlint)"
  fi
else
  check_warn "Xcode / Swift / swiftformat / swiftlint: N/A on $OS_NAME (must verify on Apple Silicon macOS 15+)"
fi

tr_section "Docker & Pinned Dual-Engine Test Images"
if tr_has_cmd docker && docker info >/dev/null 2>&1; then
  check_pass "Docker daemon reachable ($(docker info --format '{{.ServerVersion}}'))"
  for img in "mysql:8.4.4" "postgres:17.2"; do
    if docker image inspect "$img" >/dev/null 2>&1; then
      check_pass "Docker image cached: $img"
    else
      check_warn "Docker image not cached locally yet: $img (run ./scripts/dev-dbs.sh up or docker pull $img)"
    fi
  done
else
  check_warn "Docker daemon unavailable (required for scripts/dev-dbs.sh & scripts/test-dbs.sh)"
fi

for tool in openssl python3 jq; do
  if tr_has_cmd "$tool"; then
    check_pass "$tool available"
  else
    check_fail "$tool missing"
  fi
done

tr_section "Repository Assets (icon/ & Design Guard)"
REQUIRED_ASSETS=(
  "icon/TableRay.icon/icon.json"
  "icon/Classic.xcassets/Contents.json"
  "icon/TableRayUI.xcassets/TableRayArtwork.imageset/Contents.json"
  "icon/TableRayUI.xcassets/TableRayMenuTemplate.imageset/Contents.json"
  "icon/TableRayUI.xcassets/TableRayBusyTemplate.imageset/Contents.json"
  "icon/TableRayUI.xcassets/TableRayAttentionTemplate.imageset/Contents.json"
  "icon/Mark/TableRay-Mark.svg"
)
for asset in "${REQUIRED_ASSETS[@]}"; do
  if [[ -f "$REPO_ROOT/$asset" ]]; then
    check_pass "Asset present: $asset"
  else
    check_fail "Missing required asset: $asset"
  fi
done

if [[ -d "$REPO_ROOT/TableRay-Light-Dark" ]]; then
  check_warn "Ignored raw package TableRay-Light-Dark/ exists locally; ensure it is never referenced or committed"
fi

echo ""
if [[ "$FAILURES" -gt 0 ]]; then
  tr_die "doctor.sh found $FAILURES blocking issue(s)."
fi
tr_info "doctor.sh completed with 0 blocking issues."
