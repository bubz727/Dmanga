#!/usr/bin/env bash
# Dmanga Linux / macOS Installer Script
# Usage: curl -fsSL https://raw.githubusercontent.com/bubz727/Dmanga/main/install.sh | bash

set -euo pipefail

echo "=== Dmanga Installer (Linux / macOS) ==="

# 1. OS & Architecture Detection
OS_RAW="$(uname -s)"
case "$OS_RAW" in
  Linux*)  TARGET_OS="linux" ;;
  Darwin*) TARGET_OS="macos" ;;
  *)
    echo "Error: Unsupported OS $OS_RAW" >&2
    exit 1
    ;;
esac

ARCH_RAW="$(uname -m)"
case "$ARCH_RAW" in
  x86_64|amd64)  TARGET_ARCH="x86_64" ;;
  aarch64|arm64) TARGET_ARCH="arm64" ;;
  *)
    echo "Error: Unsupported architecture $ARCH_RAW" >&2
    exit 1
    ;;
esac

BUNDLE_NAME="dmanga-${TARGET_OS}-${TARGET_ARCH}"
ASSET_NAME="${BUNDLE_NAME}.tar.gz"
echo "[*] Detected platform: ${TARGET_OS}/${TARGET_ARCH} (${ASSET_NAME})"

# 2. Fetch Latest Release Info (with pre-release fallback)
echo "[*] Fetching latest release information..."
RELEASE_JSON="$(curl -fsSL -H "User-Agent: Dmanga-Installer" "https://api.github.com/repos/bubz727/Dmanga/releases/latest" 2>/dev/null || true)"

if [ -z "$RELEASE_JSON" ] || ! echo "$RELEASE_JSON" | grep -q '"tag_name"'; then
  RELEASE_JSON="$(curl -fsSL -H "User-Agent: Dmanga-Installer" "https://api.github.com/repos/bubz727/Dmanga/releases?per_page=10" 2>/dev/null || true)"
fi

if [ -z "$RELEASE_JSON" ] || ! echo "$RELEASE_JSON" | grep -q '"tag_name"'; then
  echo "Error: Failed to fetch release information from GitHub." >&2
  exit 1
fi

TAG="$(echo "$RELEASE_JSON" | grep -m 1 '"tag_name":' | sed -E 's/.*"tag_name":\s*"([^"]+)".*/\1/')"
echo "[+] Latest version: ${TAG}"

DOWNLOAD_URL="$(echo "$RELEASE_JSON" | grep -E "browser_download_url.*${ASSET_NAME}\"" | head -n 1 | sed -E 's/.*"browser_download_url":\s*"([^"]+)".*/\1/')"
CHECKSUM_URL="$(echo "$RELEASE_JSON" | grep -E "browser_download_url.*(SHA256SUMS|checksums)\.txt\"" | head -n 1 | sed -E 's/.*"browser_download_url":\s*"([^"]+)".*/\1/')"

if [ -z "$DOWNLOAD_URL" ]; then
  echo "Error: Release bundle '${ASSET_NAME}' not found in release ${TAG}." >&2
  exit 1
fi

# 3. Installation Directories (install bundle in lib/dmanga and symlink into bin/dmanga)
if [ "$(id -u)" -eq 0 ]; then
  BIN_DIR="/usr/local/bin"
  LIB_DIR="/usr/local/lib/dmanga"
else
  BIN_DIR="${HOME}/.local/bin"
  LIB_DIR="${HOME}/.local/lib/dmanga"
fi

TMP_DIR="$(mktemp -d)"
trap 'rm -rf "$TMP_DIR"' EXIT
ARCHIVE_PATH="${TMP_DIR}/${ASSET_NAME}"

# 4. Download Bundle
echo "[*] Downloading ${ASSET_NAME}..."
curl -fsSL -o "$ARCHIVE_PATH" "$DOWNLOAD_URL"

# 5. SHA-256 Checksum Verification
if [ -n "$CHECKSUM_URL" ]; then
  echo "[*] Verifying SHA-256 checksum..."
  CHECKSUMS="$(curl -fsSL "$CHECKSUM_URL" || true)"
  EXPECTED_HASH="$(echo "$CHECKSUMS" | grep "${ASSET_NAME}" | awk '{print $1}' | head -n 1)"
  if [ -n "$EXPECTED_HASH" ]; then
    if command -v sha256sum >/dev/null 2>&1; then
      ACTUAL_HASH="$(sha256sum "$ARCHIVE_PATH" | awk '{print $1}')"
    else
      ACTUAL_HASH="$(shasum -a 256 "$ARCHIVE_PATH" | awk '{print $1}')"
    fi
    if [ "$ACTUAL_HASH" != "$EXPECTED_HASH" ]; then
      echo "Error: Checksum mismatch! Expected ${EXPECTED_HASH}, got ${ACTUAL_HASH}" >&2
      exit 1
    fi
    echo "[OK] Checksum verified successfully."
  fi
fi

# 6. Extract Bundle & Symlink Executable
echo "[*] Installing bundle to ${LIB_DIR}..."
tar -xzf "$ARCHIVE_PATH" -C "$TMP_DIR"
rm -rf "$LIB_DIR"
mkdir -p "$LIB_DIR" "$BIN_DIR"

if [ -d "${TMP_DIR}/${BUNDLE_NAME}" ]; then
  cp -R "${TMP_DIR}/${BUNDLE_NAME}/." "$LIB_DIR/"
else
  cp -R "${TMP_DIR}/." "$LIB_DIR/"
fi

chmod +x "${LIB_DIR}/dmanga"
ln -sf "${LIB_DIR}/dmanga" "${BIN_DIR}/dmanga"

# 7. PATH Check
case ":$PATH:" in
  *":$BIN_DIR:"*) ;;
  *)
    echo "[!] Notice: '${BIN_DIR}' is not in your current PATH."
    echo "    Add the following line to your shell profile (~/.bashrc or ~/.zshrc):"
    echo "      export PATH=\"\$PATH:${BIN_DIR}\""
    ;;
esac

echo ""
echo "[OK] Dmanga ${TAG} was successfully installed to: ${LIB_DIR}"
echo "     Symlink: ${BIN_DIR}/dmanga"
echo "Run 'dmanga' to launch the TUI, or 'dmanga doctor' to verify your setup."
