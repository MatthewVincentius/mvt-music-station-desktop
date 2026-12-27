use regex::Regex;
use reqwest::Client;
use serde_json::Value;

const UA: &str = "MVT-Music-Station/3.10.6";

#[derive(Debug, Clone)]
pub struct LyricLine {
    pub time_sec: Option<f64>,
    pub text: String,
}

#[derive(Debug, Clone)]
pub struct LyricsResult {
    pub source: String,
    pub synced: bool,
    pub lines: Vec<LyricLine>,
}

fn has_japanese_chars(text: &str) -> bool {
    text.chars().any(|ch| {
        let code = ch as u32;
        (0x3040..=0x30FF).contains(&code)
            || (0x31F0..=0x31FF).contains(&code)
            || (0x3400..=0x4DBF).contains(&code)
            || (0x4E00..=0x9FFF).contains(&code)
    })
}

fn has_non_latin_ratio(text: &str) -> f32 {
    let mut non_latin = 0usize;
    let mut letters = 0usize;
    for ch in text.chars() {
        let code = ch as u32;
        let is_cjk_or_kana_or_hangul = (0x3040..=0x30FF).contains(&code)
            || (0x31F0..=0x31FF).contains(&code)
            || (0x3400..=0x4DBF).contains(&code)
            || (0x4E00..=0x9FFF).contains(&code)
            || (0xAC00..=0xD7AF).contains(&code)
            || (0x1100..=0x11FF).contains(&code);
        if is_cjk_or_kana_or_hangul {
            non_latin += 1;
            letters += 1;
        } else if ch.is_alphabetic() {
            letters += 1;
        }
    }
    if letters == 0 {
        return 1.0;
    }
    non_latin as f32 / letters as f32
}

/// True jika lirik sudah dominan huruf Latin / Romaji / alfabet.
pub fn is_latin_lyrics(text: &str) -> bool {
    let trimmed = text.trim();
    if trimmed.len() < 20 {
        return false;
    }
    has_non_latin_ratio(trimmed) < 0.05
}

/// Konversi otomatis baris Kanji/Hiragana/Katakana menjadi Romaji dengan kakasi.
fn to_romaji_line(text: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if !has_japanese_chars(trimmed) {
        return trimmed.to_string();
    }
    let converted = kakasi::convert(trimmed).romaji;
    // Rapikan spasi ganda dan tanda baca
    converted
        .replace("　", " ")
        .replace("、", ", ")
        .replace("。", ".")
        .replace("！", "!")
        .replace("？", "?")
        .replace("’", "'")
        .replace("（", " (")
        .replace("）", ") ")
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
}

