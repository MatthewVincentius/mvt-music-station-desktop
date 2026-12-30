#!/usr/bin/env bash
set -euo pipefail
case "$1" in
 linuxmint)
 url=https://mirrors.edge.kernel.org/linuxmint/stable/22.3/linuxmint-22.3-cinnamon-64bit.iso
 sum=a081ab202cfda17f6924128dbd2de8b63518ac0531bcfe3f1a1b88097c459bd4
 family=ubuntu;;
 cachyos)
 url=https://mirror.cachyos.org/ISO/desktop/261123/cachyos-desktop-linux-261123.iso
 sum=bb9d4c4091ef6445e78f1a67052d9d3f22bdff2608f3b2e226bac99bb0b708ec
 family=arch;;
 nobara)
 url=https://nobara-images.nobaraproject.org/Nobara-44-Desktop-2026-12-11.iso
 sum=a52d86db184c71b3ad8e407ee26019b12af4866f00691668213ad8c13d7542af
 family=fedora;;
 *) exit 1;;
esac
base=$(mktemp -d)
cd "$base"
df -h .
curl -fL --silent --show-error --retry 3 --max-time 900 -o live.iso "$url"
echo "$sum  live.iso" | sha256sum -c -
mkdir iso squash os upper work root
sudo mount -o loop,ro,nodev,nosuid live.iso iso
find iso -type f -size +450M
image=$(find iso -type f -size +450M -printf '%s %p\n' | sort -nr | head -1 | cut -d' ' -f2-)
sudo mount -o loop,ro,nodev,nosuid "$image" squash
lower=$base/squash
if [ -f squash/LiveOS/rootfs.img ]; then
 sudo mount -o loop,ro,nodev,nosuid squash/LiveOS/rootfs.img os
 lower=$base/os
fi
sudo mount -t overlay overlay -o "lowerdir=$lower,upperdir=$base/upper,workdir=$base/work" root
if [ "$1" = cachyos ]; then
  sudo chroot root /bin/bash -ec 'cat /etc/os-release; pacman -Q cachyos-keyring; pacman -Qq | grep "^cachyos-" | head -20'
  sudo chroot root /usr/bin/pacman -Q cachyos-keyring
else
  cat root/usr/lib/os-release
  grep -Eq "^ID=[\"']?$1[\"']?$" root/usr/lib/os-release
fi
export XDG_RUNTIME_DIR="$(mktemp -d)" WLR_BACKENDS=headless WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
unset DISPLAY
printf 'output * mode 1440x960\nxwayland disable\ndefault_border none\n' > "$XDG_RUNTIME_DIR/config"
sway -c "$XDG_RUNTIME_DIR/config" >wm.log 2>&1 &
sleep 3
export WAYLAND_DISPLAY="$(basename "$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' | head -1)")"
export SWAYSOCK="$(find "$XDG_RUNTIME_DIR" -name 'sway-ipc*.sock' | head -1)"
mkdir -p /tmp/mvt-wl
ln "$XDG_RUNTIME_DIR/$WAYLAND_DISPLAY" /tmp/mvt-wl/mvt-test
sudo systemd-nspawn -q --system-call-filter="landlock_create_ruleset landlock_add_rule landlock_restrict_self" --register=no --resolv-conf=replace-host -D "$base/root" --bind-ro="$GITHUB_WORKSPACE/dist:/dist" --bind-ro="$GITHUB_WORKSPACE/.github/verify-native.sh:/check" --bind-ro=/tmp/mvt-wl:/tmp/mvt-wl /bin/bash /check "$family" "$1" >run.log 2>&1 &
pid=$!
for n in {1..900}; do
 if swaymsg -t get_tree | jq -e '.. | objects | select(.shell? == "xdg_shell" and .name == "MVT Music Station")' >tree.json; then
   sleep 5
   grim "$GITHUB_WORKSPACE/$1.png"
   if [ "$(stat -c %s "$GITHUB_WORKSPACE/$1.png")" -gt 30000 ]; then break; fi
 fi
 sudo kill -0 "$pid" 2>/dev/null || break
 sleep 1
done
wait "$pid" || { tail -65 run.log; exit 1; }
tail -15 run.log
test "$(stat -c %s "$GITHUB_WORKSPACE/$1.png")" -gt 30000
