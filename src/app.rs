pub(crate) static UI_VISIBLE: AtomicBool = AtomicBool::new(true);
mod align;
mod guide;
mod lyric_edits;
mod lyric_edit_policy;
mod scroll;
mod offline;
use crate::audio::AudioEngine;
use crate::playback_policy::{PlaybackFailure,PlaybackGeneration};
use crate::backend::{db, lyrics, spotify, youtube, ytmusic};
use crate::images::ThumbLoader;
use crate::models::{HomeData, Playlist, Track, YTMusicShelfItem as ShelfItem};
use crate::theme::Theme;
use crate::ytdlp;

use gpui::{
    canvas, div, img, linear_color_stop, linear_gradient, point, prelude::*, px, relative, rgb,
    rgba, svg, Bounds, BoxShadow, Context, FocusHandle, IntoElement, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, NavigationDirection, ObjectFit, ParentElement,
    Pixels, Render, ScrollDelta, ScrollHandle, ScrollWheelEvent, SharedString, Styled, Window,
    WindowControlArea,
};
use reqwest::Client;
use rusqlite::Connection;
use std::collections::HashSet;
use std::path::PathBuf;
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

pub(crate) fn tokio_rt() -> &'static tokio::runtime::Runtime {
    static RT: OnceLock<tokio::runtime::Runtime> = OnceLock::new();
    RT.get_or_init(|| {
        tokio::runtime::Builder::new_multi_thread()
            .worker_threads(2)
            .enable_all()
            .build()
            .expect("Gagal membuat Tokio runtime")
    })
}

fn find_asset_path(name: &str) -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let p1 = dir.join("assets").join(name);
            if p1.exists() {
                return p1;
            }
            let p2 = dir.join(name);
            if p2.exists() {
                return p2;
            }
        }
    }
    for rel in [
        format!("assets/{}", name),
        format!(r"D:\MVT Music Station Rust\assets\{}", name),
        format!(r"D:\ALL\MVT Music Station Rust\assets\{}", name),
    ] {
        let p = PathBuf::from(rel);
        if p.exists() {
            return p;
        }
    }
    PathBuf::from(format!("assets/{}", name))
}

pub(crate) fn default_db_path() -> PathBuf {
    #[cfg(target_os = "windows")]
    if let Ok(appdata) = std::env::var("APPDATA") {
        let p = PathBuf::from(appdata).join("com.mvt.music.station");
        let _ = std::fs::create_dir_all(&p);
        return p.join("mvt-music-station.sqlite");
    }
    #[cfg(not(target_os = "windows"))]
    {
        if let Ok(xdg) = std::env::var("XDG_DATA_HOME") {
            let p = PathBuf::from(xdg).join("com.mvt.music.station");
            let _ = std::fs::create_dir_all(&p);
            return p.join("mvt-music-station.sqlite");
        }
        if let Ok(home) = std::env::var("HOME") {
            let p = PathBuf::from(home)
                .join(".local")
                .join("share")
                .join("com.mvt.music.station");
            let _ = std::fs::create_dir_all(&p);
            return p.join("mvt-music-station.sqlite");
        }
    }
    PathBuf::from("mvt-music-station.sqlite")
}

fn next_rand_u64() -> u64 {
    static STATE: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15);
    let prev = STATE.load(Ordering::Relaxed);
    let seed = prev.wrapping_add(0x9e37_79b9_7f4a_7c15) ^ now;
    STATE.store(seed, Ordering::Relaxed);
    // SplitMix64 mixing: menghilangkan bias resolusi timer 100ns di Windows
    let mut z = seed;
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^ (z >> 31)
}

fn format_time(sec: f64) -> String {
    if !sec.is_finite() || sec < 0.0 {
        return "0:00".into();
    }
    let total = sec.floor() as i64;
    let m = total / 60;
    let s = total % 60;
    format!("{}:{:02}", m, s)
}

fn shelf_item_to_track(item: &ShelfItem) -> Track {
    let vid = item.video_id.clone().unwrap_or_default();
    Track {
        track_key: format!("yt:{}", vid),
        source: "youtube".into(),
        youtube_id: item.video_id.clone(),
        spotify_id: None,
        title: item.title.clone(),
        artist: item.subtitle.clone(),
        album: "YouTube Music".into(),
        duration_sec: 0,
        thumbnail: item.thumbnail.clone(),
    }
}

fn open_cookies_file_dialog(initial_dir: &str) -> Option<String> {
    #[cfg(target_os = "windows")]
    {
        let esc = initial_dir.replace('\'', "''");
        let script = format!(
            "Add-Type -AssemblyName System.Windows.Forms; \
             $d = New-Object System.Windows.Forms.OpenFileDialog; \
             $d.Title = 'Pilih file cookies.txt YouTube Music'; \
             $d.Filter = 'Cookies Text (*.txt)|*.txt|Semua file (*.*)|*.*'; \
             if (Test-Path '{init}') {{ $d.InitialDirectory = '{init}' }}; \
             if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ \
                 Write-Output $d.FileName \
             }}",
            init = esc
        );
        let mut cmd = Command::new("powershell");
        cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", &script]);
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000);
        }
        let out = cmd.output().ok()?;
        let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
        if s.is_empty() {
            None
        } else {
            Some(s)
        }
    }
    #[cfg(not(target_os = "windows"))]
    {
        let start = if !initial_dir.is_empty() && std::path::Path::new(initial_dir).exists() {
            initial_dir.to_string()
        } else {
            std::env::var("HOME").unwrap_or_else(|_| ".".into())
        };
        // Coba zenity (GNOME / Fedora / Ubuntu / XFCE), lalu fallback kdialog (KDE / Arch / Fedora)
        if let Ok(out) = Command::new("zenity")
            .args([
                "--file-selection",
                "--title=Pilih file cookies.txt YouTube Music",
                &format!("--filename={}/", start.trim_end_matches('/')),
                "--file-filter=Cookies Text (*.txt) | *.txt",
                "--file-filter=Semua file | *",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
            return None;
        }
        if let Ok(out) = Command::new("kdialog")
            .args([
                "--title",
                "Pilih file cookies.txt YouTube Music",
                "--getopenfilename",
                &start,
                "*.txt|Cookies Text (*.txt)",
            ])
            .output()
        {
            if out.status.success() {
                let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
                if !s.is_empty() {
                    return Some(s);
                }
            }
        }
        None
    }
}

fn icon(path: &'static str, size_px: f32, color: gpui::Rgba) -> impl IntoElement {
    svg().path(path).size(px(size_px)).flex_shrink_0().text_color(color)
}

fn icon_rotated(
    path: &'static str,
    size_px: f32,
    color: gpui::Rgba,
    angle_rad: f32,
) -> impl IntoElement {
    svg()
        .path(path)
        .size(px(size_px))
        .flex_shrink_0()
        .text_color(color)
        .with_transformation(gpui::Transformation::rotate(gpui::radians(angle_rad)))
}

/// Meminta OS melepas halaman working set yang sudah tidak terpakai (tanpa mengubah fungsi/tampilan).
#[cfg(target_os = "windows")]
pub fn trim_working_set() {
    extern "system" {
        fn GetCurrentProcess() -> isize;
        fn SetProcessWorkingSetSize(
            process: isize,
            min_working_set_size: usize,
            max_working_set_size: usize,
        ) -> i32;
    }
    unsafe {
        let h = GetCurrentProcess();
        let _ = SetProcessWorkingSetSize(h, usize::MAX, usize::MAX);
    }
}

#[cfg(not(target_os = "windows"))]
pub fn trim_working_set() {}

#[derive(Clone, PartialEq, Eq)]
enum ActiveView {
    Home,
    Search,
    Likes,
    History,
    Offline,
    Playlist(i64),
    YtmBrowse,
    NowPlaying,
    Settings,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum SettingsField {
    Cookies,
    SpCookies,
    YtKey,
    SpId,
    SpSecret,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum RepeatMode {
    Off,
    All,
    One,
}

enum AppEvent {
    HomeLoaded(u64, HomeData, bool, bool, bool, bool),
    SearchDone(Vec<Track>, Vec<Track>),
    YtmListLoaded(String, String, Vec<Track>),
    AudioReady { generation:u64, track: Track, path: PathBuf },
    AudioFailed { generation:u64, track_key:String, failure:PlaybackFailure },
    CheckSession(PathBuf),
    UrlResolved { generation:u64, tracks:Vec<Track> },
    UrlFailed { generation:u64, failure:PlaybackFailure },
    AutoplayLoaded(Vec<Track>),
    GuideDone(Arc<AtomicBool>, Result<Option<lyrics::LyricsResult>,String>, Vec<String>),
    Downloaded(Track,Result<PathBuf,String>),

    CookiesPicked(String),
    SpCookiesPicked(String),
    YtmLoginDone(Result<String, String>),
    SpLoginDone(Result<String, String>),
    SpotifySessionRestored(String),
    ThumbReady,
    Toast(String, bool),
    TrayTogglePlay,
    TrayNextTrack,
    TrayQuit,
}

pub struct MvtApp {
    db: Arc<Mutex<Connection>>,
    http: Client,
    audio: Arc<AudioEngine>,
    thumbs: ThumbLoader,
    tx: Sender<AppEvent>,
    rx: Receiver<AppEvent>,

    active_view: ActiveView,
    prev_view: ActiveView,
    nav_history: Vec<ActiveView>,
    window_active: Arc<AtomicBool>,
    lite_tick: u64,
    lite_mode: bool,
    autoplay: bool,
    shuffle: bool,
    repeat: RepeatMode,
    queue_open: bool,
    np_cover_hovered: bool,

    cookies_found: bool,
    cookies_has_sapisid: bool,
    cookies_path: String,
    sp_cookies_path: String,
    yt_api_key: String,
    sp_id: String,
    sp_secret: String,

    settings_cookies_draft: String,
    settings_sp_cookies_draft: String,
    settings_yt_key_draft: String,
    settings_sp_id_draft: String,
    settings_sp_secret_draft: String,
    settings_active_field: SettingsField,
    settings_focus: FocusHandle,
    picking_cookies: bool,
    picking_sp_cookies: bool,
    logging_in_ytm: bool,
    logging_in_sp: bool,

    show_create_playlist: bool,
    rename_playlist_id: Option<i64>,
    add_to_playlist_track: Option<Track>,
    new_pl_name: String,
    new_pl_focus: FocusHandle,

    home_data: Option<HomeData>,
    home_loading: bool,
    ytm_synced: bool,
    sp_synced: bool,

    search_query: String,
    search_focus: FocusHandle,
    root_focus: FocusHandle,
    search_box_focused: Arc<AtomicBool>,
    search_all_selected: bool,
    blink_tick: u64,
    search_yt: Vec<Track>,
    search_sp: Vec<Track>,
    search_loading: bool,

    playlists: Vec<Playlist>,
    playlist_tracks: Vec<Track>,
    likes: Vec<Track>,
    liked_keys: HashSet<String>,
    history: Vec<Track>,

    ytm_browse_title: String,
    ytm_browse_sub: String,
    ytm_browse_tracks: Vec<Track>,
    ytm_browse_loading: bool,

    queue: Vec<Track>,
    queue_index: Option<usize>,
    queue_drag_from: Option<usize>,
    queue_drag_over: Option<usize>,
    np_queue_scroll: ScrollHandle,
    side_queue_scroll: ScrollHandle,
    main_scroll: ScrollHandle,
    main_scroll_current_y: f32,
    scroll_speed: u16,
    main_scroll_target_y: f32,
    main_scroll_velocity: f32,
    main_scroll_last_tick: std::time::Instant,
    main_scroll_active: bool,
    needs_queue_scroll: bool,
    was_side_queue_visible: bool,
    was_np_queue_visible: bool,
    is_loading_audio: bool,
    is_playing: bool,
    playback_generation: PlaybackGeneration,
    playback_failure: Option<PlaybackFailure>,
    current_sec: f64,
    current_dur: f64,
    last_sec_int: i64,
    volume: f32,
    is_muted: bool,
    loading_autoplay: bool,
    lyrics_key: String,
    lyrics_loading: bool,
    lyrics_data: Option<lyrics::LyricsResult>,
    home_task: Option<tokio::task::JoinHandle<()>>,
    ytm_rejected: bool,
    spotify_recovery_attempted: bool,
    home_generation: u64,
    session_retry: Option<std::time::Instant>,
    guide: guide::Guide,
    offline: Vec<Track>,
    download_dir: PathBuf,
    ask_download: bool,
    delete_download: Option<String>,
    offline_queue: bool,
    saving: bool,
    show_lyrics: bool,
    editing_lyrics: bool,
    lyrics_draft: String,
    lyrics_cursor: usize,
    lyrics_sel_anchor: Option<usize>,
    lyrics_selecting: bool,
    lyrics_edit_focus: FocusHandle,
    lyrics_editor_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,

    dragging_seek: bool,
    dragging_vol: bool,
    seek_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    vol_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    anim_tick: u64,

    toast: Option<(String, bool, std::time::Instant)>,
    icon_path: PathBuf,
    logo_path: PathBuf,
    restored_unloaded: bool,
    splash_start: std::time::Instant,
    splash_done: bool,
    theme_id: String,
    dark_mode: bool,
    zoom_level: f32,
    lang: String,
    audio_output_device: String,
    audio_output_devices: Vec<String>,
    #[cfg(any(windows, target_os = "linux"))]
    windows_startup: bool,
    ytm_history_sync: bool,
    ytm_reported_track: String,
    home_expanded_shelves: HashSet<usize>,
    audio_dropdown_open: bool,
    theme_grad_dropdown_open: bool,
    theme_solid_dropdown_open: bool,
}

impl MvtApp {
    pub fn new(cx: &mut Context<Self>) -> Self {
        let db_path = default_db_path();
        let conn = db::init_db(&db_path).expect("Gagal init SQLite");
        let yt_api_key = db::get_setting(&conn, "YOUTUBE_API_KEY");
        let sp_id = db::get_setting(&conn, "SPOTIFY_CLIENT_ID");
        let sp_secret = db::get_setting(&conn, "SPOTIFY_CLIENT_SECRET");
        // Reuse the existing login export before launching a headless browser.
        use crate::backend::login_popup::LoginTarget;
        let saved_path = |key: &str, target: LoginTarget| {
            let saved = db::get_setting(&conn, key);
            let default = target.default_cookie_path();
            if saved.is_empty() && target.has_persistent_profile() && default.is_file() {
                default.to_string_lossy().into_owned()
            } else { saved }
        };
        let custom_cookies = db::get_setting(&conn,"YOUTUBE_COOKIES_PATH");
        let sp_cookies_path = saved_path("SPOTIFY_COOKIES_PATH", LoginTarget::Spotify);
        let saved_theme = db::get_setting(&conn, "THEME_ID");
        let theme_id = if saved_theme.trim().is_empty() {
            "grad_neon_mvt".to_string()
        } else {
            saved_theme.trim().to_string()
        };
        let saved_dark = db::get_setting(&conn, "DARK_MODE");
        let dark_mode = !matches!(saved_dark.trim(), "0" | "false" | "off");
        let zoom_level = db::get_setting(&conn, "ZOOM_LEVEL")
            .trim()
            .parse::<f32>()
            .unwrap_or(1.0)
            .clamp(0.5, 2.0);
        let saved_lang = db::get_setting(&conn, "LANGUAGE");
        let lang = if saved_lang.trim().eq_ignore_ascii_case("en") {
            "en".to_string()
        } else {
            "id".to_string()
        };
        crate::tray::set_bar_colors(crate::theme::palette_by_id(&theme_id).bar_5_colors_u32());

        let (cookies_found, cookies_has_sapisid, cookies_path) =
            Self::inspect_cookies(&custom_cookies);

        let playlists = db::list_playlists(&conn).unwrap_or_default();
        let likes = db::list_likes(&conn).unwrap_or_default();
        let liked_keys = likes.iter().map(|t| t.track_key.clone()).collect();
        let history = db::list_history(&conn, 50).unwrap_or_default();

        let last_volume: f32 = db::get_setting(&conn, "LAST_VOLUME")
            .parse::<f32>()
            .unwrap_or(0.8)
            .clamp(0.0, 1.0);
        let last_muted_raw = db::get_setting(&conn, "LAST_MUTED");
        let last_muted = last_muted_raw == "1" || last_muted_raw.eq_ignore_ascii_case("true");
        let last_queue: Vec<Track> = {
            let raw = db::get_setting(&conn, "LAST_QUEUE_JSON");
            if raw.trim().is_empty() {
                Vec::new()
            } else {
                serde_json::from_str::<Vec<Track>>(&raw).unwrap_or_default()
            }
        };
        let last_queue_index: Option<usize> = if last_queue.is_empty() {
            None
        } else {
            let raw = db::get_setting(&conn, "LAST_QUEUE_INDEX");
            match raw.trim().parse::<usize>() {
                Ok(i) if i < last_queue.len() => Some(i),
                _ => Some(0),
            }
        };
        let restored_dur = last_queue_index
            .and_then(|i| last_queue.get(i))
            .map(|t| t.duration_sec as f64)
            .unwrap_or(0.0);
        let restored_unloaded = last_queue_index.is_some();
        let audio_output_device = db::get_setting(&conn, "AUDIO_OUTPUT_DEVICE").trim().to_string();
        let audio_output_devices = crate::audio::list_output_devices();
        let scroll_speed = scroll::parse_speed(&db::get_setting(&conn, "SCROLL_SPEED"));
        let ytm_hist_raw = db::get_setting(&conn, "YTM_HISTORY_SYNC");
        let ytm_history_sync = if ytm_hist_raw.trim().is_empty() {
            true
        } else {
            ytm_hist_raw.trim() != "0" && !ytm_hist_raw.trim().eq_ignore_ascii_case("false")
        };
        let audio = Arc::new(AudioEngine::new());
        audio.set_volume(if last_muted { 0.0 } else { last_volume });
        if !audio_output_device.is_empty() {
            audio.set_output_device(Some(audio_output_device.clone()));
        }

        let (tx, rx) = mpsc::channel();
        let offline=offline::load(&conn);
        let download_dir=offline::directory(&conn);
        let ask_download=db::get_setting(&conn,"ask_download")=="1";
        let mut app = Self {
            db: Arc::new(Mutex::new(conn)),
            http: Client::builder().build().expect("Gagal membuat HTTP client"),
            audio,
            thumbs: ThumbLoader::default(),
            tx,
            rx,
            active_view: ActiveView::Home,
            prev_view: ActiveView::Home,
            nav_history: Vec::new(),
            window_active: Arc::new(AtomicBool::new(true)),
            lite_tick: 0,
            lite_mode: false,
            autoplay: true,
            shuffle: false,
            repeat: RepeatMode::Off,
            queue_open: false,
            np_cover_hovered: false,
            cookies_found,
            cookies_has_sapisid,
            settings_cookies_draft: cookies_path.clone(),
            settings_sp_cookies_draft: sp_cookies_path.clone(),
            settings_yt_key_draft: String::new(),
            settings_sp_id_draft: sp_id.clone(),
            settings_sp_secret_draft: String::new(),
            settings_active_field: SettingsField::Cookies,
            settings_focus: cx.focus_handle(),
            picking_cookies: false,
            picking_sp_cookies: false,
            logging_in_ytm: false,
            logging_in_sp: false,
            show_create_playlist: false,
            rename_playlist_id: None,
            add_to_playlist_track: None,
            new_pl_name: String::new(),
            new_pl_focus: cx.focus_handle(),
            cookies_path,
            sp_cookies_path,
            yt_api_key,
            sp_id,
            sp_secret,
            home_data: None,
            home_loading: false,
            ytm_synced: false,
            sp_synced: false,
            search_query: String::new(),
            search_focus: cx.focus_handle(),
            root_focus: cx.focus_handle(),
            search_box_focused: Arc::new(AtomicBool::new(false)),
            search_all_selected: false,
            blink_tick: 0,
            search_yt: Vec::new(),
            search_sp: Vec::new(),
            search_loading: false,
            playlists,
            playlist_tracks: Vec::new(),
            likes,
            liked_keys,
            history,
            ytm_browse_title: String::new(),
            ytm_browse_sub: String::new(),
            ytm_browse_tracks: Vec::new(),
            ytm_browse_loading: false,
            queue: last_queue,
            queue_index: last_queue_index,
            queue_drag_from: None,
            queue_drag_over: None,
            np_queue_scroll: ScrollHandle::new(),
            side_queue_scroll: ScrollHandle::new(),
            main_scroll: ScrollHandle::new(),
            main_scroll_current_y: 0.0,
            scroll_speed,
            main_scroll_target_y: 0.0,
            main_scroll_velocity: 0.0,
            main_scroll_last_tick: std::time::Instant::now(),
            main_scroll_active: false,
            needs_queue_scroll: last_queue_index.is_some(),
            was_side_queue_visible: false,
            was_np_queue_visible: false,
            is_loading_audio: false,
            is_playing: false,
            playback_generation: PlaybackGeneration::default(),
            playback_failure: None,
            current_sec: 0.0,
            current_dur: restored_dur,
            last_sec_int: -1,
            volume: last_volume,
            is_muted: last_muted,
            loading_autoplay: false,
            lyrics_key: String::new(),
            lyrics_loading: false,
            lyrics_data: None,
            show_lyrics: false,
            home_task: None,
            ytm_rejected: false,
            spotify_recovery_attempted: false,
            home_generation: 0,
            session_retry: None,
            guide: guide::Guide::default(),
            offline,
            download_dir,
            ask_download,
            delete_download: None,
            offline_queue: false,
            saving:false,
            editing_lyrics: false,
            lyrics_draft: String::new(),
            lyrics_cursor: 0,
            lyrics_sel_anchor: None,
            lyrics_selecting: false,
            lyrics_edit_focus: cx.focus_handle(),
            lyrics_editor_bounds: Arc::new(Mutex::new(None)),
            dragging_seek: false,
            dragging_vol: false,
            seek_bounds: Arc::new(Mutex::new(None)),
            vol_bounds: Arc::new(Mutex::new(None)),
            anim_tick: 0,
            toast: None,
            icon_path: find_asset_path("mvt-icon.png"),
            logo_path: find_asset_path("mvt-logo.png"),
            restored_unloaded,
            splash_start: std::time::Instant::now(),
            splash_done: false,
            theme_id,
            dark_mode,
            zoom_level,
            lang,
            audio_output_device,
            audio_output_devices,
            #[cfg(any(windows, target_os = "linux"))]
            windows_startup: false,
            ytm_history_sync,
            ytm_reported_track: String::new(),
            home_expanded_shelves: HashSet::new(),
            audio_dropdown_open: false,
            theme_grad_dropdown_open: false,
            theme_solid_dropdown_open: false,
        };

        app.spawn_load_home();

        app.start_event_pump(cx);
        let tx_toggle = app.tx.clone();
        let tx_next = app.tx.clone();
        let tx_quit = app.tx.clone();
        crate::tray::init(
            app.audio.clone(),
            Arc::new(move || {
                let _ = tx_toggle.send(AppEvent::TrayTogglePlay);
            }),
            Arc::new(move || {
                let _ = tx_next.send(AppEvent::TrayNextTrack);
            }),
            Arc::new(move || {
                let _ = tx_quit.send(AppEvent::TrayQuit);
            }),
        );
        app
    }

    fn inspect_cookies(custom: &str) -> (bool, bool, String) {
        let trimmed = custom.trim();
        if trimmed.is_empty() {
            return (false, false, String::new());
        }
        let p = PathBuf::from(trimmed);
        if p.exists() {
            let has_sapi = ytmusic::load_cookies(&p)
                .map(|b| b.sapisid.is_some())
                .unwrap_or(false);
            (true, has_sapi, p.to_string_lossy().to_string())
        } else {
            (false, false, trimmed.to_string())
        }
    }

    fn current_track(&self) -> Option<&Track> {
        self.queue_index.and_then(|i| self.queue.get(i))
    }

    fn save_volume_state(&self) {
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "LAST_VOLUME", &format!("{:.4}", self.volume.clamp(0.0, 1.0)));
            let _ = db::set_setting(&conn, "LAST_MUTED", if self.is_muted { "1" } else { "0" });
        }
    }

    fn save_queue_state(&self) {
        if let Ok(conn) = self.db.lock() {
            if let Ok(json) = serde_json::to_string(&self.queue) {
                let _ = db::set_setting(&conn, "LAST_QUEUE_JSON", &json);
            }
            let idx_str = self
                .queue_index
                .map(|i| i.to_string())
                .unwrap_or_default();
            let _ = db::set_setting(&conn, "LAST_QUEUE_INDEX", &idx_str);
        }
    }

    fn save_all_playback_state(&self) {
        self.save_volume_state();
        self.save_queue_state();
    }

    fn navigate_to(&mut self, target: ActiveView) {
        if self.active_view != target {
            let cur = self.active_view.clone();
            self.prev_view = cur.clone();
            if self.nav_history.last() != Some(&cur) {
                self.nav_history.push(cur);
                if self.nav_history.len() > 24 {
                    self.nav_history.remove(0);
                }
            }
            self.main_scroll_active = false;
            self.main_scroll_velocity = 0.0;
            self.delete_download=None;
            self.active_view = target;
        }
    }

    fn go_back(&mut self) {
        while let Some(prev) = self.nav_history.pop() {
            if prev != self.active_view {
                self.main_scroll_active = false;
                self.main_scroll_velocity = 0.0;
                self.active_view = prev;
                self.prev_view = self
                    .nav_history
                    .last()
                    .cloned()
                    .unwrap_or(ActiveView::Home);
                return;
            }
        }
        if self.prev_view != self.active_view {
            self.main_scroll_active = false;
            self.main_scroll_velocity = 0.0;
            self.active_view = self.prev_view.clone();
            self.prev_view = ActiveView::Home;
        } else {
            self.main_scroll_active = false;
            self.main_scroll_velocity = 0.0;
            self.active_view = ActiveView::Home;
        }
    }

    fn start_event_pump(&self, cx: &mut Context<Self>) {
        let mut splash_active = !self.splash_done;
        let mut anim_60fps = true;
        let mut scroll_fast = false;
        let mut win_active = true;
        cx.spawn(async move |this, cx| loop {
            let delay = if win_active && scroll_fast {
                // Saat scrolling aktif, pakai 8ms agar VSync 60Hz tidak kelewat (menghindari patah-patah Windows timer 15.6ms).
                Duration::from_millis(8)
            } else if splash_active || (win_active && anim_60fps) {
                // Semua animasi (splash, hero banner sheen, refresh spin, visualizer) berjalan mulus 60 FPS.
                Duration::from_millis(16)
            } else if !win_active {
                // Saat jendela tidak fokus, di-minimize, atau di background/tray:
                // hemat CPU/GPU, cukup cek event/lagu selesai tiap 350ms.
                Duration::from_millis(350)
            } else {
                Duration::from_millis(90)
            };
            cx.background_executor().timer(delay).await;
            let mut next_splash_active = false;
            let mut next_anim_60fps = false;
            let mut next_scroll_fast = false;
            let mut next_win_active = crate::tray::is_main_window_active();
            let keep_going = cx.update(|cx| {
                if let Some(entity) = this.upgrade() {
                    #[cfg(target_os = "linux")]
                    crate::linux::poll(cx, &entity);
                    entity.update(cx, |app, cx| {
                        let live_active = crate::tray::is_main_window_active();
                        let prev_active = app.window_active.swap(live_active, Ordering::Relaxed);
                        next_win_active = live_active;
                        let was_visible = UI_VISIBLE.swap(live_active, Ordering::Relaxed);
                        if !live_active {
                            if let Some(task) = app.home_task.take() { task.abort(); }
                        } else if !was_visible && app.home_loading && app.home_task.is_none() {
                            app.spawn_load_home();
                        }
                        if live_active && !app.home_loading && !app.logging_in_ytm
                            && app.session_retry.is_some_and(|at| std::time::Instant::now() >= at)
                        {
                            app.session_retry = None;
                            app.spawn_load_home();
                        }
                        if app.guide_tick(live_active) && live_active { cx.notify(); }

                        app.blink_tick = app.blink_tick.wrapping_add(1);
                        let search_blink = live_active
                            && (app.search_box_focused.load(Ordering::Relaxed)
                                || app.editing_lyrics)
                            && app.blink_tick % 4 == 0;
                        if !app.splash_done && app.splash_start.elapsed().as_secs_f32() >= 2.2 {
                            app.splash_done = true;
                            trim_working_set();
                            cx.notify();
                        }
                        if was_visible && !live_active {
                            trim_working_set();
                        }
                        next_splash_active = !app.splash_done;
                        if !app.splash_done {
                            let _ = app.poll_events_and_audio();
                            cx.notify();
                            return;
                        }
                        if app.lite_mode && !app.main_scroll_active {
                            app.lite_tick = app.lite_tick.wrapping_add(1);
                            if app.lite_tick % 5 == 0 {
                                let polled = app.poll_events_and_audio();
                                if (live_active && (polled || search_blink)) || (live_active && !prev_active) {
                                    cx.notify();
                                }
                            } else if live_active && (search_blink || !prev_active) {
                                cx.notify();
                            }
                            return;
                        }
                        let mut scroll_dirty = false;
                        if live_active && app.main_scroll_active {
                            let now = std::time::Instant::now();
                            let dt = now
                                .duration_since(app.main_scroll_last_tick)
                                .as_secs_f32()
                                .clamp(0.001, 0.045);
                            app.main_scroll_last_tick = now;

                            let (mut next_y, mut next_v) = scroll::step(
                                app.main_scroll_current_y,
                                app.main_scroll_target_y,
                                app.main_scroll_velocity,
                                dt,
                            );
                            let diff = app.main_scroll_target_y - next_y;
                            if diff.abs() < 0.25 && next_v.abs() < 4.0 {
                                next_y = app.main_scroll_target_y;
                                next_v = 0.0;
                                app.main_scroll_active = false;
                            }
                            app.main_scroll_current_y = next_y;
                            app.main_scroll_velocity = next_v;
                            app.main_scroll
                                .set_offset(point(px(0.0), px(app.main_scroll_current_y)));
                            scroll_dirty = true;
                        }
                        next_scroll_fast = live_active && app.main_scroll_active;
                        let anim_dirty = live_active
                            && (scroll_dirty
                                || app.is_playing
                                || app.is_loading_audio
                                || app.home_loading
                                || app.active_view == ActiveView::Home);
                        next_anim_60fps = anim_dirty;
                        if anim_dirty {
                            app.anim_tick = app.anim_tick.wrapping_add(1);
                        }
                        let polled = app.poll_events_and_audio();
                        let regained_focus = live_active && !prev_active;
                        if live_active && (polled || anim_dirty || search_blink || regained_focus) {
                            cx.notify();
                        }
                    });
                    true
                } else {
                    false
                }
            });
            splash_active = next_splash_active;
            anim_60fps = next_anim_60fps;
            scroll_fast = next_scroll_fast;
            win_active = next_win_active;
            if !keep_going {
                break;
            }
        })
        .detach();
    }

    fn poll_events_and_audio(&mut self) -> bool {
        let mut dirty = false;

        while let Ok(ev) = self.rx.try_recv() {
            dirty = true;
            match ev {
                AppEvent::HomeLoaded(generation, data, ytm_ok, sp_ok, rejected, retry) => {
                    if generation != self.home_generation { continue; }
                    self.session_retry = if retry {
                        self.session_retry.or_else(|| Some(std::time::Instant::now() + Duration::from_secs(300)))
                    } else { None };
                    if rejected || ytm_ok { self.ytm_rejected = rejected; self.ytm_synced=ytm_ok; }
                    if ytm_ok { self.cookies_found=true; self.cookies_has_sapisid=true; }
                    if !self.spotify_recovery_attempted && self.sp_cookies_path.is_empty() && !sp_ok {
                        self.spotify_recovery_attempted = true;
                        self.recover_spotify();
                    }
                    self.home_expanded_shelves.clear();
                    self.home_loading = false;
                    if self.cookies_path.is_empty(){self.ytm_synced=false;}
                    self.sp_synced = sp_ok;
                    // Prefetch hanya ke disk (bukan RAM/GPU texture) untuk item di dalam "Show more"
                    // agar hemat memori saat collapsed tapi tetap instan saat "Show more" diklik.
                    let hidden_urls: Vec<String> = data
                        .shelves
                        .iter()
                        .flat_map(|s| s.items.iter().skip(6).map(|it| it.thumbnail.clone()))
                        .filter(|u| !u.is_empty())
                        .collect();
                    if !hidden_urls.is_empty() {
                        if UI_VISIBLE.load(Ordering::Relaxed){self.thumbs.prefetch_to_disk(hidden_urls);}
                    }
                    if rejected {
                        self.set_toast(self.tr("Sesi YouTube Music belum aktif.", "YouTube Music session is not active."),true);
                    }
                    self.home_data = Some(data);
                    trim_working_set();
                    if ytm_ok && sp_ok {
                        self.set_toast(
                            self.tr(
                                "Beranda YouTube Music & Spotify diperbarui.",
                                "YouTube Music & Spotify Home refreshed.",
                            ),
                            false,
                        );
                    } else if ytm_ok {
                        self.set_toast(
                            self.tr(
                                "Beranda YouTube Music diperbarui.",
                                "YouTube Music Home refreshed.",
                            ),
                            false,
                        );
                    } else if sp_ok {
                        self.set_toast(
                            self.tr(
                                "Beranda Spotify diperbarui.",
                                "Spotify Home refreshed.",
                            ),
                            false,
                        );
                    }
                }
                AppEvent::SearchDone(yt, sp) => {
                    self.search_loading = false;
                    self.search_yt = yt;
                    self.search_sp = sp;
                }
                AppEvent::YtmListLoaded(title, sub, list) => {
                    self.ytm_browse_loading = false;
                    self.ytm_browse_title = title;
                    self.ytm_browse_sub = sub;
                    self.ytm_browse_tracks = list;
                }
                AppEvent::AudioReady { generation, track, path } => {
                    if !self.playback_generation.accepts(generation,
                        self.current_track().map(|tr| tr.track_key.as_str()), &track.track_key) {
                        continue;
                    }
                    self.is_loading_audio = false;
                    self.playback_failure = None;
                    let vol = if self.is_muted { 0.0 } else { self.volume };
                    let vid = track.youtube_id.clone().unwrap_or_default();
                    self.guide.audio = Some((track.clone(), path.clone()));
                    self.audio.play_file(path, vid, vol);
                    self.is_playing = true;
                    self.current_sec = 0.0;
                    self.current_dur = track.duration_sec as f64;
                    self.last_sec_int = 0;
                    self.ytm_reported_track.clear();

                    if let Ok(conn) = self.db.lock() {
                        let _ = conn.execute(
                            "INSERT INTO play_history (track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                            rusqlite::params![
                                track.track_key, track.source, track.youtube_id, track.spotify_id,
                                track.title, track.artist, track.album, track.duration_sec, track.thumbnail
                            ],
                        );
                        self.history = db::list_history(&conn, 50).unwrap_or_default();
                    }
                    if UI_VISIBLE.load(Ordering::Relaxed) && !self.offline.iter().any(|x| x.track_key == track.track_key) {
                        let next = self.queue_index.and_then(|idx| self.queue.get(idx + 1));
                        if let Some(vid) = next.filter(|tr| !self.offline.iter().any(|x| x.track_key == tr.track_key))
                            .and_then(|tr| tr.youtube_id.clone()) {
                            let cp = self.cookies_path_opt();
                            std::thread::spawn(move || {
                                if UI_VISIBLE.load(Ordering::Relaxed) {
                                    let _ = ytdlp::download_audio(&vid, cp.as_ref());
                                }
                            });
                        }
                    }
                }
                AppEvent::CheckSession(path) => {
                    if !self.home_loading && !self.logging_in_ytm
                        && path==PathBuf::from(&self.cookies_path) && UI_VISIBLE.load(Ordering::Relaxed){
                        self.spawn_load_home();
                    }
                }
                AppEvent::AudioFailed { generation, track_key, failure } => {
                    if !self.playback_generation.accepts(generation,
                        self.current_track().map(|tr| tr.track_key.as_str()), &track_key) {
                        continue;
                    }
                    self.is_loading_audio = false;
                    self.is_playing = false;
                    self.playback_failure = Some(failure);
                    self.guide.audio = None;
                    self.audio.stop();
                    self.set_toast(failure.message(self.lang=="en"),true);
                }
                AppEvent::UrlFailed { generation, failure } => {
                    if !self.playback_generation.current(generation) { continue; }
                    self.is_loading_audio = false;
                    self.set_toast(failure.message(self.lang=="en"),true);
                }
                AppEvent::TrayTogglePlay => {
                    self.toggle_play();
                }
                AppEvent::TrayNextTrack => {
                    self.handle_next();
                }
                AppEvent::TrayQuit => {
                    self.save_all_playback_state();
                    self.audio.stop();
                    std::thread::sleep(std::time::Duration::from_millis(120));
                    crate::tray::shutdown();
                    crate::ytdlp::clear_runtime_cache();
                    crate::images::clear_thumb_cache();
                    let _ = std::fs::remove_file(std::env::temp_dir().join("mvt-audio.log"));
                    std::process::exit(0);
                }
                AppEvent::UrlResolved { generation, tracks } => {
                    if !self.playback_generation.current(generation) { continue; }
                    self.is_loading_audio = false;
                    if let Some(first) = tracks.first().cloned() {
                        let n = tracks.len();
                        self.queue = tracks;
                        self.queue_index = Some(0);
                        self.save_queue_state();
                        if n > 1 {
                            self.queue_open = true;
                            self.set_toast(if self.lang == "en" { format!("Playing playlist ({} tracks).", n) } else { format!("Memutar playlist ({} lagu).", n) }, false);
                        } else {
                            self.set_toast(if self.lang == "en" { format!("Playing: {}", first.title) } else { format!("Memutar: {}", first.title) }, false);
                        }
                        self.start_play_track(first);
                    }
                }
                AppEvent::AutoplayLoaded(fresh) => {
                    self.loading_autoplay = false;
                    let existing_keys: HashSet<String> =
                        self.queue.iter().map(|t| t.track_key.clone()).collect();
                    let existing_titles: HashSet<String> = self
                        .queue
                        .iter()
                        .map(|t| t.title.trim().to_ascii_lowercase())
                        .collect();
                    let search_keys: HashSet<String> = self
                        .search_yt
                        .iter()
                        .chain(self.search_sp.iter())
                        .map(|t| t.track_key.clone())
                        .collect();

                    let mut deduped: Vec<Track> = Vec::new();
                    let mut seen_keys = existing_keys;
                    let mut seen_titles = existing_titles;
                    for tr in fresh {
                        if seen_keys.contains(&tr.track_key) {
                            continue;
                        }
                        let norm_title = tr.title.trim().to_ascii_lowercase();
                        if !norm_title.is_empty() && seen_titles.contains(&norm_title) {
                            continue;
                        }
                        seen_keys.insert(tr.track_key.clone());
                        if !norm_title.is_empty() {
                            seen_titles.insert(norm_title);
                        }
                        deduped.push(tr);
                    }

                    let without_search: Vec<Track> = deduped
                        .iter()
                        .filter(|t| !search_keys.contains(&t.track_key))
                        .cloned()
                        .collect();
                    let mut filtered = if without_search.len() >= 3 {
                        without_search
                    } else {
                        deduped
                    };

                    if !filtered.is_empty() {
                        for i in (1..filtered.len()).rev() {
                            let j = (next_rand_u64() as usize) % (i + 1);
                            filtered.swap(i, j);
                        }
                        filtered.truncate(15);
                        let next_track = filtered[0].clone();
                        let next_idx = self.queue.len();
                        self.queue.extend(filtered);
                        self.queue_index = Some(next_idx);
                        self.save_queue_state();
                        self.set_toast(if self.lang == "en" { format!("Autoplay: {}", next_track.title) } else { format!("Putar Otomatis: {}", next_track.title) }, false);
                        self.start_play_track(next_track);
                    } else {
                        self.is_playing = false;
                    }
                }
                AppEvent::Downloaded(track,res)=>self.downloaded(track,res),
                AppEvent::GuideDone(token,result,latin)=>self.receive_lyrics(token,result,latin),

                AppEvent::CookiesPicked(path) => {
                    self.picking_cookies = false;
                    if !path.is_empty() {
                        self.settings_cookies_draft = path;
                    }
                }
                AppEvent::SpCookiesPicked(path) => {
                    self.picking_sp_cookies = false;
                    if !path.is_empty() {
                        self.settings_sp_cookies_draft = path;
                    }
                }
                AppEvent::YtmLoginDone(res) => {
                    self.logging_in_ytm = false;
                    match res {
                        Ok(path) => {
                            self.settings_cookies_draft = path.clone();
                            self.cookies_path = path.clone();
                            let (found, has_sap, resolved) = Self::inspect_cookies(&path);
                            self.cookies_found = found;
                            self.cookies_has_sapisid = has_sap;
                            self.cookies_path = resolved.clone();
                            self.settings_cookies_draft = resolved.clone();
                            if let Ok(conn) = self.db.lock() {
                                let _ = db::set_setting(&conn, "YOUTUBE_COOKIES_PATH", &resolved);
                            }
                            self.ytm_rejected = false;
                            self.ytm_synced = false;
                            self.set_toast(self.tr("Memeriksa sesi YouTube Music...", "Checking YouTube Music session..."),false);
                            self.spawn_load_home();
                        }
                        Err(e) => {
                            self.set_toast(e, true);
                        }
                    }
                }
                AppEvent::SpLoginDone(res) => {
                    self.logging_in_sp = false;
                    match res {
                        Ok(path) => {
                            self.settings_sp_cookies_draft = path.clone();
                            self.sp_cookies_path = path.clone();
                            if let Ok(conn) = self.db.lock() {
                                let _ = db::set_setting(&conn, "SPOTIFY_COOKIES_PATH", &path);
                            }
                            self.set_toast(
                                self.tr(
                                    "Login Spotify berhasil! Cookies disimpan otomatis.",
                                    "Spotify login succeeded! Cookies saved automatically.",
                                ),
                                false,
                            );
                            self.spawn_load_home();
                        }
                        Err(e) => {
                            self.set_toast(e, true);
                        }
                    }
                }
                AppEvent::SpotifySessionRestored(path) => {
                    if self.sp_cookies_path.is_empty() {
                        self.sp_cookies_path = path.clone();
                        self.settings_sp_cookies_draft = path.clone();
                        if let Ok(conn) = self.db.lock() {
                            let _ = db::set_setting(&conn, "SPOTIFY_COOKIES_PATH", &path);
                        }
                        self.spawn_load_home();
                    }
                }
                AppEvent::ThumbReady => {}
                AppEvent::Toast(msg, is_err) => {
                    self.set_toast(msg, is_err);
                }
            }
        }

