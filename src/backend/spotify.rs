use crate::models::{Track, YTMusicShelf, YTMusicShelfItem};
use base64::engine::general_purpose::STANDARD as BASE64;
use base64::Engine;
use regex::Regex;
use reqwest::Client;
use serde_json::Value;
use std::collections::HashMap;
use std::path::Path;

const WEB_UA: &str = "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36";

pub struct SpCookieBundle {
    pub cookie_header: String,
    pub sp_dc: Option<String>,
}

pub fn load_sp_cookies(path: &Path) -> Result<SpCookieBundle, String> {
    let content = std::fs::read_to_string(path)
        .map_err(|e| format!("Gagal membaca cookies Spotify ({}): {}", path.display(), e))?;

    let mut pairs: HashMap<String, String> = HashMap::new();
    for line in content.lines() {
        let mut l = line.trim();
        if l.is_empty() {
            continue;
        }
        // Dukung baris Netscape #HttpOnly_.spotify.com
        if let Some(stripped) = l.strip_prefix("#HttpOnly_") {
            l = stripped.trim();
        } else if l.starts_with('#') {
            continue;
        }
        let cols: Vec<&str> = l.split('\t').collect();
        if cols.len() < 7 {
            continue;
        }
        let domain = cols[0].to_lowercase();
        if !domain.contains("spotify.com") {
            continue;
        }
        let name = cols[5].trim();
        let val = cols[6].trim();
        if !name.is_empty() {
            pairs.insert(name.to_string(), val.to_string());
        }
    }

    if pairs.is_empty() {
        return Err(
            "Tidak ada cookie spotify.com ditemukan. Pastikan ekspor Netscape cookies.txt dari open.spotify.com."
                .into(),
        );
    }

    let sp_dc = pairs.get("sp_dc").cloned();
    let cookie_header = pairs
        .iter()
        .map(|(k, v)| format!("{}={}", k, v))
        .collect::<Vec<_>>()
        .join("; ");

    Ok(SpCookieBundle {
        cookie_header,
        sp_dc,
    })
}

pub async fn get_web_token(client: &Client, sp_cookies_path: &Path) -> Result<String, String> {
    let bundle = load_sp_cookies(sp_cookies_path)?;
    if bundle.sp_dc.is_none() {
        return Err(
            "Cookie sp_dc tidak ditemukan di cookies Spotify. Pastikan sudah login di open.spotify.com lalu ekspor ulang."
                .into(),
        );
    }

    // 1. Coba endpoint token web resmi
    let resp_res = client
        .get("https://open.spotify.com/get_access_token?reason=transport&productType=web_player")
        .header("Cookie", &bundle.cookie_header)
        .header("User-Agent", WEB_UA)
        .header("Accept", "application/json")
        .header("Origin", "https://open.spotify.com")
        .header("Referer", "https://open.spotify.com/")
        .send()
        .await;

    let mut api_err = String::new();
    match resp_res {
        Ok(resp) if resp.status().is_success() => {
            if let Ok(json) = resp.json::<Value>().await {
                if let Some(tok) = json["accessToken"].as_str().filter(|s| !s.is_empty()) {
                    return Ok(tok.to_string());
                }
                api_err = "accessToken kosong dari endpoint token Spotify".to_string();
            } else {
                api_err = "Gagal parse JSON token Spotify".to_string();
            }
        }
        Ok(resp) => {
            api_err = format!("get_access_token status {}", resp.status());
        }
        Err(e) => {
            api_err = e.to_string();
        }
    }

    // 2. Fallback: ekstrak accessToken langsung dari HTML halaman open.spotify.com saat login
    if let Ok(html_resp) = client
        .get("https://open.spotify.com/")
        .header("Cookie", &bundle.cookie_header)
        .header("User-Agent", WEB_UA)
        .header("Accept", "text/html,application/xhtml+xml")
        .send()
        .await
    {
        if html_resp.status().is_success() {
            if let Ok(html) = html_resp.text().await {
                if let Ok(re) = Regex::new(r#""accessToken"\s*:\s*"([^"]{20,})""#) {
                    if let Some(caps) = re.captures(&html) {
                        if let Some(m) = caps.get(1) {
                            return Ok(m.as_str().to_string());
                        }
                    }
                }
            }
        }
    }

    Err(format!(
        "Gagal mengambil token Spotify ({}). Coba ekspor ulang cookies open.spotify.com.",
        api_err
    ))
}

