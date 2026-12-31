use super::*;
use lyrics::{LyricLine, LyricsResult};
use sha2::{Digest, Sha256};
use std::{
    fs,
    io::{self, Write},
    path::{Path, PathBuf},
    process::Stdio,
};
type Result<T> = std::result::Result<T, String>;
const BIN: &str =
    "https://github.com/ggml-org/whisper.cpp/releases/download/v1.9.2/whisper-bin-x64.zip";
const MODEL: &str = "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny-q5_1.bin";
const EXE: &str = "Release/whisper-cli.exe";
fn cli_path() -> PathBuf {
    #[cfg(target_os = "linux")]
    {
        let bundled = std::env::current_exe().ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join("whisper-cli")));
        bundled.filter(|path| path.is_file()).unwrap_or_else(|| PathBuf::from("/usr/bin/whisper-cli"))
    }
    #[cfg(not(target_os = "linux"))]
    folder().join(EXE)
}
fn folder() -> PathBuf {
    default_db_path().with_file_name("whisper-1.9.2")
}
pub fn ready() -> bool {
    let dir = folder();
    cli_path().is_file() && dir.join("tiny.bin").is_file()
}
fn err(e: impl std::fmt::Display) -> String {
    e.to_string()
}
fn check(stop: &AtomicBool) -> Result<()> {
    if stop.load(Ordering::Relaxed) {
        Err("Cancelled".into())
    } else {
        Ok(())
    }
}
async fn download(
    client: &Client,
    url: &str,
    hash: &str,
    path: &Path,
    stop: &AtomicBool,
) -> Result<()> {
    let mut res = client
        .get(url)
        .timeout(Duration::from_secs(180))
        .send()
        .await
        .map_err(err)?
        .error_for_status()
        .map_err(err)?;
    let tmp = path.with_extension("part");
    let mut f = fs::File::create(&tmp).map_err(err)?;
    let mut digest = Sha256::new();
    let mut bytes = 0;
    while let Some(chunk) = res.chunk().await.map_err(err)? {
        check(stop)?;
        bytes += chunk.len();
        if bytes > 34_000_000 {
            return Err("Model size".into());
        }
        digest.update(&chunk);
        f.write_all(&chunk).map_err(err)?;
    }
    drop(f);
    if digest
        .finalize()
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>()
        != hash
    {
        return Err("SHA-256 mismatch".into());
    }
    fs::rename(tmp, path).map_err(err)
}
pub async fn setup(client: &Client, stop: &AtomicBool) -> Result<()> {
    #[cfg(target_os = "linux")]
    if !cli_path().is_file() {
        return Err("AI Sync requires whisper-cli".into());
    }
    #[cfg(not(target_os = "linux"))]
    if !cfg!(all(windows, target_arch = "x86_64")) {
        return Err("Windows x64 only".into());
    }
    let dir = folder();
    fs::create_dir_all(&dir).map_err(err)?;
    #[cfg(windows)]
    if !dir.join(EXE).is_file() {
        let zip = dir.join("runtime.zip");
        download(
            client,
            BIN,
            "49dcc16de826f20bd53d44f947a1ae49dfa81f86cad67a64d80820cb192d674a",
            &zip,
            stop,
        )
        .await?;
        let mut archive = zip::ZipArchive::new(fs::File::open(&zip).map_err(err)?).map_err(err)?;
        let dest = dir.join("Release");
        fs::create_dir_all(&dest).map_err(err)?;
        for i in 0..archive.len() {
            check(stop)?;
            let mut entry = archive.by_index(i).map_err(err)?;
            let Some(p) = entry.enclosed_name() else {
                continue;
            };
            let Some(name) = p.file_name() else { continue };
            if p.extension().is_some_and(|x| x == "dll") || p == Path::new(EXE) {
                let out = if p == Path::new(EXE) {
                    dir.join("cli.tmp")
                } else {
                    dest.join(name)
                };
                io::copy(&mut entry, &mut fs::File::create(out).map_err(err)?).map_err(err)?;
            }
        }
        drop(archive);
        let _ = fs::remove_file(zip);
        fs::rename(dir.join("cli.tmp"), dir.join(EXE)).map_err(err)?;
    }
    if !dir.join("tiny.bin").is_file() {
        download(
            client,
            MODEL,
            "818710568da3ca15689e31a743197b520007872ff9576237bda97bd1b469c3d7",
            &dir.join("tiny.bin"),
            stop,
        )
        .await?;
    }
    Ok(())
}

mod budget;
use budget::{BudgetStop,WorkBudget,MIB,DEFAULT_LIMIT,START_FREE};

#[cfg(target_os = "linux")]
fn combined_rss(child:&std::process::Child)->Option<usize> {
    fn rss(pid:u32)->Option<usize> {
        fs::read_to_string(format!("/proc/{pid}/status")).ok()?
            .lines().find_map(|line| {
                line.strip_prefix("VmRSS:")?.split_whitespace().next()?.parse::<usize>().ok()
            }).and_then(|n|n.checked_mul(1024))
    }
    rss(std::process::id())?.checked_add(rss(child.id())?)
}
#[cfg(target_os = "linux")]
fn available_ram()->Option<usize> {
    fs::read_to_string("/proc/meminfo").ok()?.lines().find_map(|line|
        line.strip_prefix("MemAvailable:")?.split_whitespace().next()?.parse::<usize>().ok()
    ).and_then(|n|n.checked_mul(1024))
}

