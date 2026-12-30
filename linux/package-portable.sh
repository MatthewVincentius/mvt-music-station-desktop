#!/usr/bin/env bash
set -euo pipefail
VERSION="$1"
APPDIR="build-linux/MVT-Music-Station.AppDir"
OUT="MVT-Music-Station-${VERSION}-x86_64.AppImage"
mkdir -p "$APPDIR/usr/bin" "$APPDIR/usr/share/applications" "$APPDIR/usr/share/icons/hicolor/256x256/apps"
cp target/release/mvt-music-station "$APPDIR/usr/bin/mvt-music-station"
cp target/whisper/{whisper-cli,LICENSE-whisper.cpp} "$APPDIR/usr/bin/"
chmod +x "$APPDIR/usr/bin/mvt-music-station"
cp -r assets "$APPDIR/usr/bin/assets"
cp linux/mvt-music-station.desktop "$APPDIR/mvt-music-station.desktop"
cp linux/mvt-music-station.desktop "$APPDIR/usr/share/applications/mvt-music-station.desktop"
cp assets/mvt-icon.png "$APPDIR/mvt-music-station.png"
cp assets/mvt-icon.png "$APPDIR/usr/share/icons/hicolor/256x256/apps/mvt-music-station.png"
cat > "$APPDIR/AppRun" << 'EOF'
#!/usr/bin/env bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/mvt-music-station" "$@"
EOF
chmod +x "$APPDIR/AppRun"
curl -fL -sS -o appimagetool.AppImage "https://github.com/AppImage/appimagetool/releases/download/continuous/appimagetool-x86_64.AppImage"
chmod +x appimagetool.AppImage
ARCH=x86_64 ./appimagetool.AppImage --appimage-extract-and-run "$APPDIR" "$OUT"
mkdir -p "build-linux/tar-pkg"
cp target/release/mvt-music-station "build-linux/tar-pkg/mvt-music-station"
cp target/whisper/{whisper-cli,LICENSE-whisper.cpp} build-linux/tar-pkg/
chmod +x "build-linux/tar-pkg/mvt-music-station"
cp -r assets "build-linux/tar-pkg/assets"
cp linux/mvt-music-station.desktop "build-linux/tar-pkg/mvt-music-station.desktop"
cp linux/install.sh "build-linux/tar-pkg/install.sh"
cp linux/uninstall.sh "build-linux/tar-pkg/uninstall.sh"
chmod +x "build-linux/tar-pkg/install.sh" "build-linux/tar-pkg/uninstall.sh"
tar -czf "MVT-Music-Station-${VERSION}-linux-x86_64.tar.gz" -C "build-linux/tar-pkg" .