pub async fn get_app_token(
    client: &Client,
    client_id: &str,
    client_secret: &str,
) -> Result<String, String> {
    if client_id.is_empty() || client_secret.is_empty() {
        return Err("Spotify Client ID & Secret belum diisi di menu Pengaturan.".into());
    }
    let auth = format!(
        "Basic {}",
        BASE64.encode(format!("{}:{}", client_id, client_secret).as_bytes())
    );
    let resp = client
        .post("https://accounts.spotify.com/api/token")
        .header("Authorization", auth)
        .header("Content-Type", "application/x-www-form-urlencoded")
        .body("grant_type=client_credentials")
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Gagal autentikasi Spotify ({})", resp.status()));
    }
    let json: Value = resp.json().await.map_err(|e| e.to_string())?;
    json["access_token"]
        .as_str()
        .map(String::from)
        .ok_or_else(|| "Token Spotify kosong.".into())
}

/// Mengambil access token Spotify: prioritas cookies web (sp_dc), lalu fallback Client ID & Secret.
pub async fn resolve_token(
    client: &Client,
    client_id: &str,
    client_secret: &str,
    sp_cookies_path: Option<&Path>,
) -> Result<String, String> {
    let mut last_err = None;
    if let Some(cp) = sp_cookies_path {
        if cp.exists() {
            match get_web_token(client, cp).await {
                Ok(t) => return Ok(t),
                Err(e) => last_err = Some(e),
            }
        }
    }
    if !client_id.is_empty() && !client_secret.is_empty() {
        match get_app_token(client, client_id, client_secret).await {
            Ok(t) => return Ok(t),
            Err(e) => last_err = Some(e),
        }
    }
    Err(last_err.unwrap_or_else(|| {
        "Cookies Spotify (sp_dc) atau Client ID/Secret belum diatur di Pengaturan.".into()
    }))
}

fn map_track(val: &Value) -> Option<Track> {
    let t = if val.get("track").is_some() {
        &val["track"]
    } else {
        val
    };
    let id = t["id"].as_str()?;
    Some(Track {
        track_key: format!("sp:{}", id),
        source: "spotify".into(),
        youtube_id: None,
        spotify_id: Some(id.to_string()),
        title: t["name"].as_str().unwrap_or("Tanpa Judul").to_string(),
        artist: t["artists"]
            .as_array()
            .map(|a| {
                a.iter()
                    .filter_map(|x| x["name"].as_str())
                    .collect::<Vec<_>>()
                    .join(", ")
            })
            .filter(|s| !s.is_empty())
            .unwrap_or_else(|| "Spotify Artist".into()),
        album: t["album"]["name"].as_str().unwrap_or("Spotify").to_string(),
        duration_sec: (t["duration_ms"].as_i64().unwrap_or(0) as f64 / 1000.0).round() as i64,
        thumbnail: t["album"]["images"][0]["url"]
            .as_str()
            .or_else(|| t["album"]["images"][1]["url"].as_str())
            .unwrap_or("")
            .to_string(),
    })
}

pub async fn search_tracks(
    client: &Client,
    token: &str,
    query: &str,
    limit: usize,
) -> Result<Vec<Track>, String> {
    let url = format!(
        "https://api.spotify.com/v1/search?q={}&type=track&limit={}",
        urlencoding::encode(query),
        limit.min(25)
    );
    let resp = client
        .get(&url)
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Spotify search error ({})", resp.status()));
    }
    let json: Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok(json["tracks"]["items"]
        .as_array()
        .map(|a| a.iter().filter_map(map_track).collect())
        .unwrap_or_default())
}