/// Bersihkan judul lagu YouTube dari embel-embel cover, MV, nama channel, serta ekstrak judul
/// di dalam kurung Jepang 『...』 / 「...」 seperti:
///   優里『ベテルギウス』Official Music Video  -> "ベテルギウス"
///   【MV】君の恋人になったら / ...           -> "君の恋人になったら"
pub fn build_search_queries(raw_title: &str, raw_artist: &str) -> Vec<String> {
    let mut candidates: Vec<String> = Vec::new();
    let mut add = |q: String| {
        let norm = q.split_whitespace().collect::<Vec<_>>().join(" ");
        if norm.len() >= 2 && !candidates.iter().any(|x| x.eq_ignore_ascii_case(&norm)) {
            candidates.push(norm);
        }
    };

    // Buang metadata setelah '•' (mis. "GKDI Worship • 8 jt x ditonton" atau "Lagu • Jacqlien Celosse")
    let raw_artist_trimmed = raw_artist
        .split('•')
        .next()
        .unwrap_or(raw_artist)
        .replace(" - Topic", "")
        .replace("VEVO", "")
        .replace("Official", "")
        .replace("Channel", "")
        .trim()
        .to_string();
    let artist_clean = if raw_artist_trimmed.eq_ignore_ascii_case("youtube")
        || raw_artist_trimmed.eq_ignore_ascii_case("unknown")
        || raw_artist_trimmed.eq_ignore_ascii_case("lagu")
        || raw_artist_trimmed.eq_ignore_ascii_case("song")
    {
        String::new()
    } else {
        raw_artist_trimmed
    };

    // Jika format artist seperti "Lagu • Jacqlien Celosse", ambil sisi kanan sebagai cadangan
    let artist_alt = raw_artist
        .split('•')
        .nth(1)
        .map(str::trim)
        .filter(|s| {
            let low = s.to_ascii_lowercase();
            !s.is_empty() && !low.contains("ditonton") && !low.contains("views")
        })
        .map(String::from);

    // 1. Ekstrak judul di dalam tanda kutip Jepang 『...』 atau 「...」
    let mut quoted_title: Option<String> = None;
    if let Ok(re_jp_quote) = Regex::new(r"[『「]([^』」]{1,60})[』」]") {
        for cap in re_jp_quote.captures_iter(raw_title) {
            let inner = cap[1].trim();
            let low = inner.to_ascii_lowercase();
            let is_noise = low == "mv" || low == "pv" || low == "cover" || low == "live" || low == "full";
            if !inner.is_empty() && !is_noise {
                quoted_title = Some(inner.to_string());
                break;
            }
        }
    }

    // 2. Ekstrak petunjuk artis / judul alternatif di dalam tanda kurung
    //    (mis. "(EGOIST)" atau "(Hari Ini Kurasa Bahagia)")
    let mut bracket_hints: Vec<String> = Vec::new();
    let noise_words = [
        "official", "video", "audio", "lyric", "lyrics", "mv", "pv", "hd", "4k", "cover",
        "ver", "version", "live", "short", "full", "tv size", "edit", "remix", "karaoke",
        "instrumental", "music", "ost", "op", "ed", "theme", "subtitle", "sub", "indo",
        "eng", "romaji", "kanji", "amv", "mad", "creditless", "opening", "ending",
        "first take", "lagu rohani", "kristen", "歌ってみた", "弾いてみた",
    ];
    if let Ok(re_paren) = Regex::new(r"[(\[【]([^)\]】]{2,50})[)\]】]") {
        for cap in re_paren.captures_iter(raw_title) {
            let inner = cap[1].trim();
            let low = inner.to_ascii_lowercase();
            if !noise_words.iter().any(|w| low.contains(w)) {
                bracket_hints.push(inner.to_string());
            }
        }
    }
    let bracket_artist = bracket_hints.first().cloned();
    let is_first_take_artist = artist_clean.to_ascii_lowercase().contains("first take");

    // 3. Judul bersih umum (potong sebelum pipe '|', hapus bracket noise, tail cover/MV/THE FIRST TAKE, gelombang ~)
    let mut cleaned = raw_title
        .split('|')
        .next()
        .unwrap_or(raw_title)
        .split('｜')
        .next()
        .unwrap_or(raw_title)
        .to_string();
    if let Ok(re_paren) = Regex::new(r"[(\[【]([^)\]】]{1,55})[)\]】]") {
        cleaned = re_paren
            .replace_all(&cleaned, |caps: &regex::Captures| {
                let inner = caps[1].trim().to_ascii_lowercase();
                if noise_words.iter().any(|w| inner.contains(w)) || inner.len() <= 35 {
                    " ".to_string()
                } else {
                    caps[0].to_string()
                }
            })
            .to_string();
    }
    if let Ok(re_cover_tail) = Regex::new(
        r"(?i)\s[-–—/]\s*.*?(?:cover|歌ってみた|ver\.?|official|mv|lyrics?|music\s+video|the\s+first\s+take|first\s+take).*$",
    ) {
        cleaned = re_cover_tail.replace(&cleaned, "").to_string();
    }
    if let Ok(re_bare) = Regex::new(
        r"(?i)\b(?:cover\.?|歌ってみた|official\s+music\s+video|official\s+video|official\s+audio|music\s+video|lyric\s+video|lyrics?|from\s+the\s+first\s+take|the\s+first\s+take)\b",
    ) {
        cleaned = re_bare.replace_all(&cleaned, " ").to_string();
    }
    cleaned = cleaned
        .replace('〜', " ")
        .replace('～', " ")
        .replace('~', " ")
        .replace('『', " ")
        .replace('』', " ")
        .replace('「', " ")
        .replace('」', " ");
    let cleaned = cleaned.split_whitespace().collect::<Vec<_>>().join(" ");

    // Prioritas query: judul dalam 『...』/「...」 paling akurat!
    if let Some(ref qt) = quoted_title {
        if !artist_clean.is_empty() && !is_first_take_artist {
            add(format!("{} {}", qt, artist_clean));
        }
        if let Some(ref aa) = artist_alt {
            add(format!("{} {}", qt, aa));
        }
        if let Some(ref ba) = bracket_artist {
            add(format!("{} {}", qt, ba));
        }
        add(qt.clone());
        let qt_romaji = to_romaji_line(qt);
        if qt_romaji != *qt {
            if !artist_clean.is_empty() && !is_first_take_artist {
                add(format!("{} {}", qt_romaji, artist_clean));
            }
            add(qt_romaji);
        }
    }

    // Jika judul berformat "Artis - Judul" (contoh: "さユり - 航海の唄 / THE FIRST TAKE")
    if let Some((left, right)) = cleaned.split_once(" - ") {
        let l = left.trim();
        let r = right.trim();
        if !r.is_empty() && !r.to_ascii_lowercase().contains("cover") {
            if !l.is_empty() {
                add(format!("{} {}", r, l));
            }
            if !artist_clean.is_empty() && !is_first_take_artist {
                add(format!("{} {}", r, artist_clean));
            }
            add(r.to_string());
        }
        if !l.is_empty() {
            if !r.is_empty() {
                add(format!("{} {}", l, r));
            }
            add(l.to_string());
        }
    }

    if let Some(ref ba) = bracket_artist {
        add(format!("{} {}", cleaned, ba));
    }
    if !artist_clean.is_empty() && !is_first_take_artist {
        add(format!("{} {}", cleaned, artist_clean));
    }
    if let Some(ref aa) = artist_alt {
        add(format!("{} {}", cleaned, aa));
    }
    add(cleaned.clone());

    // Coba juga judul alternatif di dalam tanda kurung (mis. "Hari Ini Kurasa Bahagia")
    for hint in &bracket_hints {
        if hint.split_whitespace().count() >= 2 {
            add(hint.clone());
        }
    }

    candidates
}

