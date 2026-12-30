use super::{to_romaji_line, LyricLine};
use sha2::{Digest, Sha256};

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Evidence {
    digest: [u8; 32],
    reading: String,
}

fn digest(line: &LyricLine) -> [u8; 32] {
    let mut hash = Sha256::new();
    hash.update(b"mvt-ja-reading-v1");
    for time in [line.time_sec, line.end_sec] {
        hash.update(time.unwrap_or(-1.).to_le_bytes());
    }
    hash.update(line.text.as_bytes());
    hash.finalize().into()
}

pub(super) fn validated(line: &LyricLine) -> Option<String> {
    let evidence = line.phonetic.as_ref()?;
    (evidence.digest == digest(line)).then(|| evidence.reading.clone())
}

fn ends(text: &str, forms: &[&str]) -> bool {
    forms.iter().any(|form| text.ends_with(form))
}

fn starts(text: &str, forms: &[&str]) -> bool {
    forms.iter().any(|form| text.starts_with(form))
}

fn standalone(left: &str, c: char, right: &str) -> bool {
    if right.starts_with(['（', '(', '々'])
        || left.ends_with(|x: char| x.is_numeric() || "一二三四五六七八九十百千何毎".contains(x))
    {
        return false;
    }
    match c {
        '時' => {
            !starts(
                right,
                &[
                    "間", "計", "代", "刻", "期", "差", "限", "速", "空", "点", "給", "雨", "折",
                    "々", "にゃ",
                ],
            ) && !ends(
                left,
                &[
                    "同", "当", "一", "臨", "定", "時", "常", "正", "随", "瞬", "午前", "午後",
                    "日",
                ],
            )
        }
        '日' => {
            !starts(
                right,
                &[
                    "曜", "本", "記", "常", "付", "程", "中", "光", "差", "暮", "帰", "出", "焼",
                    "々", "向", "陰", "比", "替", "和", "没", "月", "数", "間", "夜", "時", "課",
                    "刊", "誌", "米", "当", "用品",
                ],
            ) && !ends(
                left,
                &[
                    "今", "明", "昨", "平", "休", "記念", "誕生", "終", "連", "初", "翌", "朝",
                    "夕", "先", "春", "夏", "秋", "冬",
                ],
            )
        }
        _ => false,
    }
}

// Only resolve grammatical heads. Keep counters, dates, suffixes and
// dictionary compounds intact, even if a neighbouring line ends in kana.
pub(super) fn contextual(text: &str, prev: &str, next: &str) -> String {
    if !text.contains(['時', '日']) {
        return text.to_owned();
    }
    let mut out = String::with_capacity(text.len());
    for (i, c) in text.char_indices() {
        if !matches!(c, '時' | '日') {
            out.push(c);
            continue;
        }
        let left = &text[..i];
        let right = &text[i + c.len_utf8()..];
        if !standalone(left, c, right) {
            out.push(c);
            continue;
        }
        let l = if left.is_empty() { prev } else { left };
        let r = if right.is_empty() { next } else { right };
        // A neighbouring timed cue is weaker evidence than a suffix in the
        // same clause. Do not split a new compound at the start of a cue.
        if left.is_empty() && right.starts_with(|x: char| matches!(x, '一'..='龯')) {
            out.push(c);
            continue;
        }
        let modifier = ends(
            l,
            &[
                "同じ",
                "あの",
                "その",
                "この",
                "どの",
                "ある",
                "くる",
                "いた",
                "った",
                "した",
                "ない",
                "しい",
                "かった",
                "たい",
                "な",
                "の",
                "る",
                "た",
                "い",
                "う",
                "す",
                "く",
                "む",
                "ぶ",
                "ぐ",
                "つ",
                "ぬ",
                "ら",
                "と",
            ],
        );
        let particle = starts(
            r,
            &[
                "が", "は", "も", "を", "へ", "に", "で", "と", "だ", "の", "から", "まで", "こそ",
                "さえ", "だけ", "なら", "、", "。", "！", "？",
            ],
        );
        let boundary = left.is_empty() || left.ends_with(|x: char| !x.is_alphanumeric());
        if modifier || (boundary && particle) {
            out.push_str(if c == '時' { " toki " } else { " hi " });
        } else {
            out.push(c)
        }
    }
    out
}

