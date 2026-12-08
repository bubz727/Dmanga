#!/usr/bin/env bash
# Builds a self-contained Linux/macOS release bundle for Dmanga:
#   dist/dmanga-<os>-<arch>.tar.gz
#     ├── dmanga
#     ├── keiyoushi-engine.jar
#     ├── haruneko-engine.js
#     ├── haruneko-catalog.json
#     └── jre/  (minimal jlink runtime)

set -euo pipefail

REPO_ROOT="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
cd "$REPO_ROOT"

OS_RAW="$(uname -s)"
case "$OS_RAW" in
  Linux*)  OS_NAME="linux" ;;
  Darwin*) OS_NAME="macos" ;;
  *)
    echo "Error: Unsupported OS $OS_RAW" >&2
    exit 1
    ;;
esac

ARCH_RAW="$(uname -m)"
case "$ARCH_RAW" in
  x86_64|amd64)  ARCH_NAME="x86_64" ;;
  aarch64|arm64) ARCH_NAME="arm64" ;;
  *)
    echo "Error: Unsupported architecture $ARCH_RAW" >&2
    exit 1
    ;;
esac

BUNDLE_NAME="dmanga-${OS_NAME}-${ARCH_NAME}"
DIST_DIR="${REPO_ROOT}/dist"
STAGE_DIR="${DIST_DIR}/${BUNDLE_NAME}"
ARCHIVE_PATH="${DIST_DIR}/${BUNDLE_NAME}.tar.gz"

echo "=== Building Dmanga Release (${BUNDLE_NAME}) ==="

echo "[1/5] Building Rust binary (--release)..."
cargo build --release

echo "[2/5] Building keiyoushi-engine.jar..."
(cd "${REPO_ROOT}/engines/keiyoushi" && ./gradlew shadowJar --no-daemon)

echo "[3/5] Building haruneko-engine.js and catalog..."
(cd "${REPO_ROOT}/engines/haruneko" && npm ci && npm run build)

rm -rf "$STAGE_DIR"
mkdir -p "$STAGE_DIR"
cp "${REPO_ROOT}/target/release/dmanga" "${STAGE_DIR}/dmanga"
chmod +x "${STAGE_DIR}/dmanga"
cp "${REPO_ROOT}/engines/keiyoushi/build/libs/keiyoushi-engine.jar" "${STAGE_DIR}/keiyoushi-engine.jar"
cp "${REPO_ROOT}/engines/haruneko/dist/haruneko-engine.js" "${STAGE_DIR}/haruneko-engine.js"
cp "${REPO_ROOT}/engines/haruneko/dist/haruneko-catalog.json" "${STAGE_DIR}/haruneko-catalog.json"

echo "[4/5] Creating minimal JRE via jlink..."
MODULES="java.base,java.desktop,java.logging,java.naming,java.net.http,java.sql,java.xml,jdk.crypto.ec,jdk.unsupported"
jlink \
  --add-modules "$MODULES" \
  --strip-debug \
  --no-man-pages \
  --no-header-files \
  --compress=2 \
  --output "${STAGE_DIR}/jre"

echo "[5/5] Packaging ${ARCHIVE_PATH}..."
rm -f "$ARCHIVE_PATH"
tar -C "$DIST_DIR" -czf "$ARCHIVE_PATH" "$BUNDLE_NAME"

if command -v sha256sum >/dev/null 2>&1; then
  HASH="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
else
  HASH="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
fi
echo "${HASH}  ${BUNDLE_NAME}.tar.gz" > "${DIST_DIR}/SHA256SUMS.txt"

echo "[OK] Release bundle created: ${ARCHIVE_PATH}"
echo "[OK] SHA-256: ${HASH}"
