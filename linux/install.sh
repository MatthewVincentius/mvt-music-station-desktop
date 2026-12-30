#!/usr/bin/env bash
set -euo pipefail

APP_NAME="MVT Music Station"
BIN_NAME="mvt-music-station"
SCRIPT_DIR="$(cd "$(dirname "$0")" && pwd)"
INSTALL_DIR="${HOME}/.local/share/${BIN_NAME}"
BIN_LINK="${HOME}/.local/bin/${BIN_NAME}"
DESKTOP_DST="${HOME}/.local/share/applications/${BIN_NAME}.desktop"
ICON_DST="${HOME}/.local/share/icons/hicolor/256x256/apps/${BIN_NAME}.png"

echo "=== Installer ${APP_NAME} (Linux Universal) ==="

# 1. Cek & tawarkan install dependency runtime (yt-dlp, ffmpeg, zenity/kdialog)
if ! command -v yt-dlp >/dev/null 2>&1 || ! command -v ffmpeg >/dev/null 2>&1; then
    echo "Mendeteksi dependency belum lengkap (yt-dlp / ffmpeg)."
    if command -v pacman >/dev/null 2>&1; then
        echo "Distro Arch/CachyOS terdeteksi. Menjalankan pacman..."
        sudo pacman -S --needed --noconfirm yt-dlp ffmpeg alsa-lib libxkbcommon libxkbcommon-x11 wayland vulkan-icd-loader zenity || true
    elif command -v dnf >/dev/null 2>&1; then
        echo "Distro Fedora/RHEL terdeteksi. Menjalankan dnf..."
        sudo dnf install -y yt-dlp ffmpeg alsa-lib libxkbcommon libwayland-client libxkbcommon-x11 vulkan-loader zenity || true
    elif command -v apt-get >/dev/null 2>&1; then
        echo "Distro Debian/Ubuntu terdeteksi. Menjalankan apt..."
        sudo apt-get update && sudo apt-get install -y yt-dlp ffmpeg libasound2t64 libxkbcommon0 libxkbcommon-x11-0 libwayland-client0 libvulkan1 zenity || true
    elif command -v zypper >/dev/null 2>&1; then
        echo "Distro openSUSE terdeteksi. Menjalankan zypper..."
        sudo zypper install -y yt-dlp ffmpeg zenity || true
    else
        echo "Silakan install manual: yt-dlp, ffmpeg, alsa-lib, libxkbcommon, wayland, vulkan-loader"
    fi
fi

# 2. Salin binary & assets

mkdir -p "${INSTALL_DIR}" "${HOME}/.local/bin" \
         "${HOME}/.local/share/applications" \
         "${HOME}/.local/share/icons/hicolor/256x256/apps"

cp "${SCRIPT_DIR}/${BIN_NAME}" "${INSTALL_DIR}/${BIN_NAME}"
chmod +x "${INSTALL_DIR}/${BIN_NAME}"
install -m755 "${SCRIPT_DIR}/whisper-cli" "${INSTALL_DIR}/whisper-cli"
install -m644 "${SCRIPT_DIR}/LICENSE-whisper.cpp" "${INSTALL_DIR}/LICENSE-whisper.cpp"
cp -r "${SCRIPT_DIR}/assets" "${INSTALL_DIR}/"

# 3. Symlink command ke ~/.local/bin
ln -sf "${INSTALL_DIR}/${BIN_NAME}" "${BIN_LINK}"

# 4. Pasang icon & entry menu aplikasi (.desktop)
if [ -f "${INSTALL_DIR}/assets/mvt-icon.png" ]; then
    cp "${INSTALL_DIR}/assets/mvt-icon.png" "${ICON_DST}"
fi

cat > "${DESKTOP_DST}" <<EOF
[Desktop Entry]
Name=MVT Music Station
Comment=Pemutar musik desktop Native Rust + GPUI
Exec=${INSTALL_DIR}/${BIN_NAME}
Icon=${BIN_NAME}
Terminal=false
Type=Application
Categories=AudioVideo;Audio;Music;Player;
StartupWMClass=${BIN_NAME}
EOF

if command -v update-desktop-database >/dev/null 2>&1; then
    update-desktop-database "${HOME}/.local/share/applications" >/dev/null 2>&1 || true
fi
if command -v gtk-update-icon-cache >/dev/null 2>&1; then
    gtk-update-icon-cache -f -t "${HOME}/.local/share/icons/hicolor" >/dev/null 2>&1 || true
fi

echo ""
echo "SELESAI! ${APP_NAME} berhasil dipasang di:"
echo "  ${INSTALL_DIR}"
echo "Buka lewat menu aplikasi atau ketik di terminal: ${BIN_NAME}"
