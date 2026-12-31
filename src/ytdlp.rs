use crate::models::Track;
use crate::playback_policy::PlaybackFailure;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::{Arc, Mutex, OnceLock};

pub fn get_cache_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("mvt-gpui-audio-cache");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Menghapus seluruh cache audio runtime (versi GPUI dan sisa cache Tauri lama) di %TEMP%.
/// Tidak menyentuh database pengaturan, playlist, like, riwayat, atau cookies.
pub fn clear_runtime_cache() {
    let temp = std::env::temp_dir();
    for name in ["mvt-gpui-audio-cache", "mvt-audio-cache-v2"] {
        let dir = temp.join(name);
        if !dir.exists() {
            continue;
        }
        if std::fs::remove_dir_all(&dir).is_err() {
            if let Ok(entries) = std::fs::read_dir(&dir) {
                for entry in entries.flatten() {
                    let path = entry.path();
                    if path.is_dir() {
                        let _ = std::fs::remove_dir_all(&path);
                    } else {
                        let _ = std::fs::remove_file(&path);
                    }
                }
            }
        }
    }
}

pub fn find_yt_dlp_path() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(target_os = "windows")]
            let candidates = [dir.join("yt-dlp.exe"), dir.join("bin").join("yt-dlp.exe")];
            #[cfg(not(target_os = "windows"))]
            let candidates = [dir.join("yt-dlp"), dir.join("bin").join("yt-dlp")];
            for p in candidates {
                if p.exists() {
                    return p;
                }
            }
        }
    }
    #[cfg(target_os = "windows")]
    for rel in [
        "bin/yt-dlp.exe",
        "yt-dlp.exe",
        r"D:\MVT Music Station Rust\bin\yt-dlp.exe",
        r"D:\ALL\MVT Music Station Rust\bin\yt-dlp.exe",
        r"D:\MVTMusicStation\bin\yt-dlp.exe",
    ] {
        let p = PathBuf::from(rel);
        if p.exists() {
            return p;
        }
    }
    #[cfg(not(target_os = "windows"))]
    for rel in [
        "bin/yt-dlp",
        "yt-dlp",
        "/usr/bin/yt-dlp",
        "/usr/local/bin/yt-dlp",
    ] {
        let p = PathBuf::from(rel);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("yt-dlp")
}

pub fn find_ffmpeg_path() -> Option<PathBuf> {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            #[cfg(target_os = "windows")]
            let candidates = [dir.join("ffmpeg.exe"), dir.join("bin").join("ffmpeg.exe")];
            #[cfg(not(target_os = "windows"))]
            let candidates = [dir.join("ffmpeg"), dir.join("bin").join("ffmpeg")];
            for p in candidates {
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    #[cfg(target_os = "linux")]
    if PathBuf::from("/usr/bin/ffmpeg").is_file() {
        return Some(PathBuf::from("/usr/bin/ffmpeg"));
    }
    // Cek di PATH lewat where.exe (Windows) atau which (Linux)
    #[cfg(target_os = "windows")]
    let mut cmd = {
        let mut c = Command::new("where");
        c.arg("ffmpeg");
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x08000000);
        c
    };
    #[cfg(not(target_os = "windows"))]
    let mut cmd = {
        let mut c = Command::new("which");
        c.arg("ffmpeg");
        c
    };
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let s = String::from_utf8_lossy(&out.stdout);
            if let Some(first) = s.lines().map(str::trim).find(|l| !l.is_empty()) {
                let p = PathBuf::from(first);
                if p.exists() {
                    return Some(p);
                }
            }
        }
    }
    None
}

fn get_video_lock(vid: &str) -> Arc<Mutex<()>> {
    static LOCKS: OnceLock<Mutex<HashMap<String, Arc<Mutex<()>>>>> = OnceLock::new();
    let map_mutex = LOCKS.get_or_init(|| Mutex::new(HashMap::new()));
    let mut map = map_mutex.lock().unwrap();
    map.entry(vid.to_string())
        .or_insert_with(|| Arc::new(Mutex::new(())))
        .clone()
}

pub fn find_cached_audio(vid: &str) -> Option<PathBuf> {
    let cache_dir = get_cache_dir();
    // Prioritaskan format yang langsung didukung penuh oleh rodio + symphonia
    for ext in ["mp3", "m4a", "flac", "wav", "ogg"] {
        let p = cache_dir.join(format!("{}.{}", vid, ext));
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.len() > 10_000 {
                return Some(p);
            }
        }
    }
    None
}

