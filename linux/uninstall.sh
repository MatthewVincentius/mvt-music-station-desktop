#!/usr/bin/env bash
set -euo pipefail

BIN_NAME="mvt-music-station"
rm -rf "${HOME}/.local/share/${BIN_NAME}"
rm -f "${HOME}/.local/bin/${BIN_NAME}"
rm -f "${HOME}/.local/share/applications/${BIN_NAME}.desktop"
rm -f "${HOME}/.local/share/icons/hicolor/256x256/apps/${BIN_NAME}.png"

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${HOME}/.local/share/applications" >/dev/null 2>&1 || true
fi

echo "MVT Music Station berhasil dihapus dari sistem."
echo "(Data playlist/like di ~/.local/share/com.mvt.music.station tetap disimpan.)"