fn compact(s: &str) -> String {
    s.chars()
        .filter(char::is_ascii_alphabetic)
        .map(|x| x.to_ascii_lowercase())
        .collect()
}

// Only accept a complete phonetic match with context on at least one side.
// The ambiguous word must be transcribed in kana. Any remaining kanji
// must match the source literally on both sides of that word.
const ALTERNATIVES: &[(&str, [&str; 2])] = &[
    ("時間", ["jikan", "toki"]),
    ("明日", ["ashita", "asu"]),
    ("今日", ["kyou", "konjitsu"]),
    ("時", ["toki", "ji"]),
    ("日", ["hi", "nichi"]),
    ("運命", ["unmei", "sadame"]),
    ("永遠", ["eien", "towa"]),
    ("宇宙", ["uchuu", "sora"]),
    ("現在", ["genzai", "ima"]),
    ("瞬間", ["shunkan", "toki"]),
    ("生命", ["seimei", "inochi"]),
    ("未来", ["mirai", "asu"]),
];

pub(crate) fn ambiguous(text: &str) -> bool {
    ALTERNATIVES.iter().any(|(word, _)| text.contains(word))
}

pub(crate) fn confirm(line: &mut LyricLine, kana: &str, confidence: f64) -> bool {
    if line.display.is_some()
        || line.time_sec.is_none()
        || !(0.85..=1.).contains(&confidence)
        || kana
            .chars()
            .any(|c| c.is_alphabetic() && !matches!(c, 'ぁ'..='ヿ' | '一'..='龯'))
        || line.text.contains(['(', '（'])
        || line.text.len() > 600
        || kana.len() > 900
    {
        return false;
    }
    let heard = compact(&to_romaji_line(kana));
    let mut matched = None;
    for &(word, choices) in ALTERNATIVES {
        let Some((left, right)) = line.text.split_once(word) else {
            continue;
        };
        if right.contains(word)
            || (word.chars().count() == 1 && !standalone(left, word.chars().next().unwrap(), right))
        {
            continue;
        }
        if kana.contains(|c: char| matches!(c, '一'..='龯')) {
            let Some(spoken) = kana
                .trim_end_matches(['。', '、'])
                .strip_prefix(left)
                .and_then(|rest| rest.strip_suffix(right))
            else {
                continue;
            };
            if spoken.is_empty() || !spoken.chars().all(|c| matches!(c, 'ぁ'..='ヿ')) {
                continue;
            }
        }
        for choice in choices {
            let candidate = to_romaji_line(&format!("{left} {choice} {right}"));
            if heard.len() >= choice.len() + 4 && compact(&candidate) == heard {
                if matched.as_ref().is_some_and(|old| old != &candidate) {
                    return false;
                }
                matched = Some(candidate);
            }
        }
    }
    if let Some(reading) = matched {
        line.phonetic = Some(Evidence {
            digest: digest(line),
            reading,
        });
        return true;
    }
    false
}
#[cfg(test)]
mod tests;