#[cfg(windows)]
fn combined_rss(child:&std::process::Child)->Option<usize> {
    use std::os::windows::io::AsRawHandle;
    #[repr(C)]
    #[derive(Default)]
    struct Counters {
        size:u32,
        faults:u32,
        peak:usize,
        working:usize,
        rest:[usize;6],
    }
    #[link(name="kernel32")]
    extern "system" {
        fn K32GetProcessMemoryInfo(h:isize,p:*mut Counters,n:u32)->i32;
    }
    let rss=|handle| unsafe {
        let mut c=Counters::default();
        c.size=std::mem::size_of::<Counters>() as u32;
        if K32GetProcessMemoryInfo(handle,&mut c,std::mem::size_of::<Counters>() as u32)==0 {
            None
        } else {Some(c.working)}
    };
    rss(-1)?.checked_add(rss(child.as_raw_handle() as isize)?)
}
#[cfg(windows)]
fn available_ram()->Option<usize> {
    #[repr(C)]
    #[derive(Default)]
    struct Status {
        length:u32,
        load:u32,
        total_phys:u64,
        avail_phys:u64,
        total_page:u64,
        avail_page:u64,
        total_virtual:u64,
        avail_virtual:u64,
        avail_extended_virtual:u64,
    }
    #[link(name="kernel32")]
    extern "system" {fn GlobalMemoryStatusEx(status:*mut Status)->i32;}
    let mut data=Status::default();
    data.length=std::mem::size_of::<Status>() as u32;
    if unsafe{GlobalMemoryStatusEx(&mut data)}==0 {None}
    else {usize::try_from(data.avail_phys).ok()}
}
#[cfg(not(any(windows,target_os="linux")))]
fn combined_rss(_child:&std::process::Child)->Option<usize>{None}
#[cfg(not(any(windows,target_os="linux")))]
fn available_ram()->Option<usize>{None}

struct SyncBudget(WorkBudget);
impl SyncBudget {
    fn start()->Result<Self>{
        let available=available_ram();
        let work=WorkBudget::for_sync(available).map_err(|reason|{
            let msg=match reason{
                BudgetStop::SystemLow=>format!("AI Sync: need at least {} MiB available RAM; currently {} MiB",
                    START_FREE/MIB,available.unwrap_or_default()/MIB),
                _=>"AI Sync: unable to measure available RAM safely".into(),
            };
            crate::logger::log_error("AI_SYNC",&msg);
            msg
        })?;
        crate::logger::log_info("AI_SYNC",&format!(
            "Explicit single-track sync: combined working-set cap {} MiB, available system RAM {} MiB",
            work.limit()/MIB,available.unwrap_or_default()/MIB));
        Ok(Self(work))
    }
}
impl Drop for SyncBudget {
    fn drop(&mut self){
        crate::logger::log_info("AI_SYNC",&format!(
            "Explicit sync finished/cancelled: peak combined working set {} MiB ({} bytes), temporary cap {} MiB ended; default {} MiB unchanged",
            self.0.peak().div_ceil(MIB),self.0.peak(),self.0.limit()/MIB,DEFAULT_LIMIT/MIB));
        trim_working_set();
    }
}

#[cfg(test)]
static TEST_PEAK: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
fn run(mut cmd: Command, stop: &AtomicBool, budget:&mut WorkBudget) -> Result<()> {
    check(stop)?;
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000 | 0x40); // No console, idle priority
    }
    let mut child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .map_err(err)?;
    let start = std::time::Instant::now();
    loop {
        match child.try_wait() {
            Ok(Some(s)) if s.success() => return Ok(()),
            Ok(Some(s)) => return Err(format!("AI: {s}")),
            Ok(None) => (),
            Err(e) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(err(e));
            }
        }
        let total=combined_rss(&child);
        #[cfg(test)]
        TEST_PEAK.fetch_max(total.unwrap_or_default(),Ordering::Relaxed);
        let available=if budget.explicit_sync(){available_ram()}else{None};
        let observed=budget.observe(total,available);
        // The child may exit between try_wait and the memory sample. Do not
        // mistake successful process exit for an unavailable measurement.
        if observed==Err(BudgetStop::MeasurementUnavailable) {
            if let Ok(Some(status))=child.try_wait(){
                return if status.success(){Ok(())}else{Err(format!("AI: {status}"))};
            }
        }
        if observed.is_err() || stop.load(Ordering::Relaxed) || start.elapsed().as_secs() > 40 {
            let _ = child.kill();
            let _ = child.wait();
            let msg=match observed {
                Err(BudgetStop::RamLimit)=>format!("AI: RAM limit ({} MiB)",budget.limit()/MIB),
                Err(BudgetStop::SystemLow)=>"AI Sync: system available RAM too low; previous lyrics kept".into(),
                Err(BudgetStop::MeasurementUnavailable)=>"AI Sync: memory measurement unavailable; previous lyrics kept".into(),
                Ok(())=>"AI stopped".into(),
            };
            if budget.explicit_sync(){
                crate::logger::log_error("AI_SYNC",&format!(
                    "{}; peak combined working set {} MiB; limit {} MiB",
                    msg,budget.peak().div_ceil(MIB),budget.limit()/MIB));
            }
            return Err(msg);
        }
        std::thread::sleep(Duration::from_millis(35));
    }
}

struct Scratch(PathBuf);
impl Drop for Scratch {
    fn drop(&mut self) {
        for name in ["part.wav", "part.json"] {
            let _ = fs::remove_file(self.0.join(name));
        }
    }
}

