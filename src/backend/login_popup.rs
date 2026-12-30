use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use serde_json::Value;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Child, Command};
use std::time::{Duration, Instant};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum LoginTarget {
    YouTubeMusic,
    Spotify,
}

impl LoginTarget {
    pub fn start_url(&self) -> String {
        match self {
            LoginTarget::YouTubeMusic => {
                let host = "music.youtube.com";
                format!("{}://{}/", "https", host)
            }
            LoginTarget::Spotify => {
                let host = "open.spotify.com";
                format!("{}://{}/", "https", host)
            }
        }
    }

    pub fn default_cookie_path(&self) -> PathBuf {
        let filename = match self {
            LoginTarget::YouTubeMusic => "music.youtube.com_cookies.txt",
            LoginTarget::Spotify => "open.spotify.com_cookies.txt",
        };
        #[cfg(target_os = "windows")]
        {
            if Path::new(r"D:\").exists() {
                return PathBuf::from(r"D:\MVTMusicStation\Cookies").join(filename);
            }
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                return PathBuf::from(local)
                    .join("MVTMusicStation")
                    .join("Cookies")
                    .join(filename);
            }
            std::env::temp_dir().join("mvt-cookies").join(filename)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let base = std::env::var("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                    PathBuf::from(home).join(".local").join("share")
                });
            base.join("mvt-music-station")
                .join("cookies")
                .join(filename)
        }
    }

    /// Folder profil browser permanen khusus login MVT Music Station agar sesi
    /// Google/Spotify & device trust token tersimpan antar restart PC.
    pub fn persistent_profile_dir(&self) -> PathBuf {
        let sub = match self {
            LoginTarget::YouTubeMusic => "ytm",
            LoginTarget::Spotify => "spotify",
        };
        #[cfg(target_os = "windows")]
        {
            if Path::new(r"D:\").exists() {
                return PathBuf::from(r"D:\MVTMusicStation\LoginProfile").join(sub);
            }
            if let Ok(local) = std::env::var("LOCALAPPDATA") {
                return PathBuf::from(local)
                    .join("MVTMusicStation")
                    .join("LoginProfile")
                    .join(sub);
            }
            std::env::temp_dir().join("mvt-login-profile").join(sub)
        }
        #[cfg(not(target_os = "windows"))]
        {
            let base = std::env::var("XDG_DATA_HOME")
                .map(PathBuf::from)
                .unwrap_or_else(|_| {
                    let home = std::env::var("HOME").unwrap_or_else(|_| ".".into());
                    PathBuf::from(home).join(".local").join("share")
                });
            base.join("mvt-music-station")
                .join("login-profile")
                .join(sub)
        }
    }

    pub fn has_persistent_profile(&self) -> bool {
        let dir = self.persistent_profile_dir();
        dir.join("Default").exists() || dir.join("Local State").exists()
    }

    fn matches_domain(&self, domain: &str) -> bool {
        let d = domain.to_ascii_lowercase();
        match self {
            LoginTarget::YouTubeMusic => d == "youtube.com" || d.ends_with(".youtube.com"),
            LoginTarget::Spotify => d == "spotify.com" || d.ends_with(".spotify.com"),
        }
    }

    fn is_authenticated(&self, cookies: &[Value]) -> bool {
        match self {
            LoginTarget::YouTubeMusic => cookies.iter().any(|c| {
                let name = c["name"].as_str().unwrap_or("");
                let domain = c["domain"].as_str().unwrap_or("");
                let val = c["value"].as_str().unwrap_or("");
                !val.is_empty()
                    && self.matches_domain(domain)
                    && matches!(name, "SAPISID" | "__Secure-3PAPISID" | "__Secure-1PAPISID")
            }),
            LoginTarget::Spotify => cookies.iter().any(|c| {
                let name = c["name"].as_str().unwrap_or("");
                let domain = c["domain"].as_str().unwrap_or("");
                let val = c["value"].as_str().unwrap_or("");
                !val.is_empty() && self.matches_domain(domain) && name == "sp_dc"
            }),
        }
    }
}

