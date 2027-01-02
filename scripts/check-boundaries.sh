#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd cargo "Rust/Cargo is required."
tr_require_cmd python3 "Python 3 is required to validate crate DAG metadata."

tr_section "Checking Rust Crate DAG & Forbidden Dependencies"

python3 - "$REPO_ROOT" <<'PY'
import json
import pathlib
import subprocess
import sys

repo_root = pathlib.Path(sys.argv[1])
manifest = repo_root / "engine" / "Cargo.toml"

# 1. Validate internal workspace crate DAG (no cycles, no unauthorized edges)
meta_no_deps = json.loads(
    subprocess.check_output(
        ["cargo", "metadata", "--manifest-path", str(manifest), "--no-deps", "--format-version", "1"],
        text=True,
    )
)

internal_names = {pkg["name"] for pkg in meta_no_deps["packages"]}
allowed_internal_deps = {
    "tableray-domain": set(),
    "tableray-transport": {"tableray-domain"},
    "tableray-runtime": {"tableray-domain"},
    "tableray-mysql": {"tableray-domain", "tableray-transport"},
    "tableray-postgres": {"tableray-domain", "tableray-transport"},
    "tableray-sqlite": {"tableray-domain"},
    "tableray-libsql": {"tableray-domain", "tableray-transport"},
    "tableray-clickhouse": {"tableray-domain", "tableray-transport"},
    "tableray-ffi": {
        "tableray-domain",
        "tableray-runtime",
        "tableray-mysql",
        "tableray-postgres",
        "tableray-sqlite",
        "tableray-libsql",
        "tableray-clickhouse",
    },
    "tableray-acceptance": {
        "tableray-domain",
        "tableray-runtime",
        "tableray-mysql",
        "tableray-postgres",
        "tableray-sqlite",
        "tableray-libsql",
        "tableray-clickhouse",
    },
}

errors = []

missing = set(allowed_internal_deps) - internal_names
if missing:
    errors.append(f"Missing expected workspace crates: {sorted(missing)}")

for pkg in meta_no_deps["packages"]:
    name = pkg["name"]
    if name not in allowed_internal_deps:
        errors.append(f"Unexpected workspace crate '{name}' not registered in check-boundaries.sh")
        continue
    actual_internal = {
        dep["name"]
        for dep in pkg["dependencies"]
        if dep["name"] in internal_names
    }
    forbidden = actual_internal - allowed_internal_deps[name]
    if forbidden:
        errors.append(f"Crate '{name}' has forbidden internal dependency(ies): {sorted(forbidden)}")

# 2. Validate resolved transitive dependency restrictions for the active host platform
host_triple = None
for line in subprocess.check_output(["rustc", "-vV"], text=True).splitlines():
    if line.startswith("host: "):
        host_triple = line.split("host: ", 1)[1].strip()
        break
if not host_triple:
    raise RuntimeError("Could not determine rustc host triple")

meta_full = json.loads(
    subprocess.check_output(
        [
            "cargo",
            "metadata",
            "--manifest-path",
            str(manifest),
            "--format-version",
            "1",
            "--filter-platform",
            host_triple,
        ],
        text=True,
    )
)

pkg_by_id = {pkg["id"]: pkg["name"] for pkg in meta_full["packages"]}
resolve_nodes = {node["id"]: node["deps"] for node in meta_full["resolve"]["nodes"]}

def transitive_dep_names(root_name: str) -> set[str]:
    roots = [pid for pid, pname in pkg_by_id.items() if pname == root_name]
    visited = set()
    stack = list(roots)
    while stack:
        cur = stack.pop()
        for dep in resolve_nodes.get(cur, []):
            dep_id = dep["pkg"]
            if dep_id not in visited:
                visited.add(dep_id)
                stack.append(dep_id)
    return {pkg_by_id[pid] for pid in visited}

domain_forbidden = {"tokio", "rustls", "rusqlite", "mysql_async", "tokio-postgres", "tokio-postgres-rustls"}
domain_deps = transitive_dep_names("tableray-domain")
domain_violations = domain_deps & domain_forbidden
if domain_violations:
    errors.append(f"tableray-domain violates pure no-I/O boundary via transitive deps: {sorted(domain_violations)}")

