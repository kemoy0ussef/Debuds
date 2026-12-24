#!/usr/bin/env bash
set -euo pipefail

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
DESKTOP_DIR="$(cd "${SCRIPT_DIR}/../.." && pwd)"
if [[ -x "${SCRIPT_DIR}/debuds" ]]; then
  RELEASE_DIR="${SCRIPT_DIR}"
else
  RELEASE_DIR="${DESKTOP_DIR}/target/release"
fi

BIN_DIR="${HOME}/.local/bin"
APP_DIR="${HOME}/.local/share/applications"
ICON_DIR="${HOME}/.local/share/icons/hicolor/scalable/apps"

if [[ ! -x "${RELEASE_DIR}/debuds" ]]; then
  echo "Release binary not found in ${SCRIPT_DIR} or ${RELEASE_DIR}." >&2
  echo "Build it first with: (cd \"${DESKTOP_DIR}\" && cargo build --release --workspace)" >&2
  exit 1
fi

install -d "${BIN_DIR}" "${APP_DIR}" "${ICON_DIR}"
install -m 755 "${RELEASE_DIR}/debuds" "${BIN_DIR}/debuds"
rm -f "${BIN_DIR}/debuds-daemon" "${BIN_DIR}/debuds-ui"
install -m 644 "${SCRIPT_DIR}/debuds.desktop" "${APP_DIR}/debuds.desktop"
install -m 644 "${SCRIPT_DIR}/debuds.svg" "${ICON_DIR}/debuds.svg"

if command -v update-desktop-database >/dev/null 2>&1; then
  update-desktop-database "${APP_DIR}" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
  gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo "Installed debuds to ${BIN_DIR}/debuds"
echo "Installed desktop entry to ${APP_DIR}/debuds.desktop"
echo "Installed icon to ${ICON_DIR}/debuds.svg"