fn find_chromium_browser() -> Option<PathBuf> {
    #[cfg(target_os = "windows")]
    {
        let mut candidates: Vec<PathBuf> = Vec::new();
        for env_key in ["PROGRAMFILES(X86)", "PROGRAMFILES", "LOCALAPPDATA"] {
            if let Ok(base) = std::env::var(env_key) {
                let b = PathBuf::from(base);
                candidates.push(b.join(r"Microsoft\Edge\Application\msedge.exe"));
                candidates.push(b.join(r"Google\Chrome\Application\chrome.exe"));
                candidates.push(b.join(r"BraveSoftware\Brave-Browser\Application\brave.exe"));
            }
        }
        for c in candidates {
            if c.exists() {
                return Some(c);
            }
        }
        for bin in ["msedge", "chrome", "brave"] {
            let mut cmd = Command::new("where");
            cmd.arg(bin);
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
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
        }
        None
    }
    #[cfg(not(target_os = "windows"))]
    {
        for bin in [
            "microsoft-edge",
            "google-chrome",
            "chromium",
            "chromium-browser",
            "brave-browser",
        ] {
            if let Ok(out) = Command::new("which").arg(bin).output() {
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
        }
        None
    }
}

fn find_free_port() -> Result<u16, String> {
    let listener =
        TcpListener::bind("127.0.0.1:0").map_err(|e| format!("Gagal membuka port lokal: {}", e))?;
    let port = listener
        .local_addr()
        .map_err(|e| format!("Gagal membaca port lokal: {}", e))?
        .port();
    Ok(port)
}

fn ws_send_text(stream: &mut TcpStream, msg: &str) -> Result<(), String> {
    let payload = msg.as_bytes();
    let len = payload.len();
    let mask = [0x37u8, 0xfa, 0x21, 0x3d];
    let mut frame = Vec::with_capacity(len + 14);
    frame.push(0x81); // FIN + text opcode
    if len < 126 {
        frame.push(0x80 | len as u8);
    } else if len <= 65535 {
        frame.push(0x80 | 126);
        frame.extend_from_slice(&(len as u16).to_be_bytes());
    } else {
        frame.push(0x80 | 127);
        frame.extend_from_slice(&(len as u64).to_be_bytes());
    }
    frame.extend_from_slice(&mask);
    for (i, b) in payload.iter().enumerate() {
        frame.push(b ^ mask[i & 3]);
    }
    stream
        .write_all(&frame)
        .map_err(|e| format!("WS send error: {}", e))
}

fn ws_read_text(stream: &mut TcpStream) -> Result<String, String> {
    loop {
        let mut hdr = [0u8; 2];
        stream
            .read_exact(&mut hdr)
            .map_err(|e| format!("WS read header error: {}", e))?;
        let opcode = hdr[0] & 0x0f;
        let masked = (hdr[1] & 0x80) != 0;
        let mut len = (hdr[1] & 0x7f) as u64;
        if len == 126 {
            let mut ext = [0u8; 2];
            stream
                .read_exact(&mut ext)
                .map_err(|e| format!("WS read len16 error: {}", e))?;
            len = u16::from_be_bytes(ext) as u64;
        } else if len == 127 {
            let mut ext = [0u8; 8];
            stream
                .read_exact(&mut ext)
                .map_err(|e| format!("WS read len64 error: {}", e))?;
            len = u64::from_be_bytes(ext);
        }
        let mut mask_key = [0u8; 4];
        if masked {
            stream
                .read_exact(&mut mask_key)
                .map_err(|e| format!("WS read mask error: {}", e))?;
        }
        let mut data = vec![0u8; len as usize];
        stream
            .read_exact(&mut data)
            .map_err(|e| format!("WS read payload error: {}", e))?;
        if masked {
            for (i, b) in data.iter_mut().enumerate() {
                *b ^= mask_key[i & 3];
            }
        }
        match opcode {
            0x01 => {
                return String::from_utf8(data).map_err(|e| format!("WS UTF-8 error: {}", e));
            }
            0x08 => return Err("Koneksi popup login ditutup.".into()),
            0x09 => {
                // Respond pong
                let mut pong = Vec::with_capacity(data.len() + 6);
                pong.push(0x8a);
                let pl = data.len().min(125);
                pong.push(0x80 | pl as u8);
                let m = [0x12u8, 0x34, 0x56, 0x78];
                pong.extend_from_slice(&m);
                for (i, b) in data[..pl].iter().enumerate() {
                    pong.push(b ^ m[i & 3]);
                }
                let _ = stream.write_all(&pong);
            }
            _ => continue,
        }
    }
}

fn cdp_connect(port: u16, ws_path: &str) -> Result<TcpStream, String> {
    let mut stream = TcpStream::connect(("127.0.0.1", port))
        .map_err(|e| format!("Gagal terhubung ke CDP popup: {}", e))?;
    let _ = stream.set_read_timeout(Some(Duration::from_secs(4)));
    let _ = stream.set_write_timeout(Some(Duration::from_secs(4)));
    let key = BASE64.encode(b"mvt-login-ws-key");
    let req = format!(
        "GET {} HTTP/1.1\r\nHost: 127.0.0.1:{}\r\nUpgrade: websocket\r\nConnection: Upgrade\r\nSec-WebSocket-Key: {}\r\nSec-WebSocket-Version: 13\r\n\r\n",
        ws_path, port, key
    );
    stream
        .write_all(req.as_bytes())
        .map_err(|e| format!("WS handshake send error: {}", e))?;
    let mut buf = Vec::with_capacity(512);
    let mut byte = [0u8; 1];
    while !buf.ends_with(b"\r\n\r\n") && buf.len() < 8192 {
        stream
            .read_exact(&mut byte)
            .map_err(|e| format!("WS handshake read error: {}", e))?;
        buf.push(byte[0]);
    }
    let header_str = String::from_utf8_lossy(&buf);
    if !header_str.contains("101") {
        return Err("Handshake WebSocket popup gagal.".into());
    }
    Ok(stream)
}

fn fetch_ws_path(port: u16) -> Result<String, String> {
    let url = format!("{}://127.0.0.1:{}/json/version", "http", port);
    let client = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| e.to_string())?;
    let resp = client.get(&url).send().map_err(|e| e.to_string())?;
    let json: Value = resp.json().map_err(|e| e.to_string())?;
    let ws_url = json["webSocketDebuggerUrl"]
        .as_str()
        .ok_or_else(|| "webSocketDebuggerUrl tidak ditemukan.".to_string())?;
    let marker = format!("127.0.0.1:{}", port);
    if let Some(idx) = ws_url.find(&marker) {
        Ok(ws_url[idx + marker.len()..].to_string())
    } else if let Some(idx) = ws_url.find("/devtools/") {
        Ok(ws_url[idx..].to_string())
    } else {
        Err("Format webSocketDebuggerUrl tidak dikenali.".into())
    }
}