fn find_any_downloaded_audio(vid: &str) -> Option<PathBuf> {
    let cache_dir = get_cache_dir();
    for ext in ["mp3", "m4a", "flac", "wav", "ogg", "webm", "opus", "mp4"] {
        let p = cache_dir.join(format!("{}.{}", vid, ext));
        if let Ok(meta) = std::fs::metadata(&p) {
            if meta.len() > 10_000 {
                return Some(p);
            }
        }
    }
    None
}

fn remove_partial(vid: &str) {
    let cache_dir = get_cache_dir();
    for ext in [
        "m4a", "mp3", "ogg", "flac", "wav", "webm", "opus", "mp4", "part", "ytdl",
    ] {
        let _ = std::fs::remove_file(cache_dir.join(format!("{}.{}.part", vid, ext)));
        let _ = std::fs::remove_file(cache_dir.join(format!("{}.{}.ytdl", vid, ext)));
        let _ = std::fs::remove_file(cache_dir.join(format!("{}.{}", vid, ext)));
    }
}

/// Konversi file audio (misal WebM/Opus atau M4A DASH) ke MP3 agar 100% kompatibel dengan rodio + symphonia.
pub fn transcode_to_mp3(input: &Path, vid: &str) -> Result<PathBuf, String> {
    let ffmpeg = find_ffmpeg_path()
        .ok_or_else(|| "ffmpeg tidak ditemukan untuk mengonversi format audio ini.".to_string())?;
    let clean_vid: String = vid
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    let cache_dir = get_cache_dir();
    let tmp_out = cache_dir.join(format!("{}.converting.mp3", clean_vid));
    let final_out = cache_dir.join(format!("{}.mp3", clean_vid));
    let _ = std::fs::remove_file(&tmp_out);

    let mut cmd = Command::new(&ffmpeg);
    cmd.args([
        "-y",
        "-hide_banner",
        "-loglevel",
        "error",
        "-i",
        &input.to_string_lossy(),
        "-vn",
        "-sn",
        "-dn",
        "-threads",
        "0",
        "-acodec",
        "libmp3lame",
        "-b:a",
        "192k",
        "-compression_level",
        "7",
        "-ar",
        "44100",
        &tmp_out.to_string_lossy(),
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd
        .output()
        .map_err(|e| format!("Gagal menjalankan ffmpeg: {}", e))?;
    if !out.status.success() {
        let _ = std::fs::remove_file(&tmp_out);
        let stderr = String::from_utf8_lossy(&out.stderr);
        return Err(format!("ffmpeg error: {}", stderr.trim()));
    }
    std::fs::rename(&tmp_out, &final_out)
        .map_err(|e| format!("Gagal memindahkan file MP3: {}", e))?;
    Ok(final_out)
}

/// Mengunduh audio secara atomik (memakai .part bawaan yt-dlp) dan memastikan format
/// dapat didekode 100% native oleh Rust (rodio + symphonia).
pub fn download_audio(vid: &str, cookies_opt: Option<&PathBuf>) -> Result<PathBuf, String> {
    let clean_vid: String = vid
        .trim()
        .chars()
        .filter(|c| c.is_ascii_alphanumeric() || *c == '-' || *c == '_')
        .collect();
    if clean_vid.is_empty() {
        return Err("video_id kosong.".into());
    }

    let vlock = get_video_lock(&clean_vid);
    let _guard = vlock.lock().unwrap();

    if let Some(p) = find_cached_audio(&clean_vid) {
        return Ok(p);
    }

    // Jika Tauri sudah mengunduh file .webm untuk lagu yang sama di %TEMP%\mvt-audio-cache-v2,
    // kita bisa langsung konversi ke mp3 tanpa download ulang dari YouTube!
    let tauri_cache = std::env::temp_dir().join("mvt-audio-cache-v2");
    for ext in ["m4a", "mp3", "webm", "opus", "ogg"] {
        let tpath = tauri_cache.join(format!("{}.{}", clean_vid, ext));
        if let Ok(meta) = std::fs::metadata(&tpath) {
            if meta.len() > 10_000 {
                if ext == "mp3" || ext == "m4a" || ext == "ogg" {
                    let dst = get_cache_dir().join(format!("{}.{}", clean_vid, ext));
                    if std::fs::copy(&tpath, &dst).is_ok() {
                        return Ok(dst);
                    }
                } else if let Ok(mp3) = transcode_to_mp3(&tpath, &clean_vid) {
                    return Ok(mp3);
                }
            }
        }
    }

    let ytdlp = find_yt_dlp_path();
    let cache_dir = get_cache_dir();
    let url = format!("https://www.youtube.com/watch?v={}", clean_vid);
    let output_tpl = cache_dir.join(format!("{}.%(ext)s", clean_vid));
    let output_tpl_str = output_tpl.to_string_lossy().to_string();

    let run_attempt =
        |cookie_path: Option<&PathBuf>, fmt: &str, timeout: u64| -> Result<PathBuf, String> {
            remove_partial(&clean_vid);
            let mut cmd = Command::new(&ytdlp);
            cmd.args([
                "--ignore-config",
                "--no-progress",
                "--abort-on-unavailable-fragments",
                "-f",
                fmt,
            ]);
            let snapshot = cookie_snapshot(cookie_path)?;
            if let Some(file) = snapshot.as_ref() {
                cmd.arg("--cookies").arg(file.as_os_str());
            }
            cmd.args([
                "--no-playlist",
                "--no-warnings",
                "--force-ipv4",
                "--concurrent-fragments",
                "4",
                "--extractor-retries",
                "1",
                "--retries",
                "1",
                "--fragment-retries",
                "1",
                "--socket-timeout",
                "6",
                "-o",
                &output_tpl_str,
                &url,
            ]);
            #[cfg(target_os = "windows")]
            {
                use std::os::windows::process::CommandExt;
                cmd.creation_flags(0x08000000);
            }
            run_audio_command(&mut cmd, std::time::Duration::from_secs(timeout))?;
            let downloaded = find_any_downloaded_audio(&clean_vid)
                .ok_or_else(|| "File audio hasil unduhan tidak ditemukan.".to_string())?;
            let ext = downloaded
                .extension()
                .and_then(|e| e.to_str())
                .map(|s| s.to_ascii_lowercase())
                .unwrap_or_default();
            // Konversi WebM/Opus/MP4/MKV/M4A ke MP3 agar terhindar dari panic init Symphonia di rodio 0.20.1
            if matches!(
                ext.as_str(),
                "webm" | "opus" | "mp4" | "mkv" | "m4a" | "aac"
            ) {
                if find_ffmpeg_path().is_some() {
                    let mp3 = transcode_to_mp3(&downloaded, &clean_vid)?;
                    let _ = std::fs::remove_file(&downloaded);
                    Ok(mp3)
                } else {
                    Ok(downloaded)
                }
            } else {
                Ok(downloaded)
            }
        };

    // Prefer audio-only HLS. A rejected media URL does not mean the account logged out.
    let primary = "bestaudio[protocol^=m3u8]/bestaudio[ext=m4a]/bestaudio";
    let direct = "bestaudio[protocol=https][ext=m4a]/bestaudio[protocol=https]/bestaudio";
    let first = match run_attempt(None, primary, 18) {
        Ok(p) => return Ok(p),
        Err(e) => e,
    };
    let msg = first.to_ascii_lowercase();
    let auth =
        msg.contains("sign in") || msg.contains("login required") || msg.contains("private video");
    // An unavailable format or explicit source refusal is terminal; do not
    // keep trying alternate requests to override that decision.
    if PlaybackFailure::classify(&first).terminal()
        || msg.contains("video has been removed")
        || (auth && cookies_opt.is_none())
        || msg.contains("429")
    {
        remove_partial(&clean_vid);
        return Err(first);
    }
    let result = run_attempt(cookies_opt, if auth { primary } else { direct }, 18);
    if result.is_err() {
        remove_partial(&clean_vid);
    }
    result
}

// yt-dlp writes changes back to --cookies on exit. Each worker gets a private
// snapshot so concurrent downloads cannot truncate the saved login.
fn cookie_snapshot(path: Option<&PathBuf>) -> Result<Option<tempfile::TempPath>, String> {
    let Some(path) = path else { return Ok(None) };
    let temp = tempfile::NamedTempFile::new()
        .map_err(|e| e.to_string())?
        .into_temp_path();
    std::fs::copy(path, &temp).map_err(|e| e.to_string())?;
    Ok(Some(temp))
}

fn run_audio_command(cmd: &mut Command, limit: std::time::Duration) -> Result<(), String> {
    use std::io::{Read, Seek};
    use std::process::Stdio;
    let mut errors = tempfile::tempfile().map_err(|e| e.to_string())?;
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(errors.try_clone().map_err(|e| e.to_string())?)
        .spawn()
        .map_err(|e| e.to_string())?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return Ok(()),
            Ok(Some(_)) => {
                errors.rewind().map_err(|e| e.to_string())?;
                let mut buf = Vec::new();
                errors
                    .take(4096)
                    .read_to_end(&mut buf)
                    .map_err(|e| e.to_string())?;
                return Err(format!("yt-dlp: {}", String::from_utf8_lossy(&buf).trim()));
            }
            Ok(None) if start.elapsed() < limit => {
                std::thread::sleep(std::time::Duration::from_millis(50))
            }
            other => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(other
                    .err()
                    .map(|e| e.to_string())
                    .unwrap_or_else(|| "Audio download timed out".into()));
            }
        }
    }
}