fn parse_synced_lrc(raw: &str, romaji_convert: bool) -> Vec<LyricLine> {
    let re = Regex::new(r"^\[(\d{1,2}):(\d{2})(?:[.:](\d{1,3}))?\]\s*(.*)$").unwrap();
    let mut lines = Vec::new();
    for line in raw.lines() {
        let t = line.trim();
        if let Some(cap) = re.captures(t) {
            let min: f64 = cap[1].parse().unwrap_or(0.0);
            let sec: f64 = cap[2].parse().unwrap_or(0.0);
            let frac: f64 = cap
                .get(3)
                .map(|m| {
                    let s = m.as_str();
                    let denom = match s.len() {
                        1 => 10.0,
                        2 => 100.0,
                        _ => 1000.0,
                    };
                    s.parse::<f64>().unwrap_or(0.0) / denom
                })
                .unwrap_or(0.0);
            let raw_text = cap[4].trim();
            let text = if romaji_convert {
                to_romaji_line(raw_text)
            } else {
                raw_text.to_string()
            };
            lines.push(LyricLine {
                time_sec: Some(min * 60.0 + sec + frac),
                text,
            });
        }
    }
    lines
}

fn parse_plain_lyrics(raw: &str, romaji_convert: bool) -> Vec<LyricLine> {
    let mut lines = Vec::new();
    let mut prev_empty = true;
    for line in raw.lines() {
        let t = line.trim();
        if t.is_empty() {
            if !prev_empty {
                lines.push(LyricLine {
                    time_sec: None,
                    text: String::new(),
                });
                prev_empty = true;
            }
        } else {
            let text = if romaji_convert {
                to_romaji_line(t)
            } else {
                t.to_string()
            };
            lines.push(LyricLine {
                time_sec: None,
                text,
            });
            prev_empty = false;
        }
    }
    while lines.last().map(|l| l.text.is_empty()).unwrap_or(false) {
        lines.pop();
    }
    lines
}

