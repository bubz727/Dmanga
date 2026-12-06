#!/usr/bin/env bash
# Dmanga Linux / macOS Uninstaller Script
# Usage:
#   curl -fsSL https://raw.githubusercontent.com/bubz727/Dmanga/main/uninstall.sh | bash
#   ./uninstall.sh [--purge] [--yes]

set -euo pipefail

PURGE=0
ASSUME_YES=0

for arg in "$@"; do
  case "$arg" in
    --purge) PURGE=1 ;;
    -y|--yes) ASSUME_YES=1 ;;
    *)
      echo "Unknown option: $arg" >&2
      echo "Usage: uninstall.sh [--purge] [--yes]" >&2
      exit 1
      ;;
  esac
done

if [ "$(id -u)" -eq 0 ]; then
  BIN_PATH="/usr/local/bin/dmanga"
  LIB_DIR="/usr/local/lib/dmanga"
else
  BIN_PATH="${HOME}/.local/bin/dmanga"
  LIB_DIR="${HOME}/.local/lib/dmanga"
fi

if [ -n "${DMANGA_DATA_DIR:-}" ]; then
  DATA_DIR="$DMANGA_DATA_DIR"
else
  case "$(uname -s)" in
    Darwin*) DATA_DIR="${HOME}/Library/Application Support/Dmanga" ;;
    *)       DATA_DIR="${XDG_DATA_HOME:-${HOME}/.local/share}/Dmanga" ;;
  esac
fi

echo "Dmanga Uninstaller (Linux / macOS)"
echo "  Install directory : ${LIB_DIR}"
echo "  Symlink           : ${BIN_PATH}"
if [ "$PURGE" -eq 1 ]; then
  echo "  App data directory: ${DATA_DIR}"
else
  echo "  App data directory: kept (${DATA_DIR}) (pass --purge to remove)"
fi
echo "  Manga downloads   : kept (never deleted by uninstall)"

if [ "$ASSUME_YES" -eq 0 ]; then
  if [ -r /dev/tty ]; then
    printf "\nProceed with uninstall? [y/N]: " > /dev/tty
    read -r reply < /dev/tty || reply=""
  elif [ -t 0 ]; then
    printf "\nProceed with uninstall? [y/N]: "
    read -r reply || reply=""
  else
    echo "Non-interactive shell detected. Re-run with --yes (e.g. curl ... | bash -s -- --yes)." >&2
    exit 1
  fi
  case "$reply" in
    y|Y|yes|YES|Yes) ;;
    *)
      echo "Uninstall cancelled."
      exit 0
      ;;
  esac
fi

if [ -L "$BIN_PATH" ] || [ -f "$BIN_PATH" ]; then
  rm -f "$BIN_PATH"
  echo "[OK] Removed symlink: ${BIN_PATH}"
else
  echo "[--] Symlink not found: ${BIN_PATH}"
fi

if [ -d "$LIB_DIR" ]; then
  rm -rf "$LIB_DIR"
  echo "[OK] Removed install directory: ${LIB_DIR}"
else
  echo "[--] Install directory not found: ${LIB_DIR}"
fi

if [ "$PURGE" -eq 1 ]; then
  if [ -d "$DATA_DIR" ]; then
    rm -rf "$DATA_DIR"
    echo "[OK] Removed app data: ${DATA_DIR}"
  else
    echo "[--] App data directory not found: ${DATA_DIR}"
  fi
fi

echo ""
echo "Dmanga has been uninstalled."
