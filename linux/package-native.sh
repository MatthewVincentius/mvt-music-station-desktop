#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/.."
name=mvt-music-station
version=$(awk -F'"' '/^version = / {print $2; exit}' Cargo.toml)
bin=${1:-target/release/mvt-music-station}
test -x "$bin"
stage=$(mktemp -d)
trap 'rm -rf -- "$stage"' EXIT
mkdir -p dist
root="$stage/root"
install -Dm755 target/whisper/whisper-cli "$root/usr/lib/$name/whisper-cli"
install -Dm644 target/whisper/LICENSE-whisper.cpp "$root/usr/lib/$name/LICENSE-whisper.cpp"
install -Dm755 "$bin" "$root/usr/lib/$name/$name"
install -Dm644 assets/mvt-logo.png "$root/usr/lib/$name/assets/mvt-logo.png"
install -Dm644 assets/mvt-icon.png "$root/usr/lib/$name/assets/mvt-icon.png"
install -Dm644 assets/mvt-icon.png "$root/usr/share/icons/hicolor/256x256/apps/$name.png"
install -Dm644 linux/$name.desktop "$root/usr/share/applications/$name.desktop"
mkdir -p "$root/usr/bin"
ln -s "../lib/$name/$name" "$root/usr/bin/$name"
mkdir -p "$stage/rpm"/{BUILD,BUILDROOT,RPMS,SOURCES,SPECS,SRPMS}
cp -a "$root/usr" "$stage/rpm/SOURCES/"
cat > "$stage/rpm/SPECS/mvt.spec" <<EOF
Name: $name
Version: $version
Release: 1
Summary: MVT Music Station desktop music player
License: LicenseRef-Unspecified
BuildArch: x86_64
Requires: alsa-lib, libxkbcommon-x11, libxcb, libwayland-client.so.0()(64bit), vulkan-loader, fontconfig, /usr/bin/ffmpeg
Recommends: yt-dlp, zenity
%description
Native music player with offline library and synchronized lyrics.
%install
mkdir -p %{buildroot}
cp -a %{_sourcedir}/usr %{buildroot}/
%files
/usr/bin/$name
/usr/lib/$name
/usr/share/applications/$name.desktop
/usr/share/icons/hicolor/256x256/apps/$name.png
EOF
rpmbuild --define "_topdir $stage/rpm" -bb "$stage/rpm/SPECS/mvt.spec"
cp "$stage/rpm/RPMS/x86_64/"*.rpm dist/
mkdir "$root/DEBIAN"
cat > "$root/DEBIAN/control" <<EOF
Package: $name
Version: $version-1
Architecture: amd64
Maintainer: Matthew Vincentius <MatthewVincentius@users.noreply.github.com>
Depends: libc6 (>= 2.39), libasound2t64, libxkbcommon-x11-0, libxcb1, libwayland-client0, libvulkan1, fontconfig, ffmpeg, yt-dlp
Recommends: zenity
Description: MVT Music Station desktop music player
EOF
dpkg-deb --root-owner-group --build "$root" "dist/${name}_${version}-1_amd64.deb"
cat > "$root/.PKGINFO" <<EOF
pkgname = $name
pkgbase = $name
pkgver = $version-1
pkgdesc = MVT Music Station desktop music player
arch = x86_64
size = $(du -sb "$root/usr" | cut -f1)
builddate = $(date +%s)
packager = Matthew Vincentius
depend = glibc
depend = alsa-lib
depend = libxcb
depend = libxkbcommon-x11
depend = wayland
depend = vulkan-icd-loader
depend = fontconfig
depend = ffmpeg
depend = yt-dlp
optdepend = zenity: graphical folder picker
EOF
tar --owner=0 --group=0 --zstd -cf "dist/$name-$version-1-x86_64.pkg.tar.zst" -C "$root" .PKGINFO usr
(cd dist && sha256sum *.deb *.rpm *.pkg.tar.zst > SHA256SUMS)
