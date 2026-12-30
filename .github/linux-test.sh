set -eu
export PULSE_SERVER="unix:$(pactl info | sed -n 's/^Server String: //p' | sed 's/^unix://')"
export PULSE_COOKIE="$HOME/.config/pulse/cookie"
openbox >evidence/wm.log 2>&1 &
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
  "$bin" >"evidence/$mode.log" 2>&1 &
  pid=$!
  sleep 12
  find "$HOME" squashfs-root -name mvt-error.log -exec tail -15 {} \;
  if ! kill -0 "$pid"; then tail -20 "evidence/$mode.log"; continue; fi
  xdotool search --onlyvisible --pid "$pid" getwindowname %@ || true
  xwininfo -root -tree | head -30
  import -window root evidence/$mode-start.png
  wid=$(xdotool getactivewindow || true)
  if [ -n "$wid" ]; then
    timeout 5 xdotool windowactivate --sync "$wid"
    xdotool key alt+F10
    sleep 2
    import -window root evidence/$mode-home.png
    xdotool mousemove 170 477 click 1
    sleep 2
    import -window root evidence/$mode-offline.png
    xdotool mousemove 510 371 click 1
    sleep 4
    import -window root evidence/$mode-play.png
    pactl list short sink-inputs || true
    timeout 8 ffmpeg -v error -f pulse -i @DEFAULT_MONITOR@ -t 2 -y "$HOME/audio.wav" || true
    ffmpeg -hide_banner -i "$HOME/audio.wav" -af volumedetect -f null - 2>&1 | grep volume || true
    xdotool mousemove 755 825 click 1
    sleep 2
    import -window root evidence/$mode-paused.png
    xdotool mousemove 180 724 click 1
    sleep 2
    import -window root evidence/$mode-settings.png
    ps -p "$pid" -o rss,pcpu,comm
    "$bin" >"evidence/$mode-second.log" 2>&1 &
    second=$!
    sleep 4
    echo "Visible windows:"
    xdotool search --onlyvisible --name "MVT Music Station" | wc -l
    kill -9 "$second" || true
    xdotool windowactivate "$wid" key alt+F4 || true
    sleep 2
    ps -p "$pid" -o rss,pcpu,comm || true
  fi
  kill -9 "$pid" || true
  wait "$pid" || true
done
bash package/uninstall.sh
test ! -e "$HOME/.local/bin/mvt-music-station"
test -f "$XDG_DATA_HOME/com.mvt.music.station/mvt-music-station.sqlite"
test -s evidence/tar-home.png && test -s evidence/appimage-home.png
