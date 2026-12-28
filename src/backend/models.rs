use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Track {
    pub track_key: String,
    pub source: String,
    pub youtube_id: Option<String>,
    pub spotify_id: Option<String>,
    pub title: String,
    pub artist: String,
    pub album: String,
    pub duration_sec: i64,
    pub thumbnail: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YTMusicShelfItem {
    pub kind: String, // "track" | "album" | "playlist"
    pub title: String,
    pub subtitle: String,
    pub thumbnail: String,
    pub video_id: Option<String>,
    pub browse_id: Option<String>,
    pub playlist_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct YTMusicShelf {
    pub title: String,
    pub items: Vec<YTMusicShelfItem>,
    #[serde(default)]
    pub is_compact: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Playlist {
    pub id: i64,
    pub name: String,
    pub description: String,
    pub source: String,
    pub external_url: String,
    pub cover_url: String,
    pub track_count: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct PlaylistDetail {
    pub playlist: Playlist,
    pub tracks: Vec<Track>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct HomeData {
    pub ytm_synced: bool,
    pub shelves: Vec<YTMusicShelf>,
    pub fallback_tracks: Vec<Track>,
    pub playlists: Vec<Playlist>,
    pub recent: Vec<Track>,
    pub sync_message: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SearchResponse {
    pub youtube: Vec<Track>,
    pub spotify: Vec<Track>,
    pub spotify_error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppStatus {
    pub youtube_mode: String,
    pub spotify_configured: bool,
    pub cookies_found: bool,
    pub cookies_has_sapisid: bool,
    pub cookies_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SettingsView {
    pub youtube_api_key_set: bool,
    pub youtube_api_key_preview: String,
    pub spotify_client_id: String,
    pub spotify_client_secret_set: bool,
    pub cookies_path: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SaveSettingsPayload {
    pub youtube_api_key: Option<String>,
    pub spotify_client_id: Option<String>,
    pub spotify_client_secret: Option<String>,
    pub cookies_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ImportResult {
    pub playlist_id: i64,
    pub name: String,
    pub imported_count: usize,
}