struct KanaSegment {
    start: f64,
    end: f64,
    kana: String,
    confidence: f64,
}

fn phonetic_segment(seg: &serde_json::Value, base: f64) -> Option<KanaSegment> {
    let kana = seg["text"].as_str()?.trim();
    if kana.is_empty()
        || !kana
            .chars()
            .all(|c| matches!(c, 'ぁ'..='ヿ' | '一'..='龯' | '。' | '、' | ' '))
    {
        return None;
    }
    let start = seg["offsets"]["from"].as_f64()? / 1000.;
    let end = seg["offsets"]["to"].as_f64()? / 1000.;
    if !(0.0..end).contains(&start) || end > 10.1 {
        return None;
    }
    if !kana.chars().any(|c| matches!(c,'ぁ'..='ヿ')) { return None; }
    let confidence = seg["tokens"]
        .as_array()?
        .iter()
        .filter(|t| !t["text"].as_str().unwrap_or("").starts_with("[_"))
        .map(|t| t["p"].as_f64().unwrap_or_default())
        .reduce(f64::min)?;
    Some(KanaSegment {
        start: base + start,
        end: base + end,
        kana: kana.to_owned(),
        confidence,
    })
}

fn validate_readings(lines: &mut [LyricLine], kana: &[KanaSegment]) {
    for i in 0..lines.len() {
        let next = lines.get(i + 1).and_then(|l| l.time_sec);
        let line = &mut lines[i];
        let Some(start) = line.time_sec else { continue };
        if line.display.is_some() || !lyrics::readings::ambiguous(&line.text) {
            continue;
        }
        let end = line.end_sec.or(next).unwrap_or(start + 6.).min(start + 9.);
        let first = kana.partition_point(|seg| seg.start < start - 0.25);
        let mut transcript = String::new();
        let mut confidence = 1.0_f64;
        for fragment in kana[first..].iter().take_while(|s| s.start < end) {
            if fragment.end > end + 0.25 || transcript.len() > 900 {
                transcript.clear();
                break;
            }
            confidence = confidence.min(fragment.confidence);
            transcript.push_str(&fragment.kana);
        }
        if !transcript.is_empty() {
            lyrics::readings::confirm(line, &transcript, confidence);
        }
    }
}

mod multiscript;

fn japanese_script(text:&str)->bool {
    text.chars().any(|c|matches!(c as u32,0x3040..=0x30ff))
}

// Aggregate evidence from complete, uncorrupted Whisper segments. Individual
// tokens can split UTF-8 code units; use valid segment text only if its own
// offsets and confidence are bounded, never invent missing transcription.
fn segment_piece(seg:&serde_json::Value,base:f64)->(Option<multiscript::Piece>,bool) {
    let text=seg["text"].as_str().unwrap_or("");
    let mut sum=0.; let mut count=0usize; let mut fragmented=false;
    let mut usable=0usize;
    for token in seg["tokens"].as_array().into_iter().flatten(){
        let t=token["text"].as_str().unwrap_or("");
        if t.starts_with("[_"){continue}
        if t.contains('\u{fffd}'){fragmented=true;}
        if let Some(p)=token["p"].as_f64().filter(|p|p.is_finite()&&*p>=0.&&*p<=1.) {
            sum+=p; count+=1;
            if p>=0.12&&!t.contains('\u{fffd}') {usable+=norm(t).count();}
        }
    }
    let n=norm(text).count();
    // This fallback is specific to Unicode token loss, not a way to bypass
    // poor transcript confidence or create speech where none was recognized.
    if text.chars().any(|c|c as u32>0x024f&&c.is_alphabetic())&&usable*2<n {
        fragmented=true;
    }
    let full = if count>0 {
        seg["offsets"]["from"].as_f64().zip(seg["offsets"]["to"].as_f64())
            .and_then(|(a,b)|multiscript::complete_piece(text,a/1000.,b/1000.,base,sum/count as f64))
    }else{None};
    (full,fragmented)
}

fn precise_segment_tokens(seg:&serde_json::Value,base:f64)->Option<Vec<multiscript::Piece>> {
    let full=seg["text"].as_str()?;
    let start=seg["offsets"]["from"].as_f64()?/1000.;
    let end=seg["offsets"]["to"].as_f64()?/1000.;
    if !start.is_finite()||!end.is_finite()||start<0.||end<=start||end>10.1{return None}
    let mut pieces=Vec::new();
    let mut text=String::new();
    let mut previous=start;
    for token in seg["tokens"].as_array()?{
        let t=token["text"].as_str().unwrap_or("");
        if t.starts_with("[_")||!t.chars().any(char::is_alphanumeric){continue}
        let confidence=token["p"].as_f64()?;
        let a=token["offsets"]["from"].as_f64()?/1000.;
        let b=token["offsets"]["to"].as_f64()?/1000.;
        if t.contains('\u{fffd}')||!confidence.is_finite()||confidence<0.35||confidence>1.
            ||!a.is_finite()||!b.is_finite()||a<previous||a<start||b<=a||b>end+0.05{return None}
        previous=b;
        text.push_str(t);
        pieces.push(multiscript::Piece{text:t.to_owned(),start:base+a,end:base+b});
    }
    if pieces.is_empty()||norm(&text).collect::<String>()!=norm(full).collect::<String>(){return None}
    Some(pieces)
}

