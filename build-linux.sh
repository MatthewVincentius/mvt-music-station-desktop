#!/usr/bin/env bash
set -euo pipefail

cd "$(dirname "$0")"
VERSION="3.10.4"
APPDIR="build-linux/MVT-Music-Station.AppDir"
OUT_APPIMAGE="MVT-Music-Station-${VERSION}-x86_64.AppImage"

echo "[1/3] Building MVT Music Station v${VERSION} (Linux release)..."
cargo build --release

echo "[2/3] Assembling AppDir..."
rm -rf "$APPDIR"
mkdir -p "$APPDIR/usr/bin"
mkdir -p "$APPDIR/usr/share/applications"
mkdir -p "$APPDIR/usr/share/icons/hicolor/256x256/apps"

cp "target/release/mvt-music-station" "$APPDIR/usr/bin/mvt-music-station"
chmod +x "$APPDIR/usr/bin/mvt-music-station"
cp -r "assets" "$APPDIR/usr/bin/assets"

# Bundel yt-dlp & ffmpeg jika tersedia di folder bin/ Linux
if [ -d "bin" ]; then
    mkdir -p "$APPDIR/usr/bin/bin"
    [ -f "bin/yt-dlp" ] && cp "bin/yt-dlp" "$APPDIR/usr/bin/bin/yt-dlp" && chmod +x "$APPDIR/usr/bin/bin/yt-dlp"
    [ -f "bin/ffmpeg" ] && cp "bin/ffmpeg" "$APPDIR/usr/bin/bin/ffmpeg" && chmod +x "$APPDIR/usr/bin/bin/ffmpeg"
fi

cp "linux/mvt-music-station.desktop" "$APPDIR/mvt-music-station.desktop"
cp "linux/mvt-music-station.desktop" "$APPDIR/usr/share/applications/mvt-music-station.desktop"
cp "assets/mvt-icon.png" "$APPDIR/mvt-music-station.png"
cp "assets/mvt-icon.png" "$APPDIR/usr/share/icons/hicolor/256x256/apps/mvt-music-station.png"

cat > "$APPDIR/AppRun" <<'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
export PATH="$HERE/usr/bin/bin:$HERE/usr/bin:$PATH"
exec "$HERE/usr/bin/mvt-music-station" "$@"
EOF
chmod +x "$APPDIR/AppRun"

echo "[3/3] Packing AppImage..."
if command -v appimagetool >/dev/null 2>&1; then
    ARCH=x86_64 appimagetool "$APPDIR" "$OUT_APPIMAGE"
    echo "SELESAI! AppImage siap di: $(pwd)/$OUT_APPIMAGE"
else
    echo "Binary & AppDir selesai di: $(pwd)/$APPDIR"
    echo "Install 'appimagetool' lalu jalankan:"
    echo "  ARCH=x86_64 appimagetool \"$APPDIR\" \"$OUT_APPIMAGE\""
fi
