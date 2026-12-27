use crate::models::Track;
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

pub fn decode_html_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
}

fn parse_iso_duration(iso: &str) -> i64 {
    let re = Regex::new(r"PT(?:(\d+)H)?(?:(\d+)M)?(?:(\d+)S)?").unwrap();
    if let Some(cap) = re.captures(iso) {
        let h: i64 = cap.get(1).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let m: i64 = cap.get(2).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        let s: i64 = cap.get(3).and_then(|m| m.as_str().parse().ok()).unwrap_or(0);
        return h * 3600 + m * 60 + s;
    }
    0
}

fn parse_clock_duration(text: &str) -> i64 {
    let parts: Vec<i64> = text
        .split(':')
        .filter_map(|p| p.trim().parse::<i64>().ok())
        .collect();
    match parts.as_slice() {
        [m, s] => m * 60 + s,
        [h, m, s] => h * 3600 + m * 60 + s,
        _ => 0,
    }
}

pub async fn search_youtube(client: &Client, query: &str, api_key: &str, limit: usize) -> Vec<Track> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    if !api_key.is_empty() {
        if let Ok(tracks) = search_via_data_api(client, q, api_key, limit).await {
            if !tracks.is_empty() {
                return tracks;
            }
        }
    }
    search_via_html(client, q, limit).await.unwrap_or_default()
}

async fn search_via_data_api(
    client: &Client,
    query: &str,
    api_key: &str,
    limit: usize,
) -> Result<Vec<Track>, String> {
    let url = format!(
        "https://www.googleapis.com/youtube/v3/search?part=snippet&type=video&videoCategoryId=10&maxResults={}&q={}&key={}",
        limit.min(25),
        urlencoding::encode(query),
        api_key
    );
    let resp = client.get(&url).send().await.map_err(|e| e.to_string())?;
    let json: Value = resp.json().await.map_err(|e| e.to_string())?;
    let items = json["items"].as_array().cloned().unwrap_or_default();
    if items.is_empty() {
        return Ok(Vec::new());
    }

    let ids: Vec<String> = items
        .iter()
        .filter_map(|it| it["id"]["videoId"].as_str().map(String::from))
        .collect();

    let mut dur_map = std::collections::HashMap::new();
    if !ids.is_empty() {
        let v_url = format!(
            "https://www.googleapis.com/youtube/v3/videos?part=contentDetails&id={}&key={}",
            ids.join(","),
            api_key
        );
        if let Ok(v_resp) = client.get(&v_url).send().await {
            if let Ok(v_json) = v_resp.json::<Value>().await {
                if let Some(v_items) = v_json["items"].as_array() {
                    for vit in v_items {
                        if let (Some(id), Some(iso)) =
                            (vit["id"].as_str(), vit["contentDetails"]["duration"].as_str())
                        {
                            dur_map.insert(id.to_string(), parse_iso_duration(iso));
                        }
                    }
                }
            }
        }
    }

    Ok(items
        .into_iter()
        .filter_map(|it| {
            let video_id = it["id"]["videoId"].as_str()?.to_string();
            let snip = &it["snippet"];
            let title = decode_html_entities(snip["title"].as_str().unwrap_or("Tanpa Judul"));
            let artist = decode_html_entities(snip["channelTitle"].as_str().unwrap_or("YouTube"));
            let thumbnail = snip["thumbnails"]["high"]["url"]
                .as_str()
                .or_else(|| snip["thumbnails"]["medium"]["url"].as_str())
                .map(String::from)
                .unwrap_or_else(|| format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id));
            Some(Track {
                track_key: format!("yt:{}", video_id),
                source: "youtube".into(),
                youtube_id: Some(video_id.clone()),
                spotify_id: None,
                title,
                artist,
                album: "YouTube Music".into(),
                duration_sec: *dur_map.get(&video_id).unwrap_or(&0),
                thumbnail,
            })
        })
        .collect())
}

async fn search_via_html(client: &Client, query: &str, limit: usize) -> Result<Vec<Track>, String> {
    let url = format!("https://www.youtube.com/results?search_query={}", urlencoding::encode(query));
    let html = client
        .get(&url)
        .header("User-Agent", "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/134.0.0.0 Safari/537.36")
        .header("Accept-Language", "id-ID,id;q=0.9,en-US;q=0.8")
        .send()
        .await
        .map_err(|e| e.to_string())?
        .text()
        .await
        .map_err(|e| e.to_string())?;

    let re = Regex::new(r"var ytInitialData = (\{.*?\});</script>").map_err(|e| e.to_string())?;
    let json_str = re
        .captures(&html)
        .and_then(|c| c.get(1))
        .map(|m| m.as_str())
        .ok_or_else(|| "Gagal membaca ytInitialData".to_string())?;

    let data: Value = serde_json::from_str(json_str).map_err(|e| e.to_string())?;
    let contents = data["contents"]["twoColumnSearchResultsRenderer"]["primaryContents"]
        ["sectionListRenderer"]["contents"]
        .as_array();

    let mut out = Vec::new();
    if let Some(sections) = contents {
        for sec in sections {
            if let Some(items) = sec["itemSectionRenderer"]["contents"].as_array() {
                for item in items {
                    let vr = &item["videoRenderer"];
                    let Some(video_id) = vr["videoId"].as_str() else { continue; };
                    let title = decode_html_entities(vr["title"]["runs"][0]["text"].as_str().unwrap_or("Tanpa Judul"));
                    let artist = decode_html_entities(
                        vr["ownerText"]["runs"][0]["text"]
                            .as_str()
                            .or_else(|| vr["longBylineText"]["runs"][0]["text"].as_str())
                            .unwrap_or("YouTube"),
                    );
                    let duration_sec = parse_clock_duration(vr["lengthText"]["simpleText"].as_str().unwrap_or(""));
                    out.push(Track {
                        track_key: format!("yt:{}", video_id),
                        source: "youtube".into(),
                        youtube_id: Some(video_id.to_string()),
                        spotify_id: None,
                        title,
                        artist,
                        album: "YouTube".into(),
                        duration_sec,
                        thumbnail: format!("https://i.ytimg.com/vi/{}/hqdefault.jpg", video_id),
                    });
                    if out.len() >= limit {
                        return Ok(out);
                    }
                }
            }
        }
    }
    Ok(out)
}