        let snap = self.audio.snapshot();
        let current_loaded=self.current_track().is_some_and(|tr|
            self.guide.audio.as_ref().is_some_and(|(loaded,_)| loaded.track_key==tr.track_key));
        if snap.error.is_some() {
            self.audio.clear_error();
            if current_loaded && !self.is_loading_audio {
                self.is_playing=false;
                self.playback_failure=Some(PlaybackFailure::LocalMedia);
                self.set_toast(PlaybackFailure::LocalMedia.message(self.lang=="en"),true);
                dirty=true;
            }
        }
        if current_loaded && !self.is_loading_audio && self.playback_failure.is_none() &&
            snap.duration_sec > 0.0 && (snap.duration_sec - self.current_dur).abs() > 0.5 {
            self.current_dur = snap.duration_sec;
            if let Some(idx) = self.queue_index {
                if let Some(tr) = self.queue.get_mut(idx) {
                    if tr.duration_sec <= 0 {
                        tr.duration_sec = snap.duration_sec.round() as i64;
                    }
                }
            }
            dirty = true;
        }
        if current_loaded && self.playback_failure.is_none() && !snap.pending_start &&
            !self.is_loading_audio && snap.is_playing != self.is_playing {
            self.is_playing = snap.is_playing;
            dirty = true;
        }
        if self.show_lyrics && self.window_active.load(Ordering::Relaxed) && !self.dragging_seek && snap.is_playing {
            self.current_sec = snap.position_sec;
        }
        let sec_int = snap.position_sec.floor() as i64;
        if !self.dragging_seek
            && (self.is_playing || snap.pending_start)
            && sec_int != self.last_sec_int
        {
            self.last_sec_int = sec_int;
            self.current_sec = snap.position_sec;
            if self.ytm_history_sync && UI_VISIBLE.load(Ordering::Relaxed)
                && self.cookies_found
                && self.cookies_has_sapisid
                && self.is_playing
                && sec_int >= 15
            {
                if let Some(vid) = self
                    .queue_index
                    .and_then(|i| self.queue.get(i))
                    .and_then(|t| t.youtube_id.clone())
                    .filter(|s| !s.trim().is_empty())
                {
                    if self.ytm_reported_track != vid {
                        self.ytm_reported_track = vid.clone();
                        let http = self.http.clone();
                        let cp = PathBuf::from(&self.cookies_path);
                        let played = snap.position_sec;
                        let dur = self.current_dur;
                        let tx=self.tx.clone();
                        tokio_rt().spawn(async move {
                            if let Err(err)=ytmusic::report_playback_history(&http, &cp, &vid, played, dur).await {
                                if err==ytmusic::SESSION_REJECTED || err.contains("SAPISID") {
                                    let _=tx.send(AppEvent::CheckSession(cp));
                                }
                            }
                        });
                    }
                }
            }
            dirty = true;
        }
        if current_loaded && self.playback_failure.is_none() && !self.is_loading_audio &&
            snap.finished && !snap.pending_start {
            self.audio.clear_finished();
            self.handle_next();
            dirty = true;
        }

        if let Some((_, is_err, t0)) = &self.toast {
            let max_secs = if *is_err { 10 } else { 4 };
            if t0.elapsed() > Duration::from_secs(max_secs) {
                self.toast = None;
                dirty = true;
            }
        }

