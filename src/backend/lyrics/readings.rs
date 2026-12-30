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
                ],
            )
        }
        '日' => {
            !starts(
                right,
                &[
                    "曜", "本", "記", "常", "付", "程", "中", "光", "差", "暮", "帰", "出", "焼",
                    "々", "向", "陰", "比", "替", "和", "没", "月", "数", "間", "夜",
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
// Transcribed kanji are deliberately excluded: feeding the same ambiguous
// spelling through the dictionary again cannot confirm a singer's reading.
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
            .any(|c| c.is_alphabetic() && !matches!(c, 'ぁ'..='ヿ'))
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