fn compare_timing(lines:&mut [LyricLine],pieces:&[multiscript::Piece],precise:&[multiscript::Piece],duration:f64,ja:bool,stop:&AtomicBool)->Result<()> {
    check(stop)?;
    let current:Vec<_>=lines.iter().map(|l|multiscript::Timing{start:l.time_sec,end:l.end_sec}).collect();
    let original:Vec<_>=lines.iter().map(|l|l.text.as_str()).collect();
    let native=multiscript::propose(&original,&current,precise,duration);
    check(stop)?;
    let other=if ja{
        // Contextual romaji is used for comparison only. Display strings,
        // native script and phonetic evidence are never assigned here.
        let latin=lyrics::latin(lines);
        let text:Vec<_>=latin.iter().map(String::as_str).collect();
        let transcript:Vec<_>=pieces.iter().map(|p|multiscript::Piece {
            text:lyrics::to_romaji_line(&p.text),start:p.start,end:p.end,
        }).collect();
        Some(multiscript::propose(&text,&current,&transcript,duration))
    }else{None};
    check(stop)?;
    let evidence=match (native,other) {
        (Ok((a,ae)),Some(Ok((b,be))))=>{
            // Independent successful views must not contradict each other.
            if a.iter().zip(&b).any(|(x,y)|x.start.zip(y.start).is_some_and(|(x,y)|(x-y).abs()>0.85)){
                crate::logger::log_info("AI_ALIGN",&format!("comparison conflict: native anchors {}/{}; alternate anchors {}/{}",ae.anchors,ae.total,be.anchors,be.total));
                return Err("Conflicting vocal anchors. Previous lyrics kept.".into());
            }
            if be.anchors>ae.anchors{Ok((b,be))}else{Ok((a,ae))}
        }
        (Ok(v),_)=>Ok(v),
        (_,Some(Ok(v)))=>Ok(v),
        (Err(a),Some(Err(b)))=>Err(if a.anchors>=b.anchors{a}else{b}),
        (Err(a),None)=>Err(a)
    };
    let (next,e)=match evidence{
        Ok(v)=>v,
        Err(e)=>{
            crate::logger::log_info("AI_ALIGN",&format!("comparison rejected: anchors {}/{}; view {}; insufficient or inconsistent timing evidence",e.anchors,e.total,e.method));
            return Err("No reliable match".into());
        }
    };
    for (l,t) in lines.iter_mut().zip(next){l.time_sec=t.start;l.end_sec=t.end;}
    crate::logger::log_info("AI_ALIGN",&format!("comparison accepted: anchors {}/{}; method {}",e.anchors,e.total,e.method));
    Ok(())
}

