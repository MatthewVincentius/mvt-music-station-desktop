use super::*;
use crate::backend::lyrics::{latin, parse_synced_lrc};
#[test]
fn context_batch() {
    for (text, word) in [
        ("あの時", "toki"),
        ("その時は", "toki wa"),
        ("風が吹く時", "toki"),
        ("走った時に", "toki ni"),
        ("悲しい時も", "toki mo"),
        ("大切な時間", "jikan"),
        ("その時計", "tokei"),
        ("その時代", "jidai"),
        ("あの日踏み出す", "hi"),
        ("あの日の空", "hi no"),
        ("良い日だ", "hi da"),
        ("晴れた日は", "hi wa"),
        ("日が昇る", "hi ga"),
        ("時が進む", "toki ga"),
        ("あの日曜日", "nichiyoubi"),
        ("その日記", "nikki"),
        ("この日本", "nihon"),
        ("今日も", "kyou"),
        ("明日も", "ashita"),
        ("時（とき）", "toki"),
        ("時間（とき）", "toki"),
        ("日（にち）", "nichi"),
        ("日々", "hibi"),
        ("時々", "tokidoki"),
    ] {
        let got = to_romaji_line(text);
        assert!(got.contains(word), "{text}: {got} expected {word}");
    }
}
#[test]
fn protect_compounds() {
    for text in [
        "一日",
        "二日",
        "三時",
        "12時",
        "当時",
        "時刻",
        "四時間",
        "誕生日",
        "日常",
        "あの日差し",
        "あの時計",
        "あの日記",
        "その日本語",
        "時雨",
        "休日",
        "月曜日",
        "毎日",
        "時々",
        "日々",
        "明後日",
        "昨日",
        "その時間",
    ] {
        assert_eq!(contextual(text, "", ""), text);
    }
}
#[test]
fn context_and_lrc() {
    let lines = parse_synced_lrc(
        "[00:01.03]君といた\n[00:03.55]時\n[00:05.01]が流れる",
        false,
    );
    assert_eq!(latin(&lines)[1], "toki");
    assert_eq!(lines[1].time_sec, Some(3.55));
    assert_eq!(lines[1].text, "時");
    assert_eq!(
        latin(&parse_synced_lrc("[00:01.00]Hello world", false))[0],
        "Hello world"
    );
}
#[test]
fn explicit_overrides_and_evidence() {
    let mut lines = parse_synced_lrc("[00:01.00]この時間を", false);
    assert!(!confirm(&mut lines[0], "この時間を", 0.99));
    assert!(!confirm(&mut lines[0], "このときを", 0.5));
    assert!(!confirm(&mut lines[0], "そらときを", 0.99));
    assert!(confirm(&mut lines[0], "このときを", 0.99));
    assert!(latin(&lines)[0].contains("toki"));
    let raw = serde_json::to_string(&lines).unwrap();
    let mut saved: Vec<LyricLine> = serde_json::from_str(&raw).unwrap();
    assert!(latin(&saved)[0].contains("toki"));
    saved[0].time_sec = Some(4.);
    assert!(latin(&saved)[0].contains("jikan"));
    lines[0].display = Some("manual".into());
    assert!(!confirm(&mut lines[0], "このじかんを", 0.99));
    assert_eq!(latin(&lines)[0], "manual");
}

#[test]
fn independent_reading_corpus() {
    let mut seen = std::collections::HashSet::new();
    for row in include_str!("cases.txt").lines() {
        let fields: Vec<_> = row.split('|').collect();
        assert_eq!(fields.len(), 3);
        let (group, input, expected) = (fields[0], fields[1], fields[2]);
        assert!(seen.insert(input), "duplicate fixture: {input}");
        // A separate kana cue supplies the track language for Han-only titles.
        let raw = format!("[00:01.50]{input}\n[00:22.00]うた");
        let cues = parse_synced_lrc(&raw, false);
        assert_eq!(cues[0].text, input);
        assert_eq!(cues[0].time_sec, Some(1.5));
        assert_eq!(latin(&cues)[0], expected, "{group}: {input}");
    }
    assert!(seen.len() >= 200);
}

#[test]
fn only_the_target_may_change_in_mixed_script() {
    let mut lines = parse_synced_lrc("[00:02.50]明日の空", false);
    assert!(!confirm(&mut lines[0], "明日の空", 0.99));
    assert!(!confirm(&mut lines[0], "あすの海", 0.99));
    assert!(!confirm(&mut lines[0], "あすの空", 0.5));
    assert!(confirm(&mut lines[0], "あすの空", 0.99));
    assert_eq!(latin(&lines)[0], "asu no sora");
    assert_eq!(lines[0].text, "明日の空");
    lines[0].text = "明日の雨".into();
    assert!(validated(&lines[0]).is_none());
}
#[test]
fn neighbouring_cues_do_not_override_dates_or_annotations() {
    for (text, expected) in [
        ("[00:01]あの\n[00:02]日\n[00:03]に帰る", "hi"),
        ("[00:01]君がいた\n[00:02]時\n[00:03]のこと", "toki"),
        ("[00:01]あの\n[00:02]日曜日に", "nichiyoubi ni"),
        ("[00:01]あの\n[00:02]時間（とき）", "toki"),
        ("[00:01]この\n[00:02]時計", "tokei"),
        ("[00:01]あの\n[00:02]日（にち）", "nichi"),
    ] {
        let cues = parse_synced_lrc(text, false);
        assert_eq!(latin(&cues)[1], expected);
        assert_eq!(cues[1].time_sec, Some(2.));
    }
}
