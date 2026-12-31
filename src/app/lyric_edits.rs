use super::lyrics::{self, LyricLine, LyricsResult};

pub(super) fn editor_text(data: &LyricsResult, latin: &[String], original: bool) -> String {
    if !original && latin.len() == data.lines.len() {
        return latin.join("\n");
    }
    data.lines
        .iter()
        .map(|l| l.text.as_str())
        .collect::<Vec<_>>()
        .join("\n")
}

// Separate track-scoped backup for custom cue metadata. Raw text remains
// the authoritative editable copy. Restore timing only for the same exact
// playback identity and same saved draft, never across alternate recordings.
#[derive(serde::Serialize,serde::Deserialize)]
struct SavedTiming {
    recording:String,
    draft_sha256:String,
    data:LyricsResult,
}
pub(super) fn timing_key(track:&str)->String{format!("custom-lyric-timing-v1:{track}")}
fn draft_hash(raw:&str)->String{
    use sha2::{Digest,Sha256};
    Sha256::digest(raw.trim().as_bytes()).iter().map(|b|format!("{b:02x}")).collect()
}
fn valid_saved(data:&LyricsResult)->bool{
    data.source=="Tersimpan"&&data.synced&&
    data.lines.iter().any(|l|!l.text.trim().is_empty()&&l.time_sec.is_some())&&
    data.lines.iter().filter_map(|l|l.time_sec).try_fold(-1.,|last,t|
        (t.is_finite()&&t>=0.&&t>last).then_some(t)).is_some()
}
pub(super) fn encode_timing(recording:&str,raw:&str,data:&LyricsResult)->Option<String>{
    if recording.is_empty()||raw.trim().is_empty()||!valid_saved(data){return None}
    serde_json::to_string(&SavedTiming{recording:recording.into(),draft_sha256:draft_hash(raw),data:data.clone()}).ok()
}
pub(super) fn restore_timing(recording:&str,raw:&str,json:&str)->Option<LyricsResult>{
    if recording.is_empty()||raw.trim().is_empty(){return None}
    let saved:SavedTiming=serde_json::from_str(json).ok()?;
    if saved.recording!=recording||saved.draft_sha256!=draft_hash(raw)||!valid_saved(&saved.data){return None}
    Some(saved.data)
}

fn key(s: &str) -> String {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect::<String>()
        .replace("shi", "si")
        .replace("chi", "ti")
        .replace("tsu", "tu")
        .replace("wo", "o")
        .replace("ou", "o")
        .replace("wa", "ha")
}

// Keep stable line numbers for pronunciation and spacing changes. When lines
// are inserted or removed, use neighboring unchanged lines to bound each edit.
pub(super) fn apply(
    old: &LyricsResult,
    mut draft: LyricsResult,
    original: bool,
    recover: bool,
) -> Option<LyricsResult> {
    if draft.synced {
        return Some(draft);
    }
    let latin = lyrics::latin(&old.lines);
    let before: Vec<_> = old
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.text.trim().is_empty())
        .map(|(i, l)| (i, key(if original { &l.text } else { &latin[i] })))
        .collect();
    let after: Vec<_> = draft
        .lines
        .iter()
        .enumerate()
        .filter(|(_, l)| !l.text.trim().is_empty())
        .map(|(i, l)| (i, key(&l.text)))
        .collect();
    if before.is_empty() || after.is_empty() || before.len() > 800 || after.len() > 800 {
        return None;
    }
    // A plain/custom replacement can only inherit verified old time cues
    // if visible nonempty lines still correspond in order. Blank separators
    // don't change that identity.
    if !old.synced || !super::lyric_edit_policy::same_order(
        &before.iter().map(|(_,k)|k.clone()).collect::<Vec<_>>(),
        &after.iter().map(|(_,k)|k.clone()).collect::<Vec<_>>(),
    ) {
        return None;
    }
    // Weigh the visible text before phonetic normalization (e.g. "wo" -> "o").
    let weights: Vec<_> = after
        .iter()
        .map(|(row, _)| {
            (draft.lines[*row]
                .text
                .chars()
                .filter(|c| c.is_alphanumeric())
                .count()
                .max(1) as f64)
                .sqrt()
        })
        .collect();
    let mut boundaries = vec![];
    if before.len() != after.len() || recover {
        let mut cursor = 0;
        for (j, (_, k)) in after.iter().enumerate() {
            if k.chars().count() < 3 {
                continue;
            }
            if let Some(i) = (cursor..before.len().min(cursor + 10)).find(|&i| before[i].1 == *k) {
                boundaries.push((i, j));
                cursor = i + 1;
            }
        }
        if recover && (boundaries.len() < 2 || boundaries.len() * 4 < after.len()) {
            return None;
        }
        if before.len() == after.len() {
            boundaries.clear()
        }
    }
    boundaries.push((before.len(), after.len()));
    let (mut a, mut b) = (0, 0);
    for (x, y) in boundaries {
        for j in b..=y.min(after.len() - 1) {
            let row = after[j].0;
            let index = if j == y {
                x
            } else if x > a {
                a + (j - b) * (x - a) / (y - b)
            } else {
                continue;
            };
            let src = &old.lines[before[index].0];
            let line = &mut draft.lines[row];
            line.time_sec = src.time_sec;
            line.end_sec = src.end_sec.or_else(|| {
                old.lines
                    .get(before[index].0 + 1)
                    .filter(|l| l.text.is_empty())
                    .and_then(|l| l.time_sec)
            });
            if !original && (j == y || x - a == y - b) {
                line.display = Some(std::mem::replace(&mut line.text, src.text.clone()));
            } else if original && line.text == src.text {
                line.display = src.display.clone();
            }
            if j < y && y - b > x - a {
                // A split line shares the original interval, never the next cue.
                let n = x - a;
                let count = y - b;
                let first = b + ((index - a) * count).div_ceil(n);
                let last = b + ((index - a + 1) * count).div_ceil(n);
                if let Some(t) = src.time_sec {
                    let end = src
                        .end_sec
                        .or_else(|| old.lines.get(before[index].0 + 1).and_then(|l| l.time_sec))
                        .unwrap_or(t + 4.);
                    let end = end.min(t + 8.);
                    let weight = |i: usize| weights[i];
                    let total = (first..last).map(weight).sum::<f64>();
                    let elapsed = (first..j).map(weight).sum::<f64>();
                    line.time_sec = Some(t + (end - t) * elapsed / total);
                    line.end_sec = Some(t + (end - t) * (elapsed + weight(j)) / total);
                }
            }
        }
        a = x + 1;
        b = y + 1;
    }
    let valid=draft.lines.iter().filter_map(|l|l.time_sec).try_fold(-1.,|last,t|
        (t.is_finite()&&t>=0.&&t>last).then_some(t)).is_some();
    if !valid {return None;}
    draft.synced = old.synced && draft.lines.iter().any(|l|!l.text.trim().is_empty()&&l.time_sec.is_some());
    Some(draft)
}

