#!/usr/bin/env bash
set -euo pipefail
case "$1" in
  ubuntu)
    export DEBIAN_FRONTEND=noninteractive
    if [ -n "${2:-}" ]; then
      # The live system can have only a CD source; use its Ubuntu base archive.
      . /etc/os-release
      test "$UBUNTU_CODENAME" = noble
      printf 'deb https://archive.ubuntu.com/ubuntu %s main universe\n' noble noble-updates noble-security >/tmp/live.list
      getent hosts archive.ubuntu.com >/dev/null
      echo 'Dir::Etc::sourcelist "/tmp/live.list"; Dir::Etc::sourceparts "-";' >/etc/apt/apt.conf.d/99liveqa
    fi
    apt-get -qq update
    apt-get install -y --no-install-recommends /dist/*.deb fonts-dejavu-core mesa-vulkan-drivers
    ;;
  fedora)
    if [ "${2:-}" = nobara ]; then
      # Prefer the ISO multimedia stack. No package replacement on the live system.
      if rpm -q --whatprovides /usr/bin/ffmpeg && rpm -q mesa-vulkan-drivers; then
        dnf -y --disablerepo='*' install /dist/*.rpm
      else
        dnf -y --setopt=install_weak_deps=False install /dist/*.rpm mesa-vulkan-drivers
      fi
    else
      dnf -y --setopt=install_weak_deps=False install /dist/*.rpm dejavu-sans-fonts mesa-vulkan-drivers
    fi
    ;;
  arch)
    if [ -z "${2:-}" ]; then pacman -Syu --noconfirm --needed ttf-dejavu vulkan-swrast; else
      pacman-key --init
      pacman-key --populate archlinux cachyos
      if ! pacman -Sy --noconfirm > /tmp/sync.log 2>&1; then
        tail -12 /tmp/sync.log
        grep -q "Landlock is not supported" /tmp/sync.log || exit 1
        # Only this disposable overlay lacks Landlock, keep signature and syscall checks.
        sed -i '/^\[options\]/a DisableSandboxFilesystem' /etc/pacman.conf
        pacman -Sy --noconfirm
      fi
    fi
    if [ "${2:-}" = cachyos ]; then
      pacman -S --noconfirm --needed vulkan-swrast ttf-dejavu
    fi
    pacman -U --noconfirm /dist/*.pkg.tar.zst
    ;;
esac
command -v mvt-music-station
/usr/lib/mvt-music-station/whisper-cli --help >/dev/null 2>&1
ldd /usr/bin/mvt-music-station | tee /tmp/linked
! grep -q 'not found' /tmp/linked || exit 1
test -f /usr/share/applications/mvt-music-station.desktop
export HOME=/tmp/qa-home XDG_RUNTIME_DIR=/tmp/mvt-runtime WAYLAND_DISPLAY=/tmp/mvt-wl/mvt-test XDG_SESSION_TYPE=wayland
unset DISPLAY
export ZED_ALLOW_EMULATED_GPU=1
mkdir -p "$HOME"
mkdir -m700 "$XDG_RUNTIME_DIR"
mvt-music-station >/tmp/qa.log 2>&1 &
pid=$!
sleep 10
kill -0 "$pid" || { tail -30 /tmp/qa.log; exit 1; }
touch "$HOME/ready"
sleep 10
tail -12 /tmp/qa.log
kill -9 "$pid"
case "$1" in
  ubuntu) dpkg -r mvt-music-station ;;
  fedora) rpm -e mvt-music-station ;;
  arch) pacman -R --noconfirm mvt-music-station ;;
esac
test ! -e /usr/bin/mvt-music-station