pub fn parse_track_id(input: &str) -> Option<String> {
    let s = input.trim();
    if let Some(c) = Regex::new(r"spotify:track:([A-Za-z0-9]+)").ok()?.captures(s) {
        return c.get(1).map(|m| m.as_str().to_string());
    }
    if let Some(c) = Regex::new(r"open\.spotify\.com/(?:intl-[a-z-]+/)?track/([A-Za-z0-9]+)")
        .ok()?
        .captures(s)
    {
        return c.get(1).map(|m| m.as_str().to_string());
    }
    None
}

pub fn parse_playlist_id(input: &str) -> Option<String> {
    let s = input.trim();
    if let Some(c) = Regex::new(r"spotify:playlist:([A-Za-z0-9]+)")
        .ok()?
        .captures(s)
    {
        return c.get(1).map(|m| m.as_str().to_string());
    }
    if let Some(c) = Regex::new(r"open\.spotify\.com/(?:intl-[a-z-]+/)?playlist/([A-Za-z0-9]+)")
        .ok()?
        .captures(s)
    {
        return c.get(1).map(|m| m.as_str().to_string());
    }
    if Regex::new(r"^[A-Za-z0-9]{15,30}$").ok()?.is_match(s) {
        return Some(s.to_string());
    }
    None
}

fn extract_next_data(html: &str) -> Option<Value> {
    let re = Regex::new(r#"(?s)<script id="__NEXT_DATA__"[^>]*>(.*?)</script>"#).ok()?;
    let caps = re.captures(html)?;
    let raw = caps.get(1)?.as_str();
    serde_json::from_str::<Value>(raw).ok()
}

pub async fn fetch_track_embed_fallback(client: &Client, track_id: &str) -> Result<Track, String> {
    let url = format!("https://open.spotify.com/embed/track/{}", track_id);
    let resp = client
        .get(&url)
        .header("User-Agent", WEB_UA)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Gagal memuat embed lagu Spotify ({})", resp.status()));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
    let data = extract_next_data(&html)
        .ok_or_else(|| "Data embed lagu Spotify tidak ditemukan.".to_string())?;
    let entity = &data["props"]["pageProps"]["state"]["data"]["entity"];
    let title = entity["name"]
        .as_str()
        .or_else(|| entity["title"].as_str())
        .ok_or_else(|| "Judul lagu Spotify tidak ditemukan.".to_string())?
        .to_string();
    let artist = entity["artists"]
        .as_array()
        .map(|a| {
            a.iter()
                .filter_map(|x| x["name"].as_str())
                .collect::<Vec<_>>()
                .join(", ")
        })
        .filter(|s| !s.is_empty())
        .or_else(|| entity["subtitle"].as_str().map(String::from))
        .unwrap_or_else(|| "Spotify Artist".into());
    let duration_sec = (entity["duration"].as_i64().unwrap_or(0) as f64 / 1000.0).round() as i64;
    let thumbnail = entity["visualIdentity"]["image"]
        .as_array()
        .and_then(|arr| arr.last().or_else(|| arr.first()))
        .and_then(|img| img["url"].as_str())
        .unwrap_or("")
        .to_string();

    Ok(Track {
        track_key: format!("sp:{}", track_id),
        source: "spotify".into(),
        youtube_id: None,
        spotify_id: Some(track_id.to_string()),
        title,
        artist,
        album: "Spotify".into(),
        duration_sec,
        thumbnail,
    })
}

pub async fn fetch_playlist_embed_fallback(
    client: &Client,
    playlist_id: &str,
) -> Result<(String, String, Vec<Track>), String> {
    let url = format!("https://open.spotify.com/embed/playlist/{}", playlist_id);
    let resp = client
        .get(&url)
        .header("User-Agent", WEB_UA)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "Gagal memuat embed playlist Spotify ({})",
            resp.status()
        ));
    }
    let html = resp.text().await.map_err(|e| e.to_string())?;
    let data = extract_next_data(&html)
        .ok_or_else(|| "Data embed playlist Spotify tidak ditemukan.".to_string())?;
    let entity = &data["props"]["pageProps"]["state"]["data"]["entity"];
    let name = entity["name"]
        .as_str()
        .or_else(|| entity["title"].as_str())
        .unwrap_or("Playlist Spotify")
        .to_string();
    let cover = entity["visualIdentity"]["image"]
        .as_array()
        .and_then(|arr| arr.last().or_else(|| arr.first()))
        .and_then(|img| img["url"].as_str())
        .unwrap_or("")
        .to_string();

    let mut tracks = Vec::new();
    if let Some(items) = entity["trackList"].as_array() {
        for it in items {
            let title = match it["title"].as_str() {
                Some(t) if !t.trim().is_empty() => t.to_string(),
                _ => continue,
            };
            let artist = it["subtitle"]
                .as_str()
                .unwrap_or("Spotify Artist")
                .replace('\u{00a0}', " ");
            let duration_sec =
                (it["duration"].as_i64().unwrap_or(0) as f64 / 1000.0).round() as i64;
            let sp_id = it["uri"]
                .as_str()
                .and_then(parse_track_id)
                .unwrap_or_else(|| format!("{}-{}", playlist_id, tracks.len()));
            tracks.push(Track {
                track_key: format!("sp:{}", sp_id),
                source: "spotify".into(),
                youtube_id: None,
                spotify_id: Some(sp_id),
                title,
                artist,
                album: name.clone(),
                duration_sec,
                thumbnail: cover.clone(),
            });
        }
    }
    if tracks.is_empty() {
        return Err("Playlist Spotify kosong atau bersifat privat.".into());
    }
    Ok((name, cover, tracks))
}

