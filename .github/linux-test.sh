set -eu
export PULSE_SERVER="unix:$(pactl info | sed -n 's/^Server String: //p' | sed 's/^unix://')"
export PULSE_COOKIE="$HOME/.config/pulse/cookie"
export HOST_DISPLAY="$DISPLAY"
export XAUTHORITY="$XAUTHORITY"
export XDG_RUNTIME_DIR="$(mktemp -d)"
export XDG_SESSION_TYPE=wayland WLR_BACKENDS=x11 WLR_LIBINPUT_NO_DEVICES=1 WLR_RENDERER=pixman
printf 'output * mode 1440x960\nxwayland disable\ndefault_border none\n' > "$XDG_RUNTIME_DIR/config"
sway -c "$XDG_RUNTIME_DIR/config" > evidence/wm.log 2>&1 &
sleep 3
unset DISPLAY
export WAYLAND_DISPLAY="$(basename "$(find "$XDG_RUNTIME_DIR" -type s -name 'wayland-*' | head -1)")"
export SWAYSOCK="$(find "$XDG_RUNTIME_DIR" -name 'sway-ipc*.sock' | head -1)"
swaymsg -t get_outputs
click() {
  DISPLAY="$HOST_DISPLAY" xdotool mousemove "$1" "$2"
  sleep .4
  DISPLAY="$HOST_DISPLAY" xdotool click 1
  sleep 2
}
export ZED_ALLOW_EMULATED_GPU=1
export HOME="$(mktemp -d)"
export XDG_DATA_HOME="$HOME/.local/share"
export XDG_CONFIG_HOME="$HOME/.config"
mkdir -p "$XDG_CONFIG_HOME" "$XDG_DATA_HOME/com.mvt.music.station"
echo "pcm.!default { type pulse }" > "$HOME/.asoundrc"
bash package/install.sh
bin="$HOME/.local/bin/mvt-music-station"
test -x "$bin"
ldd "$bin" >evidence/ldd.log
ffmpeg -v error -f lavfi -i sine=frequency=440:duration=60 -y "$HOME/test.mp3"
python3 - <<'PY'
import os,sqlite3,json
db=sqlite3.connect(os.environ['XDG_DATA_HOME']+'/com.mvt.music.station/mvt-music-station.sqlite')
db.execute("create table app_settings(key text primary key,value text not null)")
track=dict(track_key="yt:MVTtest010J",source="youtube",youtube_id="MVTtest010J",spotify_id="",title="Linux offline audio QA",artist="Synthetic signal",album="",duration_sec=60,thumbnail="")
db.executemany("insert into app_settings values(?,?)",[("offline_tracks",json.dumps([track])),("offline_file:"+track["track_key"],os.environ["HOME"]+"/test.mp3")])
db.commit()
PY
for mode in tar appimage; do
  if [ "$mode" = appimage ]; then bin="$PWD/squashfs-root/AppRun"; fi
  if [ "$mode" = tar ]; then
    /usr/bin/python3 .github/tray-host.py &
    host=$!
    sleep 1
  fi
  "$bin" >"evidence/$mode.log" 2>&1 &
  pid=$!
  sleep 12
  find "$HOME" squashfs-root -name mvt-error.log -exec tail -15 {} \;
  if ! kill -0 "$pid"; then tail -20 "evidence/$mode.log"; continue; fi
  swaymsg -t get_tree > evidence/$mode-tree.json
  grim evidence/$mode-home.png
  DISPLAY="$HOST_DISPLAY" xwininfo -root -tree | head -12
  timeout 6 "$bin"
  test "$(swaymsg -t get_tree | jq '[.. | objects | select(.shell? == "xdg_shell")] | length')" = 1
  click 82 387
  grim evidence/$mode-offline.png
  click 430 173
  sleep 4
  grim evidence/$mode-play.png
  pactl list short sink-inputs || true
  timeout 8 ffmpeg -v error -f pulse -i @DEFAULT_MONITOR@ -t 2 -y "$HOME/audio.wav" || true
  ffmpeg -hide_banner -i "$HOME/audio.wav" -af volumedetect -f null - 2>&1 | grep volume || true
  if [ "$mode" = tar ]; then
    windows() { swaymsg -t get_tree | jq '[.. | objects | select(.shell? == "xdg_shell")] | length'; }
    service=$(cat evidence/tray-service)
    click 1415 15
    test "$(windows)" = 0
    kill -0 "$pid"
    timeout 8 ffmpeg -v error -f pulse -i @DEFAULT_MONITOR@ -t 2 -y "$HOME/hidden.wav"
    ffmpeg -hide_banner -i "$HOME/hidden.wav" -af volumedetect -f null - 2>&1 | grep 'max_volume: -2[0-9]'
    timeout 6 "$bin"
    sleep 3
    test "$(windows)" = 1
    click 1415 15
    test "$(windows)" = 0
    gdbus call --session --dest "$service" --object-path /StatusNotifierItem --method org.kde.StatusNotifierItem.Activate 0 0
    sleep 3
    test "$(windows)" = 1
    click 1415 15
    test "$(windows)" = 0
    kill "$host"
    sleep 4
    test "$(windows)" = 1
    echo 'Tray restore, background playback and host loss passed'
  fi
  click 755 898
  grim evidence/$mode-paused.png
  click 81 799
  grim evidence/$mode-settings.png
  pactl list short sink-inputs || true
  click 1415 15
  if kill -0 "$pid" 2>/dev/null; then echo "Close button failed"; exit 1; fi
  wait "$pid" || true
done
bash package/uninstall.sh
for mode in tar appimage; do
  jq -e '.. | objects | select(.shell? == "xdg_shell") | .name' evidence/$mode-tree.json
done
