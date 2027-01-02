#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

tr_require_cmd docker "Docker is required to run multi-version database matrix acceptance."
tr_require_cmd cargo "Rust/Cargo is required."

MYSQL_IMAGES=(
  "mysql:5.7.44|mysql|tier2|mysql_official"
  "mysql:8.0.40|mysql|tier1|mysql_official"
  "mysql:8.4.4|mysql|tier1|mysql_official"
  "mysql:9.1|mysql|tier2|mysql_official"
  "mariadb:11.4|mysql|tier3|mariadb"
)

PG_IMAGES=(
  "postgres:12|postgres|tier2|postgres_official"
  "postgres:14|postgres|tier1|postgres_official"
  "postgres:16|postgres|tier1|postgres_official"
  "postgres:17.2|postgres|tier1|postgres_official"
)

SELECTED=()
CUSTOM_IMAGE=""

while [[ $# -gt 0 ]]; do
  case "$1" in
    --mysql-all) SELECTED+=("${MYSQL_IMAGES[@]}"); shift ;;
    --pg-all) SELECTED+=("${PG_IMAGES[@]}"); shift ;;
    --all) SELECTED+=("${MYSQL_IMAGES[@]}" "${PG_IMAGES[@]}"); shift ;;
    --image)
      shift
      [[ $# -gt 0 ]] || tr_die "--image requires a Docker image tag (e.g. mysql:5.7.44 or postgres:14)."
      CUSTOM_IMAGE="$1"
      shift
      ;;
    *)
      tr_die "Unknown argument '$1'. Usage: $0 [--mysql-all|--pg-all|--all|--image <tag>]"
      ;;
  esac
done

if [[ -n "$CUSTOM_IMAGE" ]]; then
  case "$CUSTOM_IMAGE" in
    mariadb:*) SELECTED+=("${CUSTOM_IMAGE}|mysql|tier3|mariadb") ;;
    mysql:5.7*) SELECTED+=("${CUSTOM_IMAGE}|mysql|tier2|mysql_official") ;;
    mysql:8.0*|mysql:8.4*) SELECTED+=("${CUSTOM_IMAGE}|mysql|tier1|mysql_official") ;;
    mysql:9.*) SELECTED+=("${CUSTOM_IMAGE}|mysql|tier2|mysql_official") ;;
    postgres:12*|postgres:13*|postgres:18*) SELECTED+=("${CUSTOM_IMAGE}|postgres|tier2|postgres_official") ;;
    postgres:14*|postgres:15*|postgres:16*|postgres:17*) SELECTED+=("${CUSTOM_IMAGE}|postgres|tier1|postgres_official") ;;
    postgres:10*|postgres:11*) SELECTED+=("${CUSTOM_IMAGE}|postgres|tier3|postgres_official") ;;
    *) tr_die "Unsupported custom image '$CUSTOM_IMAGE'." ;;
  esac
fi

