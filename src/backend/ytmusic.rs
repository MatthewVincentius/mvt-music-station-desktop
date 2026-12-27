use crate::models::{Track, YTMusicShelf, YTMusicShelfItem};
use reqwest::Client;
use serde_json::{json, Value};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

const ORIGIN: &str = "https://music.youtube.com";
const USER_AGENT: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub struct CookieBundle {
    pub cookie_header: String,
    pub sapisid: Option<String>,
}

pub fn find_cookies_path(custom_path: &str) -> Option<PathBuf> {
    let mut candidates: Vec<PathBuf> = Vec::new();
    let trimmed = custom_path.trim();
    if !trimmed.is_empty() {
        candidates.push(PathBuf::from(trimmed));
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            candidates.push(dir.join("cookies.txt"));
        }
    }
    candidates.push(PathBuf::from(r"D:\MVTMusicStation\Cookies\cookies.txt"));
    candidates.push(PathBuf::from(r"D:\MVTMusicStation\Cookies\music.youtube.com_cookies.txt"));
    candidates.push(PathBuf::from(r"D:\MVT Music Station Rust\cookies.txt"));
    candidates.push(PathBuf::from(r"D:\MVT Music Station Rust\music.youtube.com_cookies.txt"));
    candidates.push(PathBuf::from("cookies.txt"));
    candidates.push(PathBuf::from("music.youtube.com_cookies.txt"));

    candidates.into_iter().find(|p| p.exists())
}

pub fn load_cookies(path: &Path) -> Result<CookieBundle, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Gagal membaca cookies.txt ({}): {}", path.display(), e))?;

    let mut pairs: HashMap<String, String> = HashMap::new();
    for line in content.lines() {
        let l = line.trim();
        if l.is_empty() || l.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = cols[0].to_lowercase();
        if !(domain.contains("youtube.com") || domain.contains("google.com")) {
            continue;
        }
        let name = cols[5].trim();
        let val = cols[6].trim();
        if !name.is_empty() {
            // Prioritaskan domain youtube.com untuk nama yang sama
            if domain.contains("youtube.com") || !pairs.contains_key(name) {
                pairs.insert(name.to_string(), val.to_string());
            }
        }
    }

    let sapisid = pairs
        .get("SAPISID")
        .or_else(|| pairs.get("__Secure-3PAPISID"))
        .or_else(|| pairs.get("__Secure-1PAPISID"))
        .cloned();

    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("; ");

    Ok(CookieBundle {
        cookie_header,
        sapisid,
    })
}

const CLIENT_VERSION: &str = "1.20261213.16.00";

fn sha1_hex(payload: &str) -> String {
    let mut hasher = Sha1::new();
    hasher.update(payload.as_bytes());
    let digest = hasher.finalize();
    digest.iter().map(|b| format!("{:02x}", b)).collect()
}

fn make_sapisid_hash(sapisid: &str) -> String {
    let ts = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs();
    let hex = sha1_hex(&format!("{} {} {}", ts, sapisid, ORIGIN));
    format!(
        "SAPISIDHASH {0}_{1} SAPISID1PHASH {0}_{1} SAPISID3PHASH {0}_{1}",
        ts, hex
    )
}

fn is_logged_in_response(data: &Value) -> bool {
    let Some(params_arr) = data["responseContext"]["serviceTrackingParams"].as_array() else {
        return true;
    };
    for svc in params_arr {
        if svc["service"].as_str() == Some("GFEEDBACK") {
            if let Some(items) = svc["params"].as_array() {
                for it in items {
                    if it["key"].as_str() == Some("logged_in") {
                        return it["value"].as_str() == Some("1");
                    }
                }
            }
        }
    }
    true
}

async fn browse_innertube(
    client: &Client,
    cookies: &CookieBundle,
    browse_id: &str,
) -> Result<Value, String> {
    let sapisid = cookies
        .sapisid
        .as_deref()
        .ok_or_else(|| "Cookie SAPISID tidak ditemukan. Pastikan ekspor cookies.txt saat login di music.youtube.com.".to_string())?;

    let auth = make_sapisid_hash(sapisid);
    let body = json!({
        "browseId": browse_id,
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": CLIENT_VERSION,
                "hl": "id",
                "gl": "ID"
            }
        }
    });

    let resp = client
        .post("https://music.youtube.com/youtubei/v1/browse?prettyPrint=false")
        .header("Authorization", auth)
        .header("Cookie", &cookies.cookie_header)
        .header("Origin", ORIGIN)
        .header("X-Origin", ORIGIN)
        .header("Referer", format!("{}/", ORIGIN))
        .header("User-Agent", USER_AGENT)
        .header("Content-Type", "application/json")
        .header("X-Goog-AuthUser", "0")
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", CLIENT_VERSION)
        .json(&body)
        .send()
        .await
        .map_err(|e| e.to_string())?;

    if !resp.status().is_success() {
        return Err(format!("YouTube Music API error ({})", resp.status()));
    }
    let data = resp.json::<Value>().await.map_err(|e| e.to_string())?;
    if !is_logged_in_response(&data) {
        return Err("Cookies ditolak/sudah dirotasi oleh Google (logged_in=0). Ekspor ulang cookies.txt dari jendela Private/Incognito di music.youtube.com lalu langsung tutup jendelanya.".into());
    }
    Ok(data)
}