        dirty
    }

    fn cookies_path_opt(&self) -> Option<PathBuf> {
        if self.cookies_path.is_empty() {
            None
        } else {
            let p = PathBuf::from(&self.cookies_path);
            if p.exists() {
                Some(p)
            } else {
                None
            }
        }
    }

    fn sp_cookies_path_opt(&self) -> Option<PathBuf> {
        if self.sp_cookies_path.is_empty() {
            None
        } else {
            let p = PathBuf::from(&self.sp_cookies_path);
            if p.exists() {
                Some(p)
            } else {
                None
            }
        }
    }

    fn set_toast(&mut self, msg: impl Into<String>, is_err: bool) {
        let msg_str = msg.into();
        if is_err {
            crate::logger::log_error("UI_TOAST", &msg_str);
        }
        self.toast = Some((msg_str, is_err, std::time::Instant::now()));
    }

    fn adjust_zoom(&mut self, delta: f32, window: &mut Window) {
        let next = ((self.zoom_level + delta) * 10.0).round() / 10.0;
        let clamped = next.clamp(0.5, 2.0);
        if (clamped - self.zoom_level).abs() > f32::EPSILON {
            self.zoom_level = clamped;
            window.set_rem_size(px(16.0 * self.zoom_level));
            if let Ok(conn) = self.db.lock() {
                let _ = db::set_setting(&conn, "ZOOM_LEVEL", &format!("{:.2}", self.zoom_level));
            }
        }
        self.set_toast(format!("Zoom: {}%", (self.zoom_level * 100.0).round() as i32), false);
    }

    fn reset_zoom(&mut self, window: &mut Window) {
        self.zoom_level = 1.0;
        window.set_rem_size(px(16.0));
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "ZOOM_LEVEL", "1.00");
        }
        self.set_toast(self.tr("Zoom: 100% (default)", "Zoom: 100% (default)"), false);
    }

    fn tr(&self, id_text: &'static str, en_text: &'static str) -> &'static str {
        if self.lang == "en" {
            en_text
        } else {
            id_text
        }
    }

    fn set_language(&mut self, code: &str) {
        let normalized = if code.eq_ignore_ascii_case("en") {
            "en"
        } else {
            "id"
        };
        self.lang = normalized.to_string();
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "LANGUAGE", normalized);
        }
        let msg = if normalized == "en" {
            "Language changed to English."
        } else {
            "Bahasa diubah ke Bahasa Indonesia."
        };
        self.set_toast(msg, false);
    }

    fn thumb_cb(&self) -> Arc<dyn Fn() + Send + Sync> {
        let tx = self.tx.clone();
        Arc::new(move || {
            let _ = tx.send(AppEvent::ThumbReady);
        })
    }

    fn refresh_audio_output_devices(&mut self) {
        self.audio_output_devices = crate::audio::list_output_devices();
    }

    fn set_audio_output_device(&mut self, device: String) {
        let trimmed = device.trim().to_string();
        self.audio_output_device = trimmed.clone();
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "AUDIO_OUTPUT_DEVICE", &trimmed);
        }
        let target = if trimmed.is_empty() {
            None
        } else {
            Some(trimmed.clone())
        };
        self.audio.set_output_device(target);
        let msg = if trimmed.is_empty() {
            self.tr(
                "Output audio diatur ke Default Sistem.",
                "Audio output set to System Default.",
            )
            .to_string()
        } else if self.lang == "en" {
            format!("Audio output switched to: {}", trimmed)
        } else {
            format!("Output audio dipindah ke: {}", trimmed)
        };
        self.set_toast(msg, false);
    }

    fn set_ytm_history_sync(&mut self, enabled: bool) {
        self.ytm_history_sync = enabled;
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "YTM_HISTORY_SYNC", if enabled { "1" } else { "0" });
        }
        let msg = if enabled {
            self.tr(
                "Sync Riwayat YouTube Music diaktifkan.",
                "YouTube Music History Sync enabled.",
            )
        } else {
            self.tr(
                "Sync Riwayat YouTube Music dinonaktifkan.",
                "YouTube Music History Sync disabled.",
            )
        };
        self.set_toast(msg, false);
    }

    fn open_settings(&mut self) {
        #[cfg(any(windows, target_os = "linux"))]
        match crate::startup::enabled() {
            Ok(enabled) => self.windows_startup = enabled,
            Err(err) => self.set_toast(format!("Startup: {err}"), true),
        }
        self.settings_cookies_draft = self.cookies_path.clone();
        self.settings_sp_cookies_draft = self.sp_cookies_path.clone();
        self.settings_yt_key_draft.clear();
        self.settings_sp_id_draft = self.sp_id.clone();
        self.settings_sp_secret_draft.clear();
        self.settings_active_field = SettingsField::Cookies;
        self.refresh_audio_output_devices();
        self.navigate_to(ActiveView::Settings);
    }

    fn browse_cookies_file(&mut self) {
        if self.picking_cookies {
            return;
        }
        self.picking_cookies = true;
        let tx = self.tx.clone();
        let init_dir = PathBuf::from(&self.settings_cookies_draft)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| r"D:\MVTMusicStation\Cookies".to_string());
        std::thread::spawn(move || {
            let picked = open_cookies_file_dialog(&init_dir).unwrap_or_default();
            let _ = tx.send(AppEvent::CookiesPicked(picked));
        });
    }

    fn browse_sp_cookies_file(&mut self) {
        if self.picking_sp_cookies {
            return;
        }
        self.picking_sp_cookies = true;
        let tx = self.tx.clone();
        let init_dir = PathBuf::from(&self.settings_sp_cookies_draft)
            .parent()
            .map(|p| p.to_string_lossy().to_string())
            .unwrap_or_else(|| r"D:\MVTMusicStation\Cookies".to_string());
        std::thread::spawn(move || {
            let picked = open_cookies_file_dialog(&init_dir).unwrap_or_default();
            let _ = tx.send(AppEvent::SpCookiesPicked(picked));
        });
    }

    fn start_ytm_login(&mut self) {
        if self.logging_in_ytm {
            return;
        }
        self.session_retry = None;
        self.logging_in_ytm = true;
        self.home_generation = self.home_generation.wrapping_add(1);
        if let Some(task) = self.home_task.take() { task.abort(); }
        self.home_loading = false;
        self.ytm_synced = false;
        self.set_toast(
            self.tr(
                "Membuka jendela login YouTube Music... Jendela akan tertutup otomatis setelah login.",
                "Opening YouTube Music login popup... It will close automatically after login.",
            ),
            false,
        );
        let tx = self.tx.clone();
        let current = PathBuf::from(&self.cookies_path);
        std::thread::spawn(move || {
            let res = crate::backend::login_popup::login_youtube(&current)
            .map(|p| p.to_string_lossy().to_string());
            let _ = tx.send(AppEvent::YtmLoginDone(res));
        });
    }

    fn start_sp_login(&mut self) {
        if self.logging_in_sp {
            return;
        }
        self.logging_in_sp = true;
        self.set_toast(
            self.tr(
                "Membuka jendela login Spotify... Jendela akan tertutup otomatis setelah login.",
                "Opening Spotify login popup... It will close automatically after login.",
            ),
            false,
        );
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = crate::backend::login_popup::run_login_popup(
                crate::backend::login_popup::LoginTarget::Spotify,
            )
            .map(|p| p.to_string_lossy().to_string());
            let _ = tx.send(AppEvent::SpLoginDone(res));
        });
    }

    fn recover_spotify(&self) {
        use crate::backend::login_popup::{refresh_cookies_headless, LoginTarget};
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            if UI_VISIBLE.load(Ordering::Relaxed) && LoginTarget::Spotify.has_persistent_profile() {
                if let Ok(path) = refresh_cookies_headless(LoginTarget::Spotify) {
                    let _ = tx.send(AppEvent::SpotifySessionRestored(path.to_string_lossy().into_owned()));
                }
            }
        });
    }

    fn auto_detect_cookies(&mut self) {
        if let Some(p) = ytmusic::find_cookies_path("") {
            let path = p.to_string_lossy().to_string();
            let has_sapi = ytmusic::load_cookies(&p)
                .map(|b| b.sapisid.is_some())
                .unwrap_or(false);
            self.settings_cookies_draft = path.clone();
            self.set_toast(
                if has_sapi {
                    format!("Ditemukan & SAPISID valid: {}", path)
                } else {
                    format!("File ditemukan, tapi SAPISID tidak ada: {}", path)
                },
                !has_sapi,
            );
        } else {
            self.set_toast(self.tr("Tidak ditemukan cookies.txt di lokasi default.", "No cookies.txt found in the default location."), true);
        }
    }

    fn remove_yt_cookies(&mut self) {
        self.session_retry = None;
        self.home_generation=self.home_generation.wrapping_add(1);
        if let Some(task)=self.home_task.take(){task.abort();}
        self.home_loading=false;
        self.ytm_synced=false;
        self.ytm_rejected=false;
        self.home_data=None;
        self.settings_cookies_draft.clear();
        self.cookies_path.clear();
        self.cookies_found = false;
        self.cookies_has_sapisid = false;
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "YOUTUBE_COOKIES_PATH", "");
        }
        self.set_toast(self.tr("Cookies YouTube Music dihapus dari pengaturan.", "YouTube Music cookies removed from settings."), false);
    }

    fn remove_sp_cookies(&mut self) {
        self.settings_sp_cookies_draft.clear();
        self.sp_cookies_path.clear();
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "SPOTIFY_COOKIES_PATH", "");
        }
        self.set_toast(self.tr("Cookies Spotify dihapus dari pengaturan.", "Spotify cookies removed from settings."), false);
    }

    fn save_settings(&mut self) {
        let cp = self.settings_cookies_draft.trim().to_string();
        let sp_cp = self.settings_sp_cookies_draft.trim().to_string();
        let yt_key = self.settings_yt_key_draft.trim().to_string();
        let sp_id = self.settings_sp_id_draft.trim().to_string();
        let sp_secret = self.settings_sp_secret_draft.trim().to_string();

        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, "YOUTUBE_COOKIES_PATH", &cp);
            let _ = db::set_setting(&conn, "SPOTIFY_COOKIES_PATH", &sp_cp);
            self.sp_cookies_path = sp_cp;
            if !yt_key.is_empty() {
                let _ = db::set_setting(&conn, "YOUTUBE_API_KEY", &yt_key);
                self.yt_api_key = yt_key;
            }
            let _ = db::set_setting(&conn, "SPOTIFY_CLIENT_ID", &sp_id);
            self.sp_id = sp_id;
            if !sp_secret.is_empty() {
                let _ = db::set_setting(&conn, "SPOTIFY_CLIENT_SECRET", &sp_secret);
                self.sp_secret = sp_secret;
            }
        }

        let (found, has_sapi, resolved) = Self::inspect_cookies(&cp);
        self.cookies_found = found;
        self.cookies_has_sapisid = has_sapi;
        self.cookies_path = resolved;
        self.ytm_synced = false;
        self.settings_yt_key_draft.clear();
        self.settings_sp_secret_draft.clear();
        self.active_view = ActiveView::Home;
        self.set_toast(self.tr("Pengaturan disimpan. Memuat ulang Beranda...", "Settings saved. Reloading Home..."), false);
        self.spawn_load_home();
    }

    fn create_playlist(&mut self) {
        let name = self.new_pl_name.trim().to_string();
        if name.is_empty() {
            return;
        }
        if let Some(pl_id) = self.rename_playlist_id.take() {
            if let Ok(conn) = self.db.lock() {
                let _ = db::rename_playlist(&conn, pl_id, &name);
                self.playlists = db::list_playlists(&conn).unwrap_or_default();
            }
            self.new_pl_name.clear();
            self.show_create_playlist = false;
            self.set_toast(
                if self.lang == "en" {
                    format!("Playlist renamed to \"{}\".", name)
                } else {
                    format!("Playlist diubah menjadi \"{}\".", name)
                },
                false,
            );
            return;
        }
        if let Ok(conn) = self.db.lock() {
            let _ = conn.execute(
                "INSERT INTO playlists (name, description, source) VALUES (?1, '', 'local')",
                rusqlite::params![name],
            );
            self.playlists = db::list_playlists(&conn).unwrap_or_default();
        }
        self.new_pl_name.clear();
        self.show_create_playlist = false;
        self.set_toast(if self.lang == "en" { format!("Playlist \"{}\" created.", name) } else { format!("Playlist \"{}\" dibuat.", name) }, false);
    }

    fn spawn_load_home(&mut self) {
        self.home_generation = self.home_generation.wrapping_add(1);
        let generation = self.home_generation;
        let english = self.lang == "en";
        self.home_loading = true;
        let tx = self.tx.clone();
        let http = self.http.clone();
        let cpath_str = self.cookies_path.clone();
        let sp_cpath_str = self.sp_cookies_path.clone();
        let yt_key = self.yt_api_key.clone();
        let playlists = self.playlists.clone();
        let recent = self.history.iter().take(15).cloned().collect();

        if let Some(task) = self.home_task.take() { task.abort(); }
        if !UI_VISIBLE.load(Ordering::Relaxed) { return; }
        self.home_task = Some(tokio_rt().spawn(async move {
            let mut shelves = Vec::new();
            let mut ytm_synced = false;
            let mut sp_synced = false;
            let mut sync_errors: Vec<String> = Vec::new();
            let mut rejected = false;
            let mut retry = false;

            use crate::backend::login_popup::{can_renew,renew_youtube};
            let cp=PathBuf::from(&cpath_str);
            let has_ytm = !cpath_str.is_empty() && (cp.is_file() || can_renew(&cp));
            let has_sp = !sp_cpath_str.is_empty() && PathBuf::from(&sp_cpath_str).exists();

            if has_ytm {
                let mut home=if cp.is_file() {ytmusic::fetch_home_shelves(&http,&cp).await}
                    else{Err(ytmusic::SESSION_REJECTED.into())};
                if home.as_ref().err().is_some_and(|e|e==ytmusic::SESSION_REJECTED)
                    && can_renew(&cp) && UI_VISIBLE.load(Ordering::Relaxed){
                    let path=cp.clone();
                    let renewal = tokio::task::spawn_blocking(move||renew_youtube(&path)).await;
                    if let Ok(Ok(candidate)) = renewal {
                        if UI_VISIBLE.load(Ordering::Relaxed){
                            let checked=ytmusic::fetch_home_shelves(&http,&candidate).await;
                            home=crate::backend::login_popup::accept_renewal(candidate,&cp,checked);
                        }
                    } else if let Ok(Err(reason)) = renewal {
                        if reason == "Session refresh cooldown" || reason == "Session refresh busy" {
                            retry = true;
                            home = Err(if english {
                                "YouTube Music will retry session refresh in five minutes."
                            } else {
                                "Pembaruan sesi YouTube Music akan dicoba lagi dalam lima menit."
                            }.into());
                        }
                    }
                }

                match home {
                    Ok(s) => {
                        shelves.extend(s);
                        ytm_synced = true;
                    }
                    Err(e) => {
                        rejected = e == ytmusic::SESSION_REJECTED;
                        sync_errors.push(if rejected && english {
                            "Open Settings and sign in to YouTube Music again.".to_string()
                        } else { e });
                    }
                }
            }

            if has_sp {
                let sp_cp = PathBuf::from(&sp_cpath_str);
                match spotify::fetch_home_shelves_from_cookies(&http, &sp_cp).await {
                    Ok(s) => {
                        shelves.extend(s);
                        sp_synced = true;
                    }
                    Err(e) => {
                        sync_errors.push(e.clone());
                        let _ = tx.send(AppEvent::Toast(format!("Spotify Sync gagal: {}", e), true));
                    }
                }
            }

            let synced_any = ytm_synced || sp_synced;
            let sync_message = if !sync_errors.is_empty() && !synced_any {
                Some(sync_errors.join(" | "))
            } else if !synced_any {
                Some(
                    "cookies.txt belum diatur. Klik tombol Atur untuk memilih cookies YouTube Music atau Spotify."
                        .into(),
                )
            } else if !sync_errors.is_empty() {
                Some(sync_errors.join(" | "))
            } else {
                None
            };

            let fallback_tracks = if shelves.is_empty() {
                youtube::search_youtube(&http, "official music video terbaru 2026", &yt_key, 12)
                    .await
            } else {
                Vec::new()
            };

            let data = HomeData {
                ytm_synced: synced_any,
                shelves,
                fallback_tracks,
                playlists,
                recent,
                sync_message,
            };
            let _ = tx.send(AppEvent::HomeLoaded(generation, data, ytm_synced, sp_synced, rejected, retry));
        }));
    }

    fn spawn_search_or_url(&mut self) {
        let q = self.search_query.trim().to_string();
        if q.is_empty() {
            return;
        }
        let lower = q.to_lowercase();
        if lower.contains("open.spotify.com/")
            || lower.starts_with("spotify:track:")
            || lower.starts_with("spotify:playlist:")
        {
            let generation=self.playback_generation.begin();
            self.is_loading_audio = true;
            self.set_toast(self.tr("Memuat tautan Spotify...", "Loading Spotify link..."), false);
            let tx = self.tx.clone();
            let http = self.http.clone();
            let sp_id = self.sp_id.clone();
            let sp_secret = self.sp_secret.clone();
            let sp_cp = self.sp_cookies_path_opt();
            self.search_query.clear();
            tokio_rt().spawn(async move {
                match spotify::resolve_spotify_url(
                    &http,
                    &q,
                    &sp_id,
                    &sp_secret,
                    sp_cp.as_deref(),
                )
                .await
                {
                    Ok((_name, tracks)) if !tracks.is_empty() => {
                        let _ = tx.send(AppEvent::UrlResolved { generation, tracks });
                    }
                    Ok(_) => {
                        let _ = tx.send(AppEvent::UrlFailed { generation, failure:PlaybackFailure::Unavailable });
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::UrlFailed { generation, failure:PlaybackFailure::classify(&e) });
                    }
                }
            });
            return;
        }
        if (lower.starts_with("http://") || lower.starts_with("https://"))
            && (lower.contains("youtube.com") || lower.contains("youtu.be"))
        {
            let generation=self.playback_generation.begin();
            self.is_loading_audio = true;
            self.set_toast(self.tr("Memuat URL YouTube...", "Loading YouTube URL..."), false);
            let tx = self.tx.clone();
            let cp = self.cookies_path_opt();
            self.search_query.clear();
            std::thread::spawn(move || match ytdlp::resolve_youtube_url(&q, cp.as_ref()) {
                Ok(list) => {
                    let _ = tx.send(AppEvent::UrlResolved { generation, tracks:list });
                }
                Err(e) => {
                    let _ = tx.send(AppEvent::UrlFailed { generation, failure:PlaybackFailure::classify(&e) });
                }
            });
            return;
        }

        self.active_view = ActiveView::Search;
        self.search_loading = true;
        let tx = self.tx.clone();
        let http = self.http.clone();
        let yt_key = self.yt_api_key.clone();
        let sp_id = self.sp_id.clone();
        let sp_secret = self.sp_secret.clone();
        let sp_cp = self.sp_cookies_path_opt();

        tokio_rt().spawn(async move {
            let yt = youtube::search_youtube(&http, &q, &yt_key, 15).await;
            let sp = match spotify::resolve_token(&http, &sp_id, &sp_secret, sp_cp.as_deref()).await
            {
                Ok(token) => spotify::search_tracks(&http, &token, &q, 12)
                    .await
                    .unwrap_or_default(),
                Err(_) => Vec::new(),
            };
            let _ = tx.send(AppEvent::SearchDone(yt, sp));
        });
    }

    fn play_track_with_context(&mut self, track: Track, context: Vec<Track>) {
        if let Some(cur) = self.current_track() {
            if cur.track_key == track.track_key && !self.is_loading_audio {
                self.toggle_play();
                return;
            }
        }
        let idx = context
            .iter()
            .position(|t| t.track_key == track.track_key)
            .unwrap_or(0);
        self.offline_queue = self.active_view == ActiveView::Offline;
        self.queue = if context.is_empty() {
            vec![track.clone()]
        } else {
            context
        };
        self.queue_index = Some(idx);
        self.save_queue_state();
        self.start_play_track(track);
    }

    fn scroll_queue_to_active(&mut self) {
        self.needs_queue_scroll = true;
        if let Some(idx) = self.queue_index {
            self.np_queue_scroll.scroll_to_item(idx);
            self.side_queue_scroll.scroll_to_item(idx);
        }
    }

    fn clamp_char_boundary(s: &str, idx: usize) -> usize {
        let mut i = idx.min(s.len());
        while i > 0 && !s.is_char_boundary(i) {
            i -= 1;
        }
        i
    }

    fn prev_char_boundary(s: &str, idx: usize) -> usize {
        let i = Self::clamp_char_boundary(s, idx);
        if i == 0 {
            return 0;
        }
        s[..i].char_indices().next_back().map(|(pos, _)| pos).unwrap_or(0)
    }

    fn next_char_boundary(s: &str, idx: usize) -> usize {
        let i = Self::clamp_char_boundary(s, idx);
        if i >= s.len() {
            return s.len();
        }
        s[i..].chars().next().map(|c| i + c.len_utf8()).unwrap_or(s.len())
    }

    fn line_byte_ranges(s: &str) -> Vec<(usize, usize)> {
        let mut ranges = Vec::new();
        let mut start = 0;
        for (idx, b) in s.bytes().enumerate() {
            if b == b'\n' {
                ranges.push((start, idx));
                start = idx + 1;
            }
        }
        ranges.push((start, s.len()));
        ranges
    }

    fn cursor_line_bounds(s: &str, idx: usize) -> (usize, usize) {
        let cur = Self::clamp_char_boundary(s, idx);
        let start = s[..cur].rfind('\n').map(|p| p + 1).unwrap_or(0);
        let end = s[cur..].find('\n').map(|p| cur + p).unwrap_or(s.len());
        (start, end)
    }

    fn cursor_move_vertical(s: &str, idx: usize, dir: isize) -> usize {
        let cur = Self::clamp_char_boundary(s, idx);
        let ranges = Self::line_byte_ranges(s);
        if ranges.is_empty() {
            return 0;
        }
        let mut line_idx = ranges.len() - 1;
        for (i, &(st, en)) in ranges.iter().enumerate() {
            if cur >= st && cur <= en {
                line_idx = i;
                break;
            }
        }
        let (st, _) = ranges[line_idx];
        let col_chars = s[st..cur].chars().count();
        let target_idx = (line_idx as isize + dir).clamp(0, (ranges.len() - 1) as isize) as usize;
        let (tst, ten) = ranges[target_idx];
        let line_slice = &s[tst..ten];
        line_slice
            .char_indices()
            .nth(col_chars)
            .map(|(off, _)| tst + off)
            .unwrap_or(ten)
    }

    fn seek_relative(&mut self, delta_sec: f64) {
        let dur = if self.current_dur > 0.0 {
            self.current_dur
        } else {
            self.current_track()
                .map(|c| c.duration_sec as f64)
                .unwrap_or(0.0)
        };
        if dur <= 0.0 {
            return;
        }
        let next_sec = (self.current_sec + delta_sec).clamp(0.0, dur);
        self.current_sec = next_sec;
        self.last_sec_int = next_sec.floor() as i64;
        self.audio.seek(next_sec);
    }

    fn adjust_volume(&mut self, delta: f32) {
        let next = (self.volume + delta).clamp(0.0, 1.0);
        // Bulatkan ke kelipatan 0.01 agar persentase rapi
        let next = (next * 100.0).round() / 100.0;
        self.volume = next;
        self.is_muted = next == 0.0;
        self.audio.set_volume(next);
        self.save_volume_state();
        self.set_toast(format!("Volume: {}%", (next * 100.0).round() as i32), false);
    }

    fn lyrics_selection_range(&self) -> Option<(usize, usize)> {
        let anchor = Self::clamp_char_boundary(&self.lyrics_draft, self.lyrics_sel_anchor?);
        let cursor = Self::clamp_char_boundary(&self.lyrics_draft, self.lyrics_cursor);
        if anchor == cursor {
            None
        } else {
            Some((anchor.min(cursor), anchor.max(cursor)))
        }
    }

    fn lyrics_delete_selection(&mut self) -> bool {
        if let Some((start, end)) = self.lyrics_selection_range() {
            self.lyrics_draft.drain(start..end);
            self.lyrics_cursor = start;
            self.lyrics_sel_anchor = None;
            true
        } else {
            self.lyrics_sel_anchor = None;
            false
        }
    }

    fn byte_pos_from_editor_xy(s: &str, rel_x: f32, rel_y: f32) -> usize {
        // Consolas: 1126/2048 ≈ 0.5498 * 15px; line_height(24px) + gap_1(4px) = 28px
        let char_w = 15.0_f32 * 0.5498;
        let line_h = 28.0_f32;
        let ranges = Self::line_byte_ranges(s);
        if ranges.is_empty() {
            return 0;
        }
        let line_idx = ((rel_y.max(0.0) / line_h).floor() as usize).min(ranges.len() - 1);
        let (st, en) = ranges[line_idx];
        let col = (rel_x.max(0.0) / char_w).round() as usize;
        let slice = &s[st..en];
        slice
            .char_indices()
            .nth(col)
            .map(|(off, _)| st + off)
            .unwrap_or(en)
    }

    fn custom_lyrics_result(text: &str) -> lyrics::LyricsResult {
        let normalized = text.replace("\r\n", "\n").replace('\r', "\n");
        let timed = lyrics::parse_synced_lrc(&normalized, false);
        if !timed.is_empty() && timed.len() == normalized.lines().filter(|l| !l.trim().is_empty()).count() {
            return lyrics::LyricsResult { source: "Tersimpan".into(), synced: true, lines: timed };
        }
        let lines = normalized
            .lines()
            .map(|l| lyrics::LyricLine {
                phonetic: None,
                display: None,
                end_sec: None,
                time_sec: None,
                text: l.to_string(),
            })
            .collect();
        lyrics::LyricsResult {
            source: "Tersimpan".to_string(),
            synced: false,
            lines,
        }
    }

    fn fetch_lyrics_for(&mut self, track: &Track) {
        self.guide.cancel();
        self.guide.ai = false;
        let key = track.track_key.clone();
        self.lyrics_key = key.clone();
        self.editing_lyrics = false;
        self.lyrics_draft.clear();
        self.lyrics_cursor = 0;
        self.lyrics_sel_anchor = None;
        self.lyrics_selecting = false;

        let recording=if self.guide.audio.as_ref().is_some_and(|(tr,_)|tr.track_key==key){self.guide.key()}else{String::new()};
        let saved = self.db.lock().ok().and_then(|conn| db::get_custom_lyric(&conn,&key).map(|raw|{
            let backup=db::get_setting(&conn,&lyric_edits::timing_key(&key));
            (raw,backup)
        }));
        if let Some((text,backup)) = saved {
            if !text.trim().is_empty() {
                let custom=lyric_edits::restore_timing(&recording,&text,&backup)
                    .unwrap_or_else(||Self::custom_lyrics_result(&text));
                self.lyrics_loading = false;
                self.guide.latin=lyrics::latin(&custom.lines);
                self.lyrics_data=Some(custom.clone());
                if !custom.synced {
                    // Old saves contain only text. Restore timing only after matching this song.
                    let tr=track.clone();
                    let http=self.http.clone();
                    let duration=self.current_dur;
                    let tx=self.tx.clone();
                    self.guide.stop=Arc::default();
                    let stop=self.guide.stop.clone();
                    self.guide.task=Some(tokio_rt().spawn(async move{
                        if let Some(data)=lyric_edits::recover(&http,&tr,duration,custom).await{
                            let latin=lyrics::latin(&data.lines);
                            let _=tx.send(AppEvent::GuideDone(stop,Ok(Some(data)),latin));
                        }
                    }));
                }
                return;
            }
        }

        self.fetch_lyrics_from_web(track);
    }

    fn fetch_lyrics_from_web(&mut self, track: &Track) {
        self.lyrics_key = track.track_key.clone();
        self.lyrics_loading = true;
        self.lyrics_data = None;
        let tx = self.tx.clone();
        let http = self.http.clone();
        let title = track.title.clone();
        let artist = track.artist.clone();
        self.guide.cancel();
        self.guide.stop=Arc::default();
        self.guide.ai=false;
        let stop=self.guide.stop.clone();
        let duration=self.current_dur;
        let first_take=title.to_ascii_lowercase().contains("first take") || artist.to_ascii_lowercase().contains("first take");
        let video=self.guide.audio.as_ref().and_then(|(tr,_)|tr.youtube_id.clone()).or_else(||track.youtube_id.clone()).filter(|_|first_take);
        self.guide.task=Some(tokio_rt().spawn(async move {
            let mut result = None;
            if let Some(id) = video {
                let cancel=stop.clone();
                result=tokio::task::spawn_blocking(move||align::video_lyrics(&id,duration,&cancel)).await.ok().flatten();
            }
            if stop.load(Ordering::Relaxed) {return}
            if result.is_none(){
                result=lyrics::fetch_lyrics(&http,&title,&artist,duration).await;
            }
            let latin=result.as_ref().map(|d|lyrics::latin(&d.lines)).unwrap_or_default();
            let _=tx.send(AppEvent::GuideDone(stop,Ok(result),latin));
        }));

    }

    fn save_lyrics_edit(&mut self, track_key: &str) {
        self.guide.cancel();
        self.guide.ai=false;
        // Never map timing from a different track or write its cache.
        let current_editor=self.lyrics_key==track_key;
        let cache_key=if self.guide.audio.as_ref().is_some_and(|(tr,_)|tr.track_key==track_key){
            self.guide.key()
        }else{String::new()};
        let normalized = self
            .lyrics_draft
            .replace("\r\n", "\n")
            .replace('\r', "\n");
        let trimmed = normalized.trim().to_string();
        if trimmed.is_empty() {
            if let Ok(conn) = self.db.lock() {
                if !cache_key.is_empty(){let _=db::set_setting(&conn,&cache_key,"");}
                let _=db::set_setting(&conn,&lyric_edits::timing_key(track_key),"");
                let _ = db::delete_custom_lyric(&conn, track_key);
            }
            self.editing_lyrics = false;
            self.lyrics_draft.clear();
            self.lyrics_cursor = 0;
            self.lyrics_sel_anchor = None;
            self.lyrics_selecting = false;
            self.lyrics_data = None;
            let msg = self
                .tr("Lirik kustom dihapus", "Custom lyrics cleared")
                .to_string();
            self.set_toast(msg, false);
            return;
        }

        let draft=Self::custom_lyrics_result(&trimmed);
        let edited=self.lyrics_data.as_ref().filter(|_|current_editor)
            .and_then(|old|lyric_edits::apply(old,draft.clone(),self.guide.original,false))
            .unwrap_or(draft);
        crate::logger::log_info("AI_ALIGN",&format!(
            "custom save: matched editor {}; cues {}; timed {}; sync {}; recording key present {}",
            current_editor,edited.lines.len(),edited.lines.iter().filter(|l|l.time_sec.is_some()).count(),
            edited.synced,!cache_key.is_empty()));
        let save_result=(||->Result<(),String>{
            let conn=self.db.lock().map_err(|e|e.to_string())?;
            let tx=conn.unchecked_transaction().map_err(|e|e.to_string())?;
            db::save_custom_lyric(&tx,track_key,&trimmed).map_err(|e|e.to_string())?;
            let timing=lyric_edits::encode_timing(&cache_key,&trimmed,&edited).unwrap_or_default();
            db::set_setting(&tx,&lyric_edits::timing_key(track_key),&timing).map_err(|e|e.to_string())?;
            if !cache_key.is_empty(){
                let json=serde_json::to_string(&edited).map_err(|e|e.to_string())?;
                db::set_setting(&tx,&cache_key,&json).map_err(|e|e.to_string())?;
            }
            tx.commit().map_err(|e|e.to_string())
        })();
        if let Err(e)=save_result{
            self.set_toast(if self.lang == "en" { format!("Failed to save lyrics: {e}") } else { format!("Gagal menyimpan lirik: {e}") }, true);
            return;
        }
        self.lyrics_key = track_key.to_string();
        self.lyrics_loading = false;
        self.guide.latin=lyrics::latin(&edited.lines);
        self.guide.manual=None;
        self.guide.active=None;
        self.guide.sync_off=false;
        self.lyrics_data=Some(edited);
        self.editing_lyrics = false;
        self.lyrics_draft.clear();
        self.lyrics_cursor = 0;
        self.lyrics_sel_anchor = None;
        self.lyrics_selecting = false;
        let msg = self
            .tr(
                "Lirik tersimpan untuk lagu ini",
                "Lyrics saved for this track",
            )
            .to_string();
        self.set_toast(msg, false);
    }

    fn reset_lyrics_to_auto(&mut self, track: &Track) {
        self.guide.cancel();
        if let Ok(conn) = self.db.lock() {
            let _ = db::set_setting(&conn, &self.guide.key(), "");
        }
        if let Ok(conn) = self.db.lock() {
            let _ = db::delete_custom_lyric(&conn, &track.track_key);
            let _=db::set_setting(&conn,&lyric_edits::timing_key(&track.track_key),"");
        }
        self.editing_lyrics = false;
        self.lyrics_draft.clear();
        self.lyrics_cursor = 0;
        self.lyrics_sel_anchor = None;
        self.lyrics_selecting = false;
        let msg = self
            .tr(
                "Mencari ulang lirik otomatis...",
                "Re-fetching automatic lyrics...",
            )
            .to_string();
        self.set_toast(msg, false);
        self.fetch_lyrics_from_web(track);
    }

    fn start_play_track(&mut self, track: Track) {
        let my_gen = self.playback_generation.begin();
        let generation_gate = self.playback_generation.clone();
        self.playback_failure = None;
        self.reset_guide();

        // Hentikan lagu sebelumnya segera agar tidak terus terputar di bawah judul lagu baru
        self.audio.stop();
        self.is_playing = false;
        self.restored_unloaded = false;
        self.is_loading_audio = true;
        self.current_sec = 0.0;
        self.current_dur = track.duration_sec as f64;
        self.last_sec_int = 0;
        self.scroll_queue_to_active();
        self.set_toast(if self.lang == "en" { format!("Preparing: {}", track.title) } else { format!("Menyiapkan: {}", track.title) }, false);
        let tx = self.tx.clone();
        let http = self.http.clone();
        let yt_key = self.yt_api_key.clone();
        let cp = self.cookies_path_opt();
        let session=PathBuf::from(&self.cookies_path);
        let check_expiry=!self.home_loading && !self.logging_in_ytm
            && !self.cookies_path.is_empty() && UI_VISIBLE.load(Ordering::Relaxed);

        let local = offline::saved_path(&self.db.lock().unwrap(), &track.track_key);
        tokio_rt().spawn(async move {
            let mut tr = track;
            if local.is_file(){
                if generation_gate.current(my_gen) {
                    let _=tx.send(AppEvent::AudioReady{generation:my_gen,track:tr,path:local});
                }
                return;
            }
            if check_expiry && crate::backend::login_popup::can_renew(&session)
                && (!session.is_file() || ytmusic::load_cookies(&session).is_ok_and(|b|b.sapisid.is_none())){
                let _=tx.send(AppEvent::CheckSession(session.clone()));
            }
            let vid = match tr.youtube_id.clone() {
                Some(v) if !v.is_empty() => v,
                _ => {
                    let q = format!("{} {}", tr.title, tr.artist);
                    let list = youtube::search_youtube(&http, &q, &yt_key, 1).await;
                    if !generation_gate.current(my_gen) {
                        return;
                    }
                    if let Some(first) = list.first() {
                        let v = first.youtube_id.clone().unwrap_or_default();
                        tr.youtube_id = Some(v.clone());
                        v
                    } else {
                        let _ = tx.send(AppEvent::AudioFailed { generation:my_gen,
                            track_key:tr.track_key.clone(),failure:PlaybackFailure::Unavailable });
                        return;
                    }
                }
            };
            let res = tokio::task::spawn_blocking(move || ytdlp::download_audio(&vid, cp.as_ref()))
                .await
                .map_err(|e| e.to_string())
                .and_then(|r| r);
            if !generation_gate.current(my_gen) {
                return;
            }
            match res {
                Ok(path) => {
                    let _ = tx.send(AppEvent::AudioReady { generation:my_gen, track:tr, path });
                }
                Err(e) => {
                    if check_expiry && e.to_ascii_lowercase().contains("sign in"){
                        let _=tx.send(AppEvent::CheckSession(session));
                    }
                    let _ = tx.send(AppEvent::AudioFailed { generation:my_gen,
                        track_key:tr.track_key.clone(),failure:PlaybackFailure::classify(&e) });
                }
            }
        });
    }

    fn toggle_play(&mut self) {
        let Some(cur) = self.current_track().cloned() else {
            return;
        };
        if self.is_loading_audio {
            return;
        }
        if let Some(failure)=self.playback_failure {
            // Explicit retry can reopen an already-owned local recording,
            // but never silently repeat a terminal provider request.
            if let Some((loaded,path))=self.guide.audio.clone() {
                if loaded.track_key==cur.track_key && path.is_file() && failure.may_retry_local(true) {
                    self.playback_failure=None;
                    let vol=if self.is_muted {0.0}else{self.volume};
                    self.audio.play_file(path,loaded.youtube_id.unwrap_or_default(),vol);
                    return;
                }
            }
            let local=self.db.lock().ok().map(|conn| offline::saved_path(&conn,&cur.track_key))
                .is_some_and(|path| path.is_file());
            if failure.may_retry_local(local) {
                self.start_play_track(cur);
            } else {
                self.set_toast(failure.message(self.lang=="en"),true);
            }
            return;
        }
        if self.restored_unloaded {
            self.start_play_track(cur);
            return;
        }
        if !self.guide.audio.as_ref().is_some_and(|(tr,path)|
            tr.track_key==cur.track_key && path.is_file()) {
            return;
        }
        if self.is_playing {
            self.audio.pause();
            self.is_playing = false;
        } else {
            self.audio.resume();
            self.is_playing = true;
        }
    }

    fn handle_next(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if self.repeat == RepeatMode::One {
            if let Some(t) = self.current_track().cloned() {
                self.start_play_track(t);
            }
            return;
        }
        if self.shuffle && self.queue.len() > 1 {
            let len = self.queue.len();
            let mut next = (next_rand_u64() as usize) % len;
            if Some(next) == self.queue_index {
                let offset = 1 + ((next_rand_u64() as usize) % (len - 1));
                next = (next + offset) % len;
            }
            self.queue_index = Some(next);
            self.save_queue_state();
            let tr = self.queue[next].clone();
            self.start_play_track(tr);
            return;
        }
        if let Some(idx) = self.queue_index {
            if idx + 1 < self.queue.len() {
                self.queue_index = Some(idx + 1);
                self.save_queue_state();
                let tr = self.queue[idx + 1].clone();
                self.start_play_track(tr);
                return;
            }
        }
        if self.repeat == RepeatMode::All {
            self.queue_index = Some(0);
            self.save_queue_state();
            let tr = self.queue[0].clone();
            self.start_play_track(tr);
            return;
        }
        if self.autoplay && !self.loading_autoplay && !self.offline_queue {
            if let Some(cur) = self.current_track().cloned() {
                self.loading_autoplay = true;
                let tx = self.tx.clone();
                let http = self.http.clone();
                let yt_key = self.yt_api_key.clone();
                let cp = self.cookies_path_opt();
                let mut exclude_keys: HashSet<String> =
                    self.queue.iter().map(|t| t.track_key.clone()).collect();
                if self.queue.len() <= 1 {
                    for tr in self.search_yt.iter().chain(self.search_sp.iter()) {
                        exclude_keys.insert(tr.track_key.clone());
                    }
                }
                tokio_rt().spawn(async move {
                    let mut list = Vec::new();
                    if let Some(vid) = cur.youtube_id.as_deref() {
                        if let Ok(rel) =
                            ytmusic::fetch_radio_tracks(&http, cp.as_deref(), vid).await
                        {
                            list = rel
                                .into_iter()
                                .filter(|t| !exclude_keys.contains(&t.track_key))
                                .collect();
                        }
                    }
                    if list.len() < 3 {
                        let cleaned_artist = cur
                            .artist
                            .replace(" - Topic", "")
                            .replace("VEVO", "")
                            .replace("Official", "")
                            .trim()
                            .to_string();
                        let artist_low = cleaned_artist.to_ascii_lowercase();
                        let q = if !cleaned_artist.is_empty()
                            && artist_low != "youtube"
                            && artist_low != "unknown"
                        {
                            format!("{} songs mix", cleaned_artist)
                        } else {
                            format!("{} similar songs", cur.title)
                        };
                        let fallback = youtube::search_youtube(&http, &q, &yt_key, 15).await;
                        let cur_title_low = cur.title.trim().to_ascii_lowercase();
                        let mut seen: HashSet<String> =
                            list.iter().map(|t| t.track_key.clone()).collect();
                        for tr in fallback {
                            if exclude_keys.contains(&tr.track_key)
                                || seen.contains(&tr.track_key)
                                || tr.title.trim().to_ascii_lowercase() == cur_title_low
                            {
                                continue;
                            }
                            seen.insert(tr.track_key.clone());
                            list.push(tr);
                        }
                    }
                    let _ = tx.send(AppEvent::AutoplayLoaded(list));
                });
            }
        } else {
            self.is_playing = false;
        }
    }

    fn handle_prev(&mut self) {
        if self.current_sec > 3.0 {
            self.audio.seek(0.0);
            self.current_sec = 0.0;
            return;
        }
        if let Some(idx) = self.queue_index {
            if idx > 0 {
                self.queue_index = Some(idx - 1);
                self.save_queue_state();
                let tr = self.queue[idx - 1].clone();
                self.start_play_track(tr);
            }
        }
    }

    fn toggle_like(&mut self, track: &Track) {
        let is_liked = self.liked_keys.contains(&track.track_key);
        if let Ok(conn) = self.db.lock() {
            if is_liked {
                let _ = conn.execute(
                    "DELETE FROM liked_tracks WHERE track_key = ?1",
                    rusqlite::params![track.track_key],
                );
            } else {
                let _ = conn.execute(
                    "INSERT OR REPLACE INTO liked_tracks (track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                    rusqlite::params![
                        track.track_key, track.source, track.youtube_id, track.spotify_id,
                        track.title, track.artist, track.album, track.duration_sec, track.thumbnail
                    ],
                );
            }
            self.likes = db::list_likes(&conn).unwrap_or_default();
            self.liked_keys = self.likes.iter().map(|t| t.track_key.clone()).collect();
        }
        self.set_toast(
            if is_liked {
                "Dihapus dari Lagu Disukai."
            } else {
                "Ditambahkan ke Lagu Disukai."
            },
            false,
        );
    }

    fn add_track_to_playlist(&mut self, playlist_id: i64, track: &Track) {
        let mut inserted = false;
        let mut pl_name = String::new();
        if let Ok(conn) = self.db.lock() {
            pl_name = self
                .playlists
                .iter()
                .find(|p| p.id == playlist_id)
                .map(|p| p.name.clone())
                .unwrap_or_else(|| "playlist".to_string());
            let next_pos: i64 = conn
                .query_row(
                    "SELECT COALESCE(MAX(position), -1) + 1 FROM playlist_tracks WHERE playlist_id = ?1",
                    rusqlite::params![playlist_id],
                    |r| r.get(0),
                )
                .unwrap_or(0);
            let rows = conn
                .execute(
                    "INSERT OR IGNORE INTO playlist_tracks (playlist_id, track_key, source, youtube_id, spotify_id, title, artist, album, duration_sec, thumbnail, position) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                    rusqlite::params![
                        playlist_id,
                        track.track_key,
                        track.source,
                        track.youtube_id,
                        track.spotify_id,
                        track.title,
                        track.artist,
                        track.album,
                        track.duration_sec,
                        track.thumbnail,
                        next_pos
                    ],
                )
                .unwrap_or(0);
            inserted = rows > 0;
            self.playlists = db::list_playlists(&conn).unwrap_or_default();
            if self.active_view == ActiveView::Playlist(playlist_id) {
                self.playlist_tracks = db::list_playlist_tracks(&conn, playlist_id).unwrap_or_default();
            }
        }
        if inserted {
            self.set_toast(if self.lang == "en" { format!("Added to playlist \"{}\".", pl_name) } else { format!("Ditambahkan ke playlist \"{}\".", pl_name) }, false);
        } else {
            self.set_toast(if self.lang == "en" { format!("Track is already in playlist \"{}\".", pl_name) } else { format!("Lagu sudah ada di playlist \"{}\".", pl_name) }, false);
        }
    }

    fn add_to_queue(&mut self, track: Track) {
        if self.queue.iter().any(|t| t.track_key == track.track_key) {
            self.set_toast(self.tr("Lagu sudah ada di antrean.", "Track is already in queue."), false);
            return;
        }
        let title = track.title.clone();
        self.queue.push(track);
        if self.queue_index.is_none() {
            self.queue_index = Some(0);
        }
        self.save_queue_state();
        self.set_toast(if self.lang == "en" { format!("Added to queue: {}", title) } else { format!("Ditambahkan ke antrean: {}", title) }, false);
    }

    fn reorder_queue(&mut self, from: usize, to: usize) {
        if from >= self.queue.len() || to >= self.queue.len() || from == to {
            return;
        }
        let item = self.queue.remove(from);
        self.queue.insert(to, item);
        if let Some(cur) = self.queue_index {
            self.queue_index = Some(if cur == from {
                to
            } else if from < cur && cur <= to {
                cur - 1
            } else if to <= cur && cur < from {
                cur + 1
            } else {
                cur
            });
        }
        self.save_queue_state();
    }

    fn remove_from_queue(&mut self, idx: usize) {
        if idx >= self.queue.len() {
            return;
        }
        if self.queue_index == Some(idx) {
            self.playback_generation.begin();
            self.playback_failure=None;
            self.reset_guide();
        }
        let removed = self.queue.remove(idx);
        if self.queue.is_empty() {
            self.queue_index = None;
            self.audio.pause();
            self.is_playing = false;
            self.is_loading_audio = false;
            self.restored_unloaded = false;
            self.current_sec = 0.0;
            self.current_dur = 0.0;
        } else if Some(idx) == self.queue_index {
            let next_idx = idx.min(self.queue.len() - 1);
            self.queue_index = Some(next_idx);
            if self.is_playing {
                let tr = self.queue[next_idx].clone();
                self.start_play_track(tr);
            } else {
                self.audio.pause();
                self.is_playing = false;
                self.is_loading_audio = false;
                self.restored_unloaded = true;
                self.current_sec = 0.0;
                self.current_dur = self.queue[next_idx].duration_sec as f64;
            }
        } else if let Some(cur_idx) = self.queue_index {
            if idx < cur_idx {
                self.queue_index = Some(cur_idx - 1);
            }
        }
        self.save_queue_state();
        self.set_toast(if self.lang == "en" { format!("Removed from queue: {}", removed.title) } else { format!("Dihapus dari antrean: {}", removed.title) }, false);
    }

    fn clear_queue_except_current(&mut self) {
        if self.queue.is_empty() {
            return;
        }
        if let Some(cur) = self.current_track().cloned() {
            if self.queue.len() <= 1 {
                self.set_toast(self.tr("Tidak ada lagu lain di antrean.", "No other tracks in queue."), false);
                return;
            }
            self.queue = vec![cur];
            self.queue_index = Some(0);
            self.save_queue_state();
            self.scroll_queue_to_active();
            self.set_toast(self.tr("Antrean dibersihkan (lagu saat ini tetap diputar).", "Queue cleared (current track keeps playing)."), false);
        } else {
            self.queue.clear();
            self.queue_index = None;
            self.save_queue_state();
            self.set_toast(self.tr("Semua lagu di antrean dihapus.", "All tracks removed from queue."), false);
        }
    }

    fn open_playlist(&mut self, id: i64) {
        self.navigate_to(ActiveView::Playlist(id));
        if let Ok(conn) = self.db.lock() {
            self.playlist_tracks = db::list_playlist_tracks(&conn, id).unwrap_or_default();
        }
    }

    fn delete_playlist(&mut self, id: i64) {
        let pl_name = self
            .playlists
            .iter()
            .find(|p| p.id == id)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Playlist".to_string());
        if let Ok(conn) = self.db.lock() {
            let _ = db::delete_playlist(&conn, id);
            self.playlists = db::list_playlists(&conn).unwrap_or_default();
        }
        if self.active_view == ActiveView::Playlist(id) {
            self.playlist_tracks.clear();
            self.navigate_to(ActiveView::Home);
        }
        self.set_toast(if self.lang == "en" { format!("Playlist \"{}\" deleted.", pl_name) } else { format!("Playlist \"{}\" dihapus.", pl_name) }, false);
    }

    fn remove_track_from_playlist(&mut self, playlist_id: i64, track_key: &str, title: &str) {
        if let Ok(conn) = self.db.lock() {
            let _ = db::remove_track_from_playlist(&conn, playlist_id, track_key);
            self.playlists = db::list_playlists(&conn).unwrap_or_default();
            if self.active_view == ActiveView::Playlist(playlist_id) {
                self.playlist_tracks = db::list_playlist_tracks(&conn, playlist_id).unwrap_or_default();
            }
        }
        self.set_toast(if self.lang == "en" { format!("Removed from playlist: {}", title) } else { format!("Dihapus dari playlist: {}", title) }, false);
    }

    fn open_shelf_item_by_index(&mut self, s_idx: usize, i_idx: usize) {
        let pair = self.home_data.as_ref().and_then(|hd| {
            let shelf = hd.shelves.get(s_idx)?;
            let item = shelf.items.get(i_idx)?.clone();
            Some((item, shelf.items.clone()))
        });
        if let Some((item, all)) = pair {
            self.open_shelf_item(&item, &all);
        }
    }

    fn open_shelf_item(&mut self, item: &ShelfItem, all_items: &[ShelfItem]) {
        if item.kind == "track" && item.video_id.is_some() {
            let tracks: Vec<Track> = all_items
                .iter()
                .filter(|x| x.kind == "track" && x.video_id.is_some())
                .map(shelf_item_to_track)
                .collect();
            self.play_track_with_context(shelf_item_to_track(item), tracks);
            return;
        }
        if item.kind == "track" {
            if let Some(bid) = item.browse_id.as_deref() {
                if let Some(sp_id) = bid.strip_prefix("sp_tr:") {
                    let sp_to_track = |x: &ShelfItem, id: &str| Track {
                        track_key: format!("sp:{}", id),
                        source: "spotify".into(),
                        youtube_id: None,
                        spotify_id: Some(id.to_string()),
                        title: x.title.clone(),
                        artist: x.subtitle.clone(),
                        album: "Spotify".into(),
                        duration_sec: 0,
                        thumbnail: x.thumbnail.clone(),
                    };
                    let context: Vec<Track> = all_items
                        .iter()
                        .filter_map(|x| {
                            let id = x.browse_id.as_deref()?.strip_prefix("sp_tr:")?;
                            Some(sp_to_track(x, id))
                        })
                        .collect();
                    let tr = sp_to_track(item, sp_id);
                    self.play_track_with_context(tr, context);
                    return;
                }
            }
        }
        if let Some(bid) = item.browse_id.clone() {
            if let Some(pid) = bid.strip_prefix("sp_pl:") {
                let pid = pid.to_string();
                self.navigate_to(ActiveView::YtmBrowse);
                self.ytm_browse_title = item.title.clone();
                self.ytm_browse_sub = item.subtitle.clone();
                self.ytm_browse_tracks.clear();
                self.ytm_browse_loading = true;
                let tx = self.tx.clone();
                let http = self.http.clone();
                let sp_id = self.sp_id.clone();
                let sp_secret = self.sp_secret.clone();
                let sp_cp = self.sp_cookies_path_opt();
                let title = item.title.clone();
                let sub = item.subtitle.clone();
                let url = format!("https://open.spotify.com/playlist/{}", pid);
                tokio_rt().spawn(async move {
                    match spotify::resolve_spotify_url(
                        &http,
                        &url,
                        &sp_id,
                        &sp_secret,
                        sp_cp.as_deref(),
                    )
                    .await
                    {
                        Ok((_, list)) => {
                            let _ = tx.send(AppEvent::YtmListLoaded(title, sub, list));
                        }
                        Err(e) => {
                            let _ = tx.send(AppEvent::Toast(
                                format!("Gagal memuat playlist Spotify: {}", e),
                                true,
                            ));
                        }
                    }
                });
                return;
            }
            if self.cookies_path.is_empty() || !PathBuf::from(&self.cookies_path).exists() {
                self.set_toast(self.tr("cookies.txt belum tersedia. Atur di Pengaturan.", "cookies.txt is not set yet. Configure it in Settings."), true);
                return;
            }
            self.navigate_to(ActiveView::YtmBrowse);
            self.ytm_browse_title = item.title.clone();
            self.ytm_browse_sub = item.subtitle.clone();
            self.ytm_browse_tracks.clear();
            self.ytm_browse_loading = true;
            let tx = self.tx.clone();
            let http = self.http.clone();
            let cp = PathBuf::from(&self.cookies_path);
            let title = item.title.clone();
            let sub = item.subtitle.clone();
            tokio_rt().spawn(async move {
                match ytmusic::fetch_ytm_list(&http, &cp, &bid).await {
                    Ok(list) => {
                        let _ = tx.send(AppEvent::YtmListLoaded(title, sub, list));
                    }
                    Err(e) => {
                        let _ = tx.send(AppEvent::Toast(format!("Gagal memuat daftar: {}", e), true));
                    }
                }
            });
        }
    }

    fn render_sidebar(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let nav_item = |id: &'static str,
                        icon_path: &'static str,
                        label: &'static str,
                        target: ActiveView,
                        cx: &mut Context<Self>| {
            let active = self.active_view == target;
            div()
                .id(id)
                .cursor_pointer()
                .flex()
                .items_center()
                .gap_3()
                .px_3p5()
                .py_2p5()
                .rounded_xl()
                .text_sm()
                .bg(if active {
                    linear_gradient(
                        90.0,
                        linear_color_stop(t.accent_rose_soft, 0.0),
                        linear_color_stop(rgba(0x00000000), 1.0),
                    )
                } else {
                    linear_gradient(
                        90.0,
                        linear_color_stop(rgba(0x00000000), 0.0),
                        linear_color_stop(rgba(0x00000000), 1.0),
                    )
                })
                .border_l_2()
                .border_color(if active {
                    t.accent_rose
                } else {
                    rgba(0x00000000)
                })
                .text_color(if active { t.text } else { t.text_muted })
                .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.navigate_to(target.clone());
                    cx.notify();
                }))
                .child(icon(
                    icon_path,
                    16.0,
                    if active { t.accent_rose } else { t.text_muted },
                ))
                .child(label)
        };

        let pal_sb = crate::theme::palette_by_id(&self.theme_id);
        let bloom_sb = crate::theme::rgb_with_alpha(pal_sb.c2, 0x22);
        div()
            .w(px(236.0))
            .flex_shrink_0()
            .my_3()
            .ml_3()
            .rounded_3xl()
            .overflow_hidden()
            .bg(if self.lite_mode {
                linear_gradient(
                    180.0,
                    linear_color_stop(t.bg_sidebar, 0.0),
                    linear_color_stop(t.bg_sidebar, 1.0),
                )
            } else {
                linear_gradient(
                    180.0,
                    linear_color_stop(crate::theme::tint_dark(pal_sb.c2, 0x0b0b18, 0.22, 0xeb), 0.0),
                    linear_color_stop(t.bg_sidebar, 0.55),
                )
            })
            .border_1()
            .border_color(t.border_strong)
            .shadow(vec![BoxShadow {
                color: bloom_sb.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(24.0),
                spread_radius: px(-4.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .child(
                div()
                    .px_4()
                    .py_3p5()
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .border_b_1()
                    .border_color(t.border)
                    .child(
                        img(self.logo_path.clone())
                            .h(px(46.0))
                            .w_full()
                            .object_fit(ObjectFit::Contain),
                    )
                    .child(
                        div()
                            .text_size(px(10.0))
                            .text_color(t.text_dim)
                            .child("Made by Matthew Vincentius"),
                    ),
            )
            .child(
                div()
                    .p_3()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .px_2()
                            .pb_1()
                            .text_xs()
                            .text_color(t.text_dim)
                            .child(self.tr("MENU UTAMA", "MAIN MENU")),
                    )
                    .child(nav_item("nav-home", "icons/home.svg", self.tr("Beranda", "Home"), ActiveView::Home, cx))
                    .child(nav_item("nav-search", "icons/search.svg", self.tr("Cari Musik", "Search"), ActiveView::Search, cx))
                    .child(nav_item("nav-likes", "icons/heart.svg", self.tr("Lagu Disukai", "Liked Songs"), ActiveView::Likes, cx))
                    .child(nav_item("nav-history", "icons/history.svg", self.tr("Riwayat", "History"), ActiveView::History, cx))
                    .child(nav_item("nav-offline","icons/download.svg","Offline",ActiveView::Offline,cx)),
            )
            .child(
                div()
                    .px_4()
                    .pt_3()
                    .pb_1p5()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_dim)
                            .child(self.tr("PLAYLIST ANDA", "YOUR PLAYLISTS")),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1()
                            .child(
                                div()
                                    .id("btn-import-pl")
                                    .cursor_pointer()
                                    .p_1p5()
                                    .rounded_lg()
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.open_settings();
                                        this.set_toast(
                                            "Isi Spotify Client ID/Secret di Pengaturan untuk impor playlist.",
                                            false,
                                        );
                                        cx.notify();
                                    }))
                                    .child(icon("icons/download.svg", 14.0, t.text_muted)),
                            )
                            .child(
                                div()
                                    .id("btn-create-pl")
                                    .cursor_pointer()
                                    .p_1p5()
                                    .rounded_lg()
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        this.show_create_playlist = true;
                                        window.focus(&this.new_pl_focus, cx);
                                        cx.notify();
                                    }))
                                    .child(icon("icons/plus.svg", 14.0, t.text_muted)),
                            ),
                    ),
            )
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .px_3()
                    .pb_2()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .when(self.playlists.is_empty(), |el| {
                        el.child(
                            div()
                                .mx_1()
                                .mt_1()
                                .p_3()
                                .rounded_xl()
                                .border_1()
                                .border_color(t.border_strong)
                                .bg(rgba(0xffffff06))
                                .text_xs()
                                .text_color(t.text_muted)
                                .child("Belum ada playlist lokal. Klik tombol + di atas untuk membuat."),
                        )
                    })
                    .children(self.playlists.iter().map(|pl| {
                        let id = pl.id;
                        let active = self.active_view == ActiveView::Playlist(id);
                        let cover_path = self.thumbs.get_or_fetch(&pl.cover_url, self.thumb_cb());
                        div()
                            .id(SharedString::from(format!("pl-{}", id)))
                            .cursor_pointer()
                            .px_2p5()
                            .py_2()
                            .rounded_xl()
                            .bg(if active {
                                rgba(0xffffff16)
                            } else {
                                rgba(0x00000000)
                            })
                            .border_l_2()
                            .border_color(if active {
                                t.accent_teal
                            } else {
                                rgba(0x00000000)
                            })
                            .text_color(if active { t.text } else { t.text_muted })
                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                this.open_playlist(id);
                                cx.notify();
                            }))
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .child(match cover_path {
                                Some(p) => img(p)
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_lg()
                                    .object_fit(ObjectFit::Cover)
                                    .flex_shrink_0()
                                    .into_any_element(),
                                None => div()
                                    .w(px(32.0))
                                    .h(px(32.0))
                                    .rounded_lg()
                                    .bg(rgba(0x1f2937ff))
                                    .border_1()
                                    .border_color(t.border)
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("icons/music.svg", 14.0, t.accent_teal))
                                    .into_any_element(),
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .flex()
                                    .flex_col()
                                    .overflow_hidden()
                                    .child(div().text_xs().truncate().child(pl.name.clone()))
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_dim)
                                            .child(format!(
                                                "{} {}",
                                                pl.track_count,
                                                self.tr("lagu", "songs")
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("pl-del-{}", id)))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .p_1()
                                    .rounded_md()
                                    .hover(|s| s.bg(t.accent_rose_soft))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.delete_playlist(id);
                                        cx.notify();
                                    }))
                                    .child(icon("icons/close.svg", 12.0, t.text_dim)),
                            )
                    })),
            )
            .child(
                div()
                    .p_3()
                    .border_t_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("nav-settings")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_3()
                            .px_3p5()
                            .py_2p5()
                            .rounded_xl()
                            .text_sm()
                            .bg(if self.active_view == ActiveView::Settings {
                                t.accent_teal_soft
                            } else {
                                rgba(0x00000000)
                            })
                            .text_color(if self.active_view == ActiveView::Settings {
                                t.text
                            } else {
                                t.text_muted
                            })
                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                            .on_click(cx.listener(|this, _, window, cx| {
                                this.open_settings();
                                window.focus(&this.settings_focus, cx);
                                cx.notify();
                            }))
                            .child(icon("icons/settings.svg", 16.0, t.text_muted))
                            .child(self.tr("Pengaturan", "Settings")),
                    )
                    .child(
                        div()
                            .px_3p5()
                            .flex()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .text_color(t.text_dim)
                            .child("MVT Music Station")
                            .child(div().text_color(t.text_muted).child(concat!("v", env!("CARGO_PKG_VERSION")))),
                    ),
            )
    }

    fn render_topbar(
        &self,
        t: Theme,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_focused = self.search_focus.is_focused(window);
        self.search_box_focused.store(is_focused, Ordering::Relaxed);
        let cursor_on = is_focused
            && ((std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis()
                / 530)
                % 2
                == 0);
        let query_empty = self.search_query.is_empty();
        let query_display = if query_empty {
            self.tr(
                "Cari lagu, artis, atau tempel URL / playlist YouTube...",
                "Search songs, artists, or paste a YouTube URL / playlist...",
            )
            .to_string()
        } else {
            self.search_query.clone()
        };

        let pal_tb = crate::theme::palette_by_id(&self.theme_id);
        div()
            .w_full()
            .h(px(68.0))
            .flex_shrink_0()
            .px_6()
            .pt_2()
            .flex()
            .items_center()
            .justify_between()
            .gap_5()
            .child(
                div()
                    .id("search-box")
                    .flex_1()
                    .max_w(px(560.0))
                    .h(px(40.0))
                    .px_4()
                    .rounded_full()
                    .bg(if is_focused {
                        if self.dark_mode {
                            rgba(0x141424f2)
                        } else {
                            rgba(0x1f1930f2)
                        }
                    } else if self.dark_mode {
                        rgba(0x0c0c16e0)
                    } else {
                        rgba(0x181c30cc)
                    })
                    .border_1()
                    .border_color(if is_focused {
                        t.accent_rose
                    } else {
                        crate::theme::rgb_with_alpha(pal_tb.c3, 0x66)
                    })
                    .shadow(vec![BoxShadow {
                        color: crate::theme::rgb_with_alpha(
                            if is_focused { pal_tb.c1 } else { pal_tb.c3 },
                            if is_focused { 0x38 } else { 0x1c },
                        )
                        .into(),
                        offset: point(px(0.0), px(4.0)),
                        blur_radius: px(20.0),
                        spread_radius: px(-2.0),
                        inset: false,
                    }])
                    .when(is_focused, |el| {
                        el.shadow(vec![BoxShadow {
                            color: rgba(0xf0309840).into(),
                            offset: point(px(0.0), px(0.0)),
                            blur_radius: px(12.0),
                            spread_radius: px(0.0),
                            inset: false,
                        }])
                    })
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .cursor_text()
                    .track_focus(&self.search_focus)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            window.focus(&this.search_focus, cx);
                            this.search_box_focused.store(true, Ordering::Relaxed);
                            this.search_all_selected = false;
                            cx.notify();
                        }),
                    )
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                        let key = ev.keystroke.key.as_str();
                        let ctrl = ev.keystroke.modifiers.control;
                        if ctrl && key.eq_ignore_ascii_case("a") {
                            if !this.search_query.is_empty() {
                                this.search_all_selected = true;
                            }
                        } else if ctrl && key.eq_ignore_ascii_case("c") {
                            if this.search_all_selected && !this.search_query.is_empty() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    this.search_query.clone(),
                                ));
                            }
                        } else if ctrl && key.eq_ignore_ascii_case("x") {
                            if this.search_all_selected && !this.search_query.is_empty() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(
                                    this.search_query.clone(),
                                ));
                                this.search_query.clear();
                                this.search_all_selected = false;
                            }
                        } else if ctrl && key.eq_ignore_ascii_case("v") {
                            if let Some(item) = cx.read_from_clipboard() {
                                if let Some(text) = item.text() {
                                    let trimmed = text.trim();
                                    if this.search_all_selected {
                                        this.search_query = trimmed.to_string();
                                        this.search_all_selected = false;
                                    } else {
                                        this.search_query.push_str(trimmed);
                                    }
                                }
                            }
                        } else if key == "enter" {
                            this.search_all_selected = false;
                            this.spawn_search_or_url();
                        } else if key == "backspace" || key == "delete" {
                            if this.search_all_selected {
                                this.search_query.clear();
                                this.search_all_selected = false;
                            } else if key == "backspace" {
                                this.search_query.pop();
                            }
                        } else if key == "escape" {
                            this.search_all_selected = false;
                            this.search_box_focused.store(false, Ordering::Relaxed);
                            window.focus(&this.root_focus, cx);
                        } else if key == "left" || key == "right" {
                            this.search_all_selected = false;
                        } else if let Some(ch) = ev.keystroke.key_char.as_deref() {
                            if !ctrl && !ev.keystroke.modifiers.alt {
                                if this.search_all_selected {
                                    this.search_query = ch.to_string();
                                    this.search_all_selected = false;
                                } else {
                                    this.search_query.push_str(ch);
                                }
                            }
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .flex_1()
                            .overflow_hidden()
                            .child(icon(
                                "icons/search.svg",
                                15.0,
                                if is_focused {
                                    t.accent_rose
                                } else {
                                    t.text_dim
                                },
                            ))
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .min_w(px(0.0))
                                    .flex_1()
                                    .overflow_hidden()
                                    .when(query_empty && is_focused, |el| {
                                        el.child(
                                            div()
                                                .w(px(1.5))
                                                .h(px(16.0))
                                                .mr(px(1.0))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(if cursor_on {
                                                    t.accent_rose
                                                } else {
                                                    rgba(0x00000000)
                                                }),
                                        )
                                    })
                                    .child(
                                        div()
                                            .text_sm()
                                            .truncate()
                                            .when(
                                                is_focused
                                                    && self.search_all_selected
                                                    && !query_empty,
                                                |el| {
                                                    el.bg(rgba(0xf0309855))
                                                        .px_1()
                                                        .rounded_sm()
                                                },
                                            )
                                            .text_color(if query_empty {
                                                t.text_dim
                                            } else {
                                                t.text
                                            })
                                            .child(query_display),
                                    )
                                    .when(
                                        !query_empty && is_focused && !self.search_all_selected,
                                        |el| {
                                            el.child(
                                                div()
                                                    .w(px(1.5))
                                                    .h(px(16.0))
                                                    .ml(px(1.5))
                                                    .flex_shrink_0()
                                                    .rounded_full()
                                                    .bg(if cursor_on {
                                                        t.accent_rose
                                                    } else {
                                                        rgba(0x00000000)
                                                    }),
                                            )
                                        },
                                    ),
                            ),
                    )
                    .when(!self.search_query.is_empty(), |el| {
                        el.child(
                            div()
                                .id("search-clear")
                                .cursor_pointer()
                                .p_1()
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.search_query.clear();
                                    cx.notify();
                                }))
                                .child(icon("icons/close.svg", 14.0, t.text_dim)),
                        )
                    }),
            )
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2()
                    .child(
                        div()
                            .id("btn-lite-toggle")
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .px_3()
                            .py_1p5()
                            .rounded_full()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .bg(if self.lite_mode {
                                rgba(0x27272aff)
                            } else {
                                rgba(0xf43f5e1e)
                            })
                            .border_1()
                            .border_color(if self.lite_mode {
                                rgba(0x52525bff)
                            } else {
                                rgba(0xf43f5e59)
                            })
                            .text_color(if self.lite_mode {
                                t.text
                            } else {
                                rgba(0xfecdd3ff)
                            })
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.lite_mode = !this.lite_mode;
                                this.set_toast(
                                    if this.lite_mode {
                                        this.tr(
                                            "Mode Lite aktif (hemat RAM/GPU).",
                                            "Lite Mode enabled (low RAM/GPU).",
                                        )
                                    } else {
                                        this.tr(
                                            "Mode Normal aktif.",
                                            "Normal Mode enabled.",
                                        )
                                    },
                                    false,
                                );
                                cx.notify();
                            }))
                            .child(icon(
                                if self.lite_mode {
                                    "icons/bolt.svg"
                                } else {
                                    "icons/sparkles.svg"
                                },
                                13.0,
                                if self.lite_mode {
                                    t.accent_amber
                                } else {
                                    t.accent_rose
                                },
                            ))
                            .child(if self.lite_mode { "Lite" } else { "Normal" }),
                    )
                    .when(self.ytm_synced, |el| {
                        el.child(
                            div()
                                .id("btn-cookies-status-ytm")
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .bg(rgba(0x14b8a61c))
                                .border_1()
                                .border_color(rgba(0x14b8a64d))
                                .text_color(rgba(0x99f6e4ff))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings();
                                    window.focus(&this.settings_focus, cx);
                                    cx.notify();
                                }))
                                .child(icon("icons/check-circle.svg", 14.0, t.accent_teal))
                                .child("YT Music Sync"),
                        )
                    })
                    .when(self.sp_synced, |el| {
                        el.child(
                            div()
                                .id("btn-cookies-status-sp")
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .bg(rgba(0x1db9541c))
                                .border_1()
                                .border_color(rgba(0x1db95455))
                                .text_color(rgba(0x86efacff))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings();
                                    window.focus(&this.settings_focus, cx);
                                    cx.notify();
                                }))
                                .child(icon("icons/check-circle.svg", 14.0, rgba(0x1db954ff)))
                                .child("Spotify Sync"),
                        )
                    })
                    .when(!self.ytm_synced && !self.sp_synced, |el| {
                        el.child(
                            div()
                                .id("btn-cookies-status")
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .gap_1p5()
                                .px_3()
                                .py_1p5()
                                .rounded_full()
                                .text_xs()
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .bg(rgba(0xf59e0b1c))
                                .border_1()
                                .border_color(rgba(0xf59e0b4d))
                                .text_color(rgba(0xfde68aff))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings();
                                    window.focus(&this.settings_focus, cx);
                                    cx.notify();
                                }))
                                .child(icon("icons/alert.svg", 14.0, t.accent_amber))
                                .child(if self.ytm_rejected { self.tr("Masuk kembali", "Sign in again") } else { self.tr("Cookies belum siap", "Cookies not ready") }),
                        )
                    })
                    .child({
                        let pal = crate::theme::palette_by_id(&self.theme_id);
                        let opp_u32 = crate::theme::opposite_contrast_u32(pal.c1);
                        let opp_color = crate::theme::rgb_with_alpha(opp_u32, 0xff);
                        let opp_border = crate::theme::rgb_with_alpha(opp_u32, 0xb8);
                        let opp_bg = crate::theme::rgb_with_alpha(opp_u32, 0x24);
                        let spin_rad = (self.splash_start.elapsed().as_secs_f32()
                            * std::f32::consts::TAU
                            * 1.35)
                            .rem_euclid(std::f32::consts::TAU);
                        div()
                            .id("btn-refresh")
                            .cursor_pointer()
                            .h(px(34.0))
                            .w(px(34.0))
                            .rounded_full()
                            .bg(if self.home_loading {
                                opp_bg
                            } else {
                                t.bg_card
                            })
                            .border_1()
                            .border_color(if self.home_loading {
                                opp_border
                            } else {
                                t.border
                            })
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(t.bg_card_hover).border_color(t.border_strong))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.spawn_load_home();
                                cx.notify();
                            }))
                            .child(if self.home_loading {
                                icon_rotated("icons/refresh.svg", 15.0, opp_color, spin_rad)
                                    .into_any_element()
                            } else {
                                icon("icons/refresh.svg", 15.0, t.text_muted).into_any_element()
                            })
                    }),
            )
    }

    fn render_track_row(
        &self,
        idx: usize,
        track: Track,
        ctx_list: Vec<Track>,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let is_cur = self
            .current_track()
            .map(|c| c.track_key == track.track_key)
            .unwrap_or(false);
        let is_liked = self.liked_keys.contains(&track.track_key);
        let thumb_path = self.thumbs.get_or_fetch(&track.thumbnail, self.thumb_cb());
        let tr_play = track.clone();
        let tr_like = track.clone();
        let tr_pl = track.clone();
        let tr_q = track.clone();
        let active_pl_id = match self.active_view {
            ActiveView::Playlist(pid) => Some(pid),
            _ => None,
        };
        let tr_rm_key = track.track_key.clone();
        let tr_rm_title = track.title.clone();

        div()
            .id(SharedString::from(format!("tr-{}-{}", idx, track.track_key)))
            .cursor_pointer()
            .flex()
            .items_center()
            .gap_3()
            .px_3()
            .py_2()
            .rounded_xl()
            .bg(if is_cur { t.accent_rose_soft } else { rgba(0x00000000) })
            .border_1()
            .border_color(if is_cur {
                t.accent_rose
            } else {
                rgba(0x00000000)
            })
            .hover(|s| s.bg(t.bg_card_hover))
            .on_click(cx.listener(move |this, _, _, cx| {
                let context=if this.active_view==ActiveView::Offline {this.offline.clone()}else{ctx_list.clone()};
                this.play_track_with_context(tr_play.clone(), context);
                cx.notify();
            }))
            .child(
                div()
                    .w(px(24.0))
                    .text_xs()
                    .text_color(if is_cur { t.accent_rose } else { t.text_dim })
                    .child(format!("{}", idx + 1)),
            )
            .child(match thumb_path {
                Some(p) => img(p)
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_lg()
                    .object_fit(ObjectFit::Cover)
                    .into_any_element(),
                None => div()
                    .w(px(40.0))
                    .h(px(40.0))
                    .rounded_lg()
                    .bg(t.bg_surface)
                    .into_any_element(),
            })
            .child(
                div()
                    .flex_1()
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .text_sm()
                            .truncate()
                            .text_color(if is_cur { t.accent_rose } else { t.text })
                            .child(track.title.clone()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .truncate()
                            .text_color(t.text_muted)
                            .child(track.artist.clone()),
                    ),
            )
            .child(
                div()
                    .id(SharedString::from(format!("add-q-{}-{}", idx, track.track_key)))
                    .p_1p5()
                    .rounded_lg()
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.add_to_queue(tr_q.clone());
                        cx.notify();
                    }))
                    .child(icon("icons/queue.svg", 14.0, t.text_dim)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("add-pl-{}-{}", idx, track.track_key)))
                    .p_1p5()
                    .rounded_lg()
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.add_to_playlist_track = Some(tr_pl.clone());
                        cx.notify();
                    }))
                    .child(icon("icons/plus.svg", 14.0, t.text_dim)),
            )
            .child(
                div()
                    .id(SharedString::from(format!("like-{}-{}", idx, track.track_key)))
                    .p_1p5()
                    .rounded_lg()
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.toggle_like(&tr_like);
                        cx.notify();
                    }))
                    .child(icon(
                        if is_liked {
                            "icons/heart-filled.svg"
                        } else {
                            "icons/heart.svg"
                        },
                        15.0,
                        if is_liked { t.accent_rose } else { t.text_dim },
                    )),
            )
            .when(self.active_view == ActiveView::Offline, |el| {
                el.child(self.delete_download_button(&tr_rm_key, t, cx))
            })
            .when_some(active_pl_id, |el, pid| {
                let rm_key = tr_rm_key.clone();
                let rm_title = tr_rm_title.clone();
                el.child(
                    div()
                        .id(SharedString::from(format!("rm-pl-{}-{}-{}", pid, idx, rm_key)))
                        .p_1p5()
                        .rounded_lg()
                        .hover(|s| s.bg(t.accent_rose_soft))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| {
                            cx.stop_propagation();
                        })
                        .on_click(cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.remove_track_from_playlist(pid, &rm_key, &rm_title);
                            cx.notify();
                        }))
                        .child(icon("icons/close.svg", 13.0, t.accent_rose)),
                )
            })
            .child(
                div()
                    .text_xs()
                    .text_color(t.text_dim)
                    .child(if track.duration_sec > 0 {
                        format_time(track.duration_sec as f64)
                    } else {
                        String::new()
                    }),
            )
    }

    fn render_home(
        &self,
        t: Theme,
        viewport_w: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let mut container = div().flex().flex_col().gap_7().pb_8();

        if let Some(hd) = &self.home_data {
            if let Some(msg) = &hd.sync_message {
                container = container.child(
                    div()
                        .p_3p5()
                        .rounded_xl()
                        .bg(rgba(0xf59e0b1a))
                        .border_1()
                        .border_color(t.accent_amber)
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .child(
                            div()
                                .flex_1()
                                .text_xs()
                                .text_color(t.accent_amber)
                                .child(msg.clone()),
                        )
                        .child(
                            div()
                                .id("btn-banner-settings")
                                .cursor_pointer()
                                .px_3()
                                .py_1p5()
                                .rounded_lg()
                                .bg(rgba(0xf59e0b38))
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(rgb(0xfef3c7))
                                .hover(|s| s.bg(rgba(0xf59e0b55)))
                                .on_click(cx.listener(|this, _, window, cx| {
                                    this.open_settings();
                                    window.focus(&this.settings_focus, cx);
                                    cx.notify();
                                }))
                                .child(self.tr("Atur", "Configure")),
                        ),
                );
            }
        }

        if !self.lite_mode {
            let hero_info: Option<(String, String, String, String, Option<(ShelfItem, Vec<ShelfItem>)>)> =
                if let Some(cur) = self.current_track().cloned() {
                    Some((
                        if self.is_loading_audio {
                            self.tr("MEMUAT AUDIO...", "LOADING...").into()
                        } else if self.is_playing {
                            self.tr("SEDANG DIPUTAR", "NOW PLAYING").into()
                        } else {
                            self.tr("DIJEDA", "PAUSED").into()
                        },
                        cur.title,
                        cur.artist,
                        cur.thumbnail,
                        None,
                    ))
                } else if let Some(hd) = &self.home_data {
                    hd.shelves.first().and_then(|s| {
                        s.items
                            .iter()
                            .find(|it| it.kind == "track" && it.video_id.is_some())
                            .map(|it| {
                                (
                                    self.tr("SOROTAN AKUN ANDA", "ACCOUNT SPOTLIGHT").into(),
                                    it.title.clone(),
                                    it.subtitle.clone(),
                                    it.thumbnail.clone(),
                                    Some((it.clone(), s.items.clone())),
                                )
                            })
                    })
                } else {
                    None
                };

            if let Some((badge, title, subtitle, thumb_url, shelf_src)) = hero_info {
                let thumb_path = self.thumbs.get_or_fetch(&thumb_url, self.thumb_cb());
                let is_current = shelf_src.is_none();
                let shelf_src_thumb = shelf_src.clone();
                let shelf_src_title = shelf_src.clone();
                let shelf_src_btn = shelf_src.clone();
                // Smooth seamless sheen matching Tauri sb-hero-sheen (9s ease-in-out cycle, time-based)
                let raw_t = (self.splash_start.elapsed().as_secs_f32() / 9.0).rem_euclid(1.0);
                let eased = 0.5 - 0.5 * (raw_t * std::f32::consts::PI).cos();
                let sheen_left = -0.45 + eased * 1.45;

                container = container.child(
                    div()
                        .id("hero-banner")
                        .relative()
                        .overflow_hidden()
                        .rounded_3xl()
                        .bg(linear_gradient(
                            135.0,
                            linear_color_stop(crate::theme::tint_dark(crate::theme::palette_by_id(&self.theme_id).c1, 0x101022, 0.36, 0xcc), 0.0),
                            linear_color_stop(t.bg_surface, 0.55),
                        ))
                        .border_1()
                        .border_color(rgba(0xffffff1a))
                        // Overlay gradient cyan kanan bawah (rounded_3xl agar sudut kanan tidak keluar kotak)
                        .child(
                            div()
                                .absolute()
                                .inset_0()
                                .rounded_3xl()
                                .bg(linear_gradient(
                                    315.0,
                                    linear_color_stop(crate::theme::tint_dark(crate::theme::palette_by_id(&self.theme_id).c3, 0x080814, 0.34, 0xc2), 0.0),
                                    linear_color_stop(rgba(0x00000000), 0.60),
                                )),
                        )
                        // Soft seamless sheen kiri -> kanan ala Tauri sb-hero-sheen (0% -> 5% -> 0%, tanpa garis potong)
                        .when(!self.lite_mode, |el| {
                            el.child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .bottom_0()
                                    .left(relative(sheen_left))
                                    .w(relative(0.45))
                                    .flex()
                                    .child(
                                        div()
                                            .w(relative(0.5))
                                            .h_full()
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(rgba(0xffffff00), 0.0),
                                                linear_color_stop(rgba(0xffffff0c), 1.0),
                                            )),
                                    )
                                    .child(
                                        div()
                                            .w(relative(0.5))
                                            .h_full()
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(rgba(0xffffff0c), 0.0),
                                                linear_color_stop(rgba(0xffffff00), 1.0),
                                            )),
                                    ),
                            )
                        })
                        .child(
                            div()
                                .relative()
                                .p_7()
                                .flex()
                                .items_center()
                                .gap_6()
                                .child(
                                    div()
                                        .id("hero-thumb")
                                        .cursor_pointer()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let Some((it, all)) = &shelf_src_thumb {
                                                this.open_shelf_item(it, all);
                                            } else {
                                                this.navigate_to(ActiveView::NowPlaying);
                                            }
                                            cx.notify();
                                        }))
                                        .child(match thumb_path {
                                            Some(p) => img(p)
                                                .w(px(140.0))
                                                .h(px(140.0))
                                                .rounded_2xl()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element(),
                                            None => div()
                                                .w(px(140.0))
                                                .h(px(140.0))
                                                .rounded_2xl()
                                                .bg(t.bg_card)
                                                .into_any_element(),
                                        }),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .overflow_hidden()
                                        .flex()
                                        .flex_col()
                                        .gap_2p5()
                                        .child(
                                            div().flex().child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2()
                                                    .px_3()
                                                    .py_1()
                                                    .rounded_full()
                                                    .bg(rgba(0xffffff14))
                                                    .border_1()
                                                    .border_color(rgba(0xffffff1a))
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(rgba(0xfecdd3ff))
                                                    .child(
                                                        div()
                                                            .w(px(6.0))
                                                            .h(px(6.0))
                                                            .rounded_full()
                                                            .bg(if self.is_playing && is_current {
                                                                t.accent_rose
                                                            } else {
                                                                t.accent_amber
                                                            }),
                                                    )
                                                    .child(badge),
                                            ),
                                        )
                                        .child({
                                            // Estimasi lebar visual judul (px) membedakan karakter CJK, kapital, dan sempit
                                            let visual_w: f32 = title
                                                .chars()
                                                .map(|c| {
                                                    if c >= '\u{2E80}' {
                                                        24.0
                                                    } else if matches!(
                                                        c,
                                                        ' ' | 'i' | 'l' | 't' | 'j' | '.' | ',' | ':' | ';' | '|' | '-' | '\'' | '"' | '(' | ')'
                                                    ) {
                                                        7.5
                                                    } else if c.is_ascii_uppercase()
                                                        || matches!(c, 'm' | 'w' | 'M' | 'W')
                                                    {
                                                        15.5
                                                    } else {
                                                        13.0
                                                    }
                                                })
                                                .sum();
                                            let slot_w = visual_w.ceil();
                                            let avail_w = (viewport_w / self.zoom_level.max(0.5)
                                                - 826.0)
                                                .max(260.0);
                                            let overflow_px = slot_w - avail_w;
                                            let gap_px = 48.0_f32;
                                            let is_long = overflow_px > 6.0;
                                            let animate_marquee = is_long && !self.lite_mode;
                                            let period = (slot_w + gap_px).max(120.0);
                                            let scroll_offset = if animate_marquee {
                                                // Seamless one-way ticker: setiap salinan dikunci di slot `slot_w`, sehingga saat wrap di `period` salinan #2 tepat di x=0 (nol patah).
                                                let speed_px_per_sec = 42.0_f32;
                                                -(self.splash_start.elapsed().as_secs_f32()
                                                    * speed_px_per_sec)
                                                    .rem_euclid(period)
                                            } else {
                                                0.0
                                            };
                                            let title_dup = title.clone();
                                            let shelf_src_dup = shelf_src_title.clone();
                                            div()
                                                .w_full()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .ml(px(scroll_offset))
                                                        .flex_shrink_0()
                                                        .flex()
                                                        .items_center()
                                                        .child(
                                                            div()
                                                                .min_w(if animate_marquee {
                                                                    px(slot_w)
                                                                } else {
                                                                    px(0.0)
                                                                })
                                                                .flex_shrink_0()
                                                                .flex()
                                                                .items_center()
                                                                .child(
                                                                    div()
                                                                        .id("hero-title")
                                                                        .flex_shrink_0()
                                                                        .cursor_pointer()
                                                                        .whitespace_nowrap()
                                                                        .text_2xl()
                                                                        .font_weight(
                                                                            gpui::FontWeight::BOLD,
                                                                        )
                                                                        .text_color(t.text)
                                                                        .hover(|s| {
                                                                            s.text_color(rgba(
                                                                                0xfecdd3ff,
                                                                            ))
                                                                        })
                                                                        .on_click(cx.listener(
                                                                            move |this, _, _, cx| {
                                                                                if let Some((
                                                                                    it,
                                                                                    all,
                                                                                )) =
                                                                                    &shelf_src_title
                                                                                {
                                                                                    this.open_shelf_item(
                                                                                        it, all,
                                                                                    );
                                                                                } else {
                                                                                    this.navigate_to(
                                                                                        ActiveView::NowPlaying,
                                                                                    );
                                                                                }
                                                                                cx.notify();
                                                                            },
                                                                        ))
                                                                        .child(title),
                                                                ),
                                                        )
                                                        .when(animate_marquee, |el| {
                                                            el.child(
                                                                div()
                                                                    .w(px(gap_px))
                                                                    .flex_shrink_0(),
                                                            )
                                                            .child(
                                                                div()
                                                                    .min_w(px(slot_w))
                                                                    .flex_shrink_0()
                                                                    .flex()
                                                                    .items_center()
                                                                    .child(
                                                                        div()
                                                                            .id("hero-title-dup")
                                                                            .flex_shrink_0()
                                                                            .cursor_pointer()
                                                                            .whitespace_nowrap()
                                                                            .text_2xl()
                                                                            .font_weight(
                                                                                gpui::FontWeight::BOLD,
                                                                            )
                                                                            .text_color(t.text)
                                                                            .hover(|s| {
                                                                                s.text_color(rgba(
                                                                                    0xfecdd3ff,
                                                                                ))
                                                                            })
                                                                            .on_click(cx.listener(
                                                                                move |this,
                                                                                      _,
                                                                                      _,
                                                                                      cx| {
                                                                                    if let Some((
                                                                                        it,
                                                                                        all,
                                                                                    )) =
                                                                                        &shelf_src_dup
                                                                                    {
                                                                                        this.open_shelf_item(
                                                                                            it, all,
                                                                                        );
                                                                                    } else {
                                                                                        this.navigate_to(
                                                                                            ActiveView::NowPlaying,
                                                                                        );
                                                                                    }
                                                                                    cx.notify();
                                                                                },
                                                                            ))
                                                                            .child(title_dup),
                                                                    ),
                                                            )
                                                        }),
                                                )
                                        })
                                        .child(
                                            div()
                                                .text_sm()
                                                .text_color(rgba(0xd4d4d8e6))
                                                .child(if subtitle.is_empty() {
                                                    "YouTube Music · Audio Native Rust".to_string()
                                                } else {
                                                    subtitle
                                                }),
                                        )
                                        .child(
                                            div()
                                                .pt_1()
                                                .flex()
                                                .items_center()
                                                .gap_3()
                                                .child(
                                                    div()
                                                        .id("hero-play-btn")
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .px_5()
                                                        .py_2p5()
                                                        .rounded_xl()
                                                        .bg(linear_gradient(
                                                            90.0,
                                                            linear_color_stop(
                                                                t.accent_rose,
                                                                0.0,
                                                            ),
                                                            linear_color_stop(
                                                                t.accent_amber,
                                                                1.0,
                                                            ),
                                                        ))
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(rgb(0xffffff))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if let Some((it, all)) =
                                                                    &shelf_src_btn
                                                                {
                                                                    this.open_shelf_item(it, all);
                                                                } else {
                                                                    this.toggle_play();
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(icon(
                                                            if is_current && self.is_playing {
                                                                "icons/pause.svg"
                                                            } else {
                                                                "icons/play.svg"
                                                            },
                                                            14.0,
                                                            rgba(0xffffffff),
                                                        ))
                                                        .child(if is_current {
                                                            if self.is_loading_audio {
                                                                self.tr("Memuat...", "Loading...")
                                                            } else if self.is_playing {
                                                                self.tr("Jeda", "Pause")
                                                            } else {
                                                                self.tr("Lanjutkan", "Resume")
                                                            }
                                                        } else {
                                                            self.tr("Putar Sekarang", "Play Now")
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id("hero-queue-btn")
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap_2()
                                                        .px_4()
                                                        .py_2p5()
                                                        .rounded_xl()
                                                        .bg(rgba(0xffffff12))
                                                        .border_1()
                                                        .border_color(rgba(0xffffff1f))
                                                        .text_xs()
                                                        .text_color(t.text)
                                                        .hover(|s| s.bg(rgba(0xffffff1f)))
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.navigate_to(ActiveView::NowPlaying);
                                                            cx.notify();
                                                        }))
                                                        .child(icon(
                                                            "icons/infinity.svg",
                                                            15.0,
                                                            t.accent_teal,
                                                        ))
                                                        .child(self.tr(
                                                            "Antrean & Radio Mix",
                                                            "Queue & Radio Mix",
                                                        )),
                                                ),
                                        ),
                                ),
                        ),
                );
            }
        }

        if let Some(hd) = &self.home_data {
            if !hd.shelves.is_empty() {
                for (s_idx, shelf) in hd.shelves.iter().enumerate() {
                    let total_items = shelf.items.len();
                    let is_expanded = self.home_expanded_shelves.contains(&s_idx);
                    let visible_items = if is_expanded {
                        &shelf.items[..]
                    } else {
                        &shelf.items[..total_items.min(6)]
                    };
                    let has_more = total_items > 6;
                    let mut rows_el = if shelf.is_compact {
                        div().w_full().min_w(px(0.0)).flex().flex_col().gap_2()
                    } else {
                        div().w_full().min_w(px(0.0)).flex().flex_col().gap_4()
                    };

                    if shelf.is_compact {
                        // Gaya daftar lagu kompak ala YouTube Music (3 kolom, thumbnail kecil di kiri)
                        for (r_idx, chunk) in visible_items.chunks(3).enumerate() {
                            let mut row = div().w_full().min_w(px(0.0)).flex().gap_3();
                            for (c_idx, item) in chunk.iter().enumerate() {
                                let i_idx = r_idx * 3 + c_idx;
                                let thumb_path = self
                                    .thumbs
                                    .get_or_fetch(&item.thumbnail, self.thumb_cb());
                                row = row.child(
                                    div()
                                        .id(SharedString::from(format!("shc-{}-{}", s_idx, i_idx)))
                                        .cursor_pointer()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .p_2()
                                        .rounded_xl()
                                        .overflow_hidden()
                                        .bg(rgba(0xffffff06))
                                        .border_1()
                                        .border_color(rgba(0xffffff08))
                                        .hover(|s| {
                                            s.bg(t.bg_card_hover).border_color(rgba(0xf0309855))
                                        })
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_shelf_item_by_index(s_idx, i_idx);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w(px(48.0))
                                                .h(px(48.0))
                                                .flex_shrink_0()
                                                .rounded_lg()
                                                .overflow_hidden()
                                                .bg(rgba(0x07070eff))
                                                .child(match thumb_path {
                                                    Some(p) => img(p)
                                                        .size_full()
                                                        .rounded_lg()
                                                        .object_fit(ObjectFit::Cover)
                                                        .into_any_element(),
                                                    None => div()
                                                        .size_full()
                                                        .rounded_lg()
                                                        .bg(t.bg_surface)
                                                        .into_any_element(),
                                                }),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.text)
                                                        .truncate()
                                                        .child(item.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(t.text_dim)
                                                        .truncate()
                                                        .child(item.subtitle.clone()),
                                                ),
                                        ),
                                );
                            }
                            for _ in chunk.len()..3 {
                                row = row.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .p_2()
                                        .border_1()
                                        .border_color(rgba(0x00000000)),
                                );
                            }
                            rows_el = rows_el.child(row);
                        }
                    } else {
                        for (r_idx, chunk) in visible_items.chunks(6).enumerate() {
                            let mut row = div().w_full().min_w(px(0.0)).flex().gap_4();
                            for (c_idx, item) in chunk.iter().enumerate() {
                                let i_idx = r_idx * 6 + c_idx;
                                let thumb_path = self
                                    .thumbs
                                    .get_or_fetch(&item.thumbnail, self.thumb_cb());
                                row = row.child(
                                    div()
                                        .id(SharedString::from(format!("sh-{}-{}", s_idx, i_idx)))
                                        .cursor_pointer()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .h(px(184.0))
                                        .p_2()
                                        .rounded_2xl()
                                        .overflow_hidden()
                                        .bg(linear_gradient(
                                            160.0,
                                            linear_color_stop(rgba(0xffffff0d), 0.0),
                                            linear_color_stop(rgba(0x101022aa), 1.0),
                                        ))
                                        .border_1()
                                        .border_color(t.border)
                                        .hover(|s| {
                                            s.bg(t.bg_card_hover).border_color(rgba(0xf0309877))
                                        })
                                        .flex()
                                        .flex_col()
                                        .gap_2()
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.open_shelf_item_by_index(s_idx, i_idx);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w_full()
                                                .h(px(116.0))
                                                .flex_shrink_0()
                                                .rounded_xl()
                                                .overflow_hidden()
                                                .bg(rgba(0x07070eff))
                                                .child(match thumb_path {
                                                    Some(p) => img(p)
                                                        .size_full()
                                                        .rounded_xl()
                                                        .object_fit(ObjectFit::Cover)
                                                        .into_any_element(),
                                                    None => div()
                                                        .size_full()
                                                        .rounded_xl()
                                                        .bg(t.bg_surface)
                                                        .into_any_element(),
                                                }),
                                        )
                                        .child(
                                            div()
                                                .w_full()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .gap_0p5()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.text)
                                                        .truncate()
                                                        .child(item.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .text_color(t.text_dim)
                                                        .truncate()
                                                        .child(item.subtitle.clone()),
                                                ),
                                        ),
                                );
                            }
                            for _ in chunk.len()..6 {
                                row = row.child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .p_2()
                                        .border_1()
                                        .border_color(rgba(0x00000000)),
                                );
                            }
                            rows_el = rows_el.child(row);
                        }
                    }

                    let pal_sh = crate::theme::palette_by_id(&self.theme_id);
                    let bento_accent = match s_idx % 3 {
                        0 => pal_sh.c1,
                        1 => pal_sh.c3,
                        _ => pal_sh.c2,
                    };
                    let bento_border = crate::theme::rgb_with_alpha(bento_accent, 0x77);
                    let bento_glow = crate::theme::rgb_with_alpha(bento_accent, 0x22);
                    container = container.child(
                        div()
                            .p_4()
                            .rounded_3xl()
                            .bg(t.bg_surface)
                            .border_1()
                            .border_color(bento_border)
                            .shadow(vec![BoxShadow {
                                color: bento_glow.into(),
                                offset: point(px(0.0), px(2.0)),
                                blur_radius: px(20.0),
                                spread_radius: px(-6.0),
                                inset: false,
                            }])
                            .flex()
                            .flex_col()
                            .gap_3p5()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .pb_2()
                                    .border_b_1()
                                    .border_color(t.border)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .child(
                                                div()
                                                    .w(px(5.0))
                                                    .h(px(20.0))
                                                    .rounded_full()
                                                    .bg(linear_gradient(
                                                        180.0,
                                                        linear_color_stop(
                                                            crate::theme::rgb_with_alpha(bento_accent, 0xff),
                                                            0.0,
                                                        ),
                                                        linear_color_stop(
                                                            crate::theme::rgb_with_alpha(pal_sh.c2, 0xff),
                                                            1.0,
                                                        ),
                                                    )),
                                            )
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(t.text)
                                                    .child(if self.lang == "en" {
                                                        match shelf.title.trim().to_lowercase().as_str() {
                                                            "dengarkan lagi" => "Listen again".to_string(),
                                                            "favorit yang terlupakan" => "Forgotten favorites".to_string(),
                                                            "acara untuk anda" => "Shows for you".to_string(),
                                                            "pilihan cepat" => "Quick picks".to_string(),
                                                            "mix untuk anda" => "Mixed for you".to_string(),
                                                            "rekomendasi untuk anda" => "Recommended for you".to_string(),
                                                            "video musik untuk anda" => "Music videos for you".to_string(),
                                                            "video musik yang disarankan" => "Recommended music videos".to_string(),
                                                            "cover dan remix" => "Covers and remixes".to_string(),
                                                            "mix lagu" => "Song mix".to_string(),
                                                            "album untuk anda" | "album rekomendasi" => "Recommended albums".to_string(),
                                                            "rilis baru" => "New releases".to_string(),
                                                            "playlist pilihan" => "Featured playlists".to_string(),
                                                            "sedang tren" | "populer" => "Trending".to_string(),
                                                            "artis serupa" => "Similar artists".to_string(),
                                                            "dari perpustakaan anda" => "From your library".to_string(),
                                                            _ => shelf.title.clone(),
                                                        }
                                                    } else {
                                                        shelf.title.clone()
                                                    }),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .when(has_more, |el| {
                                                let toggle_idx = s_idx;
                                                let btn_label = if is_expanded {
                                                    self.tr("Show less ▴", "Show less ▴")
                                                } else {
                                                    self.tr("Show more ▾", "Show more ▾")
                                                };
                                                el.child(
                                                    div()
                                                        .id(SharedString::from(format!(
                                                            "sh-toggle-{}",
                                                            s_idx
                                                        )))
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(if is_expanded {
                                                            rgba(0x14b8a626)
                                                        } else {
                                                            t.bg_card
                                                        })
                                                        .border_1()
                                                        .border_color(if is_expanded {
                                                            t.accent_teal
                                                        } else {
                                                            t.border_strong
                                                        })
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(if is_expanded {
                                                            t.accent_teal
                                                        } else {
                                                            t.text
                                                        })
                                                        .hover(|s| s.bg(t.bg_card_hover))
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                if !this
                                                                    .home_expanded_shelves
                                                                    .remove(&toggle_idx)
                                                                {
                                                                    this.home_expanded_shelves
                                                                        .insert(toggle_idx);
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(btn_label),
                                                )
                                            })
                                            .child(
                                                div()
                                                    .px_2p5()
                                                    .py_0p5()
                                                    .rounded_full()
                                                    .bg(t.bg_card)
                                                    .border_1()
                                                    .border_color(t.border)
                                                    .text_xs()
                                                    .text_color(t.text_muted)
                                                    .child(format!("{} item", total_items)),
                                            ),
                                    ),
                            )
                            .child(rows_el),
                    );
                }
            } else {
                let list = hd.fallback_tracks.clone();
                container = container.child(
                    div().flex().flex_col().gap_1().children(
                        list.iter()
                            .enumerate()
                            .map(|(i, tr)| self.render_track_row(i, tr.clone(), list.clone(), t, cx)),
                    ),
                );
            }
        } else if self.home_loading {
            container = container.child(
                div()
                    .py_12()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child("Memuat Beranda YouTube Music..."),
            );
        }

        container
    }

    fn settings_toggle(
        &self,
        t: Theme,
        cx: &mut Context<Self>,
        ids: (&'static str, &'static str),
        title: &'static str,
        description: &'static str,
        enabled: bool,
        set: fn(&mut Self, bool),
    ) -> impl IntoElement {
        div()
            .p_5()
            .rounded_2xl()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_strong)
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .flex_1()
                    .min_w(px(0.0))
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .text_sm()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text)
                            .child(title),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(t.text_dim)
                            .child(description),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id(ids.0)
                            .cursor_pointer()
                            .px_3p5()
                            .py_2()
                            .rounded_xl()
                            .border_1()
                            .border_color(if enabled {
                                t.accent_teal
                            } else {
                                t.border
                            })
                            .bg(if enabled {
                                rgba(0x14b8a626)
                            } else {
                                t.bg_card
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if enabled {
                                t.text
                            } else {
                                t.text_muted
                            })
                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                set(this, true);
                                cx.notify();
                            }))
                            .child(self.tr("Aktif", "On")),
                    )
                    .child(
                        div()
                            .id(ids.1)
                            .cursor_pointer()
                            .px_3p5()
                            .py_2()
                            .rounded_xl()
                            .border_1()
                            .border_color(if !enabled {
                                t.accent_rose
                            } else {
                                t.border
                            })
                            .bg(if !enabled {
                                t.accent_rose_soft
                            } else {
                                t.bg_card
                            })
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(if !enabled {
                                t.text
                            } else {
                                t.text_muted
                            })
                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                set(this, false);
                                cx.notify();
                            }))
                            .child(self.tr("Nonaktif", "Off")),
                    ),
            )
    }

    fn back_button(&self, id: &'static str, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let accent = |a| gpui::Rgba { a, ..t.accent_rose };
        div()
            .id(id)
            .flex_none()
            .flex()
            .items_center()
            .gap_2()
            .cursor_pointer()
            .px_3p5()
            .py_1p5()
            .rounded_xl()
            .bg(accent(0.22))
            .border_1()
            .border_color(accent(0.55))
            .text_xs()
            .font_weight(gpui::FontWeight::SEMIBOLD)
            .text_color(t.text)
            .hover(|s| s.bg(accent(0.34)).border_color(t.accent_rose))
            .active(|s| s.bg(accent(0.42)))
            .on_click(cx.listener(|this, _, _, cx| {
                this.go_back();
                cx.notify();
            }))
            .child(div().text_sm().child("\u{2190}"))
            .child(self.tr("Kembali", "Back"))
    }

    fn render_settings(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let field_box = |id: &'static str,
                         value: String,
                         placeholder: &'static str,
                         is_active: bool,
                         target: SettingsField,
                         is_secret: bool,
                         cx: &mut Context<Self>| {
            let shown = if value.is_empty() {
                placeholder.to_string()
            } else if is_secret {
                "•".repeat(value.len().min(28))
            } else {
                value
            };
            div()
                .id(id)
                .cursor_text()
                .flex_1()
                .min_w(px(0.0))
                .px_3p5()
                .py_2p5()
                .rounded_xl()
                .bg(rgba(0x00000055))
                .border_1()
                .border_color(if is_active {
                    t.accent_teal
                } else {
                    t.border_strong
                })
                .text_xs()
                .text_color(if shown == placeholder {
                    t.text_dim
                } else {
                    t.text
                })
                .truncate()
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _: &MouseDownEvent, window, cx| {
                        this.settings_active_field = target;
                        window.focus(&this.settings_focus, cx);
                        cx.notify();
                    }),
                )
                .child(shown)
        };

        let status_label = if self.ytm_rejected {
            (self.tr("Sesi ditolak. Klik Login YouTube Music untuk masuk kembali.", "Session rejected. Click Login YouTube Music to sign in again.").to_string(), t.accent_amber)
        } else if !self.cookies_found {
            (
                self.tr(
                    "Belum ditemukan (default: D:\\MVTMusicStation\\Cookies\\cookies.txt)",
                    "Not found yet (default: D:\\MVTMusicStation\\Cookies\\cookies.txt)",
                )
                .to_string(),
                t.accent_amber,
            )
        } else if self.cookies_has_sapisid {
            (
                format!(
                    "{} ({})",
                    if self.ytm_synced {self.tr("Sesi aktif", "Signed in")} else {self.tr("Sesi belum terverifikasi", "Session not verified")},
                    self.cookies_path
                ),
                t.accent_teal,
            )
        } else {
            (
                format!(
                    "{} ({})",
                    self.tr(
                        "File ditemukan, tapi SAPISID tidak ada",
                        "File found, but SAPISID is missing"
                    ),
                    self.cookies_path
                ),
                t.accent_amber,
            )
        };

        div()
            .max_w(px(720.0))
            .flex()
            .flex_col()
            .gap_5()
            .pb_10()
            .track_focus(&self.settings_focus)
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                let key = ev.keystroke.key.as_str();
                let target = match this.settings_active_field {
                    SettingsField::Cookies => &mut this.settings_cookies_draft,
                    SettingsField::SpCookies => &mut this.settings_sp_cookies_draft,
                    SettingsField::YtKey => &mut this.settings_yt_key_draft,
                    SettingsField::SpId => &mut this.settings_sp_id_draft,
                    SettingsField::SpSecret => &mut this.settings_sp_secret_draft,
                };
                if key == "backspace" {
                    target.pop();
                } else if key == "v" && ev.keystroke.modifiers.control {
                    if let Some(item) = cx.read_from_clipboard() {
                        if let Some(text) = item.text() {
                            target.push_str(text.trim());
                        }
                    }
                } else if key == "enter" {
                    this.save_settings();
                } else if let Some(ch) = ev.keystroke.key_char.as_deref() {
                    if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                        target.push_str(ch);
                    }
                }
                cx.notify();
            }))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_3()
                    .child(self.back_button("set-back", t, cx))
                    .child(
                        div()
                            .text_xl()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text)
                            .child(self.tr("Pengaturan MVT Music Station", "MVT Music Station Settings")),
                    ),
            )
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(self.tr("Bahasa / Language", "Language / Bahasa")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .child(self.tr(
                                        "Pilih bahasa tampilan aplikasi (disimpan otomatis).",
                                        "Choose the app display language (saved automatically).",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("set-lang-id")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_2()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(if self.lang != "en" {
                                        t.accent_rose
                                    } else {
                                        t.border
                                    })
                                    .bg(if self.lang != "en" {
                                        t.accent_rose_soft
                                    } else {
                                        t.bg_card
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.lang != "en" {
                                        t.text
                                    } else {
                                        t.text_muted
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_language("id");
                                        cx.notify();
                                    }))
                                    .child("Bahasa Indonesia"),
                            )
                            .child(
                                div()
                                    .id("set-lang-en")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_2()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(if self.lang == "en" {
                                        t.accent_rose
                                    } else {
                                        t.border
                                    })
                                    .bg(if self.lang == "en" {
                                        t.accent_rose_soft
                                    } else {
                                        t.bg_card
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.lang == "en" {
                                        t.text
                                    } else {
                                        t.text_muted
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.set_language("en");
                                        cx.notify();
                                    }))
                                    .child("English"),
                            ),
                    ),
            )
            .child({
                let active_dev = self.audio_output_device.clone();
                let devices = self.audio_output_devices.clone();
                let is_default = active_dev.trim().is_empty();
                let saved_missing = !is_default
                    && !devices
                        .iter()
                        .any(|d| d.trim().eq_ignore_ascii_case(active_dev.trim()));

                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_4()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.text)
                                            .child(self.tr("Output Audio", "Audio Output")),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_dim)
                                            .child(self.tr(
                                                "Pilih speaker/headset. Langsung berpindah meski lagu sedang diputar (disimpan otomatis).",
                                                "Choose your speaker/headset. Switches live even mid-song (saved automatically).",
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .id("set-audio-refresh")
                                    .cursor_pointer()
                                    .px_3()
                                    .py_1p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .border_1()
                                    .border_color(t.border)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.refresh_audio_output_devices();
                                        let msg = this
                                            .tr(
                                                "Daftar output audio diperbarui.",
                                                "Audio output device list refreshed.",
                                            )
                                            .to_string();
                                        this.set_toast(msg, false);
                                        cx.notify();
                                    }))
                                    .child(self.tr("Muat Ulang", "Refresh")),
                            ),
                    )
                    .child({
                        let audio_open = self.audio_dropdown_open;
                        let selected_label = if is_default {
                            self.tr("Default Sistem", "System Default").to_string()
                        } else {
                            active_dev.clone()
                        };
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("set-audio-dropdown-toggle")
                                    .cursor_pointer()
                                    .w_full()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .border_1()
                                    .border_color(if audio_open { t.accent_teal } else { t.border_strong })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.audio_dropdown_open = !this.audio_dropdown_open;
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2()
                                            .child(div().w(px(7.0)).h(px(7.0)).rounded_full().bg(t.accent_teal))
                                            .child(selected_label),
                                    )
                                    .child(
                                        div()
                                            .text_color(t.text_muted)
                                            .child(if audio_open { "▴" } else { "▾" }),
                                    ),
                            )
                            .when(audio_open, |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .p_1p5()
                                        .rounded_xl()
                                        .bg(t.bg_surface)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .child(
                                            div()
                                                .id("set-audio-default")
                                                .cursor_pointer()
                                                .w_full()
                                                .px_3()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(if is_default { rgba(0x14b8a626) } else { rgba(0x00000000) })
                                                .border_1()
                                                .border_color(if is_default { t.accent_teal } else { rgba(0x00000000) })
                                                .text_xs()
                                                .font_weight(if is_default {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .text_color(if is_default { t.text } else { t.text_muted })
                                                .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.set_audio_output_device(String::new());
                                                    this.audio_dropdown_open = false;
                                                    cx.notify();
                                                }))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(self.tr("Default Sistem", "System Default"))
                                                .when(is_default, |el| {
                                                    el.child(div().text_color(t.accent_teal).child("✓"))
                                                }),
                                        )
                                        .children(devices.into_iter().enumerate().map(|(idx, dev_name)| {
                                            let is_active = !is_default
                                                && active_dev.trim().eq_ignore_ascii_case(dev_name.trim());
                                            let dev_for_click = dev_name.clone();
                                            div()
                                                .id(SharedString::from(format!("set-audio-dev-{}", idx)))
                                                .cursor_pointer()
                                                .w_full()
                                                .px_3()
                                                .py_2()
                                                .rounded_lg()
                                                .bg(if is_active { rgba(0x14b8a626) } else { rgba(0x00000000) })
                                                .border_1()
                                                .border_color(if is_active { t.accent_teal } else { rgba(0x00000000) })
                                                .text_xs()
                                                .font_weight(if is_active {
                                                    gpui::FontWeight::SEMIBOLD
                                                } else {
                                                    gpui::FontWeight::NORMAL
                                                })
                                                .text_color(if is_active { t.text } else { t.text_muted })
                                                .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.set_audio_output_device(dev_for_click.clone());
                                                    this.audio_dropdown_open = false;
                                                    cx.notify();
                                                }))
                                                .flex()
                                                .items_center()
                                                .justify_between()
                                                .child(dev_name)
                                                .when(is_active, |el| {
                                                    el.child(div().text_color(t.accent_teal).child("✓"))
                                                })
                                        })),
                                )
                            })
                    })
                    .when(saved_missing, |el| {
                        let note = if self.lang == "en" {
                            format!(
                                "Saved device \"{}\" is not connected; currently using System Default.",
                                active_dev
                            )
                        } else {
                            format!(
                                "Perangkat tersimpan \"{}\" sedang tidak terhubung; sementara memakai Default Sistem.",
                                active_dev
                            )
                        };
                        el.child(div().text_xs().text_color(t.accent_amber).child(note))
                    })
            })
            .child(self.download_settings(t, cx))
            .child(self.scroll_settings(t, cx))
            .children([
                self.settings_toggle(
                    t, cx, ("set-ytm-hist-on", "set-ytm-hist-off"),
                    self.tr("Sync Riwayat YouTube Music", "YouTube Music History Sync"),
                    self.tr(
                        "Kirim laporan putar & watchtime setelah 15 detik (pakai cookies.txt SAPISID) agar lagu baru ikut masuk ke riwayat & rekomendasi YT Music.",
                        "Send playback & watchtime pings after 15 seconds (via SAPISID cookies.txt) so new tracks feed into YT Music history & recommendations.",
                    ),
                    self.ytm_history_sync, Self::set_ytm_history_sync,
                ),
                #[cfg(any(windows, target_os = "linux"))]
                self.settings_toggle(
                    t, cx, ("set-startup-on", "set-startup-off"),
                    if cfg!(windows) { self.tr("Mulai Bersama Windows", "Start with Windows") }
                    else { self.tr("Mulai saat masuk", "Start at login") },
                    #[cfg(target_os = "linux")]
                    self.tr("Buka MVT Music Station otomatis saat masuk ke desktop.", "Open MVT Music Station automatically when you sign in."),
                    #[cfg(windows)]
                    self.tr(
                        "Buka MVT Music Station otomatis saat masuk ke Windows.",
                        "Open MVT Music Station automatically when you sign in to Windows.",
                    ),
                    self.windows_startup,
                    |this, enabled| match crate::startup::set(enabled) {
                        Ok(()) => this.windows_startup = enabled,
                        Err(err) => this.set_toast(format!("Startup: {err}"), true),
                    },
                ),
            ])
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(self.tr(
                                        "Sync Riwayat Spotify",
                                        "Spotify History Sync",
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .child(self.tr(
                                        "Spotify tidak menyediakan API/endpoint cookie untuk menulis riwayat putar (Recently Played) dari pemutar non-DRM. Lagu yang diputar tetap tercatat di Riwayat lokal aplikasi.",
                                        "Spotify does not provide an API or cookie endpoint to write playback history (Recently Played) from non-DRM players. Played tracks are still saved in local app History.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .px_3()
                            .py_1p5()
                            .rounded_xl()
                            .bg(t.bg_card)
                            .border_1()
                            .border_color(t.border)
                            .text_xs()
                            .text_color(t.accent_amber)
                            .child(self.tr("Dibatasi Spotify", "Read-Only")),
                    ),
            )
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(self.tr(
                                        "Mode Tampilan (Dark / Light)",
                                        "Display Mode (Dark / Light)",
                                    )),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .child(self.tr(
                                        "Dark Mode memakai latar hitam OLED #000000; Light Mode mengembalikan nuansa kaca berwarna seperti versi sebelumnya.",
                                        "Dark Mode uses a pure black OLED #000000 background; Light Mode brings back the tinted glass look from previous versions.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("set-mode-dark")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_2()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(if self.dark_mode {
                                        t.accent_rose
                                    } else {
                                        t.border
                                    })
                                    .bg(if self.dark_mode {
                                        t.accent_rose_soft
                                    } else {
                                        t.bg_card
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if self.dark_mode {
                                        t.text
                                    } else {
                                        t.text_muted
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dark_mode = true;
                                        if let Ok(conn) = db::init_db(&default_db_path()) {
                                            let _ = db::set_setting(&conn, "DARK_MODE", "1");
                                        }
                                        this.set_toast(
                                            this.tr(
                                                "Dark Mode (OLED) aktif.",
                                                "Dark Mode (OLED) enabled.",
                                            ),
                                            false,
                                        );
                                        cx.notify();
                                    }))
                                    .child(self.tr("Dark (OLED)", "Dark (OLED)")),
                            )
                            .child(
                                div()
                                    .id("set-mode-light")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_2()
                                    .rounded_xl()
                                    .border_1()
                                    .border_color(if !self.dark_mode {
                                        t.accent_teal
                                    } else {
                                        t.border
                                    })
                                    .bg(if !self.dark_mode {
                                        t.accent_teal_soft
                                    } else {
                                        t.bg_card
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if !self.dark_mode {
                                        t.text
                                    } else {
                                        t.text_muted
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.dark_mode = false;
                                        if let Ok(conn) = db::init_db(&default_db_path()) {
                                            let _ = db::set_setting(&conn, "DARK_MODE", "0");
                                        }
                                        this.set_toast(
                                            this.tr(
                                                "Light Mode (Klasik) aktif.",
                                                "Light Mode (Classic) enabled.",
                                            ),
                                            false,
                                        );
                                        cx.notify();
                                    }))
                                    .child(self.tr("Light (Klasik)", "Light (Classic)")),
                            ),
                    ),
            )
            .child({
                let active_id = self.theme_id.clone();
                let grad_open = self.theme_grad_dropdown_open;
                let solid_open = self.theme_solid_dropdown_open;
                let active_grad = crate::theme::GRADIENT_PALETTES
                    .iter()
                    .find(|p| p.id == active_id);
                let active_solid = crate::theme::SOLID_PALETTES
                    .iter()
                    .find(|p| p.id == active_id);
                let grad_trigger_label = active_grad
                    .map(|p| p.name)
                    .unwrap_or_else(|| self.tr("Pilih tema gradasi...", "Select gradient theme..."));
                let solid_trigger_label = active_solid
                    .map(|p| p.name)
                    .unwrap_or_else(|| self.tr("Pilih warna basic...", "Select basic color..."));
                let grad_items = crate::theme::GRADIENT_PALETTES.iter().map(|p| {
                    let pid = p.id;
                    let pname = p.name;
                    let is_active = active_id == pid;
                    let c1 = crate::theme::rgb_with_alpha(p.c1, 0xff);
                    let c2 = crate::theme::rgb_with_alpha(p.c2, 0xff);
                    let c3 = crate::theme::rgb_with_alpha(p.c3, 0xff);
                    div()
                        .id(SharedString::from(format!("theme-{}", pid)))
                        .cursor_pointer()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(if is_active { t.bg_card_hover } else { rgba(0x00000000) })
                        .border_1()
                        .border_color(if is_active { c1 } else { rgba(0x00000000) })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .hover(|s| s.bg(t.bg_card_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.theme_id = pid.to_string();
                            this.theme_grad_dropdown_open = false;
                            if let Ok(conn) = this.db.lock() {
                                let _ = db::set_setting(&conn, "THEME_ID", pid);
                            }
                            let pal = crate::theme::palette_by_id(pid);
                            crate::tray::set_bar_colors(pal.bar_5_colors_u32());
                            let msg = if this.lang == "en" {
                                format!("Theme applied: {}", pname)
                            } else {
                                format!("Tema diterapkan: {}", pname)
                            };
                            this.set_toast(msg, false);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    div()
                                        .w(px(36.0))
                                        .h(px(14.0))
                                        .rounded_full()
                                        .bg(linear_gradient(
                                            90.0,
                                            linear_color_stop(c1, 0.0),
                                            linear_color_stop(c3, 1.0),
                                        ))
                                        .border_1()
                                        .border_color(crate::theme::rgb_with_alpha(p.c2, 0x66)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if is_active { t.text } else { t.text_muted })
                                        .font_weight(if is_active {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .child(pname),
                                ),
                        )
                        .when(is_active, |el| {
                            el.child(div().text_xs().text_color(c2).child("✓"))
                        })
                });
                let solid_items = crate::theme::SOLID_PALETTES.iter().map(|p| {
                    let pid = p.id;
                    let pname = p.name;
                    let is_active = active_id == pid;
                    let c1 = crate::theme::rgb_with_alpha(p.c1, 0xff);
                    div()
                        .id(SharedString::from(format!("theme-{}", pid)))
                        .cursor_pointer()
                        .w_full()
                        .px_3()
                        .py_2()
                        .rounded_lg()
                        .bg(if is_active { t.bg_card_hover } else { rgba(0x00000000) })
                        .border_1()
                        .border_color(if is_active { c1 } else { rgba(0x00000000) })
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .hover(|s| s.bg(t.bg_card_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.theme_id = pid.to_string();
                            this.theme_solid_dropdown_open = false;
                            if let Ok(conn) = this.db.lock() {
                                let _ = db::set_setting(&conn, "THEME_ID", pid);
                            }
                            let pal = crate::theme::palette_by_id(pid);
                            crate::tray::set_bar_colors(pal.bar_5_colors_u32());
                            let msg = if this.lang == "en" {
                                format!("Theme applied: {}", pname)
                            } else {
                                format!("Tema diterapkan: {}", pname)
                            };
                            this.set_toast(msg, false);
                            cx.notify();
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .gap_2p5()
                                .child(
                                    div()
                                        .w(px(16.0))
                                        .h(px(16.0))
                                        .rounded_full()
                                        .bg(c1)
                                        .border_1()
                                        .border_color(rgba(0xffffff44)),
                                )
                                .child(
                                    div()
                                        .text_xs()
                                        .text_color(if is_active { t.text } else { t.text_muted })
                                        .font_weight(if is_active {
                                            gpui::FontWeight::SEMIBOLD
                                        } else {
                                            gpui::FontWeight::NORMAL
                                        })
                                        .child(pname),
                                ),
                        )
                        .when(is_active, |el| el.child(div().text_xs().text_color(c1).child("✓")))
                });
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .flex_col()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(self.tr("Kustomisasi Tema & Warna Visualizer", "Theme & Visualizer Colors")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .child(self.tr(
                                        "Otomatis diterapkan ke aksen UI, visualizer Sedang Diputar, visualizer mini kiri bawah, dan ikon System Tray.",
                                        "Automatically applied to UI accents, Now Playing visualizer, bottom-left mini visualizer, and System Tray icon.",
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_muted)
                                    .child(self.tr(
                                        "Tema Gradasi (16 Kombinasi)",
                                        "Gradient Themes (16 Combinations)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("theme-grad-dropdown-toggle")
                                    .cursor_pointer()
                                    .w_full()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .border_1()
                                    .border_color(if grad_open { t.accent_rose } else { t.border_strong })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if active_grad.is_some() { t.text } else { t.text_muted })
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.theme_grad_dropdown_open = !this.theme_grad_dropdown_open;
                                        if this.theme_grad_dropdown_open {
                                            this.theme_solid_dropdown_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .when_some(active_grad, |el, p| {
                                                let c1 = crate::theme::rgb_with_alpha(p.c1, 0xff);
                                                let c3 = crate::theme::rgb_with_alpha(p.c3, 0xff);
                                                el.child(
                                                    div()
                                                        .w(px(32.0))
                                                        .h(px(12.0))
                                                        .rounded_full()
                                                        .bg(linear_gradient(
                                                            90.0,
                                                            linear_color_stop(c1, 0.0),
                                                            linear_color_stop(c3, 1.0),
                                                        )),
                                                )
                                            })
                                            .child(grad_trigger_label),
                                    )
                                    .child(div().text_color(t.text_muted).child(if grad_open { "▴" } else { "▾" })),
                            )
                            .when(grad_open, |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .p_1p5()
                                        .rounded_xl()
                                        .bg(t.bg_surface)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .children(grad_items),
                                )
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text_muted)
                                    .child(self.tr(
                                        "Warna Dasar / Basic (16 Warna)",
                                        "Basic / Solid Colors (16 Colors)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("theme-solid-dropdown-toggle")
                                    .cursor_pointer()
                                    .w_full()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .border_1()
                                    .border_color(if solid_open { t.accent_teal } else { t.border_strong })
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_2()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(if active_solid.is_some() { t.text } else { t.text_muted })
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.theme_solid_dropdown_open = !this.theme_solid_dropdown_open;
                                        if this.theme_solid_dropdown_open {
                                            this.theme_grad_dropdown_open = false;
                                        }
                                        cx.notify();
                                    }))
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap_2p5()
                                            .when_some(active_solid, |el, p| {
                                                let c1 = crate::theme::rgb_with_alpha(p.c1, 0xff);
                                                el.child(
                                                    div()
                                                        .w(px(14.0))
                                                        .h(px(14.0))
                                                        .rounded_full()
                                                        .bg(c1)
                                                        .border_1()
                                                        .border_color(rgba(0xffffff44)),
                                                )
                                            })
                                            .child(solid_trigger_label),
                                    )
                                    .child(div().text_color(t.text_muted).child(if solid_open { "▴" } else { "▾" })),
                            )
                            .when(solid_open, |el| {
                                el.child(
                                    div()
                                        .w_full()
                                        .p_1p5()
                                        .rounded_xl()
                                        .bg(t.bg_surface)
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .flex()
                                        .flex_col()
                                        .gap_1()
                                        .children(solid_items),
                                )
                            }),
                    )
            })
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(self.tr(
                                        "File cookies.txt (YouTube Music Sync)",
                                        "cookies.txt file (YouTube Music Sync)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-login-ytm")
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_xl()
                                    .bg(rgba(0xf0309826))
                                    .border_1()
                                    .border_color(t.accent_rose)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .hover(|s| s.bg(rgba(0xf0309840)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_ytm_login();
                                        cx.notify();
                                    }))
                                    .child(if self.logging_in_ytm {
                                        self.tr("Menunggu Login...", "Waiting for Login...")
                                    } else {
                                        self.tr("Login YouTube Music", "Login YouTube Music")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(field_box(
                                "set-cookies-input",
                                self.settings_cookies_draft.clone(),
                                r"D:\MVTMusicStation\Cookies\music.youtube.com_cookies.txt",
                                self.settings_active_field == SettingsField::Cookies,
                                SettingsField::Cookies,
                                false,
                                cx,
                            ))
                            .child(
                                div()
                                    .id("btn-browse-cookies")
                                    .cursor_pointer()
                                    .px_4()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.accent_teal_soft)
                                    .border_1()
                                    .border_color(t.accent_teal)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_teal)
                                    .hover(|s| s.bg(rgba(0x30c0e038)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.browse_cookies_file();
                                        cx.notify();
                                    }))
                                    .child(if self.picking_cookies {
                                        self.tr("Membuka...", "Opening...")
                                    } else {
                                        "Browse..."
                                    }),
                            )
                            .child(
                                div()
                                    .id("btn-detect-cookies")
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .border_1()
                                    .border_color(t.border_strong)
                                    .text_xs()
                                    .text_color(t.text)
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.auto_detect_cookies();
                                        cx.notify();
                                    }))
                                    .child(self.tr("Deteksi Otomatis", "Auto Detect")),
                            )
                            .when(
                                !self.settings_cookies_draft.is_empty() || self.cookies_found,
                                |el| {
                                    el.child(
                                        div()
                                            .id("btn-remove-cookies")
                                            .cursor_pointer()
                                            .px_3p5()
                                            .py_2p5()
                                            .rounded_xl()
                                            .bg(rgba(0xf030981f))
                                            .border_1()
                                            .border_color(rgba(0xf0309866))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent_rose)
                                            .hover(|s| s.bg(rgba(0xf0309838)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.remove_yt_cookies();
                                                cx.notify();
                                            }))
                                            .child(self.tr("Hapus", "Remove")),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(status_label.1)
                            .child(format!(
                                "{}: {}",
                                self.tr("Status saat ini", "Current status"),
                                status_label.0
                            )),
                    ),
            )
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border_strong)
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .child(self.tr(
                                        "File cookies.txt (Spotify Sync)",
                                        "cookies.txt file (Spotify Sync)",
                                    )),
                            )
                            .child(
                                div()
                                    .id("btn-login-sp")
                                    .flex_shrink_0()
                                    .cursor_pointer()
                                    .px_3p5()
                                    .py_1p5()
                                    .rounded_xl()
                                    .bg(rgba(0x14b8a626))
                                    .border_1()
                                    .border_color(t.accent_teal)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.text)
                                    .hover(|s| s.bg(rgba(0x14b8a640)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_sp_login();
                                        cx.notify();
                                    }))
                                    .child(if self.logging_in_sp {
                                        self.tr("Menunggu Login...", "Waiting for Login...")
                                    } else {
                                        self.tr("Login Spotify", "Login Spotify")
                                    }),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(field_box(
                                "set-sp-cookies-input",
                                self.settings_sp_cookies_draft.clone(),
                                r"D:\MVTMusicStation\Cookies\open.spotify.com_cookies.txt",
                                self.settings_active_field == SettingsField::SpCookies,
                                SettingsField::SpCookies,
                                false,
                                cx,
                            ))
                            .child(
                                div()
                                    .id("btn-browse-sp-cookies")
                                    .cursor_pointer()
                                    .px_4()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.accent_teal_soft)
                                    .border_1()
                                    .border_color(t.accent_teal)
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(t.accent_teal)
                                    .hover(|s| s.bg(rgba(0x30c0e038)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.browse_sp_cookies_file();
                                        cx.notify();
                                    }))
                                    .child(if self.picking_sp_cookies {
                                        self.tr("Membuka...", "Opening...")
                                    } else {
                                        "Browse..."
                                    }),
                            )
                            .when(
                                !self.settings_sp_cookies_draft.is_empty()
                                    || !self.sp_cookies_path.is_empty(),
                                |el| {
                                    el.child(
                                        div()
                                            .id("btn-remove-sp-cookies")
                                            .cursor_pointer()
                                            .px_3p5()
                                            .py_2p5()
                                            .rounded_xl()
                                            .bg(rgba(0xf030981f))
                                            .border_1()
                                            .border_color(rgba(0xf0309866))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent_rose)
                                            .hover(|s| s.bg(rgba(0xf0309838)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.remove_sp_cookies();
                                                cx.notify();
                                            }))
                                            .child(self.tr("Hapus", "Remove")),
                                    )
                                },
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if !self.sp_cookies_path.is_empty()
                                && std::path::Path::new(&self.sp_cookies_path).exists()
                            {
                                t.accent_teal
                            } else {
                                t.text_dim
                            })
                            .child(if self.sp_cookies_path.is_empty() {
                                self.tr(
                                    "Opsional - pilih file cookies.txt Spotify jika ingin sinkronisasi akun.",
                                    "Optional - select a Spotify cookies.txt file to sync your account.",
                                )
                                .to_string()
                            } else if std::path::Path::new(&self.sp_cookies_path).exists() {
                                format!(
                                    "{}: {} ({})",
                                    self.tr("Status saat ini", "Current status"),
                                    self.tr("Tersimpan", "Saved"),
                                    self.sp_cookies_path
                                )
                            } else {
                                format!(
                                    "{}: {} ({})",
                                    self.tr("Status saat ini", "Current status"),
                                    self.tr("File tidak ditemukan", "File not found"),
                                    self.sp_cookies_path
                                )
                            }),
                    ),
            )
            .child(
                div()
                    .p_5()
                    .rounded_2xl()
                    .bg(t.bg_surface)
                    .border_1()
                    .border_color(t.border)
                    .flex()
                    .flex_col()
                    .gap_3p5()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(if self.yt_api_key.is_empty() {
                                        self.tr(
                                            "YouTube Data API v3 Key (opsional)",
                                            "YouTube Data API v3 Key (optional)",
                                        )
                                        .to_string()
                                    } else {
                                        self.tr(
                                            "YouTube Data API v3 Key (opsional · tersimpan)",
                                            "YouTube Data API v3 Key (optional · saved)",
                                        )
                                        .to_string()
                                    }),
                            )
                            .child(field_box(
                                "set-ytkey-input",
                                self.settings_yt_key_draft.clone(),
                                self.tr(
                                    "Kosongkan jika tidak ingin mengubah",
                                    "Leave blank to keep unchanged",
                                ),
                                self.settings_active_field == SettingsField::YtKey,
                                SettingsField::YtKey,
                                true,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(self.tr(
                                        "Spotify Client ID (opsional)",
                                        "Spotify Client ID (optional)",
                                    )),
                            )
                            .child(field_box(
                                "set-spid-input",
                                self.settings_sp_id_draft.clone(),
                                self.tr(
                                    "Client ID dari Spotify Developer",
                                    "Client ID from Spotify Developer",
                                ),
                                self.settings_active_field == SettingsField::SpId,
                                SettingsField::SpId,
                                false,
                                cx,
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .child(if self.sp_secret.is_empty() {
                                        self.tr(
                                            "Spotify Client Secret (opsional)",
                                            "Spotify Client Secret (optional)",
                                        )
                                        .to_string()
                                    } else {
                                        self.tr(
                                            "Spotify Client Secret (opsional · tersimpan)",
                                            "Spotify Client Secret (optional · saved)",
                                        )
                                        .to_string()
                                    }),
                            )
                            .child(field_box(
                                "set-spsecret-input",
                                self.settings_sp_secret_draft.clone(),
                                self.tr(
                                    "Kosongkan jika tidak ingin mengubah",
                                    "Leave blank to keep unchanged",
                                ),
                                self.settings_active_field == SettingsField::SpSecret,
                                SettingsField::SpSecret,
                                true,
                                cx,
                            )),
                    ),
            )
            .child(
                div()
                    .p_4()
                    .rounded_xl()
                    .bg(t.bg_card)
                    .border_1()
                    .border_color(t.border)
                    .text_xs()
                    .text_color(t.text_muted)
                    .child(format!(
                        "yt-dlp: {}  •  ffmpeg: {}",
                        ytdlp::find_yt_dlp_path().display(),
                        ytdlp::find_ffmpeg_path()
                            .map(|p| p.display().to_string())
                            .unwrap_or_else(|| self
                                .tr("tidak ditemukan", "not found")
                                .to_string())
                    )),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_3()
                    .child(
                        div()
                            .id("set-open-error-log")
                            .cursor_pointer()
                            .px_4()
                            .py_2p5()
                            .rounded_xl()
                            .border_1()
                            .border_color(t.border_strong)
                            .bg(t.bg_card)
                            .text_xs()
                            .text_color(t.text_muted)
                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                            .on_click(cx.listener(|this, _, _, cx| {
                                crate::logger::open_log_file();
                                this.set_toast(
                                    format!(
                                        "{}: {}",
                                        this.tr("Membuka log error", "Opening error log"),
                                        crate::logger::log_path().display()
                                    ),
                                    false,
                                );
                                cx.notify();
                            }))
                            .child(self.tr("Buka Log Error", "Open Error Log")),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_3()
                            .child(
                                div()
                                    .id("set-cancel")
                                    .cursor_pointer()
                                    .px_4()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(t.bg_card)
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.go_back();
                                        cx.notify();
                                    }))
                                    .child(self.tr("Batal", "Cancel")),
                            )
                            .child(
                                div()
                                    .id("set-save")
                                    .cursor_pointer()
                                    .px_6()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(linear_gradient(
                                        90.0,
                                        linear_color_stop(t.accent_rose, 0.0),
                                        linear_color_stop(t.accent_amber, 1.0),
                                    ))
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xffffff))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.save_settings();
                                        cx.notify();
                                    }))
                                    .child(self.tr("Simpan & Muat Ulang", "Save & Reload")),
                            ),
                    ),
            )
    }

    fn render_now_playing(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.current_track().cloned();
        let mut root = div().size_full().overflow_hidden().flex().flex_col().gap_4();

        root = root.child(
            div()
                .flex()
                .items_center()
                .justify_between()
                .child(self.back_button("np-back", t, cx))
                .child(
                    div()
                        .text_xs()
                        .text_color(t.text_dim)
                        .child(self.tr("SEDANG DIPUTAR", "NOW PLAYING")),
                ),
        );

        let Some(track) = cur else {
            return root.child(
                div()
                    .py_16()
                    .text_sm()
                    .text_color(t.text_muted)
                    .child(self.tr(
                        "Belum ada lagu yang sedang diputar.",
                        "No track is currently playing.",
                    )),
            );
        };

        let thumb_path = self.thumbs.get_or_fetch(&track.thumbnail, self.thumb_cb());
        let is_liked = self.liked_keys.contains(&track.track_key);
        let tr_like = track.clone();
        let tr_pl = track.clone();

        let tick = self.anim_tick as f32;
        let is_playing_now = self.is_playing;
        let cover_hovered = self.np_cover_hovered;

        root.child(
            div()
                .flex_1()
                .min_h(px(0.0))
                .overflow_hidden()
                .flex()
                .gap_6()
                .child(
                    div()
                        .id("np-main-scroll")
                        .flex_1()
                        .min_w(px(0.0))
                        .h_full()
                        .overflow_y_scroll()
                        .flex()
                        .flex_col()
                        .gap_4()
                        .child({
                            let pal_bg = crate::theme::palette_by_id(&self.theme_id);
                            div()
                                .relative()
                                .w_full()
                                .h(px(340.0))
                                .flex_shrink_0()
                                .rounded_2xl()
                                .overflow_hidden()
                                .border_1()
                                .border_color(crate::theme::rgb_with_alpha(pal_bg.c2, 0x33))
                                .bg(crate::theme::tint_dark(pal_bg.c2, 0x090814, 0.16, 0xff))
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded_2xl()
                                        .bg(linear_gradient(
                                            135.0,
                                            linear_color_stop(crate::theme::rgb_with_alpha(pal_bg.c1, 0x3a), 0.0),
                                            linear_color_stop(rgba(0x09081400), 0.58),
                                        )),
                                )
                                .child(
                                    div()
                                        .absolute()
                                        .inset_0()
                                        .rounded_2xl()
                                        .bg(linear_gradient(
                                            315.0,
                                            linear_color_stop(crate::theme::rgb_with_alpha(pal_bg.c3, 0x36), 0.0),
                                            linear_color_stop(rgba(0x09081400), 0.58),
                                        )),
                                )
                                .when(!self.lite_mode, |el| {
                                    let live_spec = self.audio.spectrum(is_playing_now);
                                    let pal_np = crate::theme::palette_by_id(&self.theme_id);

                                    el.child(
                                        canvas(
                                            |_, _, _| {},
                                            move |bounds, _, window, _| {
                                                let w = f32::from(bounds.size.width).max(1.0);
                                                let h = f32::from(bounds.size.height).max(1.0);
                                                let ox = f32::from(bounds.origin.x);
                                                let oy = f32::from(bounds.origin.y);

                                                // Baseline sedikit di bawah tengah agar bar ke atas lega
                                                // dan refleksi ke bawah memudar rapi seperti referensi.
                                                let cy = oy + h * 0.56;
                                                let pad_x = 20.0_f32;
                                                let inner_w = (w - pad_x * 2.0).max(40.0);

                                                let num_bars = ((inner_w / 14.0).round() as usize).clamp(36, 68);
                                                let bar_slot = inner_w / num_bars as f32;
                                                let bar_gap = (bar_slot * 0.30).clamp(2.5, 4.5);
                                                let bar_w = (bar_slot - bar_gap).max(4.0);

                                                let seg_h = 4.0_f32;
                                                let seg_gap = 2.0_f32;
                                                let pitch = seg_h + seg_gap;
                                                let max_up_segs = (((cy - oy - 16.0) / pitch).floor() as usize).max(6);
                                                let max_dn_segs = (((oy + h - cy - 12.0) / pitch).floor() as usize).max(4);

                                                // Interpolasi warna mengikuti tema MVT Music Station:
                                                // Neon Magenta (#f03098) -> Electric Violet (#9040c0) -> Bright Cyan (#30c0e0)
                                                let lerp_rgb = |c0: u32, c1: u32, t: f32| -> (u32, u32, u32) {
                                                    let t = t.clamp(0.0, 1.0);
                                                    let r0 = ((c0 >> 16) & 0xff) as f32;
                                                    let g0 = ((c0 >> 8) & 0xff) as f32;
                                                    let b0 = (c0 & 0xff) as f32;
                                                    let r1 = ((c1 >> 16) & 0xff) as f32;
                                                    let g1 = ((c1 >> 8) & 0xff) as f32;
                                                    let b1 = (c1 & 0xff) as f32;
                                                    (
                                                        (r0 + (r1 - r0) * t).round() as u32,
                                                        (g0 + (g1 - g0) * t).round() as u32,
                                                        (b0 + (b1 - b0) * t).round() as u32,
                                                    )
                                                };
                                                let pack_rgba = |r: u32, g: u32, b: u32, a: u32| -> gpui::Rgba {
                                                    rgba((r.min(255) << 24) | (g.min(255) << 16) | (b.min(255) << 8) | a.min(255))
                                                };

                                                // Garis horizon halus tepat di baseline refleksi
                                                window.paint_quad(gpui::fill(
                                                    Bounds {
                                                        origin: point(px(ox), px(cy)),
                                                        size: gpui::size(px(w), px(1.0)),
                                                    },
                                                    rgba(0xffffff14),
                                                ));

                                                for i in 0..num_bars {
                                                    let t_norm = i as f32 / (num_bars - 1).max(1) as f32;
                                                    let x = ox + pad_x + i as f32 * bar_slot + bar_gap * 0.5;

                                                    // Warna dasar bar mengikuti palet tema aktif
                                                    let (br, bg, bb) = pal_np.sample_rgb(t_norm);

                                                    // Ambil energi band frekuensi real-time dari FFT audio (mengikuti beat lagu)
                                                    let spec_pos = t_norm * (crate::audio::SPECTRUM_BANDS - 1) as f32;
                                                    let s_lo = (spec_pos.floor() as usize).min(crate::audio::SPECTRUM_BANDS - 1);
                                                    let s_hi = (s_lo + 1).min(crate::audio::SPECTRUM_BANDS - 1);
                                                    let s_frac = spec_pos - s_lo as f32;
                                                    let level = (live_spec[s_lo] * (1.0 - s_frac) + live_spec[s_hi] * s_frac).clamp(0.0, 1.0);
                                                    let up_segs = ((level * max_up_segs as f32).round() as usize).clamp(1, max_up_segs);

                                                    // 1) Aura glow tipis di belakang bar yang aktif
                                                    let bar_h_px = up_segs as f32 * pitch;
                                                    window.paint_quad(gpui::fill(
                                                        Bounds {
                                                            origin: point(px(x - 4.0), px(cy - bar_h_px - 6.0)),
                                                            size: gpui::size(px(bar_w + 8.0), px(bar_h_px + 10.0)),
                                                        },
                                                        pack_rgba(br, bg, bb, 0x16),
                                                    ));

                                                    // 2) Segmen LED utama naik ke atas dengan gradasi horizontal + vertikal mengikuti tema
                                                    let peak_v = (up_segs as f32 / max_up_segs.max(1) as f32).clamp(0.0, 1.0);
                                                    let (pr, pg, pb) = pal_np.sample_rgb((t_norm * 0.60 + peak_v * 0.40).clamp(0.0, 1.0));
                                                    for s in 0..up_segs {
                                                        let sy = cy - 2.0 - (s as f32 + 1.0) * pitch + seg_gap;
                                                        let h_frac = if up_segs > 1 {
                                                            s as f32 / (up_segs - 1) as f32
                                                        } else {
                                                            0.0
                                                        };
                                                        let v_frac = (s as f32 / (max_up_segs - 1).max(1) as f32).clamp(0.0, 1.0);
                                                        let (vr, vg, vb) = pal_np.sample_rgb((t_norm * 0.60 + v_frac * 0.40).clamp(0.0, 1.0));
                                                        // Ujung atas sedikit lebih terang mendekati putih agar efek neon LED hidup
                                                        let glow_boost = (h_frac * 0.26).min(0.26);
                                                        let sr = (vr as f32 + (255.0 - vr as f32) * glow_boost) as u32;
                                                        let sg = (vg as f32 + (255.0 - vg as f32) * glow_boost) as u32;
                                                        let sb = (vb as f32 + (255.0 - vb as f32) * glow_boost) as u32;
                                                        let alpha = (0xd8 as f32 + h_frac * 0x27 as f32) as u32;

                                                        window.paint_quad(gpui::fill(
                                                            Bounds {
                                                                origin: point(px(x), px(sy)),
                                                                size: gpui::size(px(bar_w), px(seg_h)),
                                                            },
                                                            pack_rgba(sr, sg, sb, alpha),
                                                        ));
                                                    }

                                                    // 3) Ghost/peak cap redup di atas puncak setiap bar (ciri khas referensi)
                                                    if up_segs < max_up_segs {
                                                        let sy1 = cy - 2.0 - (up_segs as f32 + 1.0) * pitch + seg_gap;
                                                        window.paint_quad(gpui::fill(
                                                            Bounds {
                                                                origin: point(px(x), px(sy1)),
                                                                size: gpui::size(px(bar_w), px(seg_h)),
                                                            },
                                                            pack_rgba(pr, pg, pb, 0x46),
                                                        ));
                                                    }
                                                    if up_segs + 1 < max_up_segs {
                                                        let sy2 = cy - 2.0 - (up_segs as f32 + 2.0) * pitch + seg_gap;
                                                        window.paint_quad(gpui::fill(
                                                            Bounds {
                                                                origin: point(px(x), px(sy2)),
                                                                size: gpui::size(px(bar_w), px(seg_h)),
                                                            },
                                                            pack_rgba(pr, pg, pb, 0x20),
                                                        ));
                                                    }

                                                    // 4) Refleksi cermin ke bawah yang memudar halus mengikuti gradasi bar
                                                    let refl_segs = ((up_segs as f32 * 0.78).round() as usize).clamp(1, max_dn_segs);
                                                    for s in 0..refl_segs {
                                                        let ry = cy + 3.0 + s as f32 * pitch;
                                                        let fade = 1.0 - (s as f32 / refl_segs.max(1) as f32);
                                                        let v_refl = (s as f32 / (max_dn_segs - 1).max(1) as f32).clamp(0.0, 1.0);
                                                        let (rr, rg, rb) = pal_np.sample_rgb((t_norm * 0.60 + v_refl * 0.25).clamp(0.0, 1.0));
                                                        let alpha = (fade * fade * 0x6c as f32).round() as u32;
                                                        if alpha < 4 {
                                                            break;
                                                        }
                                                        window.paint_quad(gpui::fill(
                                                            Bounds {
                                                                origin: point(px(x), px(ry)),
                                                                size: gpui::size(px(bar_w), px(seg_h)),
                                                            },
                                                            pack_rgba(rr, rg, rb, alpha),
                                                        ));
                                                    }
                                                }
                                            },
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                })
                        })
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .gap_4()
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(0.0))
                                        .flex()
                                        .items_center()
                                        .gap_4()
                                        .child(
                                            div()
                                                .id("np-cover-btn")
                                                .relative()
                                                .w(px(84.0))
                                                .h(px(84.0))
                                                .flex_shrink_0()
                                                .rounded_xl()
                                                .overflow_hidden()
                                                .border_1()
                                                .border_color(rgba(0xffffff1c))
                                                .cursor_pointer()
                                                .on_hover(cx.listener(|this, hovered: &bool, _, cx| {
                                                    if this.np_cover_hovered != *hovered {
                                                        this.np_cover_hovered = *hovered;
                                                        cx.notify();
                                                    }
                                                }))
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_play();
                                                    cx.notify();
                                                }))
                                                .child(match thumb_path {
                                                    Some(p) => img(p)
                                                        .size_full()
                                                        .rounded_xl()
                                                        .object_fit(ObjectFit::Cover)
                                                        .into_any_element(),
                                                    None => div()
                                                        .size_full()
                                                        .rounded_xl()
                                                        .bg(t.bg_surface)
                                                        .into_any_element(),
                                                })
                                                .when(cover_hovered, |el| {
                                                    el.child(
                                                        div()
                                                            .absolute()
                                                            .inset_0()
                                                            .bg(rgba(0x07070e78))
                                                            .flex()
                                                            .items_center()
                                                            .justify_center()
                                                            .child(
                                                                div()
                                                                    .w(px(38.0))
                                                                    .h(px(38.0))
                                                                    .rounded_full()
                                                                    .bg(linear_gradient(
                                                                        135.0,
                                                                        linear_color_stop(rgba(0xf03098ee), 0.0),
                                                                        linear_color_stop(rgba(0x9040c0ee), 1.0),
                                                                    ))
                                                                    .border_1()
                                                                    .border_color(rgba(0xffffff44))
                                                                    .flex()
                                                                    .items_center()
                                                                    .justify_center()
                                                                    .child(icon(
                                                                        if is_playing_now {
                                                                            "icons/pause.svg"
                                                                        } else {
                                                                            "icons/play.svg"
                                                                        },
                                                                        18.0,
                                                                        rgb(0xffffff).into(),
                                                                    )),
                                                            ),
                                                    )
                                                }),
                                        )
                                        .child(
                                            div()
                                                .id("np-play-pause-btn")
                                                .cursor_pointer()
                                                .w(px(44.0))
                                                .h(px(44.0))
                                                .flex_shrink_0()
                                                .rounded_full()
                                                .bg(linear_gradient(
                                                    135.0,
                                                    linear_color_stop(rgba(0xf03098ee), 0.0),
                                                    linear_color_stop(rgba(0x9040c0ee), 1.0),
                                                ))
                                                .border_1()
                                                .border_color(rgba(0xffffff33))
                                                .hover(|s| s.border_color(rgba(0xffffff66)))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.toggle_play();
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    if is_playing_now {
                                                        "icons/pause.svg"
                                                    } else {
                                                        "icons/play.svg"
                                                    },
                                                    20.0,
                                                    rgb(0xffffff).into(),
                                                )),
                                        )
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .flex()
                                                .flex_col()
                                                .gap_1()
                                                .child(
                                                    div()
                                                        .text_xl()
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.text)
                                                        .truncate()
                                                        .child(track.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .text_color(t.text_muted)
                                                        .truncate()
                                                        .child(track.artist.clone()),
                                                ),
                                        ),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .flex_shrink_0()
                                        .child(self.download_button(false,t,cx))
                                        .child(
                                            div()
                                                .id("np-add-pl")
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .px_3()
                                                .py_2()
                                                .rounded_xl()
                                                .bg(t.bg_card)
                                                .border_1()
                                                .border_color(t.border)
                                                .hover(|s| {
                                                    s.bg(t.bg_card_hover).border_color(t.accent_rose)
                                                })
                                                .text_sm()
                                                .text_color(t.text_muted)
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.add_to_playlist_track = Some(tr_pl.clone());
                                                    cx.notify();
                                                }))
                                                .child(icon("icons/plus.svg", 14.0, t.text_muted))
                                                .child("Playlist"),
                                        )
                                        .child(
                                            div()
                                                .id("np-like")
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .px_3()
                                                .py_2()
                                                .rounded_xl()
                                                .bg(if is_liked {
                                                    t.accent_rose_soft
                                                } else {
                                                    t.bg_card
                                                })
                                                .border_1()
                                                .border_color(if is_liked {
                                                    t.accent_rose
                                                } else {
                                                    t.border
                                                })
                                                .text_sm()
                                                .text_color(if is_liked {
                                                    t.accent_rose
                                                } else {
                                                    t.text_muted
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    this.toggle_like(&tr_like);
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    if is_liked {
                                                        "icons/heart-filled.svg"
                                                    } else {
                                                        "icons/heart.svg"
                                                    },
                                                    15.0,
                                                    if is_liked {
                                                        t.accent_rose
                                                    } else {
                                                        t.text_muted
                                                    },
                                                ))
                                                .child(if is_liked {
                                                    self.tr("Disukai", "Liked")
                                                } else {
                                                    self.tr("Suka", "Like")
                                                }),
                                        ),
                                ),
                        )
                        .child({
                            let is_cur_lyrics = self.lyrics_key == track.track_key;
                            let tr_retry = track.clone();
                            let tr_reset = track.clone();
                            let tr_save_key = track.track_key.clone();
                            let key_for_editor = track.track_key.clone();
                            let source_label = if is_cur_lyrics {
                                self.lyrics_data
                                    .as_ref()
                                    .map(|l| l.source.clone())
                                    .unwrap_or_default()
                            } else {
                                String::new()
                            };
                            let is_custom_saved = source_label == "Tersimpan";
                            let editing_this = self.editing_lyrics;
                            let draft_for_render = self.lyrics_draft.clone();
                            let cursor_on = (std::time::SystemTime::now()
                                .duration_since(std::time::UNIX_EPOCH)
                                .map(|d| d.as_millis())
                                .unwrap_or(0)
                                / 530)
                                % 2
                                == 0;

                            div()
                                .w_full()
                                .flex_shrink_0()
                                .mt_1()
                                .mb_6()
                                .p_5()
                                .rounded_2xl()
                                .bg(t.bg_surface)
                                .border_1()
                                .border_color(if editing_this {
                                    t.accent_teal
                                } else {
                                    t.border
                                })
                                .flex()
                                .flex_col()
                                .gap_3()
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .justify_between()
                                        .gap_2()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.text)
                                                        .child("Lyric"),
                                                )
                                                .when(!source_label.is_empty(), |el| {
                                                    el.child(
                                                        div()
                                                            .px_2()
                                                            .py_0p5()
                                                            .rounded_full()
                                                            .bg(if is_custom_saved {
                                                                t.accent_teal_soft
                                                            } else {
                                                                t.bg_card
                                                            })
                                                            .border_1()
                                                            .border_color(if is_custom_saved {
                                                                t.accent_teal
                                                            } else {
                                                                t.border
                                                            })
                                                            .text_xs()
                                                            .text_color(if is_custom_saved {
                                                                t.accent_teal
                                                            } else {
                                                                t.text_dim
                                                            })
                                                            .child(source_label),
                                                    )
                                                }),
                                        )
                                        .child(if editing_this {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .id("np-lyrics-save")
                                                        .cursor_pointer()
                                                        .px_3()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(t.accent_teal_soft)
                                                        .border_1()
                                                        .border_color(t.accent_teal)
                                                        .text_xs()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.accent_teal)
                                                        .hover(|s| {
                                                            s.bg(t.accent_teal)
                                                                .text_color(t.bg_root)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.save_lyrics_edit(&tr_save_key);
                                                                window.focus(&this.root_focus, cx);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(self.tr("Simpan", "Save")),
                                                )
                                                .when(is_custom_saved, |el| {
                                                    el.child(
                                                        div()
                                                            .id("np-lyrics-reset")
                                                            .cursor_pointer()
                                                            .px_2p5()
                                                            .py_1()
                                                            .rounded_full()
                                                            .bg(t.bg_card)
                                                            .border_1()
                                                            .border_color(t.border)
                                                            .text_xs()
                                                            .text_color(t.text_muted)
                                                            .hover(|s| {
                                                                s.bg(t.bg_card_hover)
                                                                    .text_color(t.accent_rose)
                                                            })
                                                            .on_click(cx.listener(
                                                                move |this, _, window, cx| {
                                                                    this.reset_lyrics_to_auto(
                                                                        &tr_reset,
                                                                    );
                                                                    window.focus(
                                                                        &this.root_focus,
                                                                        cx,
                                                                    );
                                                                    cx.notify();
                                                                },
                                                            ))
                                                            .child(self.tr(
                                                                "Reset ke Auto",
                                                                "Reset to Auto",
                                                            )),
                                                    )
                                                })
                                                .child(
                                                    div()
                                                        .id("np-lyrics-cancel")
                                                        .cursor_pointer()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_xs()
                                                        .text_color(t.text_muted)
                                                        .hover(|s| {
                                                            s.bg(t.bg_card_hover).text_color(t.text)
                                                        })
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                this.editing_lyrics = false;
                                                                this.lyrics_draft.clear();
                                                                window.focus(&this.root_focus, cx);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(self.tr("Batal", "Cancel")),
                                                )
                                        } else {
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_2()
                                                .child(
                                                    div()
                                                        .id("np-lyrics-edit")
                                                        .cursor_pointer()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_xs()
                                                        .text_color(t.text_muted)
                                                        .hover(|s| {
                                                            s.bg(t.bg_card_hover).text_color(t.text)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, window, cx| {
                                                                this.show_lyrics = true;
                                                                let current_text = if this
                                                                    .lyrics_key
                                                                    == key_for_editor
                                                                {
                                                                    this.lyrics_data
                                                                        .as_ref()
                                                                        .map(|l| {
                                                                            lyric_edits::editor_text(l,&this.guide.latin,this.guide.original)
                                                                        })
                                                                        .unwrap_or_default()
                                                                } else {
                                                                    String::new()
                                                                };
                                                                this.guide.cancel();
                                                                this.guide.ai=false;
                                                                this.lyrics_draft = current_text;
                                                                this.lyrics_cursor =
                                                                    this.lyrics_draft.len();
                                                                this.editing_lyrics = true;
                                                                window.focus(
                                                                    &this.lyrics_edit_focus,
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(self.tr("Edit", "Edit")),
                                                )
                                                .child(
                                                    div()
                                                        .id("np-lyrics-refresh")
                                                        .cursor_pointer()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_xs()
                                                        .text_color(t.text_muted)
                                                        .hover(|s| {
                                                            s.bg(t.bg_card_hover).text_color(t.text)
                                                        })
                                                        .on_click(cx.listener(
                                                            move |this, _, _, cx| {
                                                                this.show_lyrics = true;
                                                                this.fetch_lyrics_for(&tr_retry);
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(if is_cur_lyrics {
                                                            self.tr("Muat ulang", "Reload")
                                                        } else {
                                                            self.tr("Muat lirik", "Load lyrics")
                                                        }),
                                                )
                                                .child(
                                                    div()
                                                        .id("np-lyrics-toggle")
                                                        .cursor_pointer()
                                                        .px_2p5()
                                                        .py_1()
                                                        .rounded_full()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_xs()
                                                        .text_color(t.text_muted)
                                                        .hover(|s| {
                                                            s.bg(t.bg_card_hover).text_color(t.text)
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.toggle_guide();
                                                            cx.notify();
                                                        }))
                                                        .child(if self.show_lyrics {
                                                            self.tr("Sembunyikan", "Hide")
                                                        } else {
                                                            self.tr("Tampilkan", "Show")
                                                        }),
                                                )
                                        }),
                                )
                                .when(self.show_lyrics && !editing_this, |el|el.child(self.guide_controls(t,cx)))
                                .when(self.show_lyrics, |el| {
                                    if editing_this {
                                        let key_for_save = track.track_key.clone();
                                        let lb_store = self.lyrics_editor_bounds.clone();
                                        let lb_down_base = self.lyrics_editor_bounds.clone();
                                        #[cfg(target_os = "windows")]
                                        let mono_font = "Consolas";
                                        #[cfg(not(target_os = "windows"))]
                                        let mono_font = "monospace";
                                        // Rasio lebar karakter monospace (Consolas: 1126/2048 ≈ 0.5498)
                                        let char_w = 15.0_f32 * 0.5498;
                                        let cursor_pos = Self::clamp_char_boundary(
                                            &draft_for_render,
                                            self.lyrics_cursor,
                                        );
                                        let line_ranges = Self::line_byte_ranges(&draft_for_render);
                                        let mut lines_col = div()
                                            .relative()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .w_full()
                                            .child(
                                                canvas(
                                                    move |bounds, _, _| {
                                                        if let Ok(mut g) = lb_store.lock() {
                                                            *g = Some(bounds);
                                                        }
                                                    },
                                                    |_, _, _, _| {},
                                                )
                                                .absolute()
                                                .inset_0(),
                                            );
                                        let sel_range = self.lyrics_selection_range();
                                        for (line_idx, &(l_start, l_end)) in
                                            line_ranges.iter().enumerate()
                                        {
                                            let line_str = &draft_for_render[l_start..l_end];
                                            let has_cursor =
                                                cursor_pos >= l_start && cursor_pos <= l_end;
                                            let lb_click = lb_down_base.clone();

                                            let mut row = div()
                                                .id(SharedString::from(format!(
                                                    "np-ly-line-{}",
                                                    line_idx
                                                )))
                                                .w_full()
                                                .min_h(px(24.0))
                                                .flex()
                                                .flex_row()
                                                .items_center()
                                                .font_family(mono_font)
                                                .text_size(px(15.0))
                                                .line_height(px(24.0))
                                                .text_color(t.text)
                                                .cursor_text()
                                                .on_mouse_down(
                                                    MouseButton::Left,
                                                    cx.listener(
                                                        move |this,
                                                              ev: &MouseDownEvent,
                                                              window,
                                                              cx| {
                                                            cx.stop_propagation();
                                                            let ranges = Self::line_byte_ranges(
                                                                &this.lyrics_draft,
                                                            );
                                                            if let Some(&(st, en)) =
                                                                ranges.get(line_idx)
                                                            {
                                                                let target = if let Ok(g) =
                                                                    lb_click.lock()
                                                                {
                                                                    if let Some(b) = *g {
                                                                        let rel_x = (f32::from(
                                                                            ev.position.x,
                                                                        ) - f32::from(
                                                                            b.origin.x,
                                                                        ))
                                                                        .max(0.0);
                                                                        let col = (rel_x / char_w)
                                                                            .round()
                                                                            as usize;
                                                                        let slice = &this
                                                                            .lyrics_draft[st..en];
                                                                        slice
                                                                            .char_indices()
                                                                            .nth(col)
                                                                            .map(|(off, _)| {
                                                                                st + off
                                                                            })
                                                                            .unwrap_or(en)
                                                                    } else {
                                                                        en
                                                                    }
                                                                } else {
                                                                    en
                                                                };
                                                                let clamped =
                                                                    Self::clamp_char_boundary(
                                                                        &this.lyrics_draft,
                                                                        target,
                                                                    );
                                                                this.lyrics_cursor = clamped;
                                                                this.lyrics_sel_anchor =
                                                                    Some(clamped);
                                                                this.lyrics_selecting = true;
                                                            }
                                                            window.focus(
                                                                &this.lyrics_edit_focus,
                                                                cx,
                                                            );
                                                            cx.notify();
                                                        },
                                                    ),
                                                );

                                            // Kumpulkan titik potong (0, len, seleksi, kursor)
                                            let mut pts = vec![0usize, line_str.len()];
                                            if let Some((ss, se)) = sel_range {
                                                if se > l_start && ss < l_end {
                                                    let s_rel = ss
                                                        .saturating_sub(l_start)
                                                        .min(line_str.len());
                                                    let e_rel = se
                                                        .saturating_sub(l_start)
                                                        .min(line_str.len());
                                                    pts.push(s_rel);
                                                    pts.push(e_rel);
                                                }
                                            }
                                            if has_cursor {
                                                pts.push(
                                                    (cursor_pos - l_start).min(line_str.len()),
                                                );
                                            }
                                            pts.sort_unstable();
                                            pts.dedup();

                                            let line_sel_bg = sel_range
                                                .map(|(ss, se)| ss < l_end && se > l_start)
                                                .unwrap_or(false);
                                            if line_str.is_empty() {
                                                if has_cursor {
                                                    row = row.child(
                                                        div()
                                                            .w(px(2.0))
                                                            .h(px(18.0))
                                                            .flex_shrink_0()
                                                            .bg(if cursor_on {
                                                                t.accent_teal
                                                            } else {
                                                                rgba(0x00000000)
                                                            }),
                                                    );
                                                }
                                                let blank_sel = sel_range
                                                    .map(|(ss, se)| ss <= l_start && se > l_start)
                                                    .unwrap_or(false);
                                                row = row.child(
                                                    div()
                                                        .h(px(16.0))
                                                        .w(if blank_sel {
                                                            px(12.0)
                                                        } else {
                                                            px(1.0)
                                                        })
                                                        .when(blank_sel, |el| {
                                                            el.bg(t.accent_teal_soft)
                                                        }),
                                                );
                                            } else {
                                                let caret_rel = if has_cursor {
                                                    Some((cursor_pos - l_start).min(line_str.len()))
                                                } else {
                                                    None
                                                };
                                                for win in pts.windows(2) {
                                                    let (a, b) = (win[0], win[1]);
                                                    if caret_rel == Some(a) {
                                                        row = row.child(
                                                            div()
                                                                .w(px(2.0))
                                                                .h(px(18.0))
                                                                .flex_shrink_0()
                                                                .bg(if cursor_on {
                                                                    t.accent_teal
                                                                } else {
                                                                    rgba(0x00000000)
                                                                }),
                                                        );
                                                    }
                                                    if b > a {
                                                        let seg = &line_str[a..b];
                                                        let seg_abs_s = l_start + a;
                                                        let seg_abs_e = l_start + b;
                                                        let is_sel = line_sel_bg
                                                            && sel_range
                                                                .map(|(ss, se)| {
                                                                    seg_abs_s >= ss
                                                                        && seg_abs_e <= se
                                                                })
                                                                .unwrap_or(false);
                                                        if is_sel {
                                                            row = row.child(
                                                                div()
                                                                    .bg(t.accent_teal_soft)
                                                                    .text_color(t.text)
                                                                    .child(seg.to_string()),
                                                            );
                                                        } else {
                                                            row = row.child(seg.to_string());
                                                        }
                                                    }
                                                }
                                                if caret_rel == Some(line_str.len()) {
                                                    row = row.child(
                                                        div()
                                                            .w(px(2.0))
                                                            .h(px(18.0))
                                                            .flex_shrink_0()
                                                            .bg(if cursor_on {
                                                                t.accent_teal
                                                            } else {
                                                                rgba(0x00000000)
                                                            }),
                                                    );
                                                }
                                            }
                                            lines_col = lines_col.child(row);
                                        }

                                        el.child(
                                            div().text_xs().text_color(t.text_dim).child(self.tr(
                                                "Klik di huruf mana saja untuk pindah kursor • Panah gerak kursor • Ctrl+V tempel • Ctrl+S simpan • Esc batal",
                                                "Click anywhere to move cursor • Arrows move cursor • Ctrl+V paste • Ctrl+S save • Esc cancel",
                                            )),
                                        )
                                        .child(
                                            // Wrapper menangkap scroll wheel agar halaman luar tidak ikut ter-scroll
                                            div()
                                                .w_full()
                                                .on_scroll_wheel(|_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .child(
                                                    div()
                                                        .id("np-lyrics-editor")
                                                        .track_focus(&self.lyrics_edit_focus)
                                                        .w_full()
                                                        .min_h(px(220.0))
                                                        .max_h(px(460.0))
                                                        .p_4()
                                                        .rounded_xl()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border_strong)
                                                        .overflow_y_scroll()
                                                        .cursor_text()
                                                        .on_click(cx.listener(
                                                            |this, _, window, cx| {
                                                                window.focus(
                                                                    &this.lyrics_edit_focus,
                                                                    cx,
                                                                );
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .on_key_down(cx.listener(
                                                            move |this,
                                                                  ev: &KeyDownEvent,
                                                                  window,
                                                                  cx| {
                                                                let key =
                                                                    ev.keystroke.key.as_str();
                                                                let ctrl = ev
                                                                    .keystroke
                                                                    .modifiers
                                                                    .control
                                                                    || ev
                                                                        .keystroke
                                                                        .modifiers
                                                                        .platform;
                                                                let shift =
                                                                    ev.keystroke.modifiers.shift;
                                                                if ctrl
                                                                    && key.eq_ignore_ascii_case("s")
                                                                {
                                                                    this.save_lyrics_edit(
                                                                        &key_for_save,
                                                                    );
                                                                    window.focus(
                                                                        &this.root_focus,
                                                                        cx,
                                                                    );
                                                                } else if ctrl
                                                                    && key.eq_ignore_ascii_case("a")
                                                                {
                                                                    this.lyrics_sel_anchor =
                                                                        Some(0);
                                                                    this.lyrics_cursor =
                                                                        this.lyrics_draft.len();
                                                                } else if ctrl
                                                                    && key.eq_ignore_ascii_case("v")
                                                                {
                                                                    if let Some(item) =
                                                                        cx.read_from_clipboard()
                                                                    {
                                                                        if let Some(text) =
                                                                            item.text()
                                                                        {
                                                                            let cleaned = text
                                                                                .replace(
                                                                                    "\r\n", "\n",
                                                                                )
                                                                                .replace('\r', "\n");
                                                                            this.lyrics_delete_selection();
                                                                            let pos =
                                                                                Self::clamp_char_boundary(
                                                                                    &this
                                                                                        .lyrics_draft,
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                            this.lyrics_draft
                                                                                .insert_str(
                                                                                    pos, &cleaned,
                                                                                );
                                                                            this.lyrics_cursor =
                                                                                pos + cleaned.len();
                                                                        }
                                                                    }
                                                                } else if ctrl
                                                                    && key.eq_ignore_ascii_case("c")
                                                                {
                                                                    let to_copy = if let Some((
                                                                        ss,
                                                                        se,
                                                                    )) =
                                                                        this.lyrics_selection_range()
                                                                    {
                                                                        this.lyrics_draft[ss..se]
                                                                            .to_string()
                                                                    } else {
                                                                        this.lyrics_draft.clone()
                                                                    };
                                                                    if !to_copy.is_empty() {
                                                                        cx.write_to_clipboard(
                                                                            gpui::ClipboardItem::new_string(
                                                                                to_copy,
                                                                            ),
                                                                        );
                                                                    }
                                                                } else if ctrl
                                                                    && key.eq_ignore_ascii_case("x")
                                                                {
                                                                    if let Some((ss, se)) =
                                                                        this.lyrics_selection_range()
                                                                    {
                                                                        let cut = this
                                                                            .lyrics_draft[ss..se]
                                                                            .to_string();
                                                                        cx.write_to_clipboard(
                                                                            gpui::ClipboardItem::new_string(
                                                                                cut,
                                                                            ),
                                                                        );
                                                                        this.lyrics_draft
                                                                            .drain(ss..se);
                                                                        this.lyrics_cursor = ss;
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    } else if !this
                                                                        .lyrics_draft
                                                                        .is_empty()
                                                                    {
                                                                        cx.write_to_clipboard(
                                                                            gpui::ClipboardItem::new_string(
                                                                                this.lyrics_draft
                                                                                    .clone(),
                                                                            ),
                                                                        );
                                                                        this.lyrics_draft.clear();
                                                                        this.lyrics_cursor = 0;
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                } else if ctrl && key == "backspace"
                                                                {
                                                                    this.lyrics_draft.clear();
                                                                    this.lyrics_cursor = 0;
                                                                    this.lyrics_sel_anchor = None;
                                                                } else if key == "left" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    this.lyrics_cursor =
                                                                        Self::prev_char_boundary(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                } else if key == "right" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    this.lyrics_cursor =
                                                                        Self::next_char_boundary(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                } else if key == "up" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    this.lyrics_cursor =
                                                                        Self::cursor_move_vertical(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                            -1,
                                                                        );
                                                                } else if key == "down" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    this.lyrics_cursor =
                                                                        Self::cursor_move_vertical(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                            1,
                                                                        );
                                                                } else if key == "home" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    let (st, _) =
                                                                        Self::cursor_line_bounds(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                    this.lyrics_cursor = st;
                                                                } else if key == "end" {
                                                                    if shift {
                                                                        if this
                                                                            .lyrics_sel_anchor
                                                                            .is_none()
                                                                        {
                                                                            this.lyrics_sel_anchor =
                                                                                Some(
                                                                                    this.lyrics_cursor,
                                                                                );
                                                                        }
                                                                    } else {
                                                                        this.lyrics_sel_anchor =
                                                                            None;
                                                                    }
                                                                    let (_, en) =
                                                                        Self::cursor_line_bounds(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                    this.lyrics_cursor = en;
                                                                } else if key == "enter" {
                                                                    this.lyrics_delete_selection();
                                                                    let pos =
                                                                        Self::clamp_char_boundary(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                    this.lyrics_draft
                                                                        .insert(pos, '\n');
                                                                    this.lyrics_cursor = pos + 1;
                                                                } else if key == "backspace" {
                                                                    if !this
                                                                        .lyrics_delete_selection()
                                                                    {
                                                                        let pos =
                                                                            Self::clamp_char_boundary(
                                                                                &this.lyrics_draft,
                                                                                this.lyrics_cursor,
                                                                            );
                                                                        if pos > 0 {
                                                                            let prev =
                                                                                Self::prev_char_boundary(
                                                                                    &this
                                                                                        .lyrics_draft,
                                                                                    pos,
                                                                                );
                                                                            this.lyrics_draft
                                                                                .drain(prev..pos);
                                                                            this.lyrics_cursor =
                                                                                prev;
                                                                        }
                                                                    }
                                                                } else if key == "delete" {
                                                                    if !this
                                                                        .lyrics_delete_selection()
                                                                    {
                                                                        let pos =
                                                                            Self::clamp_char_boundary(
                                                                                &this.lyrics_draft,
                                                                                this.lyrics_cursor,
                                                                            );
                                                                        if pos
                                                                            < this
                                                                                .lyrics_draft
                                                                                .len()
                                                                        {
                                                                            let next =
                                                                                Self::next_char_boundary(
                                                                                    &this
                                                                                        .lyrics_draft,
                                                                                    pos,
                                                                                );
                                                                            this.lyrics_draft
                                                                                .drain(pos..next);
                                                                        }
                                                                    }
                                                                } else if key == "space"
                                                                    && !ctrl
                                                                    && !ev.keystroke.modifiers.alt
                                                                {
                                                                    this.lyrics_delete_selection();
                                                                    let pos =
                                                                        Self::clamp_char_boundary(
                                                                            &this.lyrics_draft,
                                                                            this.lyrics_cursor,
                                                                        );
                                                                    this.lyrics_draft
                                                                        .insert(pos, ' ');
                                                                    this.lyrics_cursor = pos + 1;
                                                                } else if key == "escape" {
                                                                    this.editing_lyrics = false;
                                                                    this.lyrics_draft.clear();
                                                                    this.lyrics_cursor = 0;
                                                                    this.lyrics_sel_anchor = None;
                                                                    this.lyrics_selecting = false;
                                                                    window.focus(
                                                                        &this.root_focus,
                                                                        cx,
                                                                    );
                                                                } else if let Some(ch) =
                                                                    ev.keystroke.key_char.as_deref()
                                                                {
                                                                    if !ctrl
                                                                        && !ev
                                                                            .keystroke
                                                                            .modifiers
                                                                            .alt
                                                                    {
                                                                        this.lyrics_delete_selection();
                                                                        let pos =
                                                                            Self::clamp_char_boundary(
                                                                                &this.lyrics_draft,
                                                                                this.lyrics_cursor,
                                                                            );
                                                                        this.lyrics_draft
                                                                            .insert_str(pos, ch);
                                                                        this.lyrics_cursor =
                                                                            pos + ch.len();
                                                                    }
                                                                }
                                                                cx.notify();
                                                            },
                                                        ))
                                                        .child(lines_col),
                                                ),
                                        )
                                    } else if !is_cur_lyrics {
                                        el.child(
                                            div()
                                                .py_4()
                                                .text_sm()
                                                .text_color(t.text_dim)
                                                .child(self.tr(
                                                    "Klik \"Muat lirik\" untuk mencari lirik Romaji / alfabet lagu ini, atau \"Edit\" untuk menempel lirik sendiri.",
                                                    "Click \"Load lyrics\" to fetch Romaji / alphabet lyrics for this track, or \"Edit\" to paste your own.",
                                                )),
                                        )
                                    } else if self.lyrics_loading {
                                        el.child(
                                            div()
                                                .py_4()
                                                .text_sm()
                                                .text_color(t.text_muted)
                                                .child(self.tr(
                                                    "Mencari lirik Romaji / alfabet...",
                                                    "Searching Romaji / alphabet lyrics...",
                                                )),
                                        )
                                    } else if self.lyrics_data.is_some() {
                                        el.child(self.guide_list(false, t, cx))
                                    } else {
                                        el.child(
                                            div()
                                                .py_4()
                                                .text_sm()
                                                .text_color(t.text_dim)
                                                .child(self.tr(
                                                    "Lirik Romaji / alfabet belum tersedia untuk lagu ini. Klik \"Edit\" untuk menambahkan lirik sendiri.",
                                                    "Romaji / alphabet lyrics are not available for this track yet. Click \"Edit\" to add your own.",
                                                )),
                                        )
                                    }
                                })
                        }),
                )
                .child(
                    div()
                        .w(px(360.0))
                        .h_full()
                        .flex_shrink_0()
                        .p_4()
                        .rounded_2xl()
                        .bg(t.bg_surface)
                        .border_1()
                        .border_color(t.border)
                        .overflow_hidden()
                        .flex()
                        .flex_col()
                        .gap_3()
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(
                                    div()
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.text)
                                        .child(format!("{} ({})", self.tr("BERIKUTNYA", "UP NEXT"), self.queue.len())),
                                )
                                .child(
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .when(
                                            self.queue.len() > 1
                                                || (self.queue_index.is_none()
                                                    && !self.queue.is_empty()),
                                            |el| {
                                                el.child(
                                                    div()
                                                        .id("np-q-clear")
                                                        .cursor_pointer()
                                                        .flex()
                                                        .items_center()
                                                        .gap_1()
                                                        .px_2()
                                                        .py_1()
                                                        .rounded_full()
                                                        .text_xs()
                                                        .bg(t.bg_card)
                                                        .border_1()
                                                        .border_color(t.border)
                                                        .text_color(t.text_muted)
                                                        .hover(|s| {
                                                            s.bg(rgba(0xf0309822))
                                                                .border_color(rgba(0xf0309866))
                                                                .text_color(t.accent_rose)
                                                        })
                                                        .on_click(cx.listener(|this, _, _, cx| {
                                                            this.clear_queue_except_current();
                                                            cx.notify();
                                                        }))
                                                        .child(self.tr("Bersihkan", "Clear")),
                                                )
                                            },
                                        )
                                        .child(
                                            div()
                                                .id("np-autoplay")
                                                .cursor_pointer()
                                                .flex()
                                                .items_center()
                                                .gap_1p5()
                                                .px_2p5()
                                                .py_1()
                                                .rounded_full()
                                                .text_xs()
                                                .bg(if self.autoplay {
                                                    t.accent_teal_soft
                                                } else {
                                                    t.bg_card
                                                })
                                                .border_1()
                                                .border_color(if self.autoplay {
                                                    t.accent_teal
                                                } else {
                                                    t.border
                                                })
                                                .text_color(if self.autoplay {
                                                    t.accent_teal
                                                } else {
                                                    t.text_dim
                                                })
                                                .on_click(cx.listener(|this, _, _, cx| {
                                                    this.autoplay = !this.autoplay;
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    "icons/infinity.svg",
                                                    13.0,
                                                    if self.autoplay {
                                                        t.accent_teal
                                                    } else {
                                                        t.text_dim
                                                    },
                                                ))
                                                .child("Auto"),
                                        ),
                                ),
                        )
                        .child(
                            div()
                                .id("np-queue-scroll")
                                .flex_1()
                                .min_h(px(0.0))
                                .overflow_y_scroll()
                                .track_scroll(&self.np_queue_scroll)
                                .flex()
                                .flex_col()
                                .gap_1p5()
                                .children(self.queue.iter().enumerate().map(|(i, q)| {
                                    let active = Some(i) == self.queue_index;
                                    let is_liked = self.liked_keys.contains(&q.track_key);
                                    let is_dragging = self.queue_drag_from == Some(i);
                                    let is_drop_above = self.queue_drag_from.is_some_and(|f| f > i)
                                        && self.queue_drag_over == Some(i);
                                    let is_drop_below = self.queue_drag_from.is_some_and(|f| f < i)
                                        && self.queue_drag_over == Some(i);
                                    let tr_pl = q.clone();
                                    let tr_like = q.clone();
                                    let q_thumb =
                                        self.thumbs.get_or_fetch(&q.thumbnail, self.thumb_cb());
                                    div()
                                        .id(SharedString::from(format!("npq-{}", i)))
                                        .cursor_pointer()
                                        .p_2()
                                        .rounded_xl()
                                        .bg(if active {
                                            t.accent_rose_soft
                                        } else {
                                            rgba(0x00000000)
                                        })
                                        .when(is_dragging, |el| {
                                            el.opacity(0.6)
                                                .border_1()
                                                .border_color(t.accent_teal)
                                        })
                                        .when(is_drop_above, |el| {
                                            el.border_t_2().border_color(t.accent_teal)
                                        })
                                        .when(is_drop_below, |el| {
                                            el.border_b_2().border_color(t.accent_teal)
                                        })
                                        .hover(|s| s.bg(t.bg_card_hover))
                                        .flex()
                                        .items_center()
                                        .gap_2()
                                        .on_mouse_down(
                                            MouseButton::Left,
                                            cx.listener(move |this, _, _, cx| {
                                                this.queue_drag_from = Some(i);
                                                this.queue_drag_over = Some(i);
                                                cx.notify();
                                            }),
                                        )
                                        .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                            if this.queue_drag_from.is_some()
                                                && this.queue_drag_over != Some(i)
                                            {
                                                this.queue_drag_over = Some(i);
                                                cx.notify();
                                            }
                                        }))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            if let (Some(f), Some(to)) = (
                                                this.queue_drag_from.take(),
                                                this.queue_drag_over.take(),
                                            ) {
                                                if f != to {
                                                    this.reorder_queue(f, to);
                                                    cx.notify();
                                                    return;
                                                }
                                            }
                                            this.queue_index = Some(i);
                                            let tr = this.queue[i].clone();
                                            this.start_play_track(tr);
                                            cx.notify();
                                        }))
                                        .child(
                                            div()
                                                .w(px(12.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .text_color(t.text_dim)
                                                .cursor_grab()
                                                .child("⋮⋮"),
                                        )
                                        .child(match q_thumb {
                                            Some(p) => img(p)
                                                .w(px(38.0))
                                                .h(px(38.0))
                                                .flex_shrink_0()
                                                .rounded_lg()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element(),
                                            None => div()
                                                .w(px(38.0))
                                                .h(px(38.0))
                                                .flex_shrink_0()
                                                .rounded_lg()
                                                .bg(t.bg_card)
                                                .into_any_element(),
                                        })
                                        .child(
                                            div()
                                                .flex_1()
                                                .min_w(px(0.0))
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .truncate()
                                                        .text_color(if active {
                                                            t.accent_rose
                                                        } else {
                                                            t.text
                                                        })
                                                        .child(q.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .truncate()
                                                        .text_color(t.text_dim)
                                                        .child(q.artist.clone()),
                                                ),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("npq-pl-{}", i)))
                                                .flex_shrink_0()
                                                .p_1p5()
                                                .rounded_lg()
                                                .hover(|s| s.bg(t.bg_card_hover))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.add_to_playlist_track = Some(tr_pl.clone());
                                                    cx.notify();
                                                }))
                                                .child(icon("icons/plus.svg", 14.0, t.text_dim)),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("npq-like-{}", i)))
                                                .flex_shrink_0()
                                                .p_1p5()
                                                .rounded_lg()
                                                .hover(|s| s.bg(t.bg_card_hover))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.toggle_like(&tr_like);
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    if is_liked {
                                                        "icons/heart-filled.svg"
                                                    } else {
                                                        "icons/heart.svg"
                                                    },
                                                    15.0,
                                                    if is_liked { t.accent_rose } else { t.text_dim },
                                                )),
                                        )
                                        .child(
                                            div()
                                                .id(SharedString::from(format!("npq-rm-{}", i)))
                                                .cursor_pointer()
                                                .flex_shrink_0()
                                                .w(px(24.0))
                                                .h(px(24.0))
                                                .rounded_lg()
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .hover(|s| s.bg(rgba(0xf0309826)))
                                                .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                                    cx.stop_propagation();
                                                })
                                                .on_click(cx.listener(move |this, _, _, cx| {
                                                    cx.stop_propagation();
                                                    this.remove_from_queue(i);
                                                    cx.notify();
                                                }))
                                                .child(icon(
                                                    "icons/close.svg",
                                                    12.0,
                                                    if active {
                                                        t.accent_rose
                                                    } else {
                                                        t.text_dim
                                                    },
                                                )),
                                        )
                                })),
                        ),
                ),
        )
    }

    fn render_queue_drawer(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = crate::theme::palette_by_id(&self.theme_id);
        let bloom_a = crate::theme::rgb_with_alpha(pal.c2, 0x26);
        div()
            .w(px(296.0))
            .flex_shrink_0()
            .my_3()
            .mr_3()
            .rounded_3xl()
            .overflow_hidden()
            .border_1()
            .border_color(t.border_strong)
            .bg(if self.lite_mode {
                t.bg_sidebar
            } else {
                t.bg_surface
            })
            .shadow(vec![BoxShadow {
                color: bloom_a.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(28.0),
                spread_radius: px(-4.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .p_4()
            .gap_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(t.text)
                            .child(format!(
                                "{} ({})",
                                self.tr("ANTREAN", "QUEUE"),
                                self.queue.len()
                            )),
                    )
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_1p5()
                            .child(
                                div()
                                    .id("side-q-autoplay")
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .gap_1p5()
                                    .px_2()
                                    .py_1()
                                    .rounded_full()
                                    .text_xs()
                                    .bg(if self.autoplay {
                                        t.accent_teal_soft
                                    } else {
                                        t.bg_card
                                    })
                                    .border_1()
                                    .border_color(if self.autoplay {
                                        t.accent_teal
                                    } else {
                                        t.border
                                    })
                                    .text_color(if self.autoplay {
                                        t.accent_teal
                                    } else {
                                        t.text_dim
                                    })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.autoplay = !this.autoplay;
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        "icons/infinity.svg",
                                        12.0,
                                        if self.autoplay {
                                            t.accent_teal
                                        } else {
                                            t.text_dim
                                        },
                                    ))
                                    .child("Auto"),
                            )
                            .when(
                                self.queue.len() > 1
                                    || (self.queue_index.is_none() && !self.queue.is_empty()),
                                |el| {
                                    el.child(
                                        div()
                                            .id("side-q-clear")
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1()
                                            .px_2()
                                            .py_1()
                                            .rounded_full()
                                            .text_xs()
                                            .bg(t.bg_card)
                                            .border_1()
                                            .border_color(t.border)
                                            .text_color(t.text_muted)
                                            .hover(|s| {
                                                s.bg(rgba(0xf0309822))
                                                    .border_color(rgba(0xf0309866))
                                                    .text_color(t.accent_rose)
                                            })
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.clear_queue_except_current();
                                                cx.notify();
                                            }))
                                            .child(self.tr("Bersihkan", "Clear")),
                                    )
                                },
                            )
                            .child(
                                div()
                                    .id("side-q-close")
                                    .cursor_pointer()
                                    .w(px(24.0))
                                    .h(px(24.0))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.queue_open = false;
                                        cx.notify();
                                    }))
                                    .child("X"),
                            ),
                    ),
            )
            .child(if self.queue.is_empty() {
                div()
                    .flex_1()
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_xs()
                    .text_color(t.text_dim)
                    .child(self.tr(
                        "Belum ada lagu di antrean.",
                        "No tracks in queue yet.",
                    ))
                    .into_any_element()
            } else {
                div()
                    .id("side-queue-scroll")
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_y_scroll()
                    .track_scroll(&self.side_queue_scroll)
                    .flex()
                    .flex_col()
                    .gap_1p5()
                    .children(self.queue.iter().enumerate().map(|(i, q)| {
                        let active = Some(i) == self.queue_index;
                        let is_dragging = self.queue_drag_from == Some(i);
                        let is_drop_above = self.queue_drag_from.is_some_and(|f| f > i)
                            && self.queue_drag_over == Some(i);
                        let is_drop_below = self.queue_drag_from.is_some_and(|f| f < i)
                            && self.queue_drag_over == Some(i);
                        let q_thumb = self.thumbs.get_or_fetch(&q.thumbnail, self.thumb_cb());
                        div()
                            .id(SharedString::from(format!("sideq-{}", i)))
                            .cursor_pointer()
                            .p_2()
                            .rounded_xl()
                            .bg(if active {
                                t.accent_rose_soft
                            } else {
                                rgba(0x00000000)
                            })
                            .border_1()
                            .border_color(if active {
                                rgba(0xf0309855)
                            } else {
                                rgba(0x00000000)
                            })
                            .when(is_dragging, |el| {
                                el.opacity(0.6).border_color(t.accent_teal)
                            })
                            .when(is_drop_above, |el| {
                                el.border_t_2().border_color(t.accent_teal)
                            })
                            .when(is_drop_below, |el| {
                                el.border_b_2().border_color(t.accent_teal)
                            })
                            .hover(|s| s.bg(t.bg_card_hover))
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    this.queue_drag_from = Some(i);
                                    this.queue_drag_over = Some(i);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_move(cx.listener(move |this, _, _, cx| {
                                if this.queue_drag_from.is_some()
                                    && this.queue_drag_over != Some(i)
                                {
                                    this.queue_drag_over = Some(i);
                                    cx.notify();
                                }
                            }))
                            .on_click(cx.listener(move |this, _, _, cx| {
                                if let (Some(f), Some(to)) = (
                                    this.queue_drag_from.take(),
                                    this.queue_drag_over.take(),
                                ) {
                                    if f != to {
                                        this.reorder_queue(f, to);
                                        cx.notify();
                                        return;
                                    }
                                }
                                this.queue_index = Some(i);
                                this.save_queue_state();
                                let tr = this.queue[i].clone();
                                this.start_play_track(tr);
                                cx.notify();
                            }))
                            .child(
                                div()
                                    .w(px(12.0))
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .cursor_grab()
                                    .child("⋮⋮"),
                            )
                            .child(match q_thumb {
                                Some(p) => img(p)
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .flex_shrink_0()
                                    .rounded_lg()
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .w(px(36.0))
                                    .h(px(36.0))
                                    .flex_shrink_0()
                                    .rounded_lg()
                                    .bg(t.bg_card)
                                    .into_any_element(),
                            })
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .overflow_hidden()
                                    .flex()
                                    .flex_col()
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(if active {
                                                t.accent_rose
                                            } else {
                                                t.text
                                            })
                                            .child(q.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .truncate()
                                            .text_color(t.text_dim)
                                            .child(q.artist.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id(SharedString::from(format!("sideq-rm-{}", i)))
                                    .cursor_pointer()
                                    .flex_shrink_0()
                                    .w(px(22.0))
                                    .h(px(22.0))
                                    .rounded_md()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .hover(|s| s.bg(rgba(0xf0309826)))
                                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                        cx.stop_propagation();
                                    })
                                    .on_click(cx.listener(move |this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.remove_from_queue(i);
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        "icons/close.svg",
                                        11.0,
                                        if active {
                                            t.accent_rose
                                        } else {
                                            t.text_dim
                                        },
                                    )),
                            )
                    }))
                    .into_any_element()
            })
    }

    fn render_playerbar(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let cur = self.current_track().cloned();
        let dur = if self.current_dur > 0.0 {
            self.current_dur
        } else {
            cur.as_ref().map(|c| c.duration_sec as f64).unwrap_or(0.0)
        };
        let pct = if dur > 0.0 {
            (self.current_sec / dur).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let vol_pct = if self.is_muted {
            0.0
        } else {
            self.volume.clamp(0.0, 1.0)
        };
        let is_liked = cur
            .as_ref()
            .map(|c| self.liked_keys.contains(&c.track_key))
            .unwrap_or(false);

        div()
            .h(px(78.0))
            .flex_shrink_0()
            .mx_3()
            .mb_2()
            .px_5()
            .rounded_2xl()
            .bg(t.bg_player)
            .border_1()
            .border_color(t.border_strong)
            .flex()
            .items_center()
            .justify_between()
            .gap_4()
            .child(
                div()
                    .w(px(290.0))
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("pb-track-info")
                            .flex_1()
                            .min_w(px(0.0))
                            .flex()
                            .items_center()
                            .gap_3()
                            .cursor_pointer()
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.current_track().is_some() {
                                    if this.active_view == ActiveView::NowPlaying {
                                        this.go_back();
                                    } else {
                                        this.navigate_to(ActiveView::NowPlaying);
                                    }
                                    cx.notify();
                                }
                            }))
                            .child(match cur.as_ref() {
                                Some(tr) => {
                                    let tp = self.thumbs.get_or_fetch(&tr.thumbnail, self.thumb_cb());
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap_3()
                                        .overflow_hidden()
                                        .child(match tp {
                                            Some(p) => img(p)
                                                .w(px(48.0))
                                                .h(px(48.0))
                                                .rounded_xl()
                                                .object_fit(ObjectFit::Cover)
                                                .into_any_element(),
                                            None => div()
                                                .w(px(48.0))
                                                .h(px(48.0))
                                                .rounded_xl()
                                                .bg(t.bg_card)
                                                .into_any_element(),
                                        })
                                        .child(
                                            div()
                                                .overflow_hidden()
                                                .flex()
                                                .flex_col()
                                                .child(
                                                    div()
                                                        .text_sm()
                                                        .truncate()
                                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                                        .text_color(t.text)
                                                        .child(tr.title.clone()),
                                                )
                                                .child(
                                                    div()
                                                        .text_xs()
                                                        .truncate()
                                                        .text_color(t.text_muted)
                                                        .child(tr.artist.clone()),
                                                ),
                                        )
                                        .into_any_element()
                                }
                                None => div()
                                    .flex()
                                    .items_center()
                                    .gap_3()
                                    .child(
                                        div()
                                            .w(px(44.0))
                                            .h(px(44.0))
                                            .rounded_xl()
                                            .bg(t.bg_card)
                                            .border_1()
                                            .border_color(t.border)
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .child(icon("icons/music.svg", 16.0, t.text_dim)),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_dim)
                                            .child("Pilih lagu untuk mulai memutar audio."),
                                    )
                                    .into_any_element(),
                            }),
                    )
                    .when_some(cur.clone(), |el, _| {
                        let t_sec = self.splash_start.elapsed().as_secs_f32();
                        let active = self.is_playing && !self.is_loading_audio;
                        let pal_mini = crate::theme::palette_by_id(&self.theme_id);
                        let bar_colors = pal_mini
                            .bar_5_colors_u32()
                            .map(|c| crate::theme::rgb_with_alpha(c, 0xff));
                        el.child(
                            div()
                                .h(px(22.0))
                                .px_1()
                                .flex_shrink_0()
                                .flex()
                                .items_end()
                                .gap(px(2.5))
                                .children((0..5).map(|i| {
                                    let h = if active {
                                        let phase = t_sec * 4.5 + i as f32 * 1.15;
                                        let wave = (phase.sin() * 0.5 + 0.5)
                                            * (0.65 + 0.35 * (t_sec * 2.2 + i as f32 * 0.8).cos());
                                        5.0 + wave * 15.0
                                    } else {
                                        4.0 + (i % 2) as f32 * 2.0
                                    };
                                    div()
                                        .w(px(3.0))
                                        .h(px(h))
                                        .rounded_full()
                                        .bg(if active {
                                            bar_colors[i]
                                        } else {
                                            rgba(0xffffff30)
                                        })
                                })),
                        )
                    })
                    .when_some(cur.clone(), |el, tr_like| {
                        let tr_pl = tr_like.clone();
                        el.child(
                            div()
                                .id("pb-add-pl")
                                .cursor_pointer()
                                .p_2()
                                .rounded_lg()
                                .hover(|s| s.bg(t.bg_card_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.add_to_playlist_track = Some(tr_pl.clone());
                                    cx.notify();
                                }))
                                .child(icon("icons/plus.svg", 16.0, t.text_muted)),
                        )
                        .child(
                            div()
                                .id("pb-like")
                                .cursor_pointer()
                                .p_2()
                                .rounded_lg()
                                .hover(|s| s.bg(t.bg_card_hover))
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    this.toggle_like(&tr_like);
                                    cx.notify();
                                }))
                                .child(icon(
                                    if is_liked {
                                        "icons/heart-filled.svg"
                                    } else {
                                        "icons/heart.svg"
                                    },
                                    16.0,
                                    if is_liked {
                                        t.accent_rose
                                    } else {
                                        t.text_muted
                                    },
                                )),
                        )
                    }),
            )
            // Kontrol tengah
            .child(
                div()
                    .flex_1()
                    .max_w(px(560.0))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_4()
                            .child(
                                div()
                                    .id("pb-shuffle")
                                    .cursor_pointer()
                                    .p_1p5()
                                    .rounded_lg()
                                    .bg(if self.shuffle {
                                        t.accent_teal_soft
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.shuffle = !this.shuffle;
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        "icons/shuffle.svg",
                                        15.0,
                                        if self.shuffle {
                                            t.accent_teal
                                        } else {
                                            t.text_muted
                                        },
                                    )),
                            )
                            .child(
                                div()
                                    .id("pb-prev")
                                    .cursor_pointer()
                                    .p_1p5()
                                    .rounded_lg()
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_prev();
                                        cx.notify();
                                    }))
                                    .child(icon("icons/prev.svg", 16.0, rgba(0xd4d4d8ff))),
                            )
                            .child(
                                div()
                                    .id("pb-play")
                                    .cursor_pointer()
                                    .w(px(40.0))
                                    .h(px(40.0))
                                    .rounded_full()
                                    .bg(linear_gradient(
                                        135.0,
                                        linear_color_stop(t.accent_rose, 0.0),
                                        linear_color_stop(t.accent_amber, 1.0),
                                    ))
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.toggle_play();
                                        cx.notify();
                                    }))
                                    .child(if self.is_loading_audio {
                                        div()
                                            .text_xs()
                                            .text_color(rgb(0xffffff))
                                            .child("…")
                                            .into_any_element()
                                    } else {
                                        icon(
                                            if self.is_playing {
                                                "icons/pause.svg"
                                            } else {
                                                "icons/play.svg"
                                            },
                                            16.0,
                                            rgba(0xffffffff),
                                        )
                                        .into_any_element()
                                    }),
                            )
                            .child(
                                div()
                                    .id("pb-next")
                                    .cursor_pointer()
                                    .p_1p5()
                                    .rounded_lg()
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.handle_next();
                                        cx.notify();
                                    }))
                                    .child(icon("icons/next.svg", 16.0, rgba(0xd4d4d8ff))),
                            )
                            .child(
                                div()
                                    .id("pb-repeat")
                                    .cursor_pointer()
                                    .relative()
                                    .p_1p5()
                                    .rounded_lg()
                                    .bg(if self.repeat != RepeatMode::Off {
                                        t.accent_teal_soft
                                    } else {
                                        rgba(0x00000000)
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.repeat = match this.repeat {
                                            RepeatMode::Off => RepeatMode::All,
                                            RepeatMode::All => RepeatMode::One,
                                            RepeatMode::One => RepeatMode::Off,
                                        };
                                        cx.notify();
                                    }))
                                    .child(icon(
                                        "icons/repeat.svg",
                                        15.0,
                                        if self.repeat != RepeatMode::Off {
                                            t.accent_teal
                                        } else {
                                            t.text_muted
                                        },
                                    ))
                                    .when(self.repeat == RepeatMode::One, |el| {
                                        el.child(
                                            div()
                                                .absolute()
                                                .top(px(-2.0))
                                                .right(px(-2.0))
                                                .w(px(12.0))
                                                .h(px(12.0))
                                                .rounded_full()
                                                .bg(t.accent_teal)
                                                .text_color(rgb(0x000000))
                                                .flex()
                                                .items_center()
                                                .justify_center()
                                                .text_xs()
                                                .child("1"),
                                        )
                                    }),
                            ),
                    )
                    // Progress bar gradient (rose -> amber -> teal) + thumb putih ring rose
                    .child(
                        div()
                            .w_full()
                            .flex()
                            .items_center()
                            .gap_2p5()
                            .text_xs()
                            .text_color(t.text_dim)
                            .child(
                                div()
                                    .w(px(36.0))
                                    .flex()
                                    .justify_end()
                                    .child(format_time(self.current_sec)),
                            )
                            .child({
                                let sb_store = self.seek_bounds.clone();
                                let sb_down = self.seek_bounds.clone();
                                div()
                                    .id("pb-seek-bar")
                                    .cursor_pointer()
                                    .relative()
                                    .flex_1()
                                    .h(px(18.0))
                                    .flex()
                                    .items_center()
                                    .child(
                                        canvas(
                                            move |bounds, _, _| {
                                                if let Ok(mut g) = sb_store.lock() {
                                                    *g = Some(bounds);
                                                }
                                            },
                                            |_, _, _, _| {},
                                        )
                                        .absolute()
                                        .inset_0(),
                                    )
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                            if dur > 0.0 {
                                                if let Ok(g) = sb_down.lock() {
                                                    if let Some(b) = *g {
                                                        let w = f32::from(b.size.width).max(1.0);
                                                        let x = f32::from(ev.position.x)
                                                            - f32::from(b.origin.x);
                                                        let ratio = (x / w).clamp(0.0, 1.0) as f64;
                                                        let next_sec = ratio * dur;
                                                        this.dragging_seek = true;
                                                        this.current_sec = next_sec;
                                                        this.last_sec_int = next_sec.floor() as i64;
                                                        this.audio.seek(next_sec);
                                                        cx.notify();
                                                    }
                                                }
                                            }
                                        }),
                                    )
                                    .child(
                                        div()
                                            .w_full()
                                            .h(px(5.0))
                                            .rounded_full()
                                            .bg(rgba(0xffffff22))
                                            .overflow_hidden()
                                            .child(
                                                div()
                                                    .h_full()
                                                    .w(relative(pct as f32))
                                                    .bg(linear_gradient(
                                                        90.0,
                                                        linear_color_stop(t.accent_rose, 0.0),
                                                        linear_color_stop(t.accent_teal, 1.0),
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .absolute()
                                            .left(relative((pct as f32).clamp(0.0, 0.975)))
                                            .w(px(if self.dragging_seek { 13.0 } else { 11.0 }))
                                            .h(px(if self.dragging_seek { 13.0 } else { 11.0 }))
                                            .rounded_full()
                                            .bg(rgb(0xffffff))
                                            .border_2()
                                            .border_color(if self.dragging_seek {
                                                t.accent_teal
                                            } else {
                                                t.accent_rose
                                            }),
                                    )
                            })
                            .child(div().w(px(36.0)).child(format_time(dur))),
                    ),
            )
            // Kontrol kanan: Mute + Slider volume teal kontinu + thumb putih ring rose + Antrean
            .child(
                div()
                    .w(px(220.0))
                    .flex()
                    .items_center()
                    .justify_end()
                    .gap_2p5()
                    .child(
                        div()
                            .id("pb-mute")
                            .cursor_pointer()
                            .p_1p5()
                            .rounded_lg()
                            .hover(|s| s.bg(t.bg_card_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.is_muted = !this.is_muted;
                                this.audio
                                    .set_volume(if this.is_muted { 0.0 } else { this.volume });
                                this.save_volume_state();
                                cx.notify();
                            }))
                            .child(icon(
                                if self.is_muted || self.volume <= 0.01 {
                                    "icons/volume-mute.svg"
                                } else {
                                    "icons/volume.svg"
                                },
                                16.0,
                                if self.is_muted || self.volume <= 0.01 {
                                    t.accent_rose
                                } else {
                                    t.text_muted
                                },
                            )),
                    )
                    .child({
                        let vb_store = self.vol_bounds.clone();
                        let vb_down = self.vol_bounds.clone();
                        div()
                            .id("pb-vol-bar")
                            .cursor_pointer()
                            .relative()
                            .w(px(100.0))
                            .h(px(20.0))
                            .flex()
                            .items_center()
                            .child(
                                canvas(
                                    move |bounds, _, _| {
                                        if let Ok(mut g) = vb_store.lock() {
                                            *g = Some(bounds);
                                        }
                                    },
                                    |_, _, _, _| {},
                                )
                                .absolute()
                                .inset_0(),
                            )
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                                    if let Ok(g) = vb_down.lock() {
                                        if let Some(b) = *g {
                                            let w = f32::from(b.size.width).max(1.0);
                                            let x = f32::from(ev.position.x)
                                                - f32::from(b.origin.x);
                                            let level = (x / w).clamp(0.0, 1.0);
                                            this.dragging_vol = true;
                                            this.volume = level;
                                            this.is_muted = false;
                                            this.audio.set_volume(level);
                                            this.save_volume_state();
                                            cx.notify();
                                        }
                                    }
                                }),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(5.0))
                                    .rounded_full()
                                    .bg(rgba(0xffffff22))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(vol_pct))
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(t.accent_amber, 0.0),
                                                linear_color_stop(t.accent_teal, 1.0),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .left(relative((vol_pct * 0.89).clamp(0.0, 0.89)))
                                    .w(px(if self.dragging_vol { 13.0 } else { 11.0 }))
                                    .h(px(if self.dragging_vol { 13.0 } else { 11.0 }))
                                    .rounded_full()
                                    .bg(rgb(0xffffff))
                                    .border_2()
                                    .border_color(if self.dragging_vol {
                                        t.accent_teal
                                    } else {
                                        t.accent_rose
                                    }),
                            )
                    })
                    .child(
                        div()
                            .id("pb-queue")
                            .cursor_pointer()
                            .p_2()
                            .rounded_lg()
                            .border_1()
                            .border_color(if self.queue_open {
                                t.accent_rose
                            } else {
                                rgba(0x00000000)
                            })
                            .bg(if self.queue_open {
                                t.accent_rose_soft
                            } else {
                                rgba(0x00000000)
                            })
                            .hover(|s| s.bg(t.bg_card_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.queue_open = !this.queue_open;
                                cx.notify();
                            }))
                            .child(icon(
                                "icons/queue.svg",
                                16.0,
                                if self.queue_open {
                                    t.accent_rose
                                } else {
                                    t.text_muted
                                },
                            )),
                    ),
            )
    }
    fn render_spatial_now_playing_panel(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let pal = crate::theme::palette_by_id(&self.theme_id);
        let cur = self.current_track().cloned();
        let fallback_spot = if cur.is_none() {
            self.home_data.as_ref().and_then(|hd| {
                hd.shelves.first().and_then(|s| {
                    s.items
                        .iter()
                        .find(|it| it.kind == "track" && it.video_id.is_some())
                        .map(|it| (it.title.clone(), it.subtitle.clone(), it.thumbnail.clone()))
                })
            })
        } else {
            None
        };
        let (title, artist, thumb_url) = if let Some(c) = &cur {
            (c.title.clone(), c.artist.clone(), c.thumbnail.clone())
        } else if let Some(sp) = fallback_spot {
            sp
        } else {
            (
                self.tr("Belum ada lagu", "No track playing").to_string(),
                self.tr("Pilih lagu dari Bento Grid", "Pick a song from the Bento Grid").to_string(),
                String::new(),
            )
        };
        let thumb_path = if !thumb_url.is_empty() {
            self.thumbs.get_or_fetch(&thumb_url, self.thumb_cb())
        } else {
            None
        };
        let is_liked = cur
            .as_ref()
            .map(|c| self.liked_keys.contains(&c.track_key))
            .unwrap_or(false);
        let is_playing_now = self.is_playing && cur.is_some();
        let spec = self.audio.spectrum(is_playing_now);
        let bar_count = 28usize;

        let border_glow = crate::theme::rgb_with_alpha(pal.c1, 0x80);
        let bloom_a = crate::theme::rgb_with_alpha(pal.c1, 0x2a);
        let bloom_b = crate::theme::rgb_with_alpha(pal.c3, 0x22);

        div()
            .w(px(296.0))
            .flex_shrink_0()
            .my_3()
            .mr_3()
            .p_4()
            .rounded_3xl()
            .overflow_hidden()
            .bg(linear_gradient(
                155.0,
                linear_color_stop(crate::theme::tint_dark(pal.c1, 0x101324, 0.22, 0xf2), 0.0),
                linear_color_stop(crate::theme::tint_dark(pal.c3, 0x0b0e1c, 0.16, 0xf5), 1.0),
            ))
            .border_1()
            .border_color(border_glow)
            .shadow(vec![BoxShadow {
                color: bloom_a.into(),
                offset: point(px(0.0), px(4.0)),
                blur_radius: px(28.0),
                spread_radius: px(-4.0),
                inset: false,
            }])
            .flex()
            .flex_col()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_between()
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .w(px(7.0))
                                            .h(px(7.0))
                                            .rounded_full()
                                            .bg(if is_playing_now { t.accent_rose } else { t.accent_teal }),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.text)
                                            .child("Spatial Now Playing"),
                                    ),
                            ),
                    )
                    .child(
                        div()
                            .id("spatial-cover")
                            .cursor_pointer()
                            .w_full()
                            .h(px(214.0))
                            .rounded_2xl()
                            .overflow_hidden()
                            .bg(t.bg_card)
                            .border_1()
                            .border_color(crate::theme::rgb_with_alpha(pal.c3, 0x55))
                            .shadow(vec![BoxShadow {
                                color: bloom_b.into(),
                                offset: point(px(0.0), px(8.0)),
                                blur_radius: px(24.0),
                                spread_radius: px(-4.0),
                                inset: false,
                            }])
                            .on_click(cx.listener(|this, _, _, cx| {
                                if this.current_track().is_some() {
                                    this.navigate_to(ActiveView::NowPlaying);
                                    cx.notify();
                                }
                            }))
                            .child(match thumb_path {
                                Some(p) => img(p)
                                    .size_full()
                                    .rounded(px(15.0))
                                    .object_fit(ObjectFit::Cover)
                                    .into_any_element(),
                                None => div()
                                    .size_full()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .child(icon("icons/music.svg", 40.0, t.text_dim))
                                    .into_any_element(),
                            }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_1()
                            .child({
                                let visual_w: f32 = title
                                    .chars()
                                    .map(|c| {
                                        if ('\u{2e80}'..='\u{9fff}').contains(&c)
                                            || ('\u{ac00}'..='\u{d7af}').contains(&c)
                                            || ('\u{f900}'..='\u{ffef}').contains(&c)
                                        {
                                            14.0
                                        } else if matches!(
                                            c,
                                            'i' | 'l' | 'I' | '!' | '|' | '.' | ',' | ':' | ';'
                                                | '\'' | ' ' | '-' | '(' | ')'
                                        ) {
                                            4.8
                                        } else if c.is_ascii_uppercase()
                                            || matches!(c, 'm' | 'w' | 'M' | 'W')
                                        {
                                            9.5
                                        } else {
                                            7.8
                                        }
                                    })
                                    .sum();
                                let slot_w = visual_w.ceil();
                                let avail_w = 260.0_f32;
                                let gap_px = 38.0_f32;
                                let is_long = (slot_w - avail_w) > 4.0;
                                let animate_marquee = is_long && !self.lite_mode;
                                if animate_marquee {
                                    let period = (slot_w + gap_px).max(100.0);
                                    let speed_px_per_sec = 34.0_f32;
                                    let scroll_offset = -(self.splash_start.elapsed().as_secs_f32()
                                        * speed_px_per_sec)
                                        .rem_euclid(period);
                                    let title_dup = title.clone();
                                    div()
                                        .w_full()
                                        .min_w(px(0.0))
                                        .overflow_hidden()
                                        .flex()
                                        .items_center()
                                        .child(
                                            div()
                                                .ml(px(scroll_offset))
                                                .flex_shrink_0()
                                                .flex()
                                                .items_center()
                                                .child(
                                                    div()
                                                        .min_w(px(slot_w))
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .text_sm()
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.text)
                                                        .child(title),
                                                )
                                                .child(
                                                    div()
                                                        .w(px(gap_px))
                                                        .flex_shrink_0(),
                                                )
                                                .child(
                                                    div()
                                                        .min_w(px(slot_w))
                                                        .flex_shrink_0()
                                                        .whitespace_nowrap()
                                                        .text_sm()
                                                        .font_weight(gpui::FontWeight::BOLD)
                                                        .text_color(t.text)
                                                        .child(title_dup),
                                                ),
                                        )
                                        .into_any_element()
                                } else {
                                    div()
                                        .w_full()
                                        .text_sm()
                                        .font_weight(gpui::FontWeight::BOLD)
                                        .text_color(t.text)
                                        .truncate()
                                        .child(title)
                                        .into_any_element()
                                }
                            })
                            .child(
                                div()
                                    .w_full()
                                    .text_xs()
                                    .text_color(t.text_muted)
                                    .truncate()
                                    .child(artist),
                            )
                            .child(
                                div()
                                    .mt_0p5()
                                    .px_2p5()
                                    .py_0p5()
                                    .rounded_full()
                                    .bg(rgba(0xffffff0f))
                                    .border_1()
                                    .border_color(t.border)
                                    .text_xs()
                                    .text_color(t.accent_teal)
                                    .child(if self.ytm_synced {
                                        "SPATIAL • YT MUSIC SYNC"
                                    } else {
                                        "SPATIAL AUDIO • BENTO"
                                    }),
                            ),
                    )
                    .child(
                        // Glowing waveform spectrum visualizer (60 FPS)
                        div()
                            .w_full()
                            .h(px(46.0))
                            .px_1()
                            .flex()
                            .items_center()
                            .justify_between()
                            .gap(px(2.5))
                            .children((0..bar_count).map(|i| {
                                let frac = i as f32 / (bar_count.saturating_sub(1).max(1) as f32);
                                let bin_idx = ((frac * (spec.len().saturating_sub(1) as f32)).round() as usize)
                                    .min(spec.len().saturating_sub(1));
                                let raw = spec.get(bin_idx).copied().unwrap_or(0.0).clamp(0.0, 1.0);
                                let center_bias = 1.0 - ((frac - 0.5).abs() * 1.4).min(0.65);
                                let h_px = if is_playing_now {
                                    (4.0 + raw * 38.0 * center_bias).clamp(4.0, 42.0)
                                } else {
                                    let idle_wave = ((self.splash_start.elapsed().as_secs_f32() * 1.8
                                        + i as f32 * 0.42)
                                        .sin()
                                        * 0.5
                                        + 0.5)
                                        * 7.0;
                                    4.0 + idle_wave * center_bias
                                };
                                let (r, g, b) = pal.sample_rgb(frac);
                                let rgb_bar = ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff);
                                div()
                                    .w(px(3.5))
                                    .h(px(h_px))
                                    .rounded_full()
                                    .bg(crate::theme::rgb_with_alpha(
                                        rgb_bar,
                                        if is_playing_now { 0xee } else { 0x77 },
                                    ))
                            })),
                    )
                    .child(
                        // Interactive read-only synced lyrics bento card (click line to seek)
                        div()
                            .w_full()
                            .flex_1()
                            .min_h(px(110.0))
                            .p_3()
                            .rounded_2xl()
                            .bg(linear_gradient(
                                135.0,
                                linear_color_stop(crate::theme::rgb_with_alpha(pal.c1, 0x20), 0.0),
                                linear_color_stop(crate::theme::rgb_with_alpha(pal.c3, 0x16), 1.0),
                            ))
                            .border_1()
                            .border_color(crate::theme::rgb_with_alpha(pal.c2, 0x66))
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .overflow_hidden()
                            .child(
                                div()
                                    .flex_shrink_0()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.accent_teal)
                                            .child(if self.lyrics_data.as_ref().is_some_and(|d|d.synced) && !self.guide.sync_off {
                                                self.tr("Lirik Tersinkron","Synced Lyrics")
                                            }else{self.tr("Lirik","Lyrics")}),
                                    )
                                    .child(div().id("mini-lyrics-toggle").cursor_pointer().px_2().py_1().rounded_full().bg(t.accent_rose_soft)
                                        .text_xs().text_color(t.text).hover(|s|s.bg(t.bg_card_hover))
                                        .on_click(cx.listener(|this,_,_,cx|{this.toggle_guide();cx.notify()}))
                                        .child(if self.show_lyrics{self.tr("Sembunyikan","Hide")}else{self.tr("Tampilkan","Show")})),
                            )
                            .when(self.show_lyrics,|el|if self.lyrics_data.is_some(){
                                el.child(self.guide_list(true,t,cx))
                            }else{
                                el.child(div().text_xs().text_color(t.text_dim).child(if self.lyrics_loading{"..."}else{self.tr("Lirik belum tersedia","Lyrics unavailable")}))
                            }),

                    ),
            )
            .child(
                // Quick controls row
                div()
                    .pt_2()
                    .border_t_1()
                    .border_color(t.border)
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(self.download_button(true,t,cx))
                            .child(
                                div()
                                    .id("spatial-add-pl")
                                    .cursor_pointer()
                                    .p_2()
                                    .rounded_xl()
                                    .bg(rgba(0xffffff0a))
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(tr) = this.current_track().cloned() {
                                            this.add_to_playlist_track = Some(tr);
                                            cx.notify();
                                        }
                                    }))
                                    .child(icon("icons/plus.svg", 15.0, t.text_muted)),
                            )
                            .child(
                                div()
                                    .id("spatial-like")
                                    .cursor_pointer()
                                    .p_2()
                                    .rounded_xl()
                                    .bg(if is_liked {
                                        t.accent_rose_soft
                                    } else {
                                        rgba(0xffffff0a)
                                    })
                                    .hover(|s| s.bg(t.bg_card_hover))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        if let Some(tr) = this.current_track().cloned() {
                                            this.toggle_like(&tr);
                                            cx.notify();
                                        }
                                    }))
                                    .child(icon(
                                        if is_liked {
                                            "icons/heart-filled.svg"
                                        } else {
                                            "icons/heart.svg"
                                        },
                                        15.0,
                                        if is_liked { t.accent_rose } else { t.text_muted },
                                    )),
                            ),
                    )
                    .child(
                        div()
                            .id("spatial-open-np")
                            .cursor_pointer()
                            .px_3()
                            .py_1p5()
                            .rounded_xl()
                            .bg(t.accent_rose_soft)
                            .border_1()
                            .border_color(crate::theme::rgb_with_alpha(pal.c1, 0x77))
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text)
                            .hover(|s| s.bg(t.bg_card_hover))
                            .on_click(cx.listener(|this, _, _, cx| {
                                    if !this.show_lyrics{this.toggle_guide();}
                                if this.current_track().is_some() {
                                    this.navigate_to(ActiveView::NowPlaying);
                                    cx.notify();
                                }
                            }))
                            .child(self.tr("Lirik", "Lyrics")),
                    ),
            )
    }
}

