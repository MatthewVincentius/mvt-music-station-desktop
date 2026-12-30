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