pub fn analyze(
    path: PathBuf,
    duration: f64,
    mut data: LyricsResult,
    stop: Arc<AtomicBool>,
    progress: Arc<std::sync::atomic::AtomicUsize>,
) -> Result<LyricsResult> {
    static ONE: Mutex<()> = Mutex::new(());
    let _one = ONE.lock().map_err(err)?;
    check(&stop)?;
    if !(1.0..=1800.).contains(&duration) || data.lines.len() > 800 {
        return Err("AI: duration / lyrics limit".into());
    }
    let dir = folder();
    let _scratch = Scratch(dir.clone());
    let ffmpeg = ytdlp::find_ffmpeg_path().ok_or("FFmpeg")?;
    trim_working_set();
    let mut working=SyncBudget::start()?;
    let mut lang = lyrics::language(&data.lines);
    let korean_text=data.lines.iter().any(|l|multiscript::hangul(&l.text));
    let japanese_text=data.lines.iter().any(|l|japanese_script(&l.text));
    let korean_latin=multiscript::korean_markers(data.lines.iter().map(|l|l.text.as_str()));
    let japanese_latin=lyrics::looks_like_romaji(&data.lines);
    if matches!(lang,"auto"|"en") {
        if korean_latin {lang="ko";}
        else if japanese_latin {lang="ja";}
    }
    crate::logger::log_info("AI_ALIGN",&format!(
        "input script: hangul {}; kana {}; Korean Latin evidence {}; Japanese Latin evidence {}; recognizer language {}; cues {}; timed {}; requested duration {:.1}s",
        korean_text,japanese_text,korean_latin,japanese_latin,lang,data.lines.len(),
        data.lines.iter().filter(|l|l.time_sec.is_some()).count(),duration));
    let mut pieces=Vec::new();
    let mut precise=Vec::new();
    let mut exact_token_spans=0usize;
    let mut fragmented_segments=0usize;
    let mut fallback_segments=0usize;
    let mut kana = Vec::new();
    let mut heard = vec![];
    let mut live = live::Recording::default();
    for start in (0..duration.ceil() as usize).step_by(10) {
        progress.store(start * 100 / duration.ceil() as usize, Ordering::Relaxed);
        let mut decode = Command::new(&ffmpeg);
        decode
            .current_dir(&dir)
            .args([
                "-nostdin",
                "-loglevel",
                "error",
                "-threads",
                "1",
                "-ss",
                &start.to_string(),
                "-i",
            ])
            .arg(&path)
            .args([
                "-t", "10", "-vn", "-ac", "1", "-ar", "16000", "-y", "part.wav",
            ]);
        run(decode, &stop,&mut working.0)?;
        if fs::metadata(dir.join("part.wav")).map_err(err)?.len() < 3200 {
            break;
        }
        live.energy(&fs::read(dir.join("part.wav")).map_err(err)?);
        let Some(onset) = live.first_sound(start) else { continue; };
        let mut cli = Command::new(cli_path());
        cli.current_dir(&dir).args([
            "-m", "tiny.bin", "-f", "part.wav", "-ojf", "-of", "part", "-t", "1", "-bs", "1",
            "-bo", "1", "-nf", "-ng", "-ac", "550", "-l", lang, "-ml", "32", "-sow",
        ]);
        run(cli, &stop,&mut working.0)?;
        let raw = fs::read(dir.join("part.json")).map_err(err)?;
        let v = whisper_json(&raw)?;
        live.capture(&v, start as f64);
        for seg in v["transcription"].as_array().ok_or("AI JSON")? {
            let (piece,fragmented)=segment_piece(seg,start as f64);
            if fragmented{fragmented_segments+=1;}
            if let Some(ref p)=piece{
                if fragmented&&p.end>start as f64+onset{
                    // Whole valid segment timestamps are approximate, but
                    // preferable to malformed UTF-8 token character evidence.
                    let cs:Vec<_>=norm(&p.text).collect();
                    let len=cs.len();
                    heard.extend(cs.into_iter().enumerate().map(|(i,c)|(
                        c,(p.start+(p.end-p.start)*i as f64/len as f64).max(start as f64+onset))));
                    fallback_segments+=1;
                }
            }
            if let Some(p)=piece{
                if !fragmented {
                    if let Some(tokens)=precise_segment_tokens(seg,start as f64){
                        exact_token_spans+=tokens.len();
                        precise.extend(tokens);
                    }else{precise.push(p.clone());}
                }else{precise.push(p.clone());}
                pieces.push(p);
            }
            if lang == "ja" {
                if let Some(cue) = phonetic_segment(seg, start as f64) {
                    kana.push(cue);
                }
            }
            if fragmented {continue}
            for token in seg["tokens"].as_array().into_iter().flatten() {
                let text = token["text"].as_str().unwrap_or("");
                let Some(ms) = token["offsets"]["from"].as_f64() else {
                    continue;
                };
                if text.starts_with("[_")
                    || !(0.0..10000.0).contains(&ms)
                    || token["p"].as_f64().unwrap_or(0.) < 0.12
                {
                    continue;
                }
                heard.extend(norm(text).map(|c| (c, start as f64 + (ms / 1000.).max(onset))));
            }
        }
    }
    check(&stop)?;
    pieces.sort_by(|a,b|a.start.total_cmp(&b.start));
    precise.sort_by(|a,b|a.start.total_cmp(&b.start));
    let heard_korean=pieces.iter().any(|p|multiscript::hangul(&p.text));
    let heard_japanese=pieces.iter().any(|p|japanese_script(&p.text));
    crate::logger::log_info("AI_ALIGN",&format!(
        "transcript aggregate: valid spans {}; fragmented spans {}; whole-segment fallback {}; precise token spans {}; token characters {}; Korean {}; Japanese {}",
        pieces.len(),fragmented_segments,fallback_segments,exact_token_spans,heard.len(),heard_korean,heard_japanese));
    let korean=korean_text||lang=="ko"||(matches!(lang,"auto"|"en")&&heard_korean);
    let japanese=!korean&&(japanese_text||lang=="ja"||(matches!(lang,"auto"|"en")&&heard_japanese));
    if korean||japanese {
        let mut revised=data.lines.clone();
        match compare_timing(&mut revised,&pieces,&precise,duration,japanese,&stop) {
            Ok(())=>{
                data.lines=revised;
                data.synced=true;
                if data.source!="Tersimpan"{data.source="Whisper".into();}
                return Ok(data)
            }
            Err(e) if e!="No reliable match"=>return Err(e),
            // For Japanese preserve established contextual timing/reading
            // behavior as fallback; Korean never uses Japanese phonetics.
            Err(e) if korean||data.source=="Tersimpan"=>return Err(e),
            Err(_)=>crate::logger::log_info("AI_ALIGN","Japanese comparison insufficient; using existing contextual alignment"),
        }
    }
    let japanese_previous=japanese.then(||data.lines.clone());
    if data.source == "Tersimpan" {
        if lang == "ja" || lang == "en" || lang == "auto" {
            live.custom(&mut data.lines, &stop)?;
        } else {
            let previous = data.lines.clone();
            align(&mut data.lines, &heard)?;
            if previous
                .iter()
                .zip(&data.lines)
                .any(|(a, b)| a.time_sec.is_some() && b.time_sec.is_none())
            {
                return Err("No reliable match".into());
            }
        }
    } else if matches!(data.source.as_str(), "LRCLIB" | "Whisper")
        && lang == "ja"
        && data.lines.iter().filter(|l| l.time_sec.is_some()).count() >= 6
    {
        data.lines = live.sync(&data.lines, &stop)?;
    } else {
        align(&mut data.lines, &heard)?;
    }
    if let Some(previous)=japanese_previous{
        let was_plain=previous.iter().filter(|l|!l.text.trim().is_empty()).all(|l|l.time_sec.is_none());
        let identity=previous.len()==data.lines.len()&&previous.iter().zip(&data.lines).all(|(a,b)|
            a.text==b.text&&a.display==b.display&&
            ((a.time_sec.is_none()&&!was_plain)||b.time_sec.is_some()||a.text.trim().is_empty()));
        let ordered=data.lines.iter().filter_map(|l|l.time_sec).try_fold(-1.,|last,t|
            (t.is_finite()&&t>=0.&&t<duration&&t>last).then_some(t)).is_some();
        if !identity||!ordered{
            crate::logger::log_info("AI_ALIGN","Japanese fallback rejected: changed lyric identity, lost cue, or invalid timing");
            return Err("No reliable match".into())
        }
    }
    if lang == "ja" {
        kana.sort_by(|a,b| a.start.total_cmp(&b.start));
        validate_readings(&mut data.lines, &kana);
    }
    data.synced = true;
    if data.source != "Tersimpan" {
        data.source = "Whisper".into()
    }
    Ok(data)
}
// Whisper token boundaries can split one Unicode character into two JSON strings.
fn whisper_json(raw: &[u8]) -> Result<serde_json::Value> {
    serde_json::from_str(&String::from_utf8_lossy(raw)).map_err(err)
}

