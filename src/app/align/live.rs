use super::*;
#[derive(Default)]
pub(super) struct Recording {
    sound: Vec<f32>,
    speech: Vec<(u8, f64)>,
}

fn phones(s: &str) -> Vec<u8> {
    let s = lyrics::to_romaji_line(s).to_ascii_lowercase();
    s.replace("shi", "si")
        .replace("chi", "ti")
        .replace("tsu", "tu")
        .replace("ou", "o")
        .replace("ei", "e")
        .bytes()
        .filter(u8::is_ascii_alphabetic)
        .map(|c| match c {
            b'd' => b't',
            b'b' | b'p' => b'f',
            b'g' => b'k',
            b'z' => b's',
            b'l' => b'r',
            _ => c,
        })
        .collect()
}
#[derive(Clone, Copy, Debug)]
struct Hit {
    line: usize,
    offset: f64,
    weight: f64,
}
fn repeated_tail(lines: &[LyricLine]) -> bool {
    let refrain = |l: &LyricLine| {
        l.text
            .split('(')
            .next()
            .unwrap_or("")
            .trim()
            .to_lowercase()
            .split_whitespace()
            .rev()
            .take(3)
            .collect::<Vec<_>>()
            .join(" ")
    };
    (3..=8).contains(&lines.len())
        && refrain(&lines[0]).len() >= 8
        && lines.iter().all(|l| refrain(l) == refrain(&lines[0]))
}
impl Recording {
    pub(super) fn energy(&mut self, wav: &[u8]) {
        let Some(i) = wav.windows(4).position(|w| w == b"data") else {
            return;
        };
        for frame in wav.get(i + 8..).unwrap_or_default().chunks(640) {
            let mut last = 0.;
            let mut sum = 0.;
            for sample in frame.chunks_exact(2) {
                let v = i16::from_le_bytes([sample[0], sample[1]]) as f32;
                sum += (v - last).abs();
                last = v;
            }
            self.sound.push(sum / 320.);
        }
    }
    // 20 ms frames. Bound a decoder timestamp by the first non-silent
    // frame in this chunk; music itself is not evidence of vocal onset.
    pub(super) fn first_sound(&self, start: usize) -> Option<f64> {
        self.sound.get(start * 50..)?.iter().position(|&v| v > 0.0)
            .map(|frame| frame as f64 / 50.)
    }
    pub(super) fn capture(&mut self, v: &serde_json::Value, start: f64) {
        for seg in v["transcription"].as_array().into_iter().flatten() {
            let a = seg["offsets"]["from"].as_f64().unwrap_or(0.) / 1000.;
            let b = seg["offsets"]["to"].as_f64().unwrap_or(0.) / 1000.;
            let text = seg["text"].as_str().unwrap_or("");
            let ph = phones(text);
            let n = ph.len() as f64;
            if n < 3. || b <= a || b > 10.1 || n / (b - a) < 1.5 {
                continue;
            }
            for (j, c) in ph.into_iter().enumerate() {
                self.speech.push((c, start + a + (b - a) * j as f64 / n));
            }
        }
    }
    // Subsequence DTW with insertion/deletion penalties. Keep only two rows.
    fn hits(&self, line: usize, l: &LyricLine, after: f64, out: &mut Vec<Hit>) {
        let ph = phones(&l.text);
        if !(7..=100).contains(&ph.len()) {
            return;
        }
        let m = self.speech.len();
        let mut prev: Vec<_> = (0..=m).map(|i| (0usize, i)).collect();
        let mut row = prev.clone();
        for (i, c) in ph.iter().enumerate() {
            row[0] = (i + 1, 0);
            for (j, &(h, _)) in self.speech.iter().enumerate() {
                row[j + 1] = (prev[j].0 + usize::from(h != *c), prev[j].1)
                    .min((row[j].0 + 1, row[j].1))
                    .min((prev[j + 1].0 + 1, prev[j + 1].1));
            }
            std::mem::swap(&mut prev, &mut row);
        }
        for (j, &(cost, k)) in prev.iter().enumerate().skip(1) {
            if cost * 100 > ph.len() * 51
                || k >= j
                || self.speech[k].1 < after
                || self.speech[j - 1].1 - self.speech[k].1 > 7.
            {
                continue;
            }
            let weight = (ph.len() as f64 * 0.61 - cost as f64).min(9.);
            let hit = Hit {
                line,
                offset: self.speech[k].1 - l.time_sec.unwrap(),
                weight,
            };
            if let Some(last) = out
                .last_mut()
                .filter(|h| h.line == line && (h.offset - hit.offset).abs() < 1.5)
            {
                if last.weight < hit.weight {
                    *last = hit
                }
            } else {
                out.push(hit)
            }
        }
    }
    // Confirm repeated passages by normalized correlation of 20 ms energy frames.
    // Reject weak or ambiguous peaks rather than snapping to a neighboring beat.
    fn repeat_start(&self, first: f64, predicted: f64) -> Option<f64> {
        let idx = (first * 50.).round() as usize;
        let a = self.sound.get(idx..idx + 500)?;
        let mean = a.iter().sum::<f32>() / 500.;
        let mut scores = Vec::new();
        for lag in -40..=40 {
            let t = (predicted * 50.).round() as i64 + lag;
            if t < 0 {
                continue;
            }
            let Some(b) = self.sound.get(t as usize..t as usize + 500) else {
                continue;
            };
            let avg = b.iter().sum::<f32>() / 500.;
            let (mut xy, mut xx, mut yy) = (0., 0., 0.);
            for (&u, &v) in a.iter().zip(b) {
                let x = u - mean;
                let y = v - avg;
                xy += x * y;
                xx += x * x;
                yy += y * y;
            }
            scores.push((xy / (xx * yy).sqrt().max(1.), t));
        }
        let &(score, t) = scores.iter().max_by(|a, b| a.0.total_cmp(&b.0))?;
        (score > 0.68
            && !scores
                .iter()
                .any(|&(s, i)| (i - t).abs() > 5 && s > score - 0.12))
        .then_some(t as f64 / 50.)
    }
    fn level(&self, t: f64, width: f64) -> f32 {
        let i = ((t * 50.).round() as usize).min(self.sound.len());
        let end = (i + (width * 50.) as usize).min(self.sound.len());
        self.sound[i..end].iter().sum::<f32>() / (end - i).max(1) as f32
    }
    // Refine a phonetic estimate only at a sustained rise in upper-band energy.
    fn onset(&self, t: f64) -> f64 {
        let mut best = (1.65, t);
        for i in -13i32..=20 {
            let s = t + i as f64 * 0.02;
            let rise = self.level(s, 0.24) / (self.level(s - 0.18, 0.18) + 1.);
            let score = rise / (1. + 0.045 * i.abs() as f32);
            if score > best.0 {
                best = (score, s)
            }
        }
        best.1
    }
    // Match the user's own lines, without assuming a studio version or a fixed intro.
    // Select one ordered path through competing matches (including repeated choruses).
    pub(super) fn custom(&self, lines: &mut [LyricLine], stop: &AtomicBool) -> Result<()> {
        let rows: Vec<_> = lines
            .iter()
            .enumerate()
            .filter_map(|(i, l)| (!l.text.trim().is_empty()).then_some(i))
            .collect();
        let fail = || "No reliable match".to_string();
        let mut hits = vec![];
        for (i, &r) in rows.iter().enumerate() {
            check(stop)?;
            let mut l = lines[r].clone();
            l.time_sec = Some(0.);
            let mut candidates = vec![];
            self.hits(i, &l, 0., &mut candidates);
            let text = phones(&l.text);
            if text.len() > 18 {
                l.text = String::from_utf8_lossy(&text[..16]).to_string();
                self.hits(i, &l, 0., &mut candidates);
            }
            candidates.retain(|h| {
                h.weight >= 3. && lines[r].time_sec.is_none_or(|t| (h.offset - t).abs() < 2.)
            });
            candidates.sort_by(|a, b| b.weight.total_cmp(&a.weight));
            hits.extend(candidates.into_iter().take(5));
        }
        let mut scores = vec![0.; hits.len()];
        let mut prev = vec![None; hits.len()];
        for (i, h) in hits.iter().enumerate() {
            if i % 32 == 0 {
                check(stop)?
            }
            scores[i] = h.weight;
            for (j, p) in hits[..i].iter().enumerate() {
                if p.line >= h.line {
                    continue;
                }
                let gap = (h.line - p.line) as f64;
                let dt = h.offset - p.offset;
                if dt < gap * 0.6 {
                    continue;
                }
                let penalty = ((dt / gap - 4.).abs() * 0.25).min(4.) + (gap - 1.).min(6.) * 0.3;
                let score = scores[j] + h.weight - penalty;
                if score > scores[i] {
                    scores[i] = score;
                    prev[i] = Some(j);
                }
            }
        }
        let mut cur = scores
            .iter()
            .enumerate()
            .max_by(|a, b| a.1.total_cmp(b.1))
            .map(|(i, _)| i);
        let mut anchors = vec![];
        while let Some(i) = cur {
            anchors.push(hits[i]);
            cur = prev[i];
        }
        anchors.reverse();

        if anchors.len() < 2
            || anchors.len() * 4 < rows.len()
            || anchors.iter().filter(|h| h.weight >= 5.).count() < 2
        {
            return Err(fail());
        }
        for h in &anchors {
            let line = &mut lines[rows[h.line]];
            let t = self.onset(h.offset).max(0.);
            line.time_sec = Some(match line.time_sec {
                Some(old) => self.onset(old).clamp((old - 0.15).max(0.), old + 0.15),
                None => t,
            });
        }
        for pair in anchors.windows(2) {
            let (a, b) = (pair[0].line, pair[1].line);
            let start = lines[rows[a]].time_sec.unwrap();
            let end = lines[rows[b]].time_sec.unwrap();
            if b - a > 4 || end - start > 6.0 * (b - a) as f64 {
                continue;
            }
            for i in a + 1..b {
                lines[rows[i]]
                    .time_sec
                    .get_or_insert(start + (end - start) * (i - a) as f64 / (b - a) as f64);
            }
        }
        let mut next = self.sound.len() as f64 / 50.;
        for l in lines.iter_mut().rev() {
            let Some(t) = l.time_sec else { continue };
            if t >= next {
                return Err(fail());
            }
            l.end_sec = Some(l.end_sec.filter(|e| *e > t).unwrap_or(t + 8.).min(next));
            next = t;
        }
        Ok(())
    }
    pub(super) fn sync(&self, lines: &[LyricLine], stop: &AtomicBool) -> Result<Vec<LyricLine>> {
        let mut result: Vec<LyricLine> = vec![];
        let mut after = 0.;
        let duration = self.sound.len() as f64 / 50.;
        for part in lines
            .split(|l| l.text.is_empty() && l.time_sec.is_none())
            .filter(|s| !s.is_empty())
        {
            let mut hits = vec![];
            let time = |i: usize| part[i].time_sec.unwrap_or_default();
            for (i, l) in part.iter().enumerate() {
                check(stop)?;
                if l.time_sec.is_some() {
                    self.hits(i, l, after, &mut hits)
                }
            }
            if hits.len() > 12000 {
                return Err("No reliable match".into());
            }
            // On a matching live release, an instrumental break can split a reliable
            // timeline into separate clusters. Require independent matches across
            // the track before retaining cues through those gaps.
            if part.len() == lines.len()
                && part.len() >= 12
                && time(0) < 15.
                && time(part.len() - 1) > duration * 0.85
                && time(part.len() - 1) < duration
                && part.windows(2).all(|p| {
                    p[0].time_sec
                        .is_some_and(|t| p[1].time_sec.is_some_and(|u| u > t + 0.3))
                })
            {
                let mut matched = vec![false; part.len()];
                let mut sections = [0; 3];
                for h in &hits {
                    if h.weight >= 3. && h.offset.abs() <= 1.5 && !matched[h.line] {
                        matched[h.line] = true;
                        sections[h.line * 3 / part.len()] += 1;
                    }
                }
                if sections.iter().all(|&n| n >= 2)
                    && sections.iter().sum::<usize>() * 5 >= part.len() * 2
                {
                    for (i, l) in part.iter().enumerate() {
                        if l.text.is_empty() {
                            continue;
                        }
                        let mut line = l.clone();
                        let t = time(i);
                        let next = part.get(i + 1).and_then(|n| n.time_sec).unwrap_or(duration);
                        let start = self.onset(t).clamp((t - 0.14).max(0.), t + 0.14);
                        line.time_sec = Some(start);
                        line.end_sec = Some(next.min(start + 8.));
                        result.push(line);
                    }
                    continue;
                }
            }
            let mut next = 0;
            let initial = result.len();
            // Consensus over neighboring lines suppresses isolated matches to another chorus.
            for _ in 0..8 {
                check(stop)?;
                let mut best = vec![];
                let mut high = 0.;
                for (index, &h) in hits.iter().enumerate() {
                    if index % 100 == 0 {
                        check(stop)?
                    }
                    if h.line < next || time(h.line) + h.offset < after {
                        continue;
                    }
                    let mut group: Vec<Hit> = vec![];
                    for &x in hits[index..].iter().take(256) {
                        if (x.offset - h.offset).abs() > 1.6 || x.weight < 2.5 {
                            continue;
                        }
                        if let Some(last) = group.last() {
                            if x.line == last.line {
                                continue;
                            }
                            if x.line > last.line + 5 || time(x.line) - time(last.line) > 16. {
                                break;
                            }
                        }
                        group.push(x);
                    }
                    if group.len() < 3 {
                        continue;
                    }
                    let score =
                        group.iter().map(|x| x.weight).sum::<f64>() - 0.08 * (h.line - next) as f64;
                    let end = group.last().unwrap().line + 1;
                    let score = score
                        + if next > 0 && repeated_tail(&part[end..]) {
                            2.
                        } else {
                            0.
                        };
                    if score > high {
                        best = group;
                        high = score
                    }
                }
                if high < 14. {
                    break;
                }
                let first = best[0].line;
                let last = best.last().unwrap().line;
                let mut offsets = best.iter().map(|h| h.offset).collect::<Vec<_>>();
                offsets.sort_by(f64::total_cmp);
                let shift = offsets[offsets.len() / 2];
                let mut from = first;
                if first <= next + 4
                    && time(first) - time(next) < 12.
                    && time(next) + shift >= after - 0.3
                {
                    from = next
                }
                if from > next
                    && time(from - 1) + shift >= after
                    && time(from) - time(from - 1) < 5.
                    && part[..next]
                        .iter()
                        .any(|l| l.text.split('(').next() == part[from - 1].text.split('(').next())
                {
                    from -= 1;
                }
                let mut to = last + 1;
                let base = self.level(time(first) + shift, 5.);
                // A repeated short outro can continue past the last recognized words.
                if repeated_tail(&part[to..]) {
                    to = part.len();
                }
                if to < part.len()
                    && time(to) - time(last) < 4.
                    && self.level(time(to) + shift, 1.) > base * 0.55
                    && self.level(time(to) + shift + 3., 1.) < base * 0.18
                {
                    to += 1;
                }
                let center = time(from) + shift;
                let mut start = self.onset(center);
                if (start - center).abs() < 0.01 {
                    let mut best = 1.4;
                    for j in -10..=21 {
                        let s = center + j as f64 * 0.02;
                        let score = self.level(s, 0.38) / (1. + self.level(s - 0.4, 0.4));
                        if score > best {
                            start = s;
                            best = score
                        }
                    }
                }
                let mut correction = (start - time(from) - shift).clamp(-0.22, 0.36);
                for i in from..to {
                    if part[i].text.is_empty() {
                        continue;
                    }
                    let phrase =
                        |l: &LyricLine| l.text.split('(').next().unwrap_or("").trim().to_owned();
                    let mut confirmed = None;
                    if i + 2 < to && phrase(&part[i]).chars().count() >= 5 {
                        if let Some(previous) = result[initial..].windows(3).find(|w| {
                            w.iter()
                                .zip(&part[i..])
                                .all(|(a, b)| phrase(a) == phrase(b))
                        }) {
                            let first = previous[0].time_sec.unwrap();
                            let guess = time(i) + shift + correction;
                            if guess - first > 11. {
                                confirmed = self.repeat_start(first, guess);
                                if let Some(t) = confirmed {
                                    correction = t - time(i) - shift;
                                }
                            }
                        }
                    }
                    let estimate = time(i) + shift + correction;
                    let t = confirmed.unwrap_or_else(|| {
                        self.onset(estimate).clamp(estimate - 0.15, estimate + 0.16)
                    });
                    if t < after - 0.3 || t >= duration || self.level(t, 0.65) < base * 0.08 {
                        continue;
                    }
                    let mut l = part[i].clone();
                    l.time_sec = Some(t);
                    let mut end = if i + 1 < part.len() {
                        (time(i + 1) - time(i)).clamp(0.5, 5.)
                    } else {
                        2.
                    };
                    for j in 4..=(end * 5.) as usize {
                        if self.level(t + j as f64 * 0.2, 0.5) < base * 0.13 {
                            end = j as f64 * 0.2;
                            break;
                        }
                    }
                    l.end_sec = Some((t + end + 0.15).min(duration));
                    result.push(l);
                }
                next = to;
                after = time(to - 1) + shift + 0.6;
                if next >= part.len() {
                    break;
                }
            }
            if result.len() < initial + 3 || (result.len() - initial) * 4 < part.len() {
                return Err("No reliable match".into());
            }
        }
        for i in 1..result.len() {
            let t = result[i].time_sec.unwrap();
            if t <= result[i - 1].time_sec.unwrap() {
                return Err("No reliable match".into());
            }
            result[i - 1].end_sec = Some(result[i - 1].end_sec.unwrap().min(t));
        }
        if result.is_empty() {
            return Err("No reliable match".into());
        }
        Ok(result)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn repeated_audio_corrects_early_estimate() {
        let mut r = Recording::default();
        let a: Vec<_> = (0..500)
            .map(|i| ((i * i * 31 + i * 7) % 997) as f32)
            .collect();
        r.sound.extend_from_slice(&a);
        r.sound.resize(1000, 0.);
        r.sound.extend_from_slice(&a);
        r.sound.resize(1600, 0.);
        assert_eq!(r.repeat_start(0., 19.42), Some(20.));
        assert_eq!(r.repeat_start(0., 10.), None);
    }
    #[test]
    fn skips_intro_and_wrong_verses() {
        let mut rec = Recording {
            sound: vec![10.; 3000],
            speech: vec![],
        };
        let mut lines = vec![];
        for (i, text) in [
            "clear ocean",
            "new horizons",
            "velvet garden",
            "summer breeze",
            "unknown verse",
        ]
        .iter()
        .enumerate()
        {
            let t = i as f64 * 3.;
            lines.push(LyricLine {
                phonetic: None,
                display: None,
                text: text.to_string(),
                time_sec: Some(t),
                end_sec: None,
            });
            if i < 4 {
                rec.speech.extend(
                    phones(text)
                        .into_iter()
                        .enumerate()
                        .map(|(j, c)| (c, 15. + t + j as f64 * 0.1)),
                );
            }
        }
        let out = rec.sync(&lines, &AtomicBool::new(false)).unwrap();
        assert_eq!(out.len(), 4);
        assert_eq!(out[0].time_sec, Some(15.));
        assert_eq!(out[3].time_sec, Some(24.));
        let mut manual = lines[..4].to_vec();
        for line in &mut manual {
            line.time_sec = None;
        }
        let stop = AtomicBool::new(false);
        rec.custom(&mut manual, &stop).unwrap();
        assert_eq!(manual[0].time_sec, Some(15.));
        assert_eq!(manual[3].time_sec, Some(24.));
        rec.speech.clear();
        assert!(rec.custom(&mut manual, &stop).is_err());

        assert!(rec.sync(&lines, &AtomicBool::new(false)).is_err());
    }
}