fn runs_text(val: &Value) -> String {
    if let Some(arr) = val["runs"].as_array() {
        return arr
            .iter()
            .filter_map(|r| r["text"].as_str())
            .collect::<Vec<_>>()
            .join("");
    }
    val["simpleText"].as_str().unwrap_or("").to_string()
}

fn best_thumb(val: &Value) -> String {
    if let Some(arr) = val.as_array() {
        if let Some(last) = arr.last() {
            if let Some(url) = last["url"].as_str() {
                return url.to_string();
            }
        }
    }
    String::new()
}

fn parse_two_row_item(r: &Value) -> Option<YTMusicShelfItem> {
    let title = runs_text(&r["title"]);
    if title.is_empty() {
        return None;
    }
    let subtitle = runs_text(&r["subtitle"]);
    let thumbnail = best_thumb(&r["thumbnailRenderer"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]);
    let nav = &r["navigationEndpoint"];

    let video_id = nav["watchEndpoint"]["videoId"].as_str().map(String::from);
    let playlist_id = nav["watchEndpoint"]["playlistId"].as_str().map(String::from);
    let browse_id = nav["browseEndpoint"]["browseId"].as_str().map(String::from);

    let kind = if video_id.is_some() {
        "track"
    } else if browse_id.as_deref().map(|b| b.starts_with("MPRE")).unwrap_or(false) {
        "album"
    } else {
        "playlist"
    };

    Some(YTMusicShelfItem {
        kind: kind.into(),
        title,
        subtitle,
        thumbnail,
        video_id,
        browse_id,
        playlist_id,
    })
}

fn parse_list_item(r: &Value) -> Option<YTMusicShelfItem> {
    let cols = r["flexColumns"].as_array()?;
    let title = cols
        .first()
        .map(|c| runs_text(&c["musicResponsiveListItemFlexColumnRenderer"]["text"]))
        .unwrap_or_default();
    if title.is_empty() {
        return None;
    }
    let subtitle = cols
        .get(1)
        .map(|c| runs_text(&c["musicResponsiveListItemFlexColumnRenderer"]["text"]))
        .unwrap_or_default();
    let thumbnail = best_thumb(&r["thumbnail"]["musicThumbnailRenderer"]["thumbnail"]["thumbnails"]);

    let video_id = r["playlistItemData"]["videoId"]
        .as_str()
        .or_else(|| {
            r["overlay"]["musicItemThumbnailOverlayRenderer"]["content"]
                ["musicPlayButtonRenderer"]["playNavigationEndpoint"]["watchEndpoint"]["videoId"]
                .as_str()
        })
        .map(String::from);

    video_id.as_ref()?;
    Some(YTMusicShelfItem {
        kind: "track".into(),
        title,
        subtitle,
        thumbnail,
        video_id,
        browse_id: None,
        playlist_id: None,
    })
}

pub async fn fetch_home_shelves(
    client: &Client,
    cookies_path: &Path,
) -> Result<Vec<YTMusicShelf>, String> {
    let cookies = load_cookies(cookies_path)?;
    let data = browse_innertube(client, &cookies, "FEmusic_home").await?;

    let mut shelves: Vec<YTMusicShelf> = Vec::new();
    let tabs = data["contents"]["singleColumnBrowseResultsRenderer"]["tabs"].as_array();
    let sections = tabs
        .and_then(|t| t.first())
        .and_then(|tab| {
            tab["tabRenderer"]["content"]["sectionListRenderer"]["contents"].as_array()
        });

    let Some(sections) = sections else {
        return Err("Struktur beranda YouTube Music tidak terbaca (pastikan cookies.txt masih valid / belum logout).".into());
    };

    for sec in sections {
        let Some(carousel) = sec.get("musicCarouselShelfRenderer") else {
            continue;
        };
        let title = runs_text(
            &carousel["header"]["musicCarouselShelfBasicHeaderRenderer"]["title"],
        );
        if title.is_empty() {
            continue;
        }
        let mut items: Vec<YTMusicShelfItem> = Vec::new();
        if let Some(contents) = carousel["contents"].as_array() {
            for c in contents {
                if let Some(r) = c.get("musicTwoRowItemRenderer") {
                    if let Some(it) = parse_two_row_item(r) {
                        items.push(it);
                    }
                } else if let Some(r) = c.get("musicResponsiveListItemRenderer") {
                    if let Some(it) = parse_list_item(r) {
                        items.push(it);
                    }
                }
            }
        }
        if !items.is_empty() {
            shelves.push(YTMusicShelf { title, items });
        }
    }

    if shelves.is_empty() {
        return Err("Beranda YouTube Music kosong. Coba ekspor ulang cookies.txt dari tab music.youtube.com.".into());
    }
    Ok(shelves)
}

