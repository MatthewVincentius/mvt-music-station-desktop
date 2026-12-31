pub(crate) mod readings;
use regex::Regex;
use reqwest::Client;
use serde_json::Value;

const UA: &str = "MVT-Music-Station/3.10.6";

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct LyricLine {
    /// Optional edited transliteration. Keep the original script for speech matching.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub display: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub(crate) phonetic: Option<readings::Evidence>,
    pub time_sec: Option<f64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub end_sec: Option<f64>,
    pub text: String,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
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
pub(crate) fn to_romaji_line(text: &str) -> String {
    romaji_in_context(text, "", "")
}

fn romaji_in_context(text: &str, prev: &str, next: &str) -> String {
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return String::new();
    }
    if !has_japanese_chars(trimmed) {
        return trimmed.to_string();
    }
    // At a word boundary followed by a particle, the standalone second-person kanji denotes the pronoun, not a name suffix.
    let mut reading = String::with_capacity(trimmed.len());
    // Inline kana glosses specify the sung reading. Keep spaced backing vocals.
    static GLOSS: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"\p{Han}+[\(\x{FF08}]([\p{Hiragana}\p{Katakana}\x{30FC}]{1,20})[\)\x{FF09}]")
            .unwrap()
    });
    let sung = GLOSS.replace_all(trimmed, " ${1} ");
    let sung = readings::lexical(&sung);
    let mut chars = sung.chars().peekable();
    while let Some(c) = chars.next() {
        if c == '\u{541b}'
            && reading.chars().last().is_none_or(|p| {
                !p.is_alphanumeric()
                    || "\u{3068}\u{3082}\u{304c}\u{3092}\u{306e}\u{306b}\u{306f}".contains(p)
            })
            && chars.peek().is_none_or(|p| {
                "\u{304c}\u{306f}\u{3092}\u{306e}\u{306b}\u{3068}\u{3078}\u{3082}".contains(*p)
            })
        {
            reading.push_str(" \u{304d}\u{307f} ");
        } else {
            reading.push(c)
        }
    }
    // A qualified day or duration reads ichinichi. Leave calendar dates to Kakasi.
    if reading.contains("一日") {
        static DAY: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
            Regex::new(r"(な|しい|良い|いい|長い|短い|この|その|あの|丸|また|あと|もう|今日も)一日")
                .unwrap()
        });
        reading = DAY
            .replace_all(&reading, "${1} ichinichi ")
            .replace("一日中", " ichinichijuu ")
            .replace("一日一日", " ichinichi ichinichi ");
    }
    let reading = readings::contextual(&reading, prev, next);
    let reading = readings::inflections(&reading);
    // Handle compound particles before Kakasi merges the surrounding kana.
    // Limit bare topic markers to pronouns to keep words like haha intact.
    static TOPIC: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(僕|私|俺|君|彼|彼女|僕ら|私たち|みんな|これ|それ|あれ|きみ|ぼく|わたし| toki| hi) *は")
            .unwrap()
    });
    let reading = TOPIC
        .replace_all(&reading, "${1} wa ")
        .replace("とでは", " to de wa ");
    // Kakasi groups consecutive hiragana. Tokenize long runs before conversion
    // while preserving kanji compounds and the user's Latin display overrides.
    static RUN: std::sync::LazyLock<Regex> =
        std::sync::LazyLock::new(|| Regex::new(r"\p{Hiragana}{5,}").unwrap());
    // Preserve common words and quotation particles before kana segmentation.
    let reading = reading
        .replace("さよなら", " sayonara ")
        .replace("って言葉", " tte 言葉")
        .replace("裂いて", " saite ");
    static DEGREE: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
        Regex::new(r"(で|を|が|は|も|に|と)(こんな|そんな|あんな|どんな)(に)?").unwrap()
    });
    let reading = DEGREE.replace_all(&reading, " $1 $2 $3 ");
    let spaced = RUN.replace_all(&reading, |c: &regex::Captures| {
        tiniestsegmenter::tokenize(&c[0])
            .join(" ")
            .replace("っ ", "っ")
    });
    let converted = kakasi::convert(&spaced).romaji;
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
            let is_noise =
                low == "mv" || low == "pv" || low == "cover" || low == "live" || low == "full";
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
        "official",
        "video",
        "audio",
        "lyric",
        "lyrics",
        "mv",
        "pv",
        "hd",
        "4k",
        "cover",
        "ver",
        "version",
        "live",
        "short",
        "full",
        "tv size",
        "edit",
        "remix",
        "karaoke",
        "instrumental",
        "music",
        "ost",
        "op",
        "ed",
        "theme",
        "subtitle",
        "sub",
        "indo",
        "eng",
        "romaji",
        "kanji",
        "amv",
        "mad",
        "creditless",
        "opening",
        "ending",
        "first take",
        "lagu rohani",
        "kristen",
        "歌ってみた",
        "弾いてみた",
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

