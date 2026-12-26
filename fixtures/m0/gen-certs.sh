#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
REPO_ROOT="$(cd "$SCRIPT_DIR/../.." && pwd)"
OUT_DIR="${1:-$REPO_ROOT/fixtures/.generated/certs}"

mkdir -p "$OUT_DIR"

if [[ -f "$OUT_DIR/ca.crt" && -f "$OUT_DIR/server.crt" && -f "$OUT_DIR/server.key" && -f "$OUT_DIR/untrusted-ca.crt" ]]; then
  echo "[gen-certs] Existing M0 test certificates found at $OUT_DIR"
  exit 0
fi

echo "[gen-certs] Generating ephemeral M0 test TLS certificates in $OUT_DIR ..."

# 1. Trusted test CA
openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -keyout "$OUT_DIR/ca.key" \
  -out "$OUT_DIR/ca.crt" \
  -subj "/CN=TableRay M0 Test CA" 2>/dev/null

# 2. Server cert signed by trusted CA with SAN = DNS:localhost ONLY
#    (Allows testing VerifyFull pass on 'localhost', VerifyFull reject on '127.0.0.1',
#     and VerifyCa pass on '127.0.0.1' against the same live DB containers.)
cat >"$OUT_DIR/server.ext" <<'EOF'
authorityKeyIdentifier=keyid,issuer
basicConstraints=CA:FALSE
keyUsage = digitalSignature, keyEncipherment
extendedKeyUsage = serverAuth
subjectAltName = DNS:localhost
EOF

openssl req -newkey rsa:2048 -nodes \
  -keyout "$OUT_DIR/server.key" \
  -out "$OUT_DIR/server.csr" \
  -subj "/CN=localhost" 2>/dev/null

openssl x509 -req -in "$OUT_DIR/server.csr" \
  -CA "$OUT_DIR/ca.crt" -CAkey "$OUT_DIR/ca.key" -CAcreateserial \
  -out "$OUT_DIR/server.crt" -days 30 \
  -extfile "$OUT_DIR/server.ext" 2>/dev/null

# 3. Unrelated untrusted CA (for negative VerifyCa / VerifyFull verification)
openssl req -x509 -newkey rsa:2048 -nodes -days 30 \
  -keyout "$OUT_DIR/untrusted-ca.key" \
  -out "$OUT_DIR/untrusted-ca.crt" \
  -subj "/CN=TableRay M0 Untrusted CA" 2>/dev/null

# 4. Separate key copy readable inside containers (Postgres copies and chowns in entrypoint)
chmod 0644 "$OUT_DIR/ca.crt" "$OUT_DIR/server.crt" "$OUT_DIR/untrusted-ca.crt" "$OUT_DIR/server.key"
chmod 0600 "$OUT_DIR/ca.key" "$OUT_DIR/untrusted-ca.key"
rm -f "$OUT_DIR/server.csr" "$OUT_DIR/server.ext" "$OUT_DIR/ca.srl"

echo "[gen-certs] Certificates ready in $OUT_DIR"