pub(super) fn video_lyrics(id: &str, duration: f64, stop: &AtomicBool) -> Option<LyricsResult> {
    static FETCH: Mutex<()> = Mutex::new(());
    let _guard = FETCH.lock().ok()?;
    check(stop).ok()?;
    if id.len() != 11
        || !id
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        return None;
    }
    let dir = default_db_path().with_file_name("caption-cache");
    fs::create_dir_all(&dir).ok()?;
    let file = dir.join(format!("{id}.ja.json3"));
    let _ = fs::remove_file(&file);
    let mut cmd = Command::new(ytdlp::find_yt_dlp_path());
    cmd.current_dir(&dir)
        .args([
            "--ignore-config",
            "--no-playlist",
            "--skip-download",
            "--no-progress",
            "--no-part",
            "--socket-timeout",
            "6",
            "--retries",
            "1",
            "--write-subs",
            "--sub-langs",
            "ja",
            "--sub-format",
            "json3",
            "-o",
            "%(id)s.%(ext)s",
        ])
        .arg(format!("https://www.youtube.com/watch?v={id}"));
    trim_working_set();
    let status = run(cmd, stop,&mut WorkBudget::standard());
    let raw = if status.is_ok() && file.metadata().ok().is_some_and(|m| m.len() < 2_000_000) {
        fs::read(&file).ok()
    } else {
        None
    };
    let _ = fs::remove_file(file);
    lyrics::video_cues(&raw?, duration)
}

mod live;
fn norm(s: &str) -> impl Iterator<Item = char> + '_ {
    s.chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
}