fn parse_ytdlp_entry(v: &serde_json::Value) -> Option<Track> {
    let vid = v["id"].as_str()?.trim();
    if vid.is_empty() || vid.len() > 20 {
        return None;
    }
    let raw_title = v["title"].as_str().unwrap_or("").trim();
    if raw_title.is_empty() || raw_title == "[Deleted video]" || raw_title == "[Private video]" {
        return None;
    }
    let artist = v["uploader"]
        .as_str()
        .or_else(|| v["channel"].as_str())
        .or_else(|| v["artist"].as_str())
        .unwrap_or("YouTube")
        .trim()
        .to_string();
    let duration_sec = v["duration"].as_f64().map(|d| d as i64).unwrap_or(0);
    let thumbnail = v["thumbnail"]
        .as_str()
        .map(String::from)
        .or_else(|| {
            v["thumbnails"]
                .as_array()
                .and_then(|arr| arr.last())
                .and_then(|t| t["url"].as_str())
                .map(String::from)
        })
        .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", vid));

    Some(Track {
        track_key: format!("yt:{}", vid),
        source: "youtube".into(),
        youtube_id: Some(vid.to_string()),
        spotify_id: None,
        title: raw_title.to_string(),
        artist,
        album: "YouTube URL".into(),
        duration_sec,
        thumbnail,
    })
}

