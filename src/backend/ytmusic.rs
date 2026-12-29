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

    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    Ok(parse_session(&content,now))
}

fn parse_session(content:&str, now:u64)->CookieBundle {
    let mut pairs: HashMap<String,String>=HashMap::new();
    let mut specific=std::collections::HashSet::new();
    for line in content.lines(){
        let line=line.trim_start_matches('\u{feff}');
        let line=line.strip_prefix("#HttpOnly_").unwrap_or(line);
        if line.starts_with('#'){continue}
        let cols:Vec<_>=line.splitn(7,'\t').collect();
        if cols.len()!=7{continue}
        // Only send cookies scoped to this request host. Never blend Google and YouTube sessions.
        let domain=cols[0].trim_start_matches('.').to_ascii_lowercase();
        let host=domain=="music.youtube.com";
        if !host && !(domain=="youtube.com" && (cols[0].starts_with('.')||cols[1].eq_ignore_ascii_case("TRUE"))){continue}
        if !matches!(cols[2],"/"|"/youtubei"|"/youtubei/"|"/youtubei/v1"|"/youtubei/v1/"){continue}
        let expires=cols[4].parse::<u64>().unwrap_or(0);
        if expires!=0 && expires<=now{continue}
        let (name,value)=(cols[5].trim(),cols[6].trim());
        if name.is_empty() || value.is_empty() || name.contains([';','=']) || value.contains(';'){continue}
        if host{specific.insert(name);}
        if host || !specific.contains(name){pairs.insert(name.to_owned(),value.to_owned());}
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

    CookieBundle { cookie_header, sapisid }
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

pub const SESSION_REJECTED:&str = "Buka Pengaturan dan masuk kembali ke YouTube Music.";
fn is_logged_in_response(data: &Value) -> bool {
    if data["responseContext"]["mainAppWebResponseContext"]["loggedOut"].as_bool()==Some(true){return false}
    let Some(params_arr) = data["responseContext"]["serviceTrackingParams"].as_array() else {
        return true;
    };
    for svc in params_arr {
        if svc["service"].as_str() == Some("GFEEDBACK") {
            if let Some(items) = svc["params"].as_array() {
                for it in items {
                    if it["key"].as_str() == Some("logged_in") {
                        return match &it["value"]{
                            Value::Bool(value)=>*value,
                            Value::Number(value)=>value.as_u64()==Some(1),
                            Value::String(value)=>matches!(value.as_str(),"1"|"true"),
                            _=>false,
                        };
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

    if resp.status()==reqwest::StatusCode::UNAUTHORIZED { return Err(SESSION_REJECTED.into()); }
    if !resp.status().is_success() {
        return Err(format!("YouTube Music API error ({})", resp.status()));
    }
    let data = resp.json::<Value>().await.map_err(|e| e.to_string())?;
    if !is_logged_in_response(&data) {
        return Err(SESSION_REJECTED.into());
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

async fn browse_continuation(
    client: &Client,
    cookies: &CookieBundle,
    continuation: &str,
) -> Result<Value, String> {
    let sapisid = cookies
        .sapisid
        .as_deref()
        .ok_or_else(|| "Cookie SAPISID tidak ditemukan.".to_string())?;
    let auth = make_sapisid_hash(sapisid);
    let body = json!({
        "context": {
            "client": {
                "clientName": "WEB_REMIX",
                "clientVersion": CLIENT_VERSION,
                "hl": "id",
                "gl": "ID"
            }
        }
    });
    let url = format!(
        "{}/youtubei/v1/browse?prettyPrint=false&continuation={}",
        ORIGIN,
        urlencoding::encode(continuation)
    );
    let resp = client
        .post(&url)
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
        return Err(format!("YouTube Music continuation error ({})", resp.status()));
    }
    resp.json::<Value>().await.map_err(|e| e.to_string())
}

fn extract_next_continuation(continuations: Option<&Value>) -> Option<String> {
    continuations
        .and_then(|v| v.as_array())
        .and_then(|arr| {
            arr.iter().find_map(|c| {
                c["nextContinuationData"]["continuation"]
                    .as_str()
                    .filter(|s| !s.trim().is_empty())
                    .map(String::from)
            })
        })
}

fn parse_shelves_from_sections(
    sections: &[Value],
    shelves: &mut Vec<YTMusicShelf>,
    more_browse_ids: &mut HashMap<String, String>,
) {
    for sec in sections {
        let Some(carousel) = sec.get("musicCarouselShelfRenderer") else {
            continue;
        };
        let header = &carousel["header"]["musicCarouselShelfBasicHeaderRenderer"];
        let title = runs_text(&header["title"]);
        if title.is_empty() {
            continue;
        }
        if let Some(bid) = header["moreContentButton"]["buttonRenderer"]["navigationEndpoint"]
            ["browseEndpoint"]["browseId"]
            .as_str()
            .filter(|s| !s.trim().is_empty())
        {
            more_browse_ids
                .entry(title.trim().to_ascii_lowercase())
                .or_insert_with(|| bid.to_string());
        }
        let mut items: Vec<YTMusicShelfItem> = Vec::new();
        let mut list_count: usize = 0;
        let mut two_row_count: usize = 0;
        if let Some(contents) = carousel["contents"].as_array() {
            for c in contents {
                if let Some(r) = c.get("musicTwoRowItemRenderer") {
                    if let Some(it) = parse_two_row_item(r) {
                        two_row_count += 1;
                        items.push(it);
                    }
                } else if let Some(r) = c.get("musicResponsiveListItemRenderer") {
                    if let Some(it) = parse_list_item(r) {
                        list_count += 1;
                        items.push(it);
                    }
                }
            }
        }
        if items.is_empty() {
            continue;
        }
        let is_compact = list_count > 0 && list_count >= two_row_count;
        if let Some(existing) = shelves
            .iter_mut()
            .find(|s| s.title.trim().eq_ignore_ascii_case(title.trim()))
        {
            for it in items {
                let dup = existing.items.iter().any(|e| {
                    e.video_id == it.video_id
                        && e.browse_id == it.browse_id
                        && e.playlist_id == it.playlist_id
                        && e.title == it.title
                });
                if !dup {
                    existing.items.push(it);
                }
            }
        } else {
            shelves.push(YTMusicShelf {
                title,
                items,
                is_compact,
            });
        }
    }
}

fn merge_unique_shelf_items(
    target: &mut Vec<YTMusicShelfItem>,
    extras: Vec<YTMusicShelfItem>,
    max_items: usize,
) {
    for it in extras {
        if target.len() >= max_items {
            break;
        }
        let dup = target.iter().any(|e| {
            (it.video_id.is_some() && e.video_id == it.video_id)
                || (it.browse_id.is_some() && e.browse_id == it.browse_id)
                || e.title.trim().eq_ignore_ascii_case(it.title.trim())
        });
        if !dup {
            target.push(it);
        }
    }
}

fn collect_shelf_items_from_value(node: &Value, out: &mut Vec<YTMusicShelfItem>) {
    match node {
        Value::Object(map) => {
            if let Some(r) = map.get("musicResponsiveListItemRenderer") {
                if let Some(it) = parse_list_item(r) {
                    out.push(it);
                }
            } else if let Some(r) = map.get("musicTwoRowItemRenderer") {
                if let Some(it) = parse_two_row_item(r) {
                    out.push(it);
                }
            } else {
                for v in map.values() {
                    collect_shelf_items_from_value(v, out);
                }
            }
        }
        Value::Array(arr) => {
            for v in arr {
                collect_shelf_items_from_value(v, out);
            }
        }
        _ => {}
    }
}

pub async fn fetch_home_shelves(
    client: &Client,
    cookies_path: &Path,
) -> Result<Vec<YTMusicShelf>, String> {
    let cookies = load_cookies(cookies_path)?;
    if cookies.sapisid.is_none(){return Err(SESSION_REJECTED.into());}
    let data = browse_innertube(client, &cookies, "FEmusic_home").await?;

    let mut shelves: Vec<YTMusicShelf> = Vec::new();
    let mut more_browse_ids: HashMap<String, String> = HashMap::new();
    let section_list = data["contents"]["singleColumnBrowseResultsRenderer"]["tabs"]
        .as_array()
        .and_then(|t| t.first())
        .map(|tab| &tab["tabRenderer"]["content"]["sectionListRenderer"]);

    let Some(sections) = section_list.and_then(|sl| sl["contents"].as_array()) else {
        return Err("Struktur beranda YouTube Music tidak terbaca (pastikan cookies.txt masih valid / belum logout).".into());
    };

    parse_shelves_from_sections(sections, &mut shelves, &mut more_browse_ids);

    // 1. Ikuti maksimal 1 continuation page agar beranda tetap lengkap namun cepat dimuat
    if let Some(token) = section_list.and_then(|sl| extract_next_continuation(sl.get("continuations"))) {
        if let Ok(cont_data) = browse_continuation(client, &cookies, &token).await {
            let cont_sl = &cont_data["continuationContents"]["sectionListContinuation"];
            if let Some(cont_sections) = cont_sl["contents"].as_array() {
                parse_shelves_from_sections(cont_sections, &mut shelves, &mut more_browse_ids);
            }
        }
    }

    // 2. Tandai rak kompak dan perkaya isi rak secara PARALEL (maks 6 rak pertama) agar load cepat (~1-2 detik)
    const MAX_PER_SHELF: usize = 24;
    let mut handles = Vec::new();
    let cp_buf = cookies_path.to_path_buf();

    for (idx, shelf) in shelves.iter_mut().enumerate() {
        let key = shelf.title.trim().to_ascii_lowercase();
        if key.contains("mix lagu")
            || key.contains("pilihan cepat")
            || key.contains("quick picks")
            || key.contains("cover dan remix")
        {
            shelf.is_compact = true;
        }
        if idx >= 6 || shelf.items.len() >= MAX_PER_SHELF {
            continue;
        }
        let more_bid = more_browse_ids.get(&key).cloned();
        let track_count = shelf.items.iter().filter(|it| it.video_id.is_some()).count();
        let need_radio = shelf.items.len() < 18 && track_count >= shelf.items.len() / 2;
        let seed_vid = if need_radio {
            shelf.items.iter().find_map(|it| it.video_id.clone())
        } else {
            None
        };
        if more_bid.is_none() && seed_vid.is_none() {
            continue;
        }
        let http = client.clone();
        let cp = cp_buf.clone();
        let ch = cookies.cookie_header.clone();
        let sap = cookies.sapisid.clone();
        handles.push(tokio::spawn(async move {
            let mut extras: Vec<YTMusicShelfItem> = Vec::new();
            if let Some(bid) = more_bid {
                let cb = CookieBundle {
                    cookie_header: ch,
                    sapisid: sap,
                };
                if let Ok(more_data) = browse_innertube(&http, &cb, &bid).await {
                    collect_shelf_items_from_value(&more_data, &mut extras);
                }
            }
            if extras.len() < 8 {
                if let Some(vid) = seed_vid {
                    if let Ok(radio) = fetch_radio_tracks(&http, Some(&cp), &vid).await {
                        extras.extend(radio.into_iter().map(|t| YTMusicShelfItem {
                            kind: "track".into(),
                            title: t.title,
                            subtitle: t.artist,
                            thumbnail: t.thumbnail,
                            video_id: t.youtube_id,
                            browse_id: None,
                            playlist_id: None,
                        }));
                    }
                }
            }
            (idx, extras)
        }));
    }

    for h in handles {
        if let Ok((idx, extras)) = h.await {
            if let Some(shelf) = shelves.get_mut(idx) {
                merge_unique_shelf_items(&mut shelf.items, extras, MAX_PER_SHELF);
            }
        }
    }

    // 3. Jika belum ada rak daftar kompak (seperti "Mix lagu"), buat satu dari radio lagu pertama
    if !shelves.iter().any(|s| s.is_compact) {
        let seed = shelves
            .iter()
            .flat_map(|s| s.items.iter())
            .find_map(|it| it.video_id.clone());
        if let Some(seed_vid) = seed {
            if let Ok(radio) = fetch_radio_tracks(client, Some(cookies_path), &seed_vid).await {
                let mut items: Vec<YTMusicShelfItem> = radio
                    .into_iter()
                    .take(MAX_PER_SHELF)
                    .map(|t| YTMusicShelfItem {
                        kind: "track".into(),
                        title: t.title,
                        subtitle: t.artist,
                        thumbnail: t.thumbnail,
                        video_id: t.youtube_id,
                        browse_id: None,
                        playlist_id: None,
                    })
                    .collect();
                if items.len() > 6 {
                    let insert_at = shelves.len().min(1);
                    items.truncate(MAX_PER_SHELF);
                    shelves.insert(
                        insert_at,
                        YTMusicShelf {
                            title: "Mix lagu".into(),
                            items,
                            is_compact: true,
                        },
                    );
                }
            }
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

fn generate_cpn() -> String {
    const CHARS: &[u8] = b"abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789-_";
    let mut seed = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos() as u64;
    let mut out = String::with_capacity(16);
    for _ in 0..16 {
        seed = seed.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        let idx = ((seed >> 32) as usize) % CHARS.len();
        out.push(CHARS[idx] as char);
    }
    out
}

fn append_query_params(base: &str, params: &[(&str, String)]) -> String {
    let mut url = base.to_string();
    let mut has_q = url.contains('?');
    for (k, v) in params {
        url.push(if has_q { '&' } else { '?' });
        has_q = true;
        url.push_str(k);
        url.push('=');
        url.push_str(&urlencoding::encode(v));
    }
    url
}

/// Melaporkan playback & watchtime ke server YouTube Music memakai cookies SAPISID
/// agar lagu yang diputar di MVT Music Station ikut masuk ke Riwayat & rekomendasi akun Google.
pub async fn report_playback_history(
    client: &Client,
    cookies_path: &Path,
    video_id: &str,
    played_sec: f64,
    duration_sec: f64,
) -> Result<(), String> {
    let vid = video_id.trim();
    if vid.is_empty() {
        return Err("video_id kosong".into());
    }
    let bundle = load_cookies(cookies_path)?;
    let sapisid = bundle
        .sapisid
        .as_deref()
        .ok_or_else(|| "SAPISID tidak ditemukan di cookies.txt".to_string())?;
    let auth = make_sapisid_hash(sapisid);

    let body = json!({
        "videoId": vid,
        "contentCheckOk": true,
        "racyCheckOk": true,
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
        .post("https://music.youtube.com/youtubei/v1/player?prettyPrint=false")
        .header("Authorization", &auth)
        .header("Cookie", &bundle.cookie_header)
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
        return Err(format!("YT Music player API error ({})", resp.status()));
    }
    let data = resp.json::<Value>().await.map_err(|e| e.to_string())?;
    if !is_logged_in_response(&data) {
        return Err(SESSION_REJECTED.into());
    }

    let cpn = generate_cpn();
    let played = played_sec.max(1.0);
    let dur = duration_sec.max(played);
    let cmt = format!("{:.3}", played);
    let len_str = format!("{:.3}", dur);

    if let Some(pb_base) = data["playbackTracking"]["videostatsPlaybackUrl"]["baseUrl"].as_str() {
        let pb_url = append_query_params(
            pb_base,
            &[
                ("cpn", cpn.clone()),
                ("ver", "2".into()),
                ("c", "WEB_REMIX".into()),
                ("cver", CLIENT_VERSION.into()),
            ],
        );
        let _ = client
            .get(&pb_url)
            .header("Authorization", &auth)
            .header("Cookie", &bundle.cookie_header)
            .header("Origin", ORIGIN)
            .header("Referer", format!("{}/", ORIGIN))
            .header("User-Agent", USER_AGENT)
            .header("X-Goog-AuthUser", "0")
            .send()
            .await;
    }

    if let Some(wt_base) = data["playbackTracking"]["videostatsWatchtimeUrl"]["baseUrl"].as_str() {
        let wt_url = append_query_params(
            wt_base,
            &[
                ("cpn", cpn),
                ("ver", "2".into()),
                ("c", "WEB_REMIX".into()),
                ("cver", CLIENT_VERSION.into()),
                ("cmt", cmt.clone()),
                ("st", "0".into()),
                ("et", cmt),
                ("len", len_str),
                ("state", "playing".into()),
            ],
        );
        let _ = client
            .get(&wt_url)
            .header("Authorization", &auth)
            .header("Cookie", &bundle.cookie_header)
            .header("Origin", ORIGIN)
            .header("Referer", format!("{}/", ORIGIN))
            .header("User-Agent", USER_AGENT)
            .header("X-Goog-AuthUser", "0")
            .send()
            .await;
    }

    Ok(())
}

#[cfg(test)]
mod session_tests {
    use super::*;
    #[test]
    fn scoped_session(){
        let c=parse_session(concat!(
            "#HttpOnly_.youtube.com\tTRUE\t/\tTRUE\t0\tSID\ttest\n",
            ".google.com\tTRUE\t/\tTRUE\t0\tOTHER\twrong\n",
            "music.youtube.com\tFALSE\t/\tTRUE\t900\tSAPISID\thost\n",
            ".youtube.com\tTRUE\t/\tTRUE\t0\tSAPISID\tparent\n",
            ".youtube.com\tTRUE\t/\tTRUE\t1\tOLD\texpired\n",
            "notyoutube.com\tTRUE\t/\tTRUE\t0\tOTHER\twrong\n"
        ),500);
        assert!(c.cookie_header.contains("SID=test"));
        assert!(!c.cookie_header.contains("OTHER") && !c.cookie_header.contains("OLD"));
        assert_eq!(c.sapisid.as_deref(),Some("host"));
    }
    #[test]
    fn response_flags(){
        for (flag,valid) in [(json!("0"),false),(json!(false),false),(json!(0),false),(json!("1"),true),(json!(1),true),(json!(true),true)]{
            let data=json!({"responseContext":{"serviceTrackingParams":[{"service":"GFEEDBACK","params":[{"key":"logged_in","value":flag}]}]}});
            assert_eq!(is_logged_in_response(&data),valid);
        }
        assert!(!is_logged_in_response(&json!({"responseContext":{"mainAppWebResponseContext":{"loggedOut":true}}})));
    }
}