impl Render for MvtApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.window_active
            .store(window.is_window_active(), Ordering::Relaxed);
        let pal = crate::theme::palette_by_id(&self.theme_id);
        let t = if self.lite_mode {
            Theme::lite_with_palette_mode(pal, self.dark_mode)
        } else {
            Theme::normal_with_palette_mode(pal, self.dark_mode)
        };

        let main_content = match self.active_view.clone() {
            ActiveView::Home => self
                .render_home(t, f32::from(window.viewport_size().width), cx)
                .into_any_element(),
            ActiveView::NowPlaying => self.render_now_playing(t, cx).into_any_element(),
            ActiveView::Settings => self.render_settings(t, cx).into_any_element(),
            ActiveView::Search => {
                let mut col = div().flex().flex_col().gap_3().pb_8();
                col = col.child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.text)
                        .child(format!(
                            "{} ({})",
                            self.tr("Hasil Pencarian", "Search Results"),
                            self.search_yt.len() + self.search_sp.len()
                        )),
                );
                if self.search_loading {
                    col = col.child(
                        div()
                            .py_10()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child(self.tr("Mencari lagu...", "Searching tracks...")),
                    );
                } else {
                    for (i, tr) in self.search_yt.iter().enumerate() {
                        col = col.child(self.render_track_row(
                            i,
                            tr.clone(),
                            vec![tr.clone()],
                            t,
                            cx,
                        ));
                    }
                    for (i, tr) in self.search_sp.iter().enumerate() {
                        col = col.child(self.render_track_row(
                            i,
                            tr.clone(),
                            vec![tr.clone()],
                            t,
                            cx,
                        ));
                    }
                }
                col.into_any_element()
            }
            ActiveView::Likes => {
                let list = self.likes.clone();
                let mut col = div().flex().flex_col().gap_2().pb_8();
                col = col.child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.text)
                        .child(format!("Lagu Disukai ({})", list.len())),
                );
                for (i, tr) in list.iter().enumerate() {
                    col = col.child(self.render_track_row(i, tr.clone(), list.clone(), t, cx));
                }
                col.into_any_element()
            }
            ActiveView::Offline => {
                let mut col=div().flex().flex_col().gap_2().pb_8()
                    .child(div().text_lg().font_weight(gpui::FontWeight::BOLD).text_color(t.text).child(format!("Offline ({})",self.offline.len())));
                if self.offline.is_empty(){
                    col=col.child(div().text_sm().text_color(t.text_dim).child(self.tr("Putar lagu dan klik Unduh di Sedang Diputar.","Play a track and click Download in Now Playing.")));
                }
                for (i,tr) in self.offline.iter().enumerate(){
                    col=col.child(self.render_track_row(i,tr.clone(),Vec::new(),t,cx));
                }
                col.into_any_element()
            }
            ActiveView::History => {
                let list = self.history.clone();
                let mut col = div().flex().flex_col().gap_2().pb_8();
                col = col.child(
                    div()
                        .text_lg()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(t.text)
                        .child(format!("Riwayat Pemutaran ({})", list.len())),
                );
                for (i, tr) in list.iter().enumerate() {
                    col = col.child(self.render_track_row(i, tr.clone(), list.clone(), t, cx));
                }
                col.into_any_element()
            }
            ActiveView::Playlist(pl_id) => {
                let list = self.playlist_tracks.clone();
                let pl_name = self
                    .playlists
                    .iter()
                    .find(|p| p.id == pl_id)
                    .map(|p| p.name.clone())
                    .unwrap_or_else(|| "Playlist".to_string());
                let mut col = div().flex().flex_col().gap_2().pb_8();
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .gap_3()
                        .mb_1()
                        .child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text)
                                .child(if self.lang == "en" {
                                    if list.len() == 1 {
                                        format!("{} (1 song)", pl_name)
                                    } else {
                                        format!("{} ({} songs)", pl_name, list.len())
                                    }
                                } else {
                                    format!("{} ({} lagu)", pl_name, list.len())
                                }),
                        )
                        .child({
                            let pl_name_btn = pl_name.clone();
                            div()
                                .flex()
                                .items_center()
                                .gap_2()
                                .child(
                                    div()
                                        .id(SharedString::from(format!("pl-header-rename-{}", pl_id)))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_xl()
                                        .border_1()
                                        .border_color(t.border_strong)
                                        .bg(t.bg_card)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(move |this, _, window, cx| {
                                            this.rename_playlist_id = Some(pl_id);
                                            this.new_pl_name = pl_name_btn.clone();
                                            this.show_create_playlist = true;
                                            window.focus(&this.new_pl_focus, cx);
                                            cx.notify();
                                        }))
                                        .child(if self.lang == "en" {
                                            "Rename"
                                        } else {
                                            "Ubah Nama"
                                        }),
                                )
                                .child(
                                    div()
                                        .id(SharedString::from(format!("pl-header-del-{}", pl_id)))
                                        .cursor_pointer()
                                        .flex()
                                        .items_center()
                                        .gap_1p5()
                                        .px_3()
                                        .py_1p5()
                                        .rounded_xl()
                                        .border_1()
                                        .border_color(t.accent_rose)
                                        .bg(t.accent_rose_soft)
                                        .text_xs()
                                        .font_weight(gpui::FontWeight::SEMIBOLD)
                                        .text_color(t.text)
                                        .hover(|s| s.opacity(0.88))
                                        .on_click(cx.listener(move |this, _, _, cx| {
                                            this.delete_playlist(pl_id);
                                            cx.notify();
                                        }))
                                        .child(icon("icons/close.svg", 12.0, t.accent_rose))
                                        .child(if self.lang == "en" {
                                            "Delete Playlist"
                                        } else {
                                            "Hapus Playlist"
                                        }),
                                )
                        }),
                );
                if list.is_empty() {
                    col = col.child(
                        div()
                            .mt_2()
                            .p_4()
                            .rounded_xl()
                            .border_1()
                            .border_color(t.border)
                            .bg(t.bg_card)
                            .text_xs()
                            .text_color(t.text_muted)
                            .child(if self.lang == "en" {
                                "This playlist is empty. Add songs with the + button."
                            } else {
                                "Playlist ini masih kosong. Tambahkan lagu dengan tombol +."
                            }),
                    );
                } else {
                    for (i, tr) in list.iter().enumerate() {
                        col = col.child(self.render_track_row(i, tr.clone(), list.clone(), t, cx));
                    }
                }
                col.into_any_element()
            }
            ActiveView::YtmBrowse => {
                let list = self.ytm_browse_tracks.clone();
                let mut col = div().flex().flex_col().gap_2().pb_8();
                col = col.child(
                    div()
                        .flex()
                        .items_center()
                        .gap_3()
                        .child(
                            div()
                                .id("ytmb-back")
                                .cursor_pointer()
                                .px_3()
                                .py_1()
                                .rounded_xl()
                                .bg(t.bg_card)
                                .text_xs()
                                .text_color(t.text)
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.active_view = ActiveView::Home;
                                    cx.notify();
                                }))
                                .child("← Beranda"),
                        )
                        .child(
                            div()
                                .text_lg()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(t.text)
                                .child(self.ytm_browse_title.clone()),
                        ),
                );
                if self.ytm_browse_loading {
                    col = col.child(
                        div()
                            .py_10()
                            .text_sm()
                            .text_color(t.text_muted)
                            .child("Mengambil daftar lagu dari YouTube Music..."),
                    );
                } else {
                    for (i, tr) in list.iter().enumerate() {
                        col = col.child(self.render_track_row(i, tr.clone(), list.clone(), t, cx));
                    }
                }
                col.into_any_element()
            }
        };

        let sb_move = self.seek_bounds.clone();
        let vb_move = self.vol_bounds.clone();
        let lb_move = self.lyrics_editor_bounds.clone();
        window.set_rem_size(px(16.0 * self.zoom_level));
        let mut root = div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(t.bg_root)
            .text_color(t.text)
            .track_focus(&self.root_focus)
            .on_scroll_wheel(cx.listener(|this, ev: &ScrollWheelEvent, window, cx| {
                if ev.modifiers.control {
                    let dy = match ev.delta {
                        ScrollDelta::Lines(p) => p.y,
                        ScrollDelta::Pixels(p) => f32::from(p.y),
                    };
                    if dy > 0.0 {
                        this.adjust_zoom(0.10, window);
                        cx.notify();
                    } else if dy < 0.0 {
                        this.adjust_zoom(-0.10, window);
                        cx.notify();
                    }
                }
            }))
            .on_key_down(cx.listener(|this, ev: &KeyDownEvent, window, cx| {
                let key = ev.keystroke.key.as_str();
                if ev.keystroke.modifiers.control {
                    if key.eq_ignore_ascii_case("r") {
                        this.spawn_load_home();
                        this.set_toast("Memuat ulang rekomendasi Beranda...", false);
                        cx.notify();
                        return;
                    } else if key == "=" || key == "+" || key.eq_ignore_ascii_case("add") {
                        this.adjust_zoom(0.10, window);
                        cx.notify();
                        return;
                    } else if key == "-" || key == "_" || key.eq_ignore_ascii_case("subtract") {
                        this.adjust_zoom(-0.10, window);
                        cx.notify();
                        return;
                    } else if key == "0" {
                        this.reset_zoom(window);
                        cx.notify();
                        return;
                    }
                }
                if !ev.keystroke.modifiers.control
                    && !ev.keystroke.modifiers.alt
                    && !ev.keystroke.modifiers.platform
                {
                    let typing_in_search = this.search_box_focused.load(Ordering::Relaxed);
                    let typing_in_settings = this.active_view == ActiveView::Settings;
                    let typing_in_modal = this.show_create_playlist;
                    let typing_in_lyrics = this.editing_lyrics;
                    if !typing_in_search
                        && !typing_in_settings
                        && !typing_in_modal
                        && !typing_in_lyrics
                    {
                        match key {
                            "space" => {
                                this.toggle_play();
                                cx.notify();
                            }
                            "left" => {
                                this.seek_relative(-5.0);
                                cx.notify();
                            }
                            "right" => {
                                this.seek_relative(5.0);
                                cx.notify();
                            }
                            "up" => {
                                this.adjust_volume(0.10);
                                cx.notify();
                            }
                            "down" => {
                                this.adjust_volume(-0.10);
                                cx.notify();
                            }
                            _ => {}
                        }
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    if this.search_box_focused.load(Ordering::Relaxed) {
                        window.focus(&this.root_focus, cx);
                        this.search_box_focused.store(false, Ordering::Relaxed);
                        this.search_all_selected = false;
                        cx.notify();
                    }
                }),
            )
            .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                if this.dragging_seek {
                    let dur = if this.current_dur > 0.0 {
                        this.current_dur
                    } else {
                        this.current_track()
                            .map(|c| c.duration_sec as f64)
                            .unwrap_or(0.0)
                    };
                    if dur > 0.0 {
                        if let Ok(g) = sb_move.lock() {
                            if let Some(b) = *g {
                                let w = f32::from(b.size.width).max(1.0);
                                let x = f32::from(ev.position.x) - f32::from(b.origin.x);
                                let ratio = (x / w).clamp(0.0, 1.0) as f64;
                                let next_sec = ratio * dur;
                                this.current_sec = next_sec;
                                this.last_sec_int = next_sec.floor() as i64;
                                cx.notify();
                            }
                        }
                    }
                }
                if this.dragging_vol {
                    if let Ok(g) = vb_move.lock() {
                        if let Some(b) = *g {
                            let w = f32::from(b.size.width).max(1.0);
                            let x = f32::from(ev.position.x) - f32::from(b.origin.x);
                            let level = (x / w).clamp(0.0, 1.0);
                            this.volume = level;
                            this.is_muted = false;
                            this.audio.set_volume(level);
                            cx.notify();
                        }
                    }
                }
                if this.lyrics_selecting && this.editing_lyrics {
                    if let Ok(g) = lb_move.lock() {
                        if let Some(b) = *g {
                            let rel_x = f32::from(ev.position.x) - f32::from(b.origin.x);
                            let rel_y = f32::from(ev.position.y) - f32::from(b.origin.y);
                            let next =
                                Self::byte_pos_from_editor_xy(&this.lyrics_draft, rel_x, rel_y);
                            if next != this.lyrics_cursor {
                                this.lyrics_cursor = next;
                                cx.notify();
                            }
                        }
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Navigate(NavigationDirection::Back),
                cx.listener(|this, _, _, cx| {
                    this.go_back();
                    cx.notify();
                }),
            )
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, _, cx| {
                    let mut changed = false;
                    if this.dragging_seek {
                        this.dragging_seek = false;
                        this.audio.seek(this.current_sec);
                        changed = true;
                    }
                    if this.dragging_vol {
                        this.dragging_vol = false;
                        this.save_volume_state();
                        changed = true;
                    }
                    if this.lyrics_selecting {
                        this.lyrics_selecting = false;
                        if this.lyrics_sel_anchor == Some(this.lyrics_cursor) {
                            this.lyrics_sel_anchor = None;
                        }
                        changed = true;
                    }
                    if let (Some(from), Some(to)) = (
                        this.queue_drag_from.take(),
                        this.queue_drag_over.take(),
                    ) {
                        if from != to {
                            this.reorder_queue(from, to);
                        }
                        changed = true;
                    }
                    if changed {
                        cx.notify();
                    }
                }),
            );

        // Background ambient gradient mengikuti tema aktif (lebih kaya di Light/Klasik, lebih pekat di Dark OLED)
        if !self.lite_mode {
            let pal_bg = crate::theme::palette_by_id(&self.theme_id);
            let (a1, a2, a3) = if self.dark_mode {
                (0x1e, 0x1a, 0x12)
            } else {
                (0x46, 0x40, 0x2c)
            };
            let tail = if self.dark_mode {
                rgba(0x00000000)
            } else {
                rgba(0x0b0e1a00)
            };
            root = root
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        135.0,
                        linear_color_stop(crate::theme::rgb_with_alpha(pal_bg.c1, a1), 0.0),
                        linear_color_stop(tail, 0.54),
                    )),
                )
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        315.0,
                        linear_color_stop(crate::theme::rgb_with_alpha(pal_bg.c3, a2), 0.0),
                        linear_color_stop(tail, 0.54),
                    )),
                )
                .child(
                    div().absolute().inset_0().bg(linear_gradient(
                        180.0,
                        linear_color_stop(crate::theme::rgb_with_alpha(pal_bg.c2, a3), 0.30),
                        linear_color_stop(tail, 0.80),
                    )),
                );
        }

        let is_now_playing = self.active_view == ActiveView::NowPlaying;
        let side_queue_visible = self.queue_open && !is_now_playing;
        let np_queue_visible = is_now_playing;
        if (side_queue_visible && !self.was_side_queue_visible)
            || (np_queue_visible && !self.was_np_queue_visible)
        {
            self.needs_queue_scroll = true;
        }
        if self.needs_queue_scroll {
            if let Some(idx) = self.queue_index {
                if side_queue_visible {
                    self.side_queue_scroll.scroll_to_item(idx);
                    self.needs_queue_scroll = false;
                } else if np_queue_visible {
                    self.np_queue_scroll.scroll_to_item(idx);
                    self.needs_queue_scroll = false;
                }
            } else {
                self.needs_queue_scroll = false;
            }
        }
        self.was_side_queue_visible = side_queue_visible;
        self.was_np_queue_visible = np_queue_visible;
        let titlebar = div()
            .relative()
            .h(px(34.0))
            .flex_shrink_0()
            .w_full()
            .px_4()
            .bg(rgba(0x00000000))
            .flex()
            .items_center()
            .justify_between()
            .child(
                div()
                    .flex_1()
                    .h_full()
                    .flex()
                    .items_center()
                    .gap_2()
                    .window_control_area(WindowControlArea::Drag)
                    .child(
                        div()
                            .w(px(20.0))
                            .h(px(20.0))
                            .rounded_md()
                            .overflow_hidden()
                            .bg(rgb(0x0f0f1a))
                            .child(
                                img(self.icon_path.clone())
                                    .size_full()
                                    .object_fit(ObjectFit::Cover),
                            ),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(t.text_muted)
                            .child("MVT Music Station"),
                    ),
            )
            .child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .child(
                        div()
                            .id("win-min")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(30.0))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(rgba(0xffffff1a)))
                            .on_click(cx.listener(|_, _, window, _| {
                                window.minimize_window();
                            }))
                            .child(div().w(px(11.0)).h(px(1.5)).rounded_full().bg(t.text_muted)),
                    )
                    .child(
                        div()
                            .id("win-max")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(30.0))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .hover(|s| s.bg(rgba(0xffffff1a)))
                            .on_click(cx.listener(|_, _, window, cx| {
                                #[cfg(target_os = "linux")]
                                window.zoom_window();
                                #[cfg(not(target_os = "linux"))]
                                crate::tray::toggle_maximize_main_window();
                                window.refresh();
                                cx.notify();
                                cx.spawn(async move |this, cx| {
                                    for ms in [35_u64, 120_u64, 260_u64] {
                                        cx.background_executor()
                                            .timer(Duration::from_millis(ms))
                                            .await;
                                        let _ = cx.update(|cx| {
                                            if let Some(entity) = this.upgrade() {
                                                let _ = entity.update(cx, |_, cx| {
                                                    cx.notify();
                                                });
                                            }
                                        });
                                    }
                                })
                                .detach();
                            }))
                            .child(
                                div()
                                    .w(px(10.0))
                                    .h(px(10.0))
                                    .rounded(px(2.0))
                                    .border_1()
                                    .border_color(t.text_muted),
                            ),
                    )
                    .child(
                        div()
                            .id("win-close")
                            .cursor_pointer()
                            .w(px(40.0))
                            .h(px(30.0))
                            .rounded_md()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xl()
                            .text_color(t.text_muted)
                            .pb(px(2.0))
                            .hover(|s| s.bg(rgb(0xe11d48)).text_color(rgb(0xffffff)))
                            .on_click(cx.listener(|_, _, _window, _| {
                                #[cfg(target_os = "linux")]
                                _window.remove_window();
                                #[cfg(not(target_os = "linux"))]
                                crate::tray::hide_main_window();
                            }))
                            .child("\u{00D7}"),
                    ),
            );

        root = root
            .child(titlebar)
            .child(
                div()
                    .relative()
                    .flex_1()
                    .min_h(px(0.0))
                    .overflow_hidden()
                    .flex()
                    .child(self.render_sidebar(t, cx))
                    .child(
                        div()
                            .relative()
                            .flex_1()
                            .min_w(px(0.0))
                            .min_h(px(0.0))
                            .overflow_hidden()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .flex_1()
                                    .min_w(px(0.0))
                                    .min_h(px(0.0))
                                    .overflow_hidden()
                                    .flex()
                                    .child(if is_now_playing {
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .min_h(px(0.0))
                                            .overflow_hidden()
                                            .flex()
                                            .flex_col()
                                            .gap_3()
                                            .px_7()
                                            .pt(px(76.0))
                                            .pb_4()
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w(px(0.0))
                                                    .min_h(px(0.0))
                                                    .overflow_hidden()
                                                    .child(main_content),
                                            )
                                            .into_any_element()
                                    } else {
                                        div()
                                            .id("main-scroll")
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .min_h(px(0.0))
                                            .overflow_y_scroll()
                                            .track_scroll(&self.main_scroll)
                                            // Consume the wheel on the inner content before GPUI's native
                                            // scroll listener mutates the parent offset in the bubble phase.
                                            .child(div().w_full().min_h_full().flex_shrink_0()
                                            .on_scroll(cx.listener(
                                                |this, ev: &ScrollWheelEvent, _, cx| {
                                                    cx.stop_propagation();
                                                    if ev.modifiers.control {
                                                        return;
                                                    }
                                                    let dy = scroll::distance(ev.delta, this.scroll_speed);
                                                    if dy.abs() < 0.01 {
                                                        return;
                                                    }
                                                    let actual_y =
                                                        f32::from(this.main_scroll.offset().y);
                                                    if !this.main_scroll_active
                                                        || (actual_y
                                                            - this.main_scroll_current_y)
                                                            .abs()
                                                            > 40.0
                                                    {
                                                        this.main_scroll_current_y = actual_y;
                                                        this.main_scroll_target_y = actual_y;
                                                        this.main_scroll_velocity = 0.0;
                                                        this.main_scroll_last_tick =
                                                            std::time::Instant::now();
                                                    }
                                                    let limit = f32::from(this.main_scroll.max_offset().y).max(0.);
                                                    (this.main_scroll_target_y, this.main_scroll_velocity) =
                                                        scroll::retarget(
                                                            actual_y,
                                                            this.main_scroll_target_y,
                                                            this.main_scroll_velocity,
                                                            dy,
                                                            this.scroll_speed,
                                                            limit,
                                                        );
                                                    this.main_scroll_active = true;
                                                    cx.notify();
                                                },
                                            ))
                                            .px_6()
                                            .pt(px(74.0))
                                            .pb_5()
                                            .flex()
                                            .flex_col()
                                            .gap_5()
                                            .child(main_content))
                                            .into_any_element()
                                    })
                                    .when(self.queue_open && !is_now_playing, |el| {
                                        el.child(
                                            div()
                                                .h_full()
                                                .pt(px(66.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .child(self.render_queue_drawer(t, cx)),
                                        )
                                    })
                                    .when(!self.queue_open && !is_now_playing, |el| {
                                        el.child(
                                            div()
                                                .h_full()
                                                .pt(px(66.0))
                                                .flex_shrink_0()
                                                .flex()
                                                .child(
                                                    self.render_spatial_now_playing_panel(t, cx),
                                                ),
                                        )
                                    }),
                            )
                            .child(
                                div()
                                    .absolute()
                                    .top_0()
                                    .left_0()
                                    .right_0()
                                    .child(self.render_topbar(t, window, cx)),
                            ),
                    ),
            )
            .child(div().relative().child(self.render_playerbar(t, cx)));

        if self.show_create_playlist {
            root = root.child(
                div()
                    .id("create-pl-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x000000aa))
                    .flex()
                    .items_center()
                    .justify_center()
                    .track_focus(&self.new_pl_focus)
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.show_create_playlist = false;
                        this.rename_playlist_id = None;
                        cx.notify();
                    }))
                    .on_key_down(cx.listener(|this, ev: &KeyDownEvent, _, cx| {
                        let key = ev.keystroke.key.as_str();
                        if key == "escape" {
                            this.show_create_playlist = false;
                            this.rename_playlist_id = None;
                        } else if key == "enter" {
                            this.create_playlist();
                        } else if key == "backspace" {
                            this.new_pl_name.pop();
                        } else if let Some(ch) = ev.keystroke.key_char.as_deref() {
                            if !ev.keystroke.modifiers.control && !ev.keystroke.modifiers.alt {
                                this.new_pl_name.push_str(ch);
                            }
                        }
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("create-pl-card")
                            .occlude()
                            .w(px(380.0))
                            .p_5()
                            .rounded_2xl()
                            .bg(rgb(0x0f141f))
                            .border_1()
                            .border_color(t.border_strong)
                            .flex()
                            .flex_col()
                            .gap_4()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .text_sm()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(t.text)
                                    .child(if self.rename_playlist_id.is_some() {
                                        if self.lang == "en" {
                                            "Rename Playlist"
                                        } else {
                                            "Ubah Nama Playlist"
                                        }
                                    } else if self.lang == "en" {
                                        "Create New Playlist"
                                    } else {
                                        "Buat Playlist Baru"
                                    }),
                            )
                            .child(
                                div()
                                    .px_3p5()
                                    .py_2p5()
                                    .rounded_xl()
                                    .bg(rgba(0x00000066))
                                    .border_1()
                                    .border_color(t.accent_rose)
                                    .text_sm()
                                    .text_color(if self.new_pl_name.is_empty() {
                                        t.text_dim
                                    } else {
                                        t.text
                                    })
                                    .child(if self.new_pl_name.is_empty() {
                                        if self.lang == "en" {
                                            "Type playlist name...".to_string()
                                        } else {
                                            "Ketik nama playlist...".to_string()
                                        }
                                    } else {
                                        self.new_pl_name.clone()
                                    }),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_end()
                                    .gap_2()
                                    .child(
                                        div()
                                            .id("pl-modal-cancel")
                                            .cursor_pointer()
                                            .px_4()
                                            .py_2()
                                            .rounded_xl()
                                            .text_xs()
                                            .text_color(t.text_muted)
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.show_create_playlist = false;
                                                this.rename_playlist_id = None;
                                                cx.notify();
                                            }))
                                            .child(if self.lang == "en" {
                                                "Cancel"
                                            } else {
                                                "Batal"
                                            }),
                                    )
                                    .child(
                                        div()
                                            .id("pl-modal-create")
                                            .cursor_pointer()
                                            .px_5()
                                            .py_2()
                                            .rounded_xl()
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(rgba(0xf03098ff), 0.0),
                                                linear_color_stop(rgba(0x9040c0ff), 1.0),
                                            ))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(rgb(0xffffff))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.create_playlist();
                                                cx.notify();
                                            }))
                                            .child(if self.rename_playlist_id.is_some() {
                                                if self.lang == "en" {
                                                    "Save"
                                                } else {
                                                    "Simpan"
                                                }
                                            } else if self.lang == "en" {
                                                "Create"
                                            } else {
                                                "Buat"
                                            }),
                                    ),
                            ),
                    ),
            );
        }

        if let Some(target_track) = self.add_to_playlist_track.clone() {
            let playlists_snap = self.playlists.clone();
            root = root.child(
                div()
                    .id("add-pl-backdrop")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(0x000000aa))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.add_to_playlist_track = None;
                        cx.notify();
                    }))
                    .child(
                        div()
                            .id("add-pl-card")
                            .occlude()
                            .w(px(400.0))
                            .max_h(px(480.0))
                            .p_5()
                            .rounded_2xl()
                            .bg(rgb(0x0f141f))
                            .border_1()
                            .border_color(t.border_strong)
                            .flex()
                            .flex_col()
                            .gap_3()
                            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                                cx.stop_propagation();
                            })
                            .on_click(|_, _, cx| {
                                cx.stop_propagation();
                            })
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .child(
                                        div()
                                            .text_sm()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(t.text)
                                            .child("Tambah ke Playlist"),
                                    )
                                    .child(
                                        div()
                                            .id("add-pl-close-x")
                                            .cursor_pointer()
                                            .p_1()
                                            .rounded_lg()
                                            .hover(|s| s.bg(t.bg_card_hover))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.add_to_playlist_track = None;
                                                cx.notify();
                                            }))
                                            .child(icon("icons/close.svg", 14.0, t.text_dim)),
                                    ),
                            )
                            .child(
                                div()
                                    .px_3()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(rgba(0xffffff08))
                                    .border_1()
                                    .border_color(t.border)
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.text)
                                            .truncate()
                                            .child(target_track.title.clone()),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(t.text_dim)
                                            .truncate()
                                            .child(target_track.artist.clone()),
                                    ),
                            )
                            .child(
                                div()
                                    .id("add-pl-list")
                                    .flex_1()
                                    .min_h(px(0.0))
                                    .overflow_y_scroll()
                                    .flex()
                                    .flex_col()
                                    .gap_1p5()
                                    .when(playlists_snap.is_empty(), |el| {
                                        el.child(
                                            div()
                                                .py_6()
                                                .text_xs()
                                                .text_color(t.text_dim)
                                                .flex()
                                                .justify_center()
                                                .child("Belum ada playlist. Buat playlist baru terlebih dahulu."),
                                        )
                                    })
                                    .children(playlists_snap.into_iter().map(|pl| {
                                        let pl_id = pl.id;
                                        let pl_name = pl.name.clone();
                                        let pl_count = pl.track_count;
                                        let tr_add = target_track.clone();
                                        div()
                                            .id(SharedString::from(format!("add-to-pl-{}", pl_id)))
                                            .cursor_pointer()
                                            .px_3()
                                            .py_2p5()
                                            .rounded_xl()
                                            .bg(t.bg_card)
                                            .border_1()
                                            .border_color(t.border)
                                            .hover(|s| {
                                                s.bg(t.bg_card_hover).border_color(t.accent_rose)
                                            })
                                            .flex()
                                            .items_center()
                                            .justify_between()
                                            .gap_2()
                                            .on_click(cx.listener(move |this, _, _, cx| {
                                                this.add_track_to_playlist(pl_id, &tr_add);
                                                this.add_to_playlist_track = None;
                                                cx.notify();
                                            }))
                                            .child(
                                                div()
                                                    .flex()
                                                    .items_center()
                                                    .gap_2p5()
                                                    .min_w(px(0.0))
                                                    .flex_1()
                                                    .child(icon("icons/plus.svg", 14.0, t.accent_rose))
                                                    .child(
                                                        div()
                                                            .text_sm()
                                                            .text_color(t.text)
                                                            .truncate()
                                                            .child(pl_name),
                                                    ),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(t.text_dim)
                                                    .flex_shrink_0()
                                                    .child(format!(
                                                        "{} {}",
                                                        pl_count,
                                                        self.tr("lagu", "songs")
                                                    )),
                                            )
                                    })),
                            )
                            .child(
                                div()
                                    .flex()
                                    .justify_between()
                                    .items_center()
                                    .pt_1()
                                    .child(
                                        div()
                                            .id("add-pl-new")
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .gap_1p5()
                                            .px_3()
                                            .py_2()
                                            .rounded_xl()
                                            .bg(rgba(0xf0309822))
                                            .border_1()
                                            .border_color(rgba(0xf0309855))
                                            .text_xs()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(t.accent_rose)
                                            .on_click(cx.listener(|this, _, window, cx| {
                                                this.add_to_playlist_track = None;
                                                this.show_create_playlist = true;
                                                window.focus(&this.new_pl_focus, cx);
                                                cx.notify();
                                            }))
                                            .child(icon("icons/plus.svg", 12.0, t.accent_rose))
                                            .child("Buat Playlist Baru"),
                                    )
                                    .child(
                                        div()
                                            .id("add-pl-cancel")
                                            .cursor_pointer()
                                            .px_4()
                                            .py_2()
                                            .rounded_xl()
                                            .text_xs()
                                            .text_color(t.text_muted)
                                            .hover(|s| s.bg(t.bg_card_hover).text_color(t.text))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.add_to_playlist_track = None;
                                                cx.notify();
                                            }))
                                            .child("Tutup"),
                                    ),
                            ),
                    ),
            );
        }

        if let Some((msg, is_err, _)) = &self.toast {
            root = root.child(
                div()
                    .absolute()
                    .bottom(px(96.0))
                    .right(px(20.0))
                    .px_4()
                    .py_2()
                    .rounded_xl()
                    .bg(if *is_err {
                        rgba(0x4c0519ee)
                    } else {
                        t.bg_surface
                    })
                    .border_1()
                    .border_color(if *is_err {
                        t.accent_rose
                    } else {
                        t.border_strong
                    })
                    .text_xs()
                    .text_color(t.text)
                    .child(msg.clone()),
            );
        }

        if !self.splash_done {
            let t_sec = self.splash_start.elapsed().as_secs_f32();
            let duration = 2.2_f32;
            let progress = (t_sec / duration).clamp(0.0, 1.0);
            let fade = if t_sec > 1.75 {
                let f = (1.0 - (t_sec - 1.75) / (duration - 1.75)).clamp(0.0, 1.0);
                f * f
            } else {
                1.0
            };
            let a = |base: f32| -> u32 {
                ((base * fade).clamp(0.0, 1.0) * 255.0).round() as u32
            };
            let pulse = (t_sec * 2.4).sin() * 0.5 + 0.5;
            let angle1 = 125.0 + t_sec * 34.0;
            let angle2 = 305.0 - t_sec * 26.0;
            let pal_sp = crate::theme::palette_by_id(&self.theme_id);
            let dim_rgb = |c: u32, f: f32| -> u32 {
                let r = (((c >> 16) & 0xff) as f32 * f).round() as u32;
                let g = (((c >> 8) & 0xff) as f32 * f).round() as u32;
                let b = ((c & 0xff) as f32 * f).round() as u32;
                ((r & 0xff) << 16) | ((g & 0xff) << 8) | (b & 0xff)
            };
            let glow_pink = ((pal_sp.c1 & 0x00ff_ffff) << 8) | a(0.18 + pulse * 0.12);
            let glow_cyan = ((pal_sp.c3 & 0x00ff_ffff) << 8) | a(0.16 + (1.0 - pulse) * 0.10);
            let bg_solid = 0x03030800 | a(0.99);
            let grad1_a = (dim_rgb(pal_sp.c1, 0.42) << 8) | a(0.24 + pulse * 0.08);
            let grad1_b = (dim_rgb(pal_sp.c2, 0.22) << 8) | a(0.18 + (1.0 - pulse) * 0.06);
            let grad2_a = (dim_rgb(pal_sp.c3, 0.38) << 8) | a(0.22 + (1.0 - pulse) * 0.08);
            let grad2_b = (dim_rgb(pal_sp.c2, 0.18) << 8) | a(0.14);
            let text_main = 0xffffff00 | a(0.84);
            let text_sub = 0xffffff00 | a(0.40);
            let track_bg = 0xffffff00 | a(0.12);
            let bar_a = ((pal_sp.c1 & 0x00ff_ffff) << 8) | a(1.0);
            let bar_b = ((pal_sp.c3 & 0x00ff_ffff) << 8) | a(1.0);

            root = root.child(
                div()
                    .id("splash-overlay")
                    .absolute()
                    .inset_0()
                    .occlude()
                    .bg(rgba(bg_solid))
                    .flex()
                    .items_center()
                    .justify_center()
                    .on_mouse_down(MouseButton::Left, |_, _, cx| {
                        cx.stop_propagation();
                    })
                    .on_click(cx.listener(|this, _, _, cx| {
                        cx.stop_propagation();
                        this.splash_done = true;
                        cx.notify();
                    }))
                    .child(
                        div().absolute().inset_0().bg(linear_gradient(
                            angle1,
                            linear_color_stop(rgba(grad1_a), 0.0),
                            linear_color_stop(rgba(grad1_b), 0.58),
                        )),
                    )
                    .child(
                        div().absolute().inset_0().bg(linear_gradient(
                            angle2,
                            linear_color_stop(rgba(grad2_a), 0.0),
                            linear_color_stop(rgba(grad2_b), 0.62),
                        )),
                    )
                    .child(
                        div()
                            .relative()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_6()
                            .child(
                                div()
                                    .p_6()
                                    .rounded_3xl()
                                    .shadow(vec![
                                        BoxShadow {
                                            color: rgba(glow_pink).into(),
                                            offset: point(px(-6.0), px(4.0)),
                                            blur_radius: px(46.0),
                                            spread_radius: px(-2.0),
                                            inset: false,
                                        },
                                        BoxShadow {
                                            color: rgba(glow_cyan).into(),
                                            offset: point(px(6.0), px(-4.0)),
                                            blur_radius: px(46.0),
                                            spread_radius: px(-2.0),
                                            inset: false,
                                        },
                                    ])
                                    .child(
                                        img(self.logo_path.clone())
                                            .h(px(128.0))
                                            .object_fit(ObjectFit::Contain),
                                    ),
                            )
                            .child(
                                div()
                                    .w(px(240.0))
                                    .h(px(4.0))
                                    .rounded_full()
                                    .bg(rgba(track_bg))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(progress))
                                            .rounded_full()
                                            .bg(linear_gradient(
                                                90.0,
                                                linear_color_stop(rgba(bar_a), 0.0),
                                                linear_color_stop(rgba(bar_b), 1.0),
                                            )),
                                    ),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::MEDIUM)
                                    .text_color(rgba(text_main))
                                    .child(if self.home_loading {
                                        self.tr(
                                            "Memuat rekomendasi terbaru...",
                                            "Loading latest recommendations...",
                                        )
                                    } else {
                                        self.tr("Siap diputar", "Ready to play")
                                    }),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgba(text_sub))
                                    .child(self.tr("Klik untuk melewati", "Click to skip")),
                            ),
                    ),
            );
        }

        root
    }
}

impl Drop for MvtApp {
    fn drop(&mut self) {
        crate::tray::shutdown();
        self.save_all_playback_state();
        self.audio.stop();
        std::thread::sleep(std::time::Duration::from_millis(120));
        crate::ytdlp::clear_runtime_cache();
        crate::images::clear_thumb_cache();
        let _ = std::fs::remove_file(std::env::temp_dir().join("mvt-audio.log"));
    }
}