fn format_netscape_cookies(target: LoginTarget, cookies: &[Value]) -> String {
    let mut lines = vec![
        "# Netscape HTTP Cookie File".to_string(),
        "# Exported automatically by MVT Music Station login popup".to_string(),
    ];
    for c in cookies {
        let domain = c["domain"].as_str().unwrap_or("").trim();
        if domain.is_empty() || !target.matches_domain(domain) {
            continue;
        }
        let include_sub = if domain.starts_with('.') {
            "TRUE"
        } else {
            "FALSE"
        };
        let path = c["path"].as_str().unwrap_or("/");
        let secure = if c["secure"].as_bool().unwrap_or(false) {
            "TRUE"
        } else {
            "FALSE"
        };
        let expires = c["expires"]
            .as_f64()
            .map(|e| if e < 0.0 { 0i64 } else { e.round() as i64 })
            .unwrap_or(0);
        let name = c["name"].as_str().unwrap_or("");
        let value = c["value"].as_str().unwrap_or("");
        if name.is_empty() {
            continue;
        }
        lines.push(format!(
            "{}\t{}\t{}\t{}\t{}\t{}\t{}",
            domain, include_sub, path, secure, expires, name, value
        ));
    }
    lines.push(String::new());
    lines.join("\n")
}

struct PopupGuard {
    child: Option<Child>,
}