pub(super) async fn recover(
    http: &reqwest::Client,
    tr: &super::Track,
    duration: f64,
    custom: LyricsResult,
) -> Option<LyricsResult> {
    let reference = lyrics::fetch_lyrics(http, &tr.title, &tr.artist, duration).await?;
    if !reference.lines.iter().any(|l| l.time_sec.is_some()) {
        return None;
    }
    let original = lyrics::language(&custom.lines) == "ja";
    apply(&reference, custom, original, true)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::MvtApp;
    fn draft(s: &str) -> LyricsResult {
        MvtApp::custom_lyrics_result(s)
    }
    #[test]
    fn contextual_lrc_editor_reload_and_highlight() {
        let song = draft("[00:02.50]その時は\n[00:06.00]あの日の空");
        let latin = lyrics::latin(&song.lines);
        assert_eq!(latin[0], "sono toki wa");
        assert!(latin[1].starts_with("ano hi no"));
        let edited = apply(&song, draft("sono toki wa\nano hi no sora!"), false, false).unwrap();
        let loaded: LyricsResult = serde_json::from_slice(&serde_json::to_vec(&edited).unwrap()).unwrap();
        assert_eq!(loaded.lines[1].text, song.lines[1].text);
        assert_eq!(lyrics::active_line(&loaded, 2.6), Some(0));
        assert_eq!(lyrics::active_line(&loaded, 6.1), Some(1));
        assert_eq!(lyrics::latin(&loaded.lines)[1], "ano hi no sora!");
    }

    #[test]
    fn preserves_highlight_after_edit_and_reload() {
        let mut song = draft("[00:02.50]watashi ha\n[00:06.00]second line");
        song.source = "Whisper".into();
        song.lines[0].end_sec = Some(4.);
        let saved = apply(&song, draft("watashi wa\n\nsecond  line"), false, false).unwrap();
        let loaded: LyricsResult =
            serde_json::from_str(&serde_json::to_string(&saved).unwrap()).unwrap();
        let latin = lyrics::latin(&loaded.lines);
        assert_eq!(
            editor_text(&loaded, &latin, false),
            "watashi wa\n\nsecond  line"
        );
        assert_eq!(loaded.lines[0].text, "watashi ha");
        assert!(loaded.synced);
        assert_eq!(lyrics::active_line(&loaded, 3.), Some(0));
        assert_eq!(lyrics::active_line(&loaded, 5.), None);
        assert_eq!(lyrics::active_line(&loaded, 6.1), Some(2));
    }
    #[test]
    fn custom_save_backup_is_recording_and_draft_bound() {
        let old=draft("[00:01]first little line\n[00:05]second little line\n[00:09]third little line");
        let raw="first little line\n\nsecond little line\nthird little line";
        let edited=apply(&old,draft(raw),false,false).unwrap();
        let json=encode_timing("recording-one",raw,&edited).unwrap();
        let restored=restore_timing("recording-one",raw,&json).unwrap();
        assert!(restored.synced);
        assert_eq!(lyrics::active_line(&restored,5.1),Some(2));
        assert!(restore_timing("other-recording",raw,&json).is_none());
        assert!(restore_timing("recording-one","unrelated replacement",&json).is_none());
        assert!(encode_timing("recording-one","plain",&draft("plain")).is_none());
    }
    #[test]
    fn split_cue_and_explicit_time() {
        let song = draft("[00:01]one two\n[00:05]three\n[00:08]four");
        let split = apply(&song, draft("one\ntwo\nthree\nfour"), false, false).unwrap();
        assert_eq!(split.lines[1].time_sec, Some(3.));
        assert_eq!(split.lines[2].time_sec, Some(5.));
        assert_eq!(
            apply(&song, draft("[00:09]one"), true, false)
                .unwrap()
                .lines[0]
                .time_sec,
            Some(9.)
        );
        assert!(apply(&song, draft("different\nlyrics"), false, true).is_none());
    }
}