pub async fn fetch_track(client: &Client, token: &str, input: &str) -> Result<Track, String> {
    let tid =
        parse_track_id(input).ok_or_else(|| "URL lagu Spotify tidak valid.".to_string())?;
    let resp = client
        .get(format!("https://api.spotify.com/v1/tracks/{}", tid))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!("Gagal mengambil lagu Spotify ({})", resp.status()));
    }
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    map_track(&data).ok_or_else(|| "Format respons lagu Spotify tidak valid.".into())
}

pub async fn fetch_playlist(
    client: &Client,
    token: &str,
    input: &str,
) -> Result<(String, String, String, String, Vec<Track>), String> {
    let pid =
        parse_playlist_id(input).ok_or_else(|| "URL playlist Spotify tidak valid.".to_string())?;
    let resp = client
        .get(format!("https://api.spotify.com/v1/playlists/{}", pid))
        .bearer_auth(token)
        .send()
        .await
        .map_err(|e| e.to_string())?;
    if !resp.status().is_success() {
        return Err(format!(
            "Gagal mengambil playlist Spotify ({})",
            resp.status()
        ));
    }
    let data: Value = resp.json().await.map_err(|e| e.to_string())?;
    Ok((
        data["name"]
            .as_str()
            .unwrap_or("Playlist Spotify")
            .to_string(),
        data["description"]
            .as_str()
            .unwrap_or("Diimpor dari Spotify")
            .to_string(),
        data["images"][0]["url"].as_str().unwrap_or("").to_string(),
        data["external_urls"]["spotify"]
            .as_str()
            .map(String::from)
            .unwrap_or_else(|| format!("https://open.spotify.com/playlist/{}", pid)),
        data["tracks"]["items"]
            .as_array()
            .map(|a| a.iter().filter_map(map_track).collect())
            .unwrap_or_default(),
    ))
}

/// Resolve lagu atau playlist Spotify lewat token (cookies/API) atau fallback embed publik.
pub async fn resolve_spotify_url(
    client: &Client,
    input: &str,
    client_id: &str,
    client_secret: &str,
    sp_cookies_path: Option<&Path>,
) -> Result<(String, Vec<Track>), String> {
    let token_opt = resolve_token(client, client_id, client_secret, sp_cookies_path)
        .await
        .ok();

    if let Some(tid) = parse_track_id(input) {
        if let Some(tok) = token_opt.as_deref() {
            if let Ok(tr) = fetch_track(client, tok, input).await {
                return Ok((tr.title.clone(), vec![tr]));
            }
        }
        let tr = fetch_track_embed_fallback(client, &tid).await?;
        return Ok((tr.title.clone(), vec![tr]));
    }

    if let Some(pid) = parse_playlist_id(input) {
        if let Some(tok) = token_opt.as_deref() {
            if let Ok((name, _, _, _, tracks)) = fetch_playlist(client, tok, input).await {
                if !tracks.is_empty() {
                    return Ok((name, tracks));
                }
            }
        }
        let (name, _, tracks) = fetch_playlist_embed_fallback(client, &pid).await?;
        return Ok((name, tracks));
    }

    Err("URL Spotify tidak dikenali (gunakan link track atau playlist).".into())
}