impl PopupGuard {
    fn wait_for_shutdown(&mut self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        while let Some(child) = self.child.as_mut() {
            if child.try_wait().ok().flatten().is_some() {
                self.child = None;
                return;
            }
            if Instant::now() >= deadline { break; }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

impl Drop for PopupGuard {
    fn drop(&mut self) {
        if let Some(mut c) = self.child.take() {
            let _ = c.kill();
            let _ = c.wait();
        }
        // Profil browser permanen TIDAK dihapus agar sesi login & device trust token tetap tersimpan.
    }
}

/// Membuka jendela popup login menggunakan profil permanen (terisolasi, tanpa address bar),
/// menunggu sampai cookie autentikasi terdeteksi, menyimpannya ke file cookies.txt,
/// lalu menutup popup sambil mempertahankan sesi browser untuk auto-refresh berikutnya.
pub fn run_login_popup(target: LoginTarget) -> Result<PathBuf, String> {
    let profile = target.persistent_profile_dir();
    open_login_window(target, profile, target.default_cookie_path())
}

// Only profiles created by MVT may be used for silent renewal. Imported files
// are never overwritten and are not linked to a different browser account.
fn session_root() -> PathBuf {
    crate::app::default_db_path().with_file_name("YouTubeSessions")
}
fn managed_profile(path: &Path) -> Option<PathBuf> {
    let target = LoginTarget::YouTubeMusic;
    if path == target.default_cookie_path() && target.has_persistent_profile() {
        return Some(target.persistent_profile_dir());
    }
    session_profile(path, &session_root())
}

fn session_profile(path: &Path, root: &Path) -> Option<PathBuf> {
    let dir = path.parent()?;
    if dir.parent()? != root
        || !dir.file_name()?.to_str()?.starts_with("session-")
        || path.file_name()? != "youtube.txt"
    {
        return None;
    }
    let profile = dir.join("profile");
    profile.is_dir().then_some(profile)
}
static YOUTUBE_BROWSER: std::sync::Mutex<()> = std::sync::Mutex::new(());

pub fn login_youtube(current: &Path) -> Result<PathBuf, String> {
    let _guard = YOUTUBE_BROWSER.lock().map_err(|_| "Session unavailable")?;
    if let Some(profile) = managed_profile(current) {
        let staged = tempfile::NamedTempFile::new_in(current.parent().ok_or("Session folder missing")?)
            .map_err(|e| e.to_string())?.into_temp_path();
        open_login_window(LoginTarget::YouTubeMusic, profile, staged.to_path_buf())?;
        return accept_renewal(staged, current, Ok(current.to_path_buf()));
    }
    let root = session_root();
    std::fs::create_dir_all(&root).map_err(|e| e.to_string())?;
    let dir = tempfile::Builder::new()
        .prefix("session-")
        .tempdir_in(root)
        .map_err(|e| e.to_string())?;
    let path = open_login_window(
        LoginTarget::YouTubeMusic,
        dir.path().join("profile"),
        dir.path().join("youtube.txt"),
    )?;
    let _ = dir.keep();
    Ok(path)
}
pub fn can_renew(path: &Path) -> bool {
    managed_profile(path).is_some()
}
pub fn renew_youtube(path: &Path) -> Result<tempfile::TempPath, String> {
    let _guard = YOUTUBE_BROWSER.try_lock().map_err(|_| "Session refresh busy")?;
    static LAST: std::sync::Mutex<Option<Instant>> = std::sync::Mutex::new(None);
    let profile = managed_profile(path).ok_or("Not an MVT session")?;
    let mut last = LAST.try_lock().map_err(|_| "Session refresh busy")?;
    if last.is_some_and(|t| t.elapsed() < Duration::from_secs(300)) {
        return Err("Session refresh cooldown".into());
    }
    *last = Some(Instant::now());
    let staged = tempfile::NamedTempFile::new_in(path.parent().ok_or("Session folder missing")?)
        .map_err(|e| e.to_string())?
        .into_temp_path();
    refresh_profile(LoginTarget::YouTubeMusic, profile, staged.to_path_buf())?;
    Ok(staged)
}
fn open_login_window(
    target: LoginTarget,
    profile_dir: PathBuf,
    out_path: PathBuf,
) -> Result<PathBuf, String> {
    let browser = find_chromium_browser().ok_or_else(|| {
        "Tidak menemukan Microsoft Edge, Chrome, atau Brave di komputer ini.".to_string()
    })?;
    let port = find_free_port()?;
    let _ = std::fs::create_dir_all(&profile_dir);

    let url = target.start_url();
    let mut cmd = Command::new(&browser);
    cmd.args([
        &format!("--app={}", url),
        "--window-size=480,720",
        "--new-window",
        &format!("--user-data-dir={}", profile_dir.to_string_lossy()),
        &format!("--remote-debugging-port={}", port),
        "--no-first-run",
        "--no-default-browser-check",
        "--no-proxy-server",
        "--disable-extensions",
        "--disable-sync",
        "--disable-background-mode",
        "--disable-features=msEdgeFirstRunExperience",
    ]);
    let child = cmd
        .spawn()
        .map_err(|e| format!("Gagal membuka jendela login: {}", e))?;

    let mut guard = PopupGuard { child: Some(child) };

    // Tunggu sampai endpoint CDP siap.
    // Pada Microsoft Edge, proses launcher awal bisa langsung exit (handoff ke proses window),
    // jadi jangan abort hanya karena try_wait() selesai selama endpoint CDP masih belum menyerah.
    let start = Instant::now();
    let mut ws_stream: Option<TcpStream> = None;
    let mut startup_misses = 0u32;
    while start.elapsed() < Duration::from_secs(20) {
        if let Ok(ws_path) = fetch_ws_path(port) {
            if let Ok(s) = cdp_connect(port, &ws_path) {
                ws_stream = Some(s);
                break;
            }
        }
        let child_exited = guard
            .child
            .as_mut()
            .and_then(|c| c.try_wait().ok())
            .flatten()
            .is_some();
        if child_exited {
            startup_misses += 1;
            if startup_misses >= 10 {
                return Err("Jendela login ditutup sebelum siap.".into());
            }
        }
        std::thread::sleep(Duration::from_millis(350));
    }

    let mut ws = ws_stream.ok_or_else(|| "Gagal terhubung ke jendela popup login.".to_string())?;
    let mut req_id = 1u64;
    let deadline = Instant::now() + Duration::from_secs(300);
    let mut authenticated_at: Option<Instant> = None;
    let mut rejected_snapshot = None;
    let mut cdp_unreachable_streak = 0u32;

    while Instant::now() < deadline {
        let sent_id = req_id;
        let cmd_json = format!(r#"{{"id":{},"method":"Storage.getCookies"}}"#, sent_id);
        req_id += 1;

        let mut cookies_val: Option<Value> = None;
        if ws_send_text(&mut ws, &cmd_json).is_ok() {
            // Baca respons CDP yang sesuai dengan sent_id (abaikan event acak)
            for _ in 0..8 {
                match ws_read_text(&mut ws) {
                    Ok(resp_str) => {
                        if let Ok(val) = serde_json::from_str::<Value>(&resp_str) {
                            if val["id"].as_u64() == Some(sent_id) {
                                cookies_val = Some(val);
                                break;
                            }
                        }
                    }
                    Err(_) => {
                        break;
                    }
                }
            }
        }

        if let Some(val) = cookies_val {
            cdp_unreachable_streak = 0;
            if let Some(cookies) = val["result"]["cookies"].as_array() {
                if target.is_authenticated(cookies) {
                    if let Some(t0) = authenticated_at {
                        if t0.elapsed() >= Duration::from_millis(1500) {
                            let content = format_netscape_cookies(target, cookies);

                            if rejected_snapshot.as_ref() == Some(&content) {
                                std::thread::sleep(Duration::from_secs(1));
                                continue;
                            }
                            if let Some(parent) = out_path.parent() {
                                std::fs::create_dir_all(parent)
                                    .map_err(|e| format!("Gagal membuat folder cookies: {}", e))?;
                            }
                            std::fs::write(&out_path, &content)
                                .map_err(|e| format!("Gagal menyimpan cookies.txt: {}", e))?;
                            if target == LoginTarget::YouTubeMusic {
                                let client = reqwest::Client::builder()
                                    .timeout(Duration::from_secs(12))
                                    .build().map_err(|e| e.to_string())?;
                                let validation = crate::app::tokio_rt().block_on(
                                    super::ytmusic::fetch_home_shelves(&client, &out_path)
                                );
                                match validation {
                                    Ok(_) => {}
                                    Err(reason) if reason == super::ytmusic::SESSION_REJECTED => {
                                        // A stale cookie may still exist while the account picker is open.
                                        rejected_snapshot = Some(content);
                                        authenticated_at = None;
                                        std::thread::sleep(Duration::from_secs(2));
                                        continue;
                                    }
                                    Err(reason) => return Err(reason),
                                }
                            }
                            // Minta browser menutup seluruh jendela popup lewat CDP
                            let _ =
                                ws_send_text(&mut ws, r#"{"id":99999,"method":"Browser.close"}"#);
                            drop(ws);
                            guard.wait_for_shutdown();
                            drop(guard);
                            return Ok(out_path);
                        }
                    } else {
                        authenticated_at = Some(Instant::now());
                    }
                }
            }
        } else {
            // Koneksi WS sempat terputus/timeout (misal saat modal Passkey muncul) — coba reconnect ke CDP
            if let Ok(ws_path) = fetch_ws_path(port) {
                if let Ok(new_ws) = cdp_connect(port, &ws_path) {
                    ws = new_ws;
                    cdp_unreachable_streak = 0;
                } else {
                    cdp_unreachable_streak += 1;
                }
            } else {
                cdp_unreachable_streak += 1;
            }

            if cdp_unreachable_streak >= 3 {
                return Err("Jendela login ditutup sebelum login selesai.".into());
            }
        }

        std::thread::sleep(Duration::from_millis(1000));
    }

    let _ = ws_send_text(&mut ws, r#"{"id":99999,"method":"Browser.close"}"#);
    Err("Waktu login habis (5 menit). Silakan coba lagi.".into())
}

/// Menyegarkan cookies.txt secara senyap (headless) dari profil browser permanen
/// tanpa membuka jendela popup dan tanpa meminta email/password/verifikasi HP ulang.
pub fn refresh_cookies_headless(target: LoginTarget) -> Result<PathBuf, String> {
    if !target.has_persistent_profile() {
        return Err("Profil login permanen belum ada.".into());
    }
    refresh_profile(
        target,
        target.persistent_profile_dir(),
        target.default_cookie_path(),
    )
}
fn refresh_profile(
    target: LoginTarget,
    profile_dir: PathBuf,
    out_path: PathBuf,
) -> Result<PathBuf, String> {
    let browser = find_chromium_browser().ok_or("Browser unavailable")?;
    let port = find_free_port()?;
    let url = target.start_url();

    let mut cmd = Command::new(&browser);
    cmd.args([
        "--headless=new",
        "--disable-gpu",
        &format!("--user-data-dir={}", profile_dir.to_string_lossy()),
        &format!("--remote-debugging-port={}", port),
        "--no-first-run",
        "--no-default-browser-check",
        "--no-proxy-server",
        "--disable-extensions",
        "--disable-sync",
        "--disable-background-mode",
        "--disable-features=msEdgeFirstRunExperience",
        &url,
    ]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }

    let child = cmd
        .spawn()
        .map_err(|e| format!("Gagal menjalankan refresh cookies headless: {}", e))?;

    let mut guard = PopupGuard { child: Some(child) };

    let start = Instant::now();
    let mut ws_stream: Option<TcpStream> = None;
    let mut startup_misses = 0u32;
    while start.elapsed() < Duration::from_secs(12) {
        if let Ok(ws_path) = fetch_ws_path(port) {
            if let Ok(s) = cdp_connect(port, &ws_path) {
                ws_stream = Some(s);
                break;
            }
        }
        let child_exited = guard
            .child
            .as_mut()
            .and_then(|c| c.try_wait().ok())
            .flatten()
            .is_some();
        if child_exited {
            startup_misses += 1;
            if startup_misses >= 8 {
                return Err("Proses refresh cookies berhenti lebih awal.".into());
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }

    let mut ws = ws_stream.ok_or_else(|| "Gagal terhubung ke CDP headless.".to_string())?;
    if target == LoginTarget::YouTubeMusic {
        std::thread::sleep(Duration::from_millis(1800));
    }
    let deadline = Instant::now() + Duration::from_secs(12);
    let mut req_id = 1u64;

    while Instant::now() < deadline {
        let sent_id = req_id;
        let cmd_json = format!(r#"{{"id":{},"method":"Storage.getCookies"}}"#, sent_id);
        req_id += 1;

        if ws_send_text(&mut ws, &cmd_json).is_ok() {
            for _ in 0..8 {
                match ws_read_text(&mut ws) {
                    Ok(resp_str) => {
                        if let Ok(val) = serde_json::from_str::<Value>(&resp_str) {
                            if val["id"].as_u64() == Some(sent_id) {
                                if let Some(cookies) = val["result"]["cookies"].as_array() {
                                    if target.is_authenticated(cookies) {
                                        let content = format_netscape_cookies(target, cookies);

                                        if let Some(parent) = out_path.parent() {
                                            std::fs::create_dir_all(parent).map_err(|e| {
                                                format!("Gagal membuat folder cookies: {}", e)
                                            })?;
                                        }
                                        std::fs::write(&out_path, content).map_err(|e| {
                                            format!("Gagal menyimpan cookies.txt: {}", e)
                                        })?;
                                        let _ = ws_send_text(
                                            &mut ws,
                                            r#"{"id":99999,"method":"Browser.close"}"#,
                                        );
                                        drop(ws);
                                        guard.wait_for_shutdown();
                                        drop(guard);
                                        return Ok(out_path);
                                    }
                                }
                                break;
                            }
                        }
                    }
                    Err(_) => break,
                }
            }
        }
        std::thread::sleep(Duration::from_millis(600));
    }

    let _ = ws_send_text(&mut ws, r#"{"id":99999,"method":"Browser.close"}"#);
    Err("Sesi profil permanen sudah kedaluwarsa, silakan login ulang lewat popup.".into())
}

pub fn accept_renewal<T>(
    candidate: tempfile::TempPath,
    path: &Path,
    validation: Result<T, String>,
) -> Result<T, String> {
    let data = validation?;
    candidate.persist(path).map_err(|e| e.error.to_string())?;
    Ok(data)
}
#[cfg(test)]
mod renewal_tests {
    use super::*;
    #[test]
    fn validate_before_replace() {
        let dir = tempfile::tempdir().unwrap();
        let old = dir.path().join("manual.txt");
        assert!(!can_renew(&old));
        std::fs::write(&old, "original").unwrap();
        let stage = || {
            let p = tempfile::NamedTempFile::new_in(dir.path())
                .unwrap()
                .into_temp_path();
            std::fs::write(&p, "refreshed").unwrap();
            p
        };
        assert!(accept_renewal::<()>(stage(), &old, Err("denied".into())).is_err());
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "original");
        accept_renewal(stage(), &old, Ok(())).unwrap();
        assert_eq!(std::fs::read_to_string(&old).unwrap(), "refreshed");
    }
    #[test]
    fn reuse_only_the_selected_managed_profile() {
        let root = tempfile::tempdir().unwrap();
        let dir = root.path().join("session-test");
        let profile = dir.join("profile");
        std::fs::create_dir_all(&profile).unwrap();
        let path = dir.join("youtube.txt");
        assert_eq!(session_profile(&path, root.path()), Some(profile));
        assert!(session_profile(&dir.join("manual.txt"), root.path()).is_none());
        assert!(session_profile(&path, &dir).is_none());
    }
    #[test]
    fn scope() {
        let yt = LoginTarget::YouTubeMusic;
        assert!(yt.matches_domain(".youtube.com"));
        assert!(!yt.matches_domain("notyoutube.com"));
        assert!(!yt.matches_domain("youtube.com.invalid"));
    }
}