fn item_matches_title(item: &Value, raw_title: &str) -> bool {
    let track_name = item["trackName"]
        .as_str()
        .or_else(|| item["name"].as_str())
        .unwrap_or("")
        .trim();
    if track_name.is_empty() {
        return true;
    }
    let norm = |s: &str| -> String {
        s.chars()
            .filter(|c| c.is_alphanumeric())
            .collect::<String>()
            .to_lowercase()
    };
    let cand = norm(track_name);
    let cand_rom = norm(&to_romaji_line(track_name));
    let raw_norm = norm(raw_title);
    let raw_rom = norm(&to_romaji_line(raw_title));
    if cand.len() >= 2 && (raw_norm.contains(&cand) || cand.contains(&raw_norm)) {
        return true;
    }
    if cand_rom.len() >= 3 && (raw_rom.contains(&cand_rom) || cand_rom.contains(&raw_rom)) {
        return true;
    }
    false
}

async fn fetch_lrclib(client: &Client, query: &str, raw_title: &str) -> Option<LyricsResult> {
    let q = query.trim();
    if q.is_empty() {
        return None;
    }
    let url = format!("https://lrclib.net/api/search?q={}", urlencoding::encode(q));
    let resp = client
        .get(&url)
        .header("User-Agent", UA)
        .timeout(std::time::Duration::from_secs(6))
        .send()
        .await
        .ok()?;
    if !resp.status().is_success() {
        return None;
    }
    let arr = resp.json::<Value>().await.ok()?;
    let all_items = arr.as_array()?;
    let matched_items: Vec<&Value> = all_items
        .iter()
        .filter(|it| item_matches_title(it, raw_title))
        .collect();
    if matched_items.is_empty() {
        return None;
    }

    // 1. Prioritas tertinggi: plain/synced yang sudah Latin/Romaji asli (judul wajib cocok!)
    for item in &matched_items {
        if let Some(plain) = item["plainLyrics"].as_str() {
            if is_latin_lyrics(plain) {
                let lines = parse_plain_lyrics(plain, false);
                if lines.len() >= 3 {
                    return Some(LyricsResult {
                        source: "LRCLIB".into(),
                        synced: false,
                        lines,
                    });
                }
            }
        }
        if let Some(synced) = item["syncedLyrics"].as_str() {
            if is_latin_lyrics(synced) {
                let lines = parse_synced_lrc(synced, false);
                if lines.len() >= 3 {
                    return Some(LyricsResult {
                        source: "LRCLIB".into(),
                        synced: false,
                        lines,
                    });
                }
            }
        }
    }

    // 2. Jepang (Kanji/Kana) -> otomatis konversi ke 100% Romaji via kakasi! (judul wajib cocok!)
    for item in &matched_items {
        if let Some(plain) = item["plainLyrics"].as_str() {
            if has_japanese_chars(plain) && plain.trim().len() >= 20 {
                let lines = parse_plain_lyrics(plain, true);
                if lines.len() >= 3 {
                    return Some(LyricsResult {
                        source: "LRCLIB → Romaji".into(),
                        synced: false,
                        lines,
                    });
                }
            }
        }
        if let Some(synced) = item["syncedLyrics"].as_str() {
            if has_japanese_chars(synced) && synced.trim().len() >= 20 {
                let lines = parse_synced_lrc(synced, true);
                if lines.len() >= 3 {
                    return Some(LyricsResult {
                        source: "LRCLIB → Romaji".into(),
                        synced: false,
                        lines,
                    });
                }
            }
        }
    }

    None
}

pub async fn fetch_romaji_lyrics(
    client: &Client,
    raw_title: &str,
    raw_artist: &str,
) -> Option<LyricsResult> {
    let queries = build_search_queries(raw_title, raw_artist);
    for q in &queries {
        if let Some(res) = fetch_lrclib(client, q, raw_title).await {
            return Some(res);
        }
    }
    None
}