pub async fn fetch_ytm_list(
    client: &Client,
    cookies_path: &Path,
    browse_id: &str,
) -> Result<Vec<Track>, String> {
    let cookies = load_cookies(cookies_path)?;
    let data = browse_innertube(client, &cookies, browse_id).await?;
    let mut tracks: Vec<Track> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    collect_list_items(&data, &mut tracks, &mut seen);
    Ok(tracks)
}

fn collect_list_items(
    node: &Value,
    out: &mut Vec<Track>,
    seen: &mut std::collections::HashSet<String>,
) {
    match node {
        Value::Object(map) => {
            if let Some(r) = map.get("musicResponsiveListItemRenderer") {
                if let Some(it) = parse_list_item(r) {
                    if let Some(vid) = it.video_id {
                        if seen.insert(vid.clone()) {
                            let artist = it
                                .subtitle
                                .split('•')
                                .next()
                                .unwrap_or("YouTube Music")
                                .trim()
                                .to_string();
                            out.push(Track {
                                track_key: format!("yt:{}", vid),
                                source: "youtube".into(),
                                youtube_id: Some(vid),
                                spotify_id: None,
                                title: it.title,
                                artist,
                                album: "YouTube Music".into(),
                                duration_sec: 0,
                                thumbnail: it.thumbnail,
                            });
                        }
                    }
                }
            } else {
                for v in map.values() {
                    collect_list_items(v, out, seen);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_list_items(v, out, seen);
            }
        }
        _ => {}
    }
}

fn parse_duration_text(text: &str) -> i64 {
    let mut total: i64 = 0;
    for part in text.trim().split(':') {
        let Ok(n) = part.trim().parse::<i64>() else {
            return 0;
        };
        total = total * 60 + n;
    }
    total
}

fn collect_panel_videos(
    node: &Value,
    out: &mut Vec<Track>,
    seen: &mut std::collections::HashSet<String>,
) {
    match node {
        Value::Object(map) => {
            if let Some(r) = map.get("playlistPanelVideoRenderer") {
                if let Some(vid) = r["videoId"].as_str() {
                    if !vid.is_empty() && seen.insert(vid.to_string()) {
                        let title = runs_text(&r["title"]);
                        if !title.is_empty() {
                            let artist = runs_text(&r["longBylineText"])
                                .split('•')
                                .next()
                                .unwrap_or("YouTube Music")
                                .trim()
                                .to_string();
                            let dur_str = runs_text(&r["lengthText"]);
                            let duration_sec = parse_duration_text(&dur_str);
                            let thumbnail = best_thumb(&r["thumbnail"]["thumbnails"]);
                            out.push(Track {
                                track_key: format!("yt:{}", vid),
                                source: "youtube".into(),
                                youtube_id: Some(vid.to_string()),
                                spotify_id: None,
                                title,
                                artist: if artist.is_empty() {
                                    "YouTube Music".into()
                                } else {
                                    artist
                                },
                                album: "Mix Otomatis".into(),
                                duration_sec,
                                thumbnail,
                            });
                        }
                    }
                }
            } else {
                for v in map.values() {
                    collect_panel_videos(v, out, seen);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_panel_videos(v, out, seen);
            }
        }
        _ => {}
    }
}

pub async fn fetch_radio_tracks(
    client: &Client,
    cookies_path: Option<&Path>,
    video_id: &str,
) -> Result<Vec<Track>, String> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Err("video_id kosong.".into());
    }

    let body = json!({
        "videoId": vid,
        "playlistId": format!("RDAMVM{}", vid),
        "isAudioOnly": true,
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": CLIENT_VERSION,
                "hl": "id",
                "gl": "ID"
            }
        }
    });

    let mut req = client
        .post("https://music.youtube.com/youtubei/v1/next?prettyPrint=false")
        .header("Origin", ORIGIN)
        .header("X-Origin", ORIGIN)
        .header("Referer", format!("{}/", ORIGIN))
        .header("User-Agent", USER_AGENT)
        .header("Content-Type", "application/json")
        .header("X-YouTube-Client-Name", "67")
        .header("X-YouTube-Client-Version", CLIENT_VERSION);

    if let Some(cp) = cookies_path {
        if let Ok(bundle) = load_cookies(cp) {
            if let Some(sapisid) = bundle.sapisid.as_deref() {
                req = req
                    .header("Authorization", make_sapisid_hash(sapisid))
                    .header("Cookie", bundle.cookie_header)
                    .header("X-Goog-AuthUser", "0");
            }
        }
    }

    let resp = req.json(&body).send().await.map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("YT Music radio API error ({})", resp.status()));
    }
    let data = resp.json::<Value>().await.map_err(|e| e.to_string())?;
    let mut tracks: Vec<Track> = Vec::new();
    let mut seen = std::collections::HashSet::new();
    // Jangan masukkan ulang lagu yang sedang diputar
    seen.insert(vid.to_string());
    collect_panel_videos(&data, &mut tracks, &mut seen);
    Ok(tracks)
}