// Resolve lexical units before isolating day/time heads. Explicit annotations
// have already been converted to a space-delimited kana span at this point.
pub(super) fn lexical(text: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static UNITS: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"こんにちは|日時|日の出|二?十四日|十日|[六八]時間?|一日に[一二三四五六七八九十何数]+[回度食錠枚]|\p{Han}っ[たて]|生の(?:声|音|魚|肉|野菜)|[扉窓戸]が開く|[風雨雪]が止む|彼の|な人"
    ).unwrap()
    });
    let words = UNITS.replace_all(text, |caps: &regex::Captures| {
        let word = &caps[0];
        let left = &text[..caps.get(0).unwrap().start()];
        match word {
            "こんにちは" => " konnichiwa ".into(),
            "日時" if !ends(left, &["今", "明", "昨", "先", "毎"]) => " nichiji ".into(),
            "日の出"
                if !text[caps.get(0).unwrap().end()..].starts_with(['会', '来', '発'])
                    && !ends(
                        left,
                        &["今", "明", "昨", "先", "毎", "あの", "この", "どの"],
                    ) =>
            {
                " hinode ".into()
            }
            "十日" if !ends(left, &["二", "三"]) => " tooka ".into(),
            "二十四日" => " nijuuyokka ".into(),
            "十四日" => " juuyokka ".into(),
            "六時" | "八時" | "六時間" | "八時間" => format!(
                "{}{} ",
                if word.starts_with('六') {
                    "roku"
                } else {
                    "hachi"
                },
                if word.ends_with('間') { "jikan" } else { "ji" }
            ),
            "彼の" if left.is_empty() || !left.ends_with(|c: char| matches!(c, '一'..='龯')) => {
                " kare no ".into()
            }
            "な人"
                if !text[caps.get(0).unwrap().end()..]
                    .starts_with(|c: char| matches!(c, '一'..='龯')) =>
            {
                "な hito ".into()
            }
            _ if word.ends_with("が止む") => format!("{}が yamu ", word.chars().next().unwrap()),
            _ if word.contains('っ') => {
                let kana = kakasi::convert(word).hiragana.replace(' ', "");
                if kana.contains('っ') && !kana.contains(|c: char| matches!(c, '一'..='龯')) {
                    format!(" {} ", kakasi::convert(kana).romaji)
                } else {
                    word.to_owned()
                }
            }
            _ if word.starts_with("一日に") && !left.ends_with('月') => {
                format!(" ichinichi に{}", &word["一日に".len()..])
            }
            _ if word.starts_with("生の")
                && !left.ends_with(|c: char| matches!(c, '一'..='龯')) =>
            {
                format!(" nama の{}", &word["生の".len()..])
            }
            _ if word.ends_with("が開く") => format!("{}が aku ", word.chars().next().unwrap()),
            _ => word.to_owned(),
        }
    });
    static MARKER: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(r"(\p{Han}+さん|\p{Han}+|[\p{Hiragana}\p{Katakana}]+ )([はへ])").unwrap()
    });
    MARKER
        .replace_all(&words, |caps: &regex::Captures| {
            let right = &words[caps.get(0).unwrap().end()..];
            let noun = &caps[1];
            let boundary = right
                .chars()
                .next()
                .is_none_or(|c| !c.is_alphanumeric() || matches!(c, '一'..='龯'));
            if matches!(noun, "時" | "日") && &caps[2] == "は" {
                caps[0].to_owned()
            } else if boundary && noun == "君" && &caps[2] == "へ" {
                " kimi e ".to_owned()
            } else if boundary && (&caps[2] == "へ" || !ends(noun, &["君", "私", "彼", "僕", "俺"]))
            {
                format!("{} {} ", noun, if &caps[2] == "は" { "wa" } else { "e" })
            } else {
                caps[0].to_owned()
            }
        })
        .into_owned()
}

pub(super) fn inflections(words: &str) -> String {
    use regex::Regex;
    use std::sync::LazyLock;
    static JOIN: LazyLock<Regex> = LazyLock::new(|| {
        Regex::new(
        r"同時に|一緒に|時点で|三十日|このまま|そのまま|あのまま|がない|になる|さん[のがとをもに]|[生消見燃変越増教答考伝覚迎与支]える|[明開抜逃負溶欠掛]ける|[晴生離忘疲流壊倒揺]れた|生まれた|[引咲泣歩書聞届続吹]い[てた]|[新美悲楽寂優嬉愛涼眩恋]しい|冷たい|[痛眠強弱青赤白黒遠重深長短高広]い|生きている"
    ).unwrap()
    });
    JOIN.replace_all(words, |caps: &regex::Captures| {
        let word = &caps[0];
        let left = &words[..caps.get(0).unwrap().start()];
        if word.starts_with("さん") && !left.ends_with(|c: char| matches!(c, '一'..='龯')) {
            return word.to_owned();
        }
        match word {
            "同時に" => " 同時 に ".into(),
            "一緒に" => " 一緒 に ".into(),
            "時点で" => " 時点 で ".into(),
            "三十日" => " sanjuunichi ".into(),
            "がない" => " が ない ".into(),
            "になる" => " に なる ".into(),
            "生きている" => " ikite iru ".into(),
            _ if word.starts_with("さん") => format!(" san {} ", &word["さん".len()..]),
            _ if word.ends_with("まま") => format!("{} mama ", word.trim_end_matches("まま")),
            _ => format!(" {} ", kakasi::convert(word).romaji.replace(' ', "")),
        }
    })
    .into_owned()
}