if [[ ${#SELECTED[@]} -eq 0 ]]; then
  SELECTED=("${MYSQL_IMAGES[@]}" "${PG_IMAGES[@]}")
fi

ACTIVE_CONTAINER=""
cleanup_container() {
  if [[ -n "$ACTIVE_CONTAINER" ]]; then
    docker rm -f "$ACTIVE_CONTAINER" >/dev/null 2>&1 || true
    ACTIVE_CONTAINER=""
  fi
}
trap cleanup_container EXIT

# Pre-build tableray-acceptance once to avoid recompiling per image.
tr_section "Building tableray-acceptance binary"
cargo build --manifest-path "$REPO_ROOT/engine/Cargo.toml" -p tableray-acceptance

PASS_COUNT=0
FAIL_COUNT=0
SUMMARY_LINES=()

run_single_target() {
  local spec="$1"
  IFS='|' read -r image engine expected_tier expected_flavor <<<"$spec"
  local safe_name
  safe_name="tableray-me1-$(echo "$image" | tr ':/.' '---')-$$"
  local host_port
  if [[ "$engine" == "mysql" ]]; then
    host_port="${TABLERAY_ME1_MYSQL_PORT:-23306}"
  else
    host_port="${TABLERAY_ME1_PG_PORT:-25432}"
  fi

  tr_section "ME1 Matrix Target: $image (engine=$engine expected_tier=$expected_tier)"

  cleanup_container
  ACTIVE_CONTAINER="$safe_name"

  if [[ "$engine" == "mysql" ]]; then
    local extra_args=()
    local platform_args=()
    if [[ "$image" == mysql:5.7* && "$(uname -m)" == "arm64" ]]; then
      platform_args=(--platform linux/amd64)
    fi
    if [[ "$image" == mariadb:* ]]; then
      docker run -d --name "$safe_name" \
        -e MARIADB_ROOT_PASSWORD=tableray_me1_root \
        -e MARIADB_DATABASE=tableray_me1 \
        -p "127.0.0.1:${host_port}:3306" \
        "$image" >/dev/null
    else
      if [[ "$image" == mysql:5.7* ]]; then
        extra_args=(--character-set-server=utf8mb4 --collation-server=utf8mb4_unicode_ci)
      fi
      docker run -d --name "$safe_name" \
        ${platform_args[@]+"${platform_args[@]}"} \
        -e MYSQL_ROOT_PASSWORD=tableray_me1_root \
        -e MYSQL_DATABASE=tableray_me1 \
        -p "127.0.0.1:${host_port}:3306" \
        "$image" ${extra_args[@]+"${extra_args[@]}"} >/dev/null
    fi

    local ready=0
    local cli_bin="mysql"
    if [[ "$image" == mariadb:* ]]; then
      cli_bin="mariadb"
    fi
    for _ in $(seq 1 90); do
      if docker exec "$safe_name" "$cli_bin" -h 127.0.0.1 -P 3306 -uroot -ptableray_me1_root -e "SELECT 1" >/dev/null 2>&1; then
        ready=1
        break
      fi
      sleep 1
    done
    if [[ "$ready" -ne 1 ]]; then
      tr_warn "Container $image failed to become ready within 90s."
      docker logs --tail 40 "$safe_name" || true
      cleanup_container
      return 1
    fi

    docker exec -i "$safe_name" "$cli_bin" -h 127.0.0.1 -P 3306 -uroot -ptableray_me1_root < "$REPO_ROOT/fixtures/me1/mysql-me1-init.sql"

    TABLERAY_ME1_ENGINE="mysql" \
    TABLERAY_ME1_HOST="127.0.0.1" \
    TABLERAY_ME1_PORT="$host_port" \
    TABLERAY_ME1_USER="root" \
    TABLERAY_ME1_PASSWORD="tableray_me1_root" \
    TABLERAY_ME1_DATABASE="tableray_me1" \
    TABLERAY_ME1_EXPECTED_TIER="$expected_tier" \
    TABLERAY_ME1_EXPECTED_FLAVOR="$expected_flavor" \
    TABLERAY_ME1_TLS_MODE="disabled" \
    "$REPO_ROOT/engine/target/debug/tableray-acceptance" --suite me1
  else
    docker run -d --name "$safe_name" \
      -e POSTGRES_USER=postgres \
      -e POSTGRES_PASSWORD=tableray_me1_root \
      -e POSTGRES_DB=tableray_me1 \
      -p "127.0.0.1:${host_port}:5432" \
      "$image" >/dev/null

    local ready=0
    for _ in $(seq 1 90); do
      if docker exec -e PGPASSWORD=tableray_me1_root "$safe_name" psql -h 127.0.0.1 -U postgres -d tableray_me1 -tAc "SELECT 1" >/dev/null 2>&1; then
        ready=1
        break
      fi
      sleep 1
    done
    if [[ "$ready" -ne 1 ]]; then
      tr_warn "Container $image failed to become ready within 90s."
      docker logs --tail 40 "$safe_name" || true
      cleanup_container
      return 1
    fi

    docker exec -i -e PGPASSWORD=tableray_me1_root "$safe_name" psql -h 127.0.0.1 -U postgres -d tableray_me1 -v ON_ERROR_STOP=1 < "$REPO_ROOT/fixtures/me1/postgres-me1-init.sql" >/dev/null

    TABLERAY_ME1_ENGINE="postgres" \
    TABLERAY_ME1_HOST="127.0.0.1" \
    TABLERAY_ME1_PORT="$host_port" \
    TABLERAY_ME1_USER="postgres" \
    TABLERAY_ME1_PASSWORD="tableray_me1_root" \
    TABLERAY_ME1_DATABASE="tableray_me1" \
    TABLERAY_ME1_SCHEMA="tableray_me1" \
    TABLERAY_ME1_EXPECTED_TIER="$expected_tier" \
    TABLERAY_ME1_EXPECTED_FLAVOR="$expected_flavor" \
    TABLERAY_ME1_TLS_MODE="disabled" \
    "$REPO_ROOT/engine/target/debug/tableray-acceptance" --suite me1
  fi

  cleanup_container
}

for spec in "${SELECTED[@]}"; do
  IFS='|' read -r image _ _ _ <<<"$spec"
  if run_single_target "$spec"; then
    PASS_COUNT=$((PASS_COUNT + 1))
    SUMMARY_LINES+=("PASS  $image")
  else
    FAIL_COUNT=$((FAIL_COUNT + 1))
    SUMMARY_LINES+=("FAIL  $image")
  fi
done

tr_section "ME1 Multi-Version Matrix Summary (pass=$PASS_COUNT fail=$FAIL_COUNT)"
for line in "${SUMMARY_LINES[@]}"; do
  echo "  $line"
done

if [[ "$FAIL_COUNT" -gt 0 ]]; then
  exit 1
fi