workspace_forbidden = {"openssl-sys", "native-tls"}
all_pkg_names = set(pkg_by_id.values())
ws_violations = all_pkg_names & workspace_forbidden
if ws_violations:
    errors.append(f"Workspace contains forbidden TLS dependency(ies): {sorted(ws_violations)}")

# 3. Validate Swift & asset redlines if apps/macos exists
apps_macos = repo_root / "apps" / "macos"
if apps_macos.exists():
    for path in apps_macos.rglob("*"):
        if not path.is_file():
            continue
        if any(part in {".build", "build", "DerivedData", "Binaries"} for part in path.parts):
            continue
        if path.suffix in {".png", ".icns", ".a", ".dylib", ".framework"}:
            continue
        text = path.read_text(encoding="utf-8", errors="ignore")
        rel = path.relative_to(repo_root).as_posix()

        if "TableRay-Light-Dark" in text:
            errors.append(f"Forbidden reference to ignored raw icon package 'TableRay-Light-Dark' in {rel}")

        if rel.startswith("apps/macos/Packages/TableRayApp/Sources/") and not rel.startswith("apps/macos/Packages/TableRayApp/Sources/TableRayApp/Services/EngineClient"):
            if "import TableRayBridge" in text:
                errors.append(f"Only Services/EngineClient may import TableRayBridge (violation in {rel})")

        if rel.startswith("apps/macos/Packages/TableRayApp/Sources/"):
            if "Bundle.module" in text and any(tok in text for tok in ("TableRayArtwork", "TableRayMenuTemplate", "TableRayBusyTemplate", "TableRayAttentionTemplate")):
                errors.append(f"Icon assets must load from Bundle.main via DesignSystem/AppAssets, not Bundle.module ({rel})")

    pbxproj = apps_macos / "TableRay.xcodeproj" / "project.pbxproj"
    if pbxproj.exists():
        pbx_text = pbxproj.read_text(encoding="utf-8", errors="ignore")
        if "TableRay.icon" in pbx_text and "Classic.xcassets" in pbx_text:
            errors.append("TableRay.xcodeproj must not reference both icon/TableRay.icon and icon/Classic.xcassets simultaneously (DESIGN.md §2.2)")

# 4. Validate tableray-runtime contains zero concrete EngineKind::<Variant> branches in non-test source (ADR-0014 / ADR-0015)
runtime_src = repo_root / "engine" / "crates" / "runtime" / "src"
if runtime_src.exists():
    import re
    forbidden_engine_re = re.compile(r"\bEngineKind::(?!ALL\b)[A-Z][A-Za-z0-9_]*\b")
    for rs_path in sorted(runtime_src.rglob("*.rs")):
        text = rs_path.read_text(encoding="utf-8", errors="ignore")
        # Stop scanning at `#[cfg(test)]` so unit tests remain free to construct concrete fixtures.
        non_test_text = text.split("#[cfg(test)]", 1)[0]
        # Strip line comments (`//...`) and block comments (`/*...*/`) before checking.
        stripped = re.sub(r"/\*.*?\*/", "", non_test_text, flags=re.DOTALL)
        for line_no, raw_line in enumerate(stripped.splitlines(), start=1):
            code_part = raw_line.split("//", 1)[0]
            if forbidden_engine_re.search(code_part):
                rel = rs_path.relative_to(repo_root).as_posix()
                errors.append(
                    f"tableray-runtime must not branch on concrete EngineKind variants outside tests ({rel}:{line_no}): {code_part.strip()}"
                )

if errors:
    for err in errors:
        print(f"[BOUNDARY VIOLATION] {err}", file=sys.stderr)
    sys.exit(1)

print("Rust 7-crate DAG, no-I/O domain guard, runtime zero-EngineKind guard, rustls-only guard, and Swift/asset boundary checks passed.")
PY

tr_info "check-boundaries.sh passed."
