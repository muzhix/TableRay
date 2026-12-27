#!/usr/bin/env bash
set -euo pipefail
source "$(cd "$(dirname "$0")" && pwd)/lib.sh"

MYSQL_IMAGE="mysql:8.4.4"
PG_IMAGE="postgres:17.2"
MYSQL_CONTAINER="tableray-m0-mysql"
PG_CONTAINER="tableray-m0-postgres"

MYSQL_PORT="${TABLERAY_TEST_MYSQL_PORT:-13306}"
PG_PORT="${TABLERAY_TEST_PG_PORT:-15432}"
CERT_DIR="$REPO_ROOT/fixtures/.generated/certs"

require_docker() {
  tr_require_cmd docker "Docker or OrbStack is required for local dual-engine testing."
  if ! docker info >/dev/null 2>&1; then
    tr_die "Docker daemon is not running. Start Docker/OrbStack and retry."
  fi
}

wait_for_mysql() {
  tr_info "Waiting for $MYSQL_CONTAINER ($MYSQL_IMAGE) on 127.0.0.1:$MYSQL_PORT ..."
  for _ in $(seq 1 60); do
    if docker exec "$MYSQL_CONTAINER" mysqladmin ping -h 127.0.0.1 -uroot -ptableray_m0_root_pass --silent >/dev/null 2>&1; then
      # Also verify fixture DB and user exist (entrypoint init completed)
      if docker exec "$MYSQL_CONTAINER" mysql -h 127.0.0.1 -utableray_rw -ptableray_m0_rw_pass -e "SELECT 1 FROM tableray_m0.type_matrix LIMIT 1" >/dev/null 2>&1; then
        tr_info "MySQL 8.4.4 is ready (TLS enabled)."
        return 0
      fi
    fi
    sleep 1
  done
  docker logs --tail 40 "$MYSQL_CONTAINER" >&2 || true
  tr_die "Timed out waiting for $MYSQL_CONTAINER."
}

wait_for_pg() {
  tr_info "Waiting for $PG_CONTAINER ($PG_IMAGE) on 127.0.0.1:$PG_PORT ..."
  for _ in $(seq 1 60); do
    if docker exec "$PG_CONTAINER" pg_isready -U postgres -d tableray_m0 >/dev/null 2>&1; then
      if docker exec -e PGPASSWORD=tableray_m0_rw_pass "$PG_CONTAINER" psql -h 127.0.0.1 -U tableray_rw -d tableray_m0 -tAc "SELECT count(*) FROM public.type_matrix" >/dev/null 2>&1; then
        tr_info "PostgreSQL 17.2 is ready (TLS enabled)."
        return 0
      fi
    fi
    sleep 1
  done
  docker logs --tail 40 "$PG_CONTAINER" >&2 || true
  tr_die "Timed out waiting for $PG_CONTAINER."
}

cmd_up() {
  require_docker
  tr_require_cmd openssl "OpenSSL is required to generate ephemeral test TLS certificates."

  "$REPO_ROOT/fixtures/m0/gen-certs.sh" "$CERT_DIR"

  if ! docker ps --format '{{.Names}}' | grep -qx "$MYSQL_CONTAINER"; then
    docker rm -f "$MYSQL_CONTAINER" >/dev/null 2>&1 || true
    tr_info "Starting $MYSQL_CONTAINER ($MYSQL_IMAGE) on 127.0.0.1:$MYSQL_PORT ..."
    docker run -d \
      --name "$MYSQL_CONTAINER" \
      -p "127.0.0.1:${MYSQL_PORT}:3306" \
      -e MYSQL_ROOT_PASSWORD=tableray_m0_root_pass \
      -e MYSQL_DATABASE=tableray_m0 \
      -v "$CERT_DIR:/certs:ro" \
      -v "$REPO_ROOT/fixtures/m0/mysql-init.sql:/docker-entrypoint-initdb.d/01-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m1/mysql-init.sql:/docker-entrypoint-initdb.d/02-m1-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m2/mysql-init.sql:/docker-entrypoint-initdb.d/03-m2-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m3/mysql-init.sql:/docker-entrypoint-initdb.d/04-m3-init.sql:ro" \
      "$MYSQL_IMAGE" \
      --ssl-ca=/certs/ca.crt \
      --ssl-cert=/certs/server.crt \
      --ssl-key=/certs/server.key \
      --require-secure-transport=OFF >/dev/null
  else
    tr_info "$MYSQL_CONTAINER is already running."
  fi

  if ! docker ps --format '{{.Names}}' | grep -qx "$PG_CONTAINER"; then
    docker rm -f "$PG_CONTAINER" >/dev/null 2>&1 || true
    tr_info "Starting $PG_CONTAINER ($PG_IMAGE) on 127.0.0.1:$PG_PORT ..."
    # Postgres requires server.key owned by postgres user with mode 0600; copy inside container before exec.
    docker run -d \
      --name "$PG_CONTAINER" \
      -p "127.0.0.1:${PG_PORT}:5432" \
      -e POSTGRES_PASSWORD=tableray_m0_root_pass \
      -e POSTGRES_DB=tableray_m0 \
      -e POSTGRES_INITDB_ARGS="--auth-host=scram-sha-256 --auth-local=scram-sha-256" \
      -v "$CERT_DIR:/certs-ro:ro" \
      -v "$REPO_ROOT/fixtures/m0/postgres-init.sql:/docker-entrypoint-initdb.d/01-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m1/postgres-init.sql:/docker-entrypoint-initdb.d/02-m1-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m2/postgres-init.sql:/docker-entrypoint-initdb.d/03-m2-init.sql:ro" \
      -v "$REPO_ROOT/fixtures/m3/postgres-init.sql:/docker-entrypoint-initdb.d/04-m3-init.sql:ro" \
      "$PG_IMAGE" \
      bash -c '
        mkdir -p /var/lib/postgresql/certs &&
        cp /certs-ro/ca.crt /certs-ro/server.crt /certs-ro/server.key /var/lib/postgresql/certs/ &&
        chown postgres:postgres /var/lib/postgresql/certs/* &&
        chmod 600 /var/lib/postgresql/certs/server.key &&
        exec docker-entrypoint.sh postgres \
          -c ssl=on \
          -c ssl_ca_file=/var/lib/postgresql/certs/ca.crt \
          -c ssl_cert_file=/var/lib/postgresql/certs/server.crt \
          -c ssl_key_file=/var/lib/postgresql/certs/server.key \
          -c password_encryption=scram-sha-256
      ' >/dev/null
  else
    tr_info "$PG_CONTAINER is already running."
  fi

  wait_for_mysql
  wait_for_pg
  tr_info "Dual-engine test databases ready: MySQL=127.0.0.1:$MYSQL_PORT, Postgres=127.0.0.1:$PG_PORT"
}

cmd_down() {
  require_docker
  docker rm -f "$MYSQL_CONTAINER" "$PG_CONTAINER" >/dev/null 2>&1 || true
  tr_info "Stopped and removed $MYSQL_CONTAINER and $PG_CONTAINER."
}

cmd_status() {
  require_docker
  docker ps -a --filter "name=tableray-m0-" --format "table {{.Names}}\t{{.Image}}\t{{.Status}}\t{{.Ports}}"
}

ACTION="${1:-}"
case "$ACTION" in
  up) cmd_up ;;
  down) cmd_down ;;
  reset) cmd_down; rm -rf "$CERT_DIR"; cmd_up ;;
  status) cmd_status ;;
  *)
    tr_die "Usage: $0 {up|down|reset|status}"
    ;;
esac