// Find ordered lyric anchors. Skip speech and unmatched lines instead of forcing a timestamp.
fn align(lines: &mut [LyricLine], heard: &[(char, f64)]) -> Result<()> {
    use std::collections::HashMap;
    let mut index: HashMap<[char; 3], Vec<usize>> = HashMap::new();
    for (i, w) in heard.windows(3).enumerate() {
        index.entry([w[0].0, w[1].0, w[2].0]).or_default().push(i)
    }
    let mut cursor = 0;
    let mut anchors = vec![];
    for (i, l) in lines.iter().enumerate() {
        let chars: Vec<_> = norm(&l.text).take(180).collect();
        if chars.len() < 4 {
            continue;
        }
        let mut votes = HashMap::new();
        for (j, w) in chars.windows(3).enumerate() {
            if let Some(matches) = index.get(&[w[0], w[1], w[2]]) {
                for &k in matches.iter().filter(|&&k| k >= cursor).take(100) {
                    let base = k.saturating_sub(j).max(cursor);
                    *votes.entry(base).or_insert(0usize) += 1;
                }
            }
        }
        let Some((&pos, &score)) = votes
            .iter()
            .max_by_key(|(k, v)| (**v, std::cmp::Reverse(**k)))
        else {
            continue;
        };
        let sec = heard[pos].1;
        if score >= 2
            && score * 100 >= (chars.len() - 2) * 45
            && anchors.last().is_none_or(|&(_, s)| sec > s + 0.4)
        {
            anchors.push((i, sec));
            cursor = pos + chars.len() * 2 / 3;
        }
    }
    let count = lines.iter().filter(|l| !l.text.trim().is_empty()).count();
    if anchors.len() < 2 || anchors.len() * 4 < count {
        return Err("No reliable match".into());
    }
    // A complete LRC with broad, close agreement is more precise than
    // quantized token boundaries. Preserve its missing vocal anchors and ends.
    if anchors.len() >= 3
        && anchors.len() * 4 >= count * 3
        && lines
            .iter()
            .filter(|l| !l.text.trim().is_empty())
            .all(|l| l.time_sec.is_some())
        && lines
            .iter()
            .filter_map(|l| l.time_sec)
            .try_fold(-1., |prev, t| {
                (t.is_finite() && t >= 0. && t > prev).then_some(t)
            })
            .is_some()
        && anchors
            .iter()
            .all(|&(i, t)| lines[i].time_sec.is_some_and(|x| (x - t).abs() <= 0.35))
    {
        return Ok(());
    }
    for line in lines.iter_mut() {
        line.end_sec = None;
        line.time_sec = None
    }
    for &(i, sec) in &anchors {
        lines[i].time_sec = Some(sec)
    }
    for pair in anchors.windows(2) {
        let (a, x) = pair[0];
        let (b, y) = pair[1];
        if b - a <= 3 && y - x <= 12.0 {
            for i in a + 1..b {
                lines[i].time_sec = Some(x + (y - x) * (i - a) as f64 / (b - a) as f64)
            }
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn multiscript_complete_segment_survives_fragmented_utf8_tokens() {
        let seg=serde_json::json!({
            "text":"오늘 하늘","offsets":{"from":1000,"to":2400},
            "tokens":[{"text":"오\u{fffd}","p":0.92},{"text":"\u{fffd} 하늘","p":0.84}]
        });
        let (piece,fragmented)=segment_piece(&seg,10.);
        assert!(fragmented);
        let p=piece.unwrap();
        assert_eq!(p.text,"오늘 하늘");
        assert_eq!((p.start,p.end),(11.,12.4));
        let mut bad=seg.clone();bad["text"]=serde_json::json!("오늘\u{fffd}하늘");
        assert!(segment_piece(&bad,10.).0.is_none());
    }
    #[test]
    fn multiscript_native_token_timing_requires_coherent_spans() {
        let seg=serde_json::json!({
            "text":"오늘 하늘","offsets":{"from":1000,"to":2400},
            "tokens":[{"text":"오늘","offsets":{"from":1000,"to":1450},"p":0.91},
                {"text":" 하늘","offsets":{"from":1700,"to":2400},"p":0.9}]
        });
        let p=precise_segment_tokens(&seg,10.).unwrap();
        assert_eq!(p.len(),2);assert_eq!(p[1].start,11.7);
        let mut invalid=seg.clone();invalid["tokens"][1]["offsets"]["from"]=serde_json::json!(900);
        assert!(precise_segment_tokens(&invalid,10.).is_none());
    }
    #[test]
    fn multiscript_japanese_kana_matches_romanized_lyrics_without_editing_text() {
        let mut lines=lyrics::parse_synced_lrc(
            "[00:01]aoi sora\n[00:05]shiroi kumo\n[00:10]chiisana hana",false);
        let old=lines.clone();
        let pieces=[("あおいそら",11.),("しろいくも",15.),("ちいさなはな",20.)].into_iter()
            .map(|(text,start)|multiscript::Piece{text:text.into(),start,end:start+1.}).collect::<Vec<_>>();
        compare_timing(&mut lines,&pieces,&pieces,30.,true,&AtomicBool::new(false)).unwrap();
        assert_eq!(lines.iter().map(|l|l.time_sec.unwrap()).collect::<Vec<_>>(),vec![11.,15.,20.]);
        assert!(old.iter().zip(&lines).all(|(a,b)|a.text==b.text&&a.display==b.display));
    }
    #[test]
    fn kana_alignment_is_bounded_by_the_active_cue() {
        let data = serde_json::json!({"text":"このときを", "offsets":{"from":1000,"to":2400}, "tokens":[{"text":"このときを","p":0.96}]});
        let mut lines =
            lyrics::parse_synced_lrc("[00:01.00]この時間を\n[00:04.00]この時間を", false);
        let frag = phonetic_segment(&data, 0.).unwrap();
        validate_readings(&mut lines, &[frag]);
        let display = lyrics::latin(&lines);
        assert!(display[0].contains("toki"));
        assert!(display[1].contains("jikan"));
        assert_eq!(lines[0].text, "この時間を");
    }

    #[test]
    #[ignore = "Isolated APPDATA, FFmpeg, installed tiny model and MVT_JA_QA_WAV"]
    fn japanese_audio_to_highlight() {
        let source =
            "[00:01.00]あの日の空\n[00:03.00]この時を\n[00:05.00]今日の天気\n[00:07.00]明日の空";
        let original = lyrics::parse_synced_lrc(source, false);
        let data = LyricsResult {
            source: "test".into(),
            synced: true,
            lines: original.clone(),
        };
        let output = analyze(
            std::env::var("MVT_JA_QA_WAV").unwrap().into(),
            10.,
            data,
            Arc::default(),
            Arc::default(),
        )
        .unwrap();
        let rendered = lyrics::latin(&output.lines);
        let mut errors = vec![];
        for (i, l) in output.lines.iter().enumerate() {
            assert_eq!(l.text, original[i].text);
            if let Some(t) = l.time_sec {
                errors.push((t - original[i].time_sec.unwrap()).abs());
                assert_eq!(lyrics::active_line(&output, t + 0.01), Some(i));
            }
        }
        println!("AUDIO CHECK {rendered:?} absolute errors {errors:?}");
        assert_eq!(
            rendered,
            [
                "ano hi no sora",
                "kono toki wo",
                "kyou no tenki",
                "ashita no sora"
            ]
        );
        assert_eq!(errors, vec![0.; 4]);
    }
    #[test]
    #[ignore = "Local Open JTalk and Whisper JSON. No network or user library required."]
    fn synthetic_readings() {
        type Sample = (String, String, String, Vec<serde_json::Value>);
        let samples: Vec<Sample> =
            serde_json::from_slice(&fs::read(std::env::var("MVT_JA_TEST_JSON").unwrap()).unwrap())
                .unwrap();
        let (mut correct, mut confirmed, mut wrong, mut lexical, mut annotated) = (0, 0, 0, 0, 0);
        for (text, kana, expected, output) in &samples {
            let mut lines =
                lyrics::parse_synced_lrc(&format!("[00:00.00]{text}\n[00:04.00]うた"), false);
            let target = expected.replace(' ', "");
            let before = lyrics::latin(&lines)[0].replace(' ', "");
            lexical += usize::from(before == target);
            let segments = output
                .iter()
                .filter_map(|s| phonetic_segment(s, 0.))
                .collect::<Vec<_>>();
            validate_readings(&mut lines, &segments);
            let after = lyrics::latin(&lines)[0].replace(' ', "");
            correct += usize::from(after == target);
            confirmed += usize::from(lines[0].phonetic.is_some());
            wrong += usize::from(lines[0].phonetic.is_some() && after != target);
            assert_eq!(lines[0].time_sec, Some(0.));
            assert_eq!(lines[0].text, *text);
            let exact = lyrics::to_romaji_line(kana).replace(' ', "");
            annotated += usize::from(exact == target);
            if after != target {
                println!("Unconfirmed: {text} default={after}, target={target}");
            }
        }
        println!("SYNTHETIC total={} default={lexical} after={correct} phonetic={confirmed} wrong={wrong} kana={annotated}",samples.len());
        assert_eq!(annotated, samples.len());
        assert_eq!(wrong, 0);
        assert!(correct >= lexical);
    }

    #[test]
    #[ignore = "Requires MVT_LOCAL_CUES from an authorized local library"]
    fn local_reading_batch() {
        let cases: Vec<(LyricLine, Vec<serde_json::Value>)> =
            serde_json::from_slice(&fs::read(std::env::var("MVT_LOCAL_CUES").unwrap()).unwrap())
                .unwrap();
        let mut counts = [0usize; 4];
        for (mut line, segments) in cases {
            let start = line.time_sec.unwrap();
            let original = line.clone();
            let kana: Vec<_> = segments
                .iter()
                .filter_map(|s| phonetic_segment(s, start))
                .collect();
            validate_readings(std::slice::from_mut(&mut line), &kana);
            counts[0] += 1;
            counts[1] += usize::from(original.display.is_some());
            counts[2] += usize::from(!kana.is_empty());
            counts[3] += usize::from(line.phonetic.is_some());
            assert_eq!(line.display, original.display);
            assert_eq!(line.text, original.text);
            assert_eq!(line.time_sec, original.time_sec);
            assert_eq!(line.end_sec, original.end_sec);
            assert!(!lyrics::latin(&[line])[0].is_empty());
        }
        println!("cues/manual/kana/confirmed: {counts:?}");
    }

    #[test]
    #[ignore = "Requires MVT_TEST_WAV, FFmpeg and model download in isolated APPDATA"]
    fn local_model() {
        let rt = tokio_rt();
        rt.block_on(setup(&Client::new(), &AtomicBool::new(false)))
            .unwrap();
        let data = LyricsResult {
            source: "test".into(),
            synced: false,
            lines: [
                "I see the moon above the trees",
                "I hear the waves beyond the sea",
                "The morning light will set me free",
            ]
            .into_iter()
            .map(|s| LyricLine {
                phonetic: None,
                display: None,
                text: s.into(),
                time_sec: None,
                end_sec: None,
            })
            .collect(),
        };
        let output = analyze(
            std::env::var("MVT_TEST_WAV").unwrap().into(),
            9.,
            data,
            Arc::default(),
            Arc::default(),
        )
        .unwrap();
        println!(
            "Peak combined RSS {} bytes, {:?}",
            TEST_PEAK.load(Ordering::Relaxed),
            output.lines
        );
        assert!(output.synced && output.lines[0].time_sec.is_some_and(|s| (1.45..=1.85).contains(&s)));
    }
    #[test]
    fn split_unicode_token_does_not_abort_song() {
        let doc = whisper_json(b"{\"tokens\":[\"a\xe3\",\"b\"],\"from\":260}").unwrap();
        assert_eq!(doc["from"], 260);
        assert_eq!(doc["tokens"][1], "b");
        assert!(whisper_json(b"{").is_err());
    }
    #[test]
    fn cancel_before_launch() {
        let stop = AtomicBool::new(true);
        assert_eq!(run(Command::new("unused"), &stop,&mut WorkBudget::standard()).unwrap_err(), "Cancelled");
    }
    #[test]
    fn protect_complete_lrc_only_when_vocals_agree() {
        let mut cues = lyrics::parse_synced_lrc(
            "[00:01]first abc\n[00:03]second def\n[00:05]third ghi\n[00:07]last jkl",
            false,
        );
        cues[3].end_sec = Some(8.25);
        let heard = |shift: f64| {
            [("first abc", 1.1), ("second def", 3.2), ("third ghi", 5.3)]
                .into_iter()
                .flat_map(|(s, t)| norm(s).map(move |c| (c, t + shift)))
                .collect::<Vec<_>>()
        };
        align(&mut cues, &heard(0.)).unwrap();
        assert_eq!((cues[3].time_sec, cues[3].end_sec), (Some(7.), Some(8.25)));
        align(&mut cues, &heard(30.)).unwrap();
        assert_eq!(cues[0].time_sec, Some(31.1));
        assert_eq!(cues[3].time_sec, None);
    }

    #[test]
    fn intro_and_pause() {
        let mut lines: Vec<_> = ["moon above", "my heart", "morning light", "moon above"]
            .iter()
            .map(|s| LyricLine {
                phonetic: None,
                display: None,
                text: s.to_string(),
                time_sec: None,
                end_sec: None,
            })
            .collect();
        let input = [
            ("welcome and hello", 0.),
            ("moon above", 42.),
            ("morning light", 51.),
            ("moon above", 77.),
        ];
        let heard: Vec<_> = input
            .iter()
            .flat_map(|(s, t)| norm(s).map(move |c| (c, *t)))
            .collect();
        align(&mut lines, &heard).unwrap();
        assert_eq!(
            lines
                .iter()
                .map(|l| l.time_sec.unwrap())
                .collect::<Vec<_>>(),
            vec![42., 46.5, 51., 77.]
        );
        assert!(align(&mut lines, &[]).is_err());
    }
}
