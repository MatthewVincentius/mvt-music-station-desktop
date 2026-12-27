use std::any::Any;
use std::fs::{self, OpenOptions};
use std::io::Write;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

const MAX_LOG_BYTES: u64 = 2 * 1024 * 1024; // 2 MB cap
static LOG_LOCK: Mutex<()> = Mutex::new(());

/// Lokasi file log error persisten (tidak dihapus saat aplikasi keluar).
/// Diutamakan di folder tempat aplikasi terinstal (sejajar dengan mvt-music-station.exe).
/// Jika folder instalasi tidak bisa ditulis (mis. izin akses terbatas), otomatis fallback ke %APPDATA%\com.mvt.music.station\mvt-error.log.
pub fn log_path() -> PathBuf {
    if let Some(exe_dir) = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
    {
        let candidate = exe_dir.join("mvt-error.log");
        if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&candidate) {
            let _ = f.flush();
            return candidate;
        }
    }
    let base = std::env::var_os("APPDATA")
        .map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir);
    let dir = base.join("com.mvt.music.station");
    let _ = fs::create_dir_all(&dir);
    dir.join("mvt-error.log")
}

fn utc_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let days = secs.div_euclid(86_400);
    let sod = secs.rem_euclid(86_400);
    let hour = sod / 3_600;
    let min = (sod % 3_600) / 60;
    let sec = sod % 60;

    // Howard Hinnant civil-from-days algorithm (UTC)
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = if m <= 2 { y + 1 } else { y };

    format!("{:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC", year, m, d, hour, min, sec)
}

fn write_line(level: &str, tag: &str, msg: &str) {
    let _guard = LOG_LOCK.lock();
    let path = log_path();

    if let Ok(meta) = fs::metadata(&path) {
        if meta.len() > MAX_LOG_BYTES {
            let old_path = path.with_file_name("mvt-error.old.log");
            let _ = fs::remove_file(&old_path);
            let _ = fs::rename(&path, &old_path);
        }
    }

    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(&path) {
        let ver = env!("CARGO_PKG_VERSION");
        let _ = writeln!(f, "[{}] [v{}] [{}] [{}] {}", utc_timestamp(), ver, level, tag, msg);
    }
}

pub fn log_info(tag: &str, msg: &str) {
    write_line("INFO", tag, msg);
}

pub fn log_error(tag: &str, msg: &str) {
    write_line("ERROR", tag, msg);
}

pub fn panic_payload_to_string(payload: &(dyn Any + Send)) -> String {
    if let Some(s) = payload.downcast_ref::<&str>() {
        (*s).to_string()
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.clone()
    } else {
        "panic tanpa pesan teks".to_string()
    }
}

/// Pasang panic hook global agar setiap panic (termasuk di thread background/decoder)
/// selalu tercatat lengkap dengan pesan, nama thread, dan lokasi file:baris di mvt-error.log.
pub fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread_name = std::thread::current()
            .name()
            .unwrap_or("unnamed")
            .to_string();
        let location = info
            .location()
            .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
            .unwrap_or_else(|| "unknown location".to_string());
        let payload = panic_payload_to_string(info.payload());
        write_line(
            "PANIC",
            &thread_name,
            &format!("{} @ {}", payload, location),
        );
        default_hook(info);
    }));
}

/// Buka file log error persisten dengan Notepad (buat file terlebih dahulu jika belum ada).
pub fn open_log_file() {
    let path = log_path();
    if !path.exists() {
        log_info("LOGGER", "File log error dibuat.");
    }
    #[cfg(target_os = "windows")]
    {
        let _ = Command::new("notepad.exe").arg(&path).spawn();
    }
    #[cfg(not(target_os = "windows"))]
    {
        let _ = Command::new("xdg-open").arg(&path).spawn();
    }
}