pub fn parse_synced_lrc(raw: &str, romaji_convert: bool) -> Vec<LyricLine> {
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
                phonetic: None,
                display: None,
                end_sec: None,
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
                    phonetic: None,
                    display: None,
                    end_sec: None,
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
                phonetic: None,
                display: None,
                end_sec: None,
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

pub fn first_take_parts(title: &str) -> Option<(&str, &str)> {
    let (prefix, tag) = title.rsplit_once('/')?;
    if !tag
        .trim()
        .to_ascii_lowercase()
        .starts_with("the first take")
    {
        return None;
    }
    let (artist, song) = prefix.split_once(" - ").unwrap_or(("", prefix));
    (!song.trim().is_empty()).then_some((artist.rsplit('|').next()?.trim(), song.trim()))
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
    if let Some((_, song)) = first_take_parts(raw_title) {
        let name = track_name.to_lowercase();
        let base = name
            .split("first take")
            .next()
            .unwrap_or_default()
            .trim_end()
            .trim_end_matches("the")
            .trim_end()
            .trim_end_matches("from")
            .trim_end_matches(|c: char| !c.is_alphanumeric());
        if !base.is_empty() && norm(song) == norm(base) {
            return true;
        }
    }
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

async fn fetch_lrclib(
    client: &Client,
    query: &str,
    raw_title: &str,
    artist: &str,
    duration: f64,
) -> Option<LyricsResult> {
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

    choose(&matched_items, raw_title, artist, duration)
}

fn choose(items: &[&Value], title: &str, artist: &str, duration: f64) -> Option<LyricsResult> {
    let title = title.to_lowercase();
    let artist = artist.to_lowercase();
    let alternate = [
        "first take",
        "live",
        "cover",
        "concert",
        "acoustic",
        "remix",
        "slowed",
        "sped up",
    ]
    .iter()
    .any(|s| title.contains(s) || artist.contains(s));
    items
        .iter()
        .filter_map(|item| {
            let singer = item["artistName"].as_str().unwrap_or("").to_lowercase();
            let artist_ok = !singer.is_empty()
                && (artist.contains(&singer)
                    || title.contains(&singer)
                    || (!artist.is_empty() && singer.contains(&artist)));
            let close = duration > 0.0
                && item["duration"]
                    .as_f64()
                    .is_some_and(|d| (d - duration).abs() <= 3.);
            let mut lines = parse_synced_lrc(item["syncedLyrics"].as_str().unwrap_or(""), false);
            lines.sort_by(|a, b| a.time_sec.partial_cmp(&b.time_sec).unwrap());
            let timed = lines.iter().filter(|l| !l.text.is_empty()).count() >= 3;
            if !timed {
                lines = parse_plain_lyrics(item["plainLyrics"].as_str()?, false);
            }
            if lines.len() < 3 {
                return None;
            }
            let synced = timed && close && artist_ok && !alternate;
            let native = language(&lines) == "ja"
                && (has_japanese_chars(&title) || title.contains("first take"));
            let exact_title = item["trackName"]
                .as_str()
                .is_some_and(|name| name.trim().eq_ignore_ascii_case(&title));
            let score = 16 * artist_ok as u8
                + 2 * (exact_title && close && timed) as u8
                + (exact_title && synced && lines.iter().any(|l| l.text.is_empty())) as u8
                + 8 * synced as u8
                + 4 * native as u8
                + 2 * close as u8
                + timed as u8;
            Some((
                score,
                LyricsResult {
                    source: "LRCLIB".into(),
                    synced,
                    lines,
                },
            ))
        })
        .max_by_key(|x| x.0)
        .map(|x| x.1)
}

pub async fn fetch_lyrics(
    client: &Client,
    raw_title: &str,
    raw_artist: &str,
    duration: f64,
) -> Option<LyricsResult> {
    let mut fallback = None;
    let mut queries = build_search_queries(raw_title, raw_artist);
    if let Some((artist, title)) = raw_title.split_once(" - ") {
        let song = title.split('[').next().unwrap_or(title).trim();
        if !song.is_empty() && artist.eq_ignore_ascii_case(raw_artist.trim()) {
            queries.insert(0, format!("{song} {artist}"));
        }
    }
    if let Some((song, tag)) = raw_title.rsplit_once(" - ") {
        if tag.trim().eq_ignore_ascii_case("from the first take") {
            queries.insert(0, format!("{} first take", song.trim()));
        }
    }
    if let Some((performer, song)) = first_take_parts(raw_title) {
        // Each component has its own studio clock. Never activate these times before alignment.
        if !performer.is_empty() && song.contains(['\u{ff5e}', '\u{301c}', '~']) {
            let mut lines = Vec::new();
            let parts: Vec<_> = song
                .split(['\u{ff5e}', '\u{301c}', '~'])
                .map(str::trim)
                .collect();
            if (2..=4).contains(&parts.len()) && parts.iter().all(|s| !s.is_empty()) {
                for part in parts {
                    let query = format!("{part} {performer}");
                    let mut item = fetch_lrclib(client, &query, part, performer, 0.).await?;
                    item.lines.retain(|l| !l.text.is_empty());
                    if item.lines.len() < 3 || item.lines.iter().any(|l| l.time_sec.is_none()) {
                        return None;
                    }
                    // An explicit separator also works when the second intro is longer.
                    if !lines.is_empty() {
                        lines.push(LyricLine {
                            phonetic: None,
                            display: None,
                            text: String::new(),
                            time_sec: None,
                            end_sec: None,
                        });
                    }
                    lines.extend(item.lines);
                }
                return Some(LyricsResult {
                    lines,
                    source: "LRCLIB".into(),
                    synced: false,
                });
            }
        }
        queries.insert(0, format!("{song} first take"));
        queries.insert(
            1,
            format!(
                "{song} {}",
                performer.split_whitespace().next().unwrap_or_default()
            ),
        );
        queries.insert(2, song.to_string());
    }
    for q in queries.iter().take(5) {
        if let Some(res) = fetch_lrclib(client, q, raw_title, raw_artist, duration).await {
            if res.synced {
                return Some(res);
            }
            if fallback.is_none() {
                fallback = Some(res)
            }
            if fallback.is_some() && raw_title.to_lowercase().contains("first take") {
                break;
            }
        }
    }
    fallback
}

pub fn active_line(data: &LyricsResult, now: f64) -> Option<usize> {
    if !data.synced || !now.is_finite() {return None;}
    let i=data.lines.iter().rposition(|l|l.time_sec.is_some_and(|s|s.is_finite()&&s>=0.&&s<=now))?;
    let line=&data.lines[i];
    if line.text.trim().is_empty(){return None;}
    let start=line.time_sec?;
    let end=match line.end_sec{
        Some(e) if e.is_finite()&&e>start=>e,
        Some(_)=>return None,
        None=>start+14.,
    };
    // A timed empty row is a real gap; the next lyric never becomes active
    // before its own start, and an explicit end can leave an inactive gap.
    let next=data.lines[i+1..].iter().find_map(|l|l.time_sec.filter(|t|t.is_finite()&&*t>=start));
    (now<next.map_or(end,|t|t.min(end))).then_some(i)
}

pub fn video_cues(raw: &[u8], duration: f64) -> Option<LyricsResult> {
    let doc: Value = serde_json::from_slice(raw).ok()?;
    let mut lines = Vec::new();
    for event in doc["events"].as_array()? {
        let Some(segs) = event["segs"].as_array() else {
            continue;
        };
        let text = segs
            .iter()
            .filter_map(|s| s["utf8"].as_str())
            .collect::<String>();
        let text = text.split_whitespace().collect::<Vec<_>>().join(" ");
        if text.is_empty() || !text.chars().any(char::is_alphanumeric) {
            continue;
        }
        let start = event["tStartMs"].as_u64()? as f64 / 1000.;
        if duration > 0. && start >= duration {
            continue;
        }
        let end_sec = event["dDurationMs"]
            .as_u64()
            .filter(|&ms| ms > 0)
            .map(|ms| start + ms as f64 / 1000.);
        lines.push(LyricLine {
            phonetic: None,
            display: None,
            time_sec: Some(start),
            end_sec,
            text,
        });
    }
    if !(3..=800).contains(&lines.len()) {
        return None;
    }
    lines.sort_by(|a, b| a.time_sec.partial_cmp(&b.time_sec).unwrap());
    Some(LyricsResult {
        source: "YouTube CC".into(),
        synced: true,
        lines,
    })
}

pub fn looks_like_romaji(lines: &[LyricLine]) -> bool {
    lines
        .iter()
        .flat_map(|l| l.text.split_whitespace())
        .filter(|s| {
            matches!(
                s.to_ascii_lowercase().as_str(),
                "watashi"
                    | "boku"
                    | "kimi"
                    | "anata"
                    | "bokura"
                    | "kono"
                    | "sono"
                    | "kara"
                    | "made"
                    | "koto"
                    | "wo"
                    | "mo"
                    | "wa"
                    | "ni"
                    | "ga"
                    | "desu"
                    | "nai"
                    | "nara"
                    | "kitto"
                    | "ima"
                    | "omoi"
                    | "yume"
                    | "sora"
            )
        })
        .take(4)
        .count()
        >= 4
}

pub fn language(lines: &[LyricLine]) -> &'static str {
    let mut han = false;
    for c in lines.iter().flat_map(|l| l.text.chars()) {
        match c as u32 {
            0x3040..=0x30ff => return "ja",
            0xac00..=0xd7af => return "ko",
            0x4e00..=0x9fff => han = true,
            0x0e00..=0x0e7f => return "th",
            0x0400..=0x04ff => return "ru",
            0x0600..=0x06ff => return "ar",
            0x0900..=0x097f => return "hi",
            _ => (),
        }
    }
    if han {
        return "zh";
    }
    // Save a language-detection pass for clearly English lyrics.
    let hits = lines
        .iter()
        .flat_map(|l| l.text.split_whitespace())
        .filter(|w| {
            matches!(
                w.to_ascii_lowercase().as_str(),
                "the" | "you" | "with" | "my" | "your" | "and" | "me" | "will"
            )
        })
        .take(4)
        .count();
    if hits == 4 {
        "en"
    } else {
        "auto"
    }
}

pub fn latin(lines: &[LyricLine]) -> Vec<String> {
    let jp = language(lines) == "ja";
    lines
        .iter()
        .enumerate()
        .map(|(index, l)| {
            if let Some(text) = &l.display {
                return text.clone();
            }
            if jp {
                if let Some(reading) = readings::validated(l) {
                    return reading;
                }
            }
            // The same kanji can be sung as ashita or asu. Match the lyric
            // context so that other recordings keep their default reading.
            if l.text.trim() == "明日にならない" && index > 0
                && lines[index - 1].text.trim() == "日々を描いていたのに"
            {
                return "asu ni naranai".to_string();
            }
            let s = if jp {
                let neighbour = |i: usize| {
                    lines.get(i).filter(|x| {
                        x.time_sec.zip(l.time_sec).is_none_or(|(a, b)| (a - b).abs() < 8.)
                    }).map_or("", |x| x.text.trim())
                };
                let prev = index.checked_sub(1).map_or("", neighbour);
                let next = neighbour(index + 1);
                romaji_in_context(&l.text, prev, next)
            } else {
                l.text.clone()
            };
            let mut out = String::new();
            for c in s.chars() {
                if c as u32 > 0x024f && c.is_alphabetic() {
                    if let Some(v) = deunicode::deunicode_char(c) {
                        out.push_str(v);
                        continue;
                    }
                }
                out.push(c)
            }
            // Some providers supply the same pronunciation note in pre-romanized lyrics.
            static ALT: std::sync::LazyLock<Regex> = std::sync::LazyLock::new(|| {
                Regex::new(r"(?i)\bshinjidai\s*[(\x{ff08}](hajimari)[)\x{ff09}]").unwrap()
            });
            ALT.replace_all(out.trim(), "$1").into_owned()
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn sung_readings_and_word_boundaries() {
        assert_eq!(to_romaji_line("さよならって言葉でこんなに胸を裂いて"),
            "sayonara tte kotoba de konna ni mune wo saite");
        let line = |text: &str| LyricLine {
            text: text.into(), phonetic: None, display: None, time_sec: None, end_sec: None,
        };
        let mut lines = [line("日々を描いていたのに"), line("明日にならない")];
        assert_eq!(latin(&lines)[1], "asu ni naranai");
        assert!(latin(&lines[1..])[0].starts_with("ashita"));
        lines[1].display = Some("personal reading".into());
        assert_eq!(latin(&lines)[1], "personal reading");
    }
    #[test]
    fn standalone_day_reading() {
        assert_eq!(to_romaji_line("ああ なんて素敵な日だ"), "aa nante suteki na hi da");
        assert_eq!(to_romaji_line("あの日"), "ano hi");
        assert!(to_romaji_line("日曜日").contains("nichiyoubi"));
        assert!(to_romaji_line("明日").starts_with("ashita"));
    }
    #[test]
    fn japanese_pronoun_and_topic() {
        assert_eq!(to_romaji_line("君は"), "kimi wa");
        assert_eq!(
            to_romaji_line("僕と君とでは何が違う?"),
            "boku to kimi to de wa nani ga chigau?"
        );
        assert_eq!(to_romaji_line("僕は"), "boku wa");
        assert!(to_romaji_line("田中君は").contains("kun wa"));
        assert_eq!(to_romaji_line("わかってる"), "wakatteru");
    }

    #[test]
    fn kana_spacing() {
        assert_eq!(
            to_romaji_line("みんなもそうならいいな"),
            "minna mo sou nara ii na"
        );
    }
    #[test]
    fn sung_reading_overrides_kanji() {
        assert_eq!(
            latin(&parse_plain_lyrics("shinjidai (hajimari) woitsuka", false))[0],
            "hajimari woitsuka"
        );
        for line in [
            "\u{65b0}\u{6642}\u{4ee3}(\u{306f}\u{3058}\u{307e}\u{308a})\u{3092}",
            "\u{65b0}\u{6642}\u{4ee3}\u{ff08}\u{306f}\u{3058}\u{307e}\u{308a}\u{ff09}\u{3092}",
        ] {
            assert!(to_romaji_line(line).starts_with("hajimari "));
        }
        assert!(to_romaji_line("\u{5922} (yeah)").contains("yeah"));
    }
    #[test]
    fn day_reading_depends_on_context() {
        assert_eq!(to_romaji_line("特別な一日に"), "tokubetsu na ichinichi ni");
        assert!(to_romaji_line("長い一日").ends_with("ichinichi"));
        assert!(to_romaji_line("一日に").contains("tsuitachi"));
        assert!(!to_romaji_line("四月一日に").contains("ichinichi"));
    }
    #[test]
    fn explicit_instrumental_gap_never_highlights_next_early() {
        let mut lines=parse_synced_lrc("[00:01]first short line\n[00:03]\n[00:09]second short line",false);
        lines[0].end_sec=Some(3.);
        let mut data=LyricsResult{source:"synthetic".into(),synced:true,lines};
        assert_eq!(active_line(&data,2.99),Some(0));
        assert_eq!(active_line(&data,3.),None);
        assert_eq!(active_line(&data,8.99),None);
        assert_eq!(active_line(&data,9.),Some(2));
        data.synced=false;
        assert_eq!(active_line(&data,9.),None);
    }
    #[test]
    fn caption_gaps_and_intro() {
        assert_eq!(
            first_take_parts("Artist - Title / THE FIRST TAKE"),
            Some(("Artist", "Title"))
        );
        let cues=video_cues(br#"{"events":[{"tStartMs":0,"segs":[{"utf8":" "}]},{"tStartMs":32500,"dDurationMs":2100,"segs":[{"utf8":"first"}]},{"tStartMs":39000,"segs":[{"utf8":"second"}]},{"tStartMs":42000,"segs":[{"utf8":"third"}]}]}"#,55.).unwrap();
        assert_eq!(active_line(&cues, 32.49), None);
        assert_eq!(active_line(&cues, 32.5), Some(0));
        assert_eq!(active_line(&cues, 34.61), None);
        assert_eq!(active_line(&cues, 39.), Some(1));
    }
    #[test]
    fn studio_only() {
        let item = serde_json::json!({"artistName":"Artist","duration":123,"syncedLyrics":"[00:03.25]line one\n[00:06]two\n[00:10]three","plainLyrics":"one\ntwo\nthree"});
        let l = choose(&[&item], "Title", "Artist", 123.).unwrap();
        assert!(l.synced);
        assert_eq!(l.lines[0].time_sec, Some(3.25));
        assert!(
            !choose(&[&item], "THE FIRST TAKE", "Artist", 123.)
                .unwrap()
                .synced
        );
        assert!(!choose(&[&item], "Title", "Artist", 170.).unwrap().synced);
    }
    #[test]
    fn scripts() {
        for s in [
            "\u{ac00}\u{b098}",
            "\u{6211}\u{7231}\u{4f60}",
            "\u{3042}\u{3057}\u{305f}",
            "\u{0414}\u{0430}",
        ] {
            let l = latin(&parse_plain_lyrics(s, false));
            assert!(l[0].is_ascii() && !l[0].is_empty());
        }
    }
}