/// Mengambil rak beranda dari cookies Spotify (sp_dc) secara independen tanpa cookies YouTube Music.
pub async fn fetch_home_shelves_from_cookies(
    client: &Client,
    sp_cookies_path: &Path,
) -> Result<Vec<YTMusicShelf>, String> {
    let token = get_web_token(client, sp_cookies_path).await?;
    let mut shelves = Vec::new();

    // 1. Baru Saja Diputar (Spotify)
    if let Ok(resp) = client
        .get("https://api.spotify.com/v1/me/player/recently-played?limit=12")
        .bearer_auth(&token)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<Value>().await {
                let mut seen = std::collections::HashSet::new();
                let items: Vec<YTMusicShelfItem> = json["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(map_track)
                            .filter(|t| seen.insert(t.track_key.clone()))
                            .map(|t| YTMusicShelfItem {
                                kind: "track".into(),
                                title: t.title,
                                subtitle: t.artist,
                                thumbnail: t.thumbnail,
                                video_id: None,
                                browse_id: t.spotify_id.map(|id| format!("sp_tr:{}", id)),
                                playlist_id: None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    shelves.push(YTMusicShelf {
                        title: "Baru Saja Diputar (Spotify)".into(),
                        items,
                        is_compact: false,
                    });
                }
            }
        }
    }

    // 2. Lagu Teratas / Rekomendasi (Spotify)
    if let Ok(resp) = client
        .get("https://api.spotify.com/v1/me/top/tracks?limit=12&time_range=short_term")
        .bearer_auth(&token)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<Value>().await {
                let items: Vec<YTMusicShelfItem> = json["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(map_track)
                            .map(|t| YTMusicShelfItem {
                                kind: "track".into(),
                                title: t.title,
                                subtitle: t.artist,
                                thumbnail: t.thumbnail,
                                video_id: None,
                                browse_id: t.spotify_id.map(|id| format!("sp_tr:{}", id)),
                                playlist_id: None,
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    shelves.push(YTMusicShelf {
                        title: "Rekomendasi Teratas (Spotify)".into(),
                        items,
                        is_compact: false,
                    });
                }
            }
        }
    }

    // 3. Playlist Spotify Anda
    if let Ok(resp) = client
        .get("https://api.spotify.com/v1/me/playlists?limit=12")
        .bearer_auth(&token)
        .send()
        .await
    {
        if resp.status().is_success() {
            if let Ok(json) = resp.json::<Value>().await {
                let items: Vec<YTMusicShelfItem> = json["items"]
                    .as_array()
                    .map(|arr| {
                        arr.iter()
                            .filter_map(|p| {
                                let pid = p["id"].as_str()?;
                                let name = p["name"].as_str().unwrap_or("Playlist Spotify");
                                let owner = p["owner"]["display_name"]
                                    .as_str()
                                    .unwrap_or("Spotify");
                                let thumb = p["images"][0]["url"].as_str().unwrap_or("");
                                Some(YTMusicShelfItem {
                                    kind: "playlist".into(),
                                    title: name.to_string(),
                                    subtitle: owner.to_string(),
                                    thumbnail: thumb.to_string(),
                                    video_id: None,
                                    browse_id: Some(format!("sp_pl:{}", pid)),
                                    playlist_id: Some(pid.to_string()),
                                })
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                if !items.is_empty() {
                    shelves.push(YTMusicShelf {
                        title: "Playlist Spotify Anda".into(),
                        items,
                        is_compact: false,
                    });
                }
            }
        }
    }

    if shelves.is_empty() {
        Err("Tidak dapat memuat beranda Spotify. Pastikan cookies open.spotify.com (sp_dc) masih aktif.".into())
    } else {
        Ok(shelves)
    }
}