pub fn resolve_youtube_url(url: &str, cookies_opt: Option<&PathBuf>) -> Result<Vec<Track>, String> {
    let clean = url.trim().to_string();
    let ytdlp = find_yt_dlp_path();

    let run_resolve = |cookie_path: Option<&PathBuf>| -> Result<Vec<Track>, String> {
        let mut cmd = Command::new(&ytdlp);
        let snapshot = cookie_snapshot(cookie_path)?;
        if let Some(file) = snapshot.as_ref() {
            cmd.arg("--cookies").arg(file.as_os_str());
        }
        cmd.args([
            "--flat-playlist",
            "--no-warnings",
            "--playlist-end",
            "100",
            "-J",
            &clean,
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let output = cmd
            .output()
            .map_err(|e| format!("Gagal menjalankan yt-dlp: {}", e))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(format!("yt-dlp error: {}", stderr.trim()));
        }
        let data: serde_json::Value = serde_json::from_slice(&output.stdout)
            .map_err(|e| format!("Gagal membaca metadata URL: {}", e))?;
        let mut tracks = Vec::new();
        if let Some(entries) = data["entries"].as_array() {
            for e in entries {
                if let Some(t) = parse_ytdlp_entry(e) {
                    tracks.push(t);
                }
            }
        } else if let Some(t) = parse_ytdlp_entry(&data) {
            tracks.push(t);
        }
        if tracks.is_empty() {
            return Err("Tidak ada lagu ditemukan dari URL tersebut.".into());
        }
        Ok(tracks)
    };

    match run_resolve(None) {
        Ok(list) => Ok(list),
        Err(first_err) => {
            if let Some(cp) = cookies_opt {
                run_resolve(Some(cp)).map_err(|_| first_err)
            } else {
                Err(first_err)
            }
        }
    }
}

#[cfg(test)]
mod playback_tests {
    use super::*;
    #[test]
    fn private_copy_does_not_change_saved_session() {
        let dir = tempfile::tempdir().unwrap();
        let src = dir.path().join("session.txt");
        std::fs::write(&src, "synthetic").unwrap();
        let tmp = cookie_snapshot(Some(&src)).unwrap().unwrap();
        std::fs::write(&tmp, "changed").unwrap();
        assert_eq!(std::fs::read_to_string(src).unwrap(), "synthetic");
        let path = tmp.to_path_buf();
        drop(tmp);
        assert!(!path.exists());
    }
    #[test]
    #[ignore = "Requires network, yt-dlp, ffmpeg and isolated TEMP"]
    fn fresh_playback() {
        let vid = std::env::var("MVT_TEST_VIDEO").unwrap();
        let now = std::time::Instant::now();
        let p = download_audio(&vid, None).unwrap();
        let elapsed = now.elapsed();
        let file = std::io::BufReader::new(std::fs::File::open(&p).unwrap());
        assert!(rodio::Decoder::new(file).unwrap().take(4096).count() == 4096);
        println!("Cold {:?}, bytes {}", elapsed, p.metadata().unwrap().len());
        let start = std::time::Instant::now();
        assert_eq!(download_audio(&vid, None).unwrap(), p);
        println!("Cached {:?}", start.elapsed());
    }
}
