use crate::ytdlp;
use rodio::{Decoder, OutputStream, OutputStreamHandle, Sink, Source};
use std::f32::consts::TAU;
use std::fs::{File, OpenOptions};
use std::io::{BufReader, Write};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU16, AtomicU32, AtomicUsize, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

pub const SPECTRUM_BANDS: usize = 64;
const FFT_SIZE: usize = 1024;

/// Buffer ring lock-free untuk menyadap sample mono dari rodio tanpa bikin audio patah-patah.
struct SampleTapBuffer {
    samples: Box<[AtomicU32; FFT_SIZE]>,
    write_pos: AtomicUsize,
    sample_rate: AtomicU32,
    channels: AtomicU16,
}

impl SampleTapBuffer {
    fn new() -> Self {
        let vec: Vec<AtomicU32> = (0..FFT_SIZE).map(|_| AtomicU32::new(0)).collect();
        let boxed: Box<[AtomicU32; FFT_SIZE]> = vec
            .into_boxed_slice()
            .try_into()
            .ok()
            .expect("FFT_SIZE mismatch");
        Self {
            samples: boxed,
            write_pos: AtomicUsize::new(0),
            sample_rate: AtomicU32::new(44100),
            channels: AtomicU16::new(2),
        }
    }

    #[inline]
    fn push_mono(&self, sample: f32) {
        let idx = self.write_pos.load(Ordering::Relaxed) & (FFT_SIZE - 1);
        self.samples[idx].store(sample.to_bits(), Ordering::Relaxed);
        self.write_pos.fetch_add(1, Ordering::Release);
    }

    fn clear(&self) {
        for s in self.samples.iter() {
            s.store(0, Ordering::Relaxed);
        }
    }

    fn read_latest(&self, out: &mut [f32; FFT_SIZE]) {
        let wp = self.write_pos.load(Ordering::Acquire);
        for (i, slot) in out.iter_mut().enumerate() {
            let idx = (wp.wrapping_sub(FFT_SIZE).wrapping_add(i)) & (FFT_SIZE - 1);
            *slot = f32::from_bits(self.samples[idx].load(Ordering::Relaxed));
        }
    }
}

/// Wrapper rodio::Source yang meneruskan audio apa adanya ke speaker sambil menyalin sample ke SampleTapBuffer.
struct TapSource<S> {
    inner: S,
    tap: Arc<SampleTapBuffer>,
    channels: usize,
    ch_idx: usize,
    accum: f32,
}

impl<S: Source<Item = i16>> TapSource<S> {
    fn new(inner: S, tap: Arc<SampleTapBuffer>) -> Self {
        let channels = inner.channels().max(1) as usize;
        let rate = inner.sample_rate().max(8000);
        tap.channels.store(channels as u16, Ordering::Relaxed);
        tap.sample_rate.store(rate, Ordering::Relaxed);
        Self {
            inner,
            tap,
            channels,
            ch_idx: 0,
            accum: 0.0,
        }
    }
}

impl<S: Source<Item = i16>> Iterator for TapSource<S> {
    type Item = i16;

    #[inline]
    fn next(&mut self) -> Option<i16> {
        let s = self.inner.next()?;
        if !crate::app::UI_VISIBLE.load(std::sync::atomic::Ordering::Relaxed){return Some(s)}
        self.accum += (s as f32) / 32768.0;
        self.ch_idx += 1;
        if self.ch_idx >= self.channels {
            self.tap.push_mono(self.accum / self.channels as f32);
            self.accum = 0.0;
            self.ch_idx = 0;
        }
        Some(s)
    }
}

impl<S: Source<Item = i16>> Source for TapSource<S> {
    #[inline]
    fn current_frame_len(&self) -> Option<usize> {
        self.inner.current_frame_len()
    }

    #[inline]
    fn channels(&self) -> u16 {
        self.inner.channels()
    }

    #[inline]
    fn sample_rate(&self) -> u32 {
        self.inner.sample_rate()
    }

    #[inline]
    fn total_duration(&self) -> Option<Duration> {
        self.inner.total_duration()
    }

    #[inline]
    fn try_seek(&mut self, pos: Duration) -> Result<(), rodio::source::SeekError> {
        self.accum = 0.0;
        self.ch_idx = 0;
        self.inner.try_seek(pos)
    }
}

/// FFT radix-2 Cooley-Tukey in-place (tanpa dependency eksternal).
fn fft_radix2(re: &mut [f32; FFT_SIZE], im: &mut [f32; FFT_SIZE]) {
    let n = FFT_SIZE;
    let mut j = 0usize;
    for i in 1..n {
        let mut bit = n >> 1;
        while j & bit != 0 {
            j ^= bit;
            bit >>= 1;
        }
        j ^= bit;
        if i < j {
            re.swap(i, j);
            im.swap(i, j);
        }
    }
    let mut len = 2usize;
    while len <= n {
        let half = len >> 1;
        let ang = -TAU / len as f32;
        let wlen_re = ang.cos();
        let wlen_im = ang.sin();
        let mut start = 0usize;
        while start < n {
            let mut wr = 1.0_f32;
            let mut wi = 0.0_f32;
            for k in 0..half {
                let i0 = start + k;
                let i1 = i0 + half;
                let tr = wr * re[i1] - wi * im[i1];
                let ti = wr * im[i1] + wi * re[i1];
                re[i1] = re[i0] - tr;
                im[i1] = im[i0] - ti;
                re[i0] += tr;
                im[i0] += ti;
                let next_wr = wr * wlen_re - wi * wlen_im;
                wi = wr * wlen_im + wi * wlen_re;
                wr = next_wr;
            }
            start += len;
        }
        len <<= 1;
    }
}

fn log_audio(msg: &str) {
    let path = std::env::temp_dir().join("mvt-audio.log");
    if let Ok(mut f) = OpenOptions::new().create(true).append(true).open(path) {
        let _ = writeln!(f, "{}", msg);
    }
    let lower = msg.to_ascii_lowercase();
    if lower.contains("panic")
        || lower.contains("error")
        || lower.contains("gagal")
        || lower.contains("fail")
    {
        crate::logger::log_error("AUDIO", msg);
    }
}

#[derive(Clone, Debug, Default)]
pub struct AudioSnapshot {
    pub is_playing: bool,
    pub pending_start: bool,
    pub position_sec: f64,
    pub sampled_at: Option<std::time::Instant>,
    pub duration_sec: f64,
    pub finished: bool,
    pub error: Option<String>,
}

enum AudioCmd {
    LoadAndPlay { path: PathBuf, video_id: String, volume: f32 },
    Pause,
    Resume,
    Stop,
    SetVolume(f32),
    Seek(f64),
    SetOutputDevice(Option<String>),
}

/// Mengambil daftar nama perangkat output audio (speaker/headset) yang tersedia di sistem.
pub fn list_output_devices() -> Vec<String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    let host = rodio::cpal::default_host();
    let Ok(devices) = host.output_devices() else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for dev in devices {
        if let Ok(name) = dev.name() {
            let trimmed = name.trim().to_string();
            if !trimmed.is_empty() && !out.contains(&trimmed) {
                out.push(trimmed);
            }
        }
    }
    out
}

fn open_output_stream(
    preferred: Option<&str>,
) -> Result<(OutputStream, OutputStreamHandle), String> {
    use rodio::cpal::traits::{DeviceTrait, HostTrait};
    if let Some(target) = preferred.map(str::trim).filter(|s| !s.is_empty()) {
        let host = rodio::cpal::default_host();
        if let Ok(devices) = host.output_devices() {
            for dev in devices {
                if let Ok(name) = dev.name() {
                    if name.trim().eq_ignore_ascii_case(target) {
                        match OutputStream::try_from_device(&dev) {
                            Ok((st, hd)) => {
                                log_audio(&format!(
                                    "OutputStream opened on device: {}",
                                    name.trim()
                                ));
                                return Ok((st, hd));
                            }
                            Err(e) => {
                                log_audio(&format!(
                                    "Gagal membuka device '{}': {}, fallback ke default",
                                    target, e
                                ));
                            }
                        }
                    }
                }
            }
        }
        log_audio(&format!(
            "Device '{}' tidak ditemukan, fallback ke default sistem",
            target
        ));
    }
    match OutputStream::try_default() {
        Ok((st, hd)) => {
            log_audio("OutputStream::try_default() OK");
            Ok((st, hd))
        }
        Err(e) => {
            let msg = format!("Perangkat audio gagal dibuka: {}", e);
            log_audio(&msg);
            Err(msg)
        }
    }
}

/// Engine audio native Rust berbasis rodio + symphonia (tanpa browser/WebView2).
/// Berjalan di thread audio khusus agar UI GPUI tidak pernah terblokir.
pub struct AudioEngine {
    tx: Sender<AudioCmd>,
    snap: Arc<Mutex<AudioSnapshot>>,
    tap: Arc<SampleTapBuffer>,
    spectrum_smooth: Mutex<[f32; SPECTRUM_BANDS]>,
}

impl AudioEngine {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCmd>();
        let snap = Arc::new(Mutex::new(AudioSnapshot::default()));
        let snap_bg = snap.clone();
        let tap = Arc::new(SampleTapBuffer::new());
        let tap_bg = tap.clone();

        thread::spawn(move || {
            log_audio("=== AudioEngine thread started ===");
            let mut _stream: Option<OutputStream> = None;
            let mut handle: Option<OutputStreamHandle> = None;
            let mut sink: Option<Sink> = None;
            let mut playing = false;
            let mut has_track = false;
            let mut pos_base = 0.0f64;
            let mut track_dur = 0.0f64;
            let mut started_at: Option<Instant> = None;
            let mut current_vol: f32 = 0.8;
            let mut preferred_device: Option<String> = None;
            let mut current_path: Option<PathBuf> = None;

            let ensure_stream = |s: &mut Option<OutputStream>,
                                 h: &mut Option<OutputStreamHandle>,
                                 pref: Option<&str>|
             -> Result<(), String> {
                if h.is_none() {
                    let (st, hd) = open_output_stream(pref)?;
                    *s = Some(st);
                    *h = Some(hd);
                }
                Ok(())
            };

            let try_open_decoder = |path: &PathBuf| -> Result<Decoder<BufReader<File>>, String> {
                let p_clone = path.clone();
                let res = catch_unwind(AssertUnwindSafe(|| {
                    let file = File::open(&p_clone)
                        .map_err(|e| format!("File audio tidak bisa dibuka: {}", e))?;
                    Decoder::new(BufReader::new(file))
                        .map_err(|e| format!("Gagal decode audio: {}", e))
                }));
                match res {
                    Ok(inner) => inner,
                    Err(payload) => {
                        let detail = crate::logger::panic_payload_to_string(payload.as_ref());
                        let msg = format!(
                            "Decoder panic saat membuka {}: {}",
                            path.display(),
                            detail
                        );
                        log_audio(&msg);
                        Err(msg)
                    }
                }
            };

            loop {
                match rx.recv_timeout(Duration::from_millis(120)) {
                    Ok(cmd) => match cmd {
                        AudioCmd::LoadAndPlay { path, video_id, volume } => {
                            log_audio(&format!(
                                "LoadAndPlay vid={} path={} vol={:.2}",
                                video_id,
                                path.display(),
                                volume
                            ));
                            current_vol = volume.clamp(0.0, 1.0);
                            if let Some(old) = sink.take() {
                                old.stop();
                            }
                            if let Err(err) = ensure_stream(
                                &mut _stream,
                                &mut handle,
                                preferred_device.as_deref(),
                            ) {
                                let mut g = snap_bg.lock().unwrap();
                                g.is_playing = false;
                                g.pending_start = false;
                                g.error = Some(err);
                                continue;
                            }
                            let hd = handle.as_ref().unwrap();

                            // Coba decode langsung; jika gagal (mis. M4A DASH), otomatis transcode ke MP3 via ffmpeg!
                            let mut active_path = path.clone();
                            let decode_res = match try_open_decoder(&path) {
                                Ok(dec) => Ok(dec),
                                Err(first_err) => {
                                    log_audio(&format!(
                                        "Direct decode gagal ({}), mencoba transcode ke MP3...",
                                        first_err
                                    ));
                                    let is_mp3 = path
                                        .extension()
                                        .and_then(|e| e.to_str())
                                        .map(|s| s.eq_ignore_ascii_case("mp3"))
                                        .unwrap_or(false);
                                    if !is_mp3 && !video_id.is_empty() {
                                        match ytdlp::transcode_to_mp3(&path, &video_id) {
                                            Ok(mp3_path) => {
                                                log_audio(&format!(
                                                    "Transcode MP3 OK -> {}",
                                                    mp3_path.display()
                                                ));
                                                active_path = mp3_path.clone();
                                                try_open_decoder(&mp3_path)
                                            }
                                            Err(conv_err) => {
                                                let msg = format!("{} | {}", first_err, conv_err);
                                                log_audio(&msg);
                                                Err(msg)
                                            }
                                        }
                                    } else {
                                        Err(first_err)
                                    }
                                }
                            };
                            current_path = Some(active_path);

                            match decode_res {
                                Ok(source) => {
                                    track_dur = source
                                        .total_duration()
                                        .map(|d| d.as_secs_f64())
                                        .unwrap_or(0.0);
                                    log_audio(&format!(
                                        "Decoder OK, duration={:.2}s, rate={}Hz, ch={}",
                                        track_dur,
                                        source.sample_rate(),
                                        source.channels()
                                    ));
                                    match Sink::try_new(hd) {
                                        Ok(new_sink) => {
                                            tap_bg.clear();
                                            new_sink.set_volume(current_vol);
                                            new_sink.append(TapSource::new(source, tap_bg.clone()));
                                            new_sink.play();
                                            sink = Some(new_sink);
                                            playing = true;
                                            has_track = true;
                                            pos_base = 0.0;
                                            started_at = Some(Instant::now());
                                            let mut g = snap_bg.lock().unwrap();
                                            g.is_playing = true;
                                            g.pending_start = false;
                                            g.position_sec = 0.0;
                                            g.duration_sec = track_dur;
                                            g.finished = false;
                                            g.error = None;
                                            log_audio("Playback STARTED OK");
                                        }
                                        Err(e) => {
                                            let msg = format!("Gagal membuat audio sink: {}", e);
                                            log_audio(&msg);
                                            // Reset stream supaya lagu berikutnya mencoba device baru
                                            handle = None;
                                            _stream = None;
                                            let mut g = snap_bg.lock().unwrap();
                                            g.is_playing = false;
                                            g.pending_start = false;
                                            g.error = Some(msg);
                                        }
                                    }
                                }
                                Err(e) => {
                                    log_audio(&format!("LoadAndPlay ERROR: {}", e));
                                    let mut g = snap_bg.lock().unwrap();
                                    g.is_playing = false;
                                    g.pending_start = false;
                                    g.error = Some(e);
                                }
                            }
                        }
                        AudioCmd::Pause => {
                            if let Some(s) = sink.as_ref() {
                                s.pause();
                            }
                            if let Some(t0) = started_at.take() {
                                pos_base += t0.elapsed().as_secs_f64();
                            }
                            playing = false;
                            let mut g = snap_bg.lock().unwrap();
                            g.is_playing = false;
                            g.pending_start = false;
                            g.position_sec = pos_base;
                        }
                        AudioCmd::Resume => {
                            if let Some(s) = sink.as_ref() {
                                s.play();
                                playing = true;
                                started_at = Some(Instant::now());
                                let mut g = snap_bg.lock().unwrap();
                                g.is_playing = true;
                                g.pending_start = false;
                            }
                        }
                        AudioCmd::Stop => {
                            if let Some(s) = sink.take() {
                                s.stop();
                            }
                            tap_bg.clear();
                            playing = false;
                            has_track = false;
                            current_path = None;
                            pos_base = 0.0;
                            track_dur = 0.0;
                            started_at = None;
                            let mut g = snap_bg.lock().unwrap();
                            g.is_playing = false;
                            g.pending_start = false;
                            g.position_sec = 0.0;
                            g.duration_sec = 0.0;
                            g.finished = false;
                        }
                        AudioCmd::SetVolume(v) => {
                            current_vol = v.clamp(0.0, 1.0);
                            if let Some(s) = sink.as_ref() {
                                s.set_volume(current_vol);
                            }
                        }
                        AudioCmd::Seek(sec) => {
                            if let Some(s) = sink.as_ref() {
                                let clamped = if track_dur > 0.0 {
                                    sec.clamp(0.0, (track_dur - 0.5).max(0.0))
                                } else {
                                    sec.max(0.0)
                                };
                                let target = Duration::from_secs_f64(clamped);
                                let seek_res = catch_unwind(AssertUnwindSafe(|| s.try_seek(target)));
                                match seek_res {
                                    Ok(Ok(())) => {
                                        pos_base = clamped;
                                        if playing {
                                            started_at = Some(Instant::now());
                                        }
                                        let mut g = snap_bg.lock().unwrap();
                                        g.position_sec = pos_base;
                                    }
                                    Ok(Err(e)) => {
                                        log_audio(&format!("Seek error ({:.1}s): {:?}", clamped, e));
                                    }
                                    Err(payload) => {
                                        let detail = crate::logger::panic_payload_to_string(payload.as_ref());
                                        log_audio(&format!("Seek panic at {:.1}s: {}", clamped, detail));
                                    }
                                }
                            }
                        }
                        AudioCmd::SetOutputDevice(new_dev) => {
                            let cleaned = new_dev
                                .map(|s| s.trim().to_string())
                                .filter(|s| !s.is_empty());
                            log_audio(&format!(
                                "SetOutputDevice -> {}",
                                cleaned.as_deref().unwrap_or("<default>")
                            ));
                            let was_playing = playing;
                            let resume_pos = if was_playing {
                                pos_base + started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0)
                            } else {
                                pos_base
                            };
                            if let Some(old_sink) = sink.take() {
                                old_sink.stop();
                            }
                            handle = None;
                            _stream = None;
                            preferred_device = cleaned;

                            if has_track {
                                if let Some(ref p) = current_path.clone() {
                                    match ensure_stream(
                                        &mut _stream,
                                        &mut handle,
                                        preferred_device.as_deref(),
                                    ) {
                                        Ok(()) => {
                                            let hd = handle.as_ref().unwrap();
                                            match try_open_decoder(p) {
                                                Ok(source) => {
                                                    match Sink::try_new(hd) {
                                                        Ok(new_sink) => {
                                                            new_sink.set_volume(current_vol);
                                                            new_sink.append(TapSource::new(
                                                                source,
                                                                tap_bg.clone(),
                                                            ));
                                                            if resume_pos > 0.2 {
                                                                let target = Duration::from_secs_f64(
                                                                    if track_dur > 0.0 {
                                                                        resume_pos.clamp(
                                                                            0.0,
                                                                            (track_dur - 0.5).max(0.0),
                                                                        )
                                                                    } else {
                                                                        resume_pos
                                                                    },
                                                                );
                                                                let _ = catch_unwind(AssertUnwindSafe(
                                                                    || new_sink.try_seek(target),
                                                                ));
                                                            }
                                                            if was_playing {
                                                                new_sink.play();
                                                                started_at = Some(Instant::now());
                                                            } else {
                                                                new_sink.pause();
                                                                started_at = None;
                                                            }
                                                            pos_base = resume_pos;
                                                            playing = was_playing;
                                                            sink = Some(new_sink);
                                                            let mut g = snap_bg.lock().unwrap();
                                                            g.is_playing = was_playing;
                                                            g.position_sec = resume_pos;
                                                            g.error = None;
                                                        }
                                                        Err(e) => {
                                                            let msg = format!(
                                                                "Gagal membuat audio sink di output baru: {}",
                                                                e
                                                            );
                                                            log_audio(&msg);
                                                            let mut g = snap_bg.lock().unwrap();
                                                            g.is_playing = false;
                                                            g.error = Some(msg);
                                                        }
                                                    }
                                                }
                                                Err(e) => {
                                                    log_audio(&format!(
                                                        "Gagal membuka ulang audio saat ganti output: {}",
                                                        e
                                                    ));
                                                    playing = false;
                                                    started_at = None;
                                                    let mut g = snap_bg.lock().unwrap();
                                                    g.is_playing = false;
                                                    g.error = Some(e);
                                                }
                                            }
                                        }
                                        Err(e) => {
                                            playing = false;
                                            started_at = None;
                                            let mut g = snap_bg.lock().unwrap();
                                            g.is_playing = false;
                                            g.error = Some(e);
                                        }
                                    }
                                }
                            }
                        }
                    },
                    Err(mpsc::RecvTimeoutError::Timeout) => {}
                    Err(mpsc::RecvTimeoutError::Disconnected) => break,
                }

                // Update posisi & deteksi lagu selesai
                let mut g = snap_bg.lock().unwrap();
                if playing {
                    let elapsed = started_at.map(|t| t.elapsed().as_secs_f64()).unwrap_or(0.0);
                    let pos = pos_base + elapsed;
                    g.sampled_at = Some(std::time::Instant::now());
                    g.position_sec = if track_dur > 0.0 { pos.min(track_dur) } else { pos };
                }
                if has_track && !g.pending_start {
                    if let Some(s) = sink.as_ref() {
                        if s.empty() {
                            log_audio("Sink empty -> track finished");
                            playing = false;
                            has_track = false;
                            started_at = None;
                            g.is_playing = false;
                            g.finished = true;
                        }
                    }
                }
            }
            log_audio("=== AudioEngine thread exited ===");
        });

        Self {
            tx,
            snap,
            tap,
            spectrum_smooth: Mutex::new([0.0; SPECTRUM_BANDS]),
        }
    }

    pub fn play_file(&self, path: PathBuf, video_id: String, volume: f32) {
        {
            let mut g = self.snap.lock().unwrap();
            g.pending_start = true;
            g.is_playing = true;
            g.position_sec = 0.0;
            g.duration_sec = 0.0;
            g.finished = false;
            g.error = None;
        }
        if self
            .tx
            .send(AudioCmd::LoadAndPlay { path, video_id, volume })
            .is_err()
        {
            log_audio("ERROR: AudioEngine channel disconnected!");
            let mut g = self.snap.lock().unwrap();
            g.pending_start = false;
            g.is_playing = false;
            g.error = Some("Thread audio berhenti. Tutup dan buka ulang aplikasi.".into());
        }
    }

    pub fn pause(&self) {
        *self.spectrum_smooth.lock().unwrap() = [0.0; SPECTRUM_BANDS];
        let _ = self.tx.send(AudioCmd::Pause);
    }

    pub fn resume(&self) {
        let _ = self.tx.send(AudioCmd::Resume);
    }

    pub fn stop(&self) {
        *self.spectrum_smooth.lock().unwrap() = [0.0; SPECTRUM_BANDS];
        let _ = self.tx.send(AudioCmd::Stop);
    }

    pub fn set_volume(&self, volume: f32) {
        let _ = self.tx.send(AudioCmd::SetVolume(volume));
    }

    pub fn seek(&self, sec: f64) {
        let _ = self.tx.send(AudioCmd::Seek(sec));
    }

    pub fn set_output_device(&self, device: Option<String>) {
        let _ = self.tx.send(AudioCmd::SetOutputDevice(device));
    }

    pub fn snapshot(&self) -> AudioSnapshot {
        self.snap.lock().unwrap().clone()
    }

    pub fn clear_finished(&self) {
        self.snap.lock().unwrap().finished = false;
    }

    pub fn clear_error(&self) {
        self.snap.lock().unwrap().error = None;
    }

    /// Menghitung 64 band spektrum frekuensi real-time (0.0..=1.0) dari buffer audio yang sedang diputar.
    /// Menggunakan FFT radix-2 + Hann window + pemetaan logaritmik + fast attack / smooth decay.
    pub fn spectrum(&self, is_playing: bool) -> [f32; SPECTRUM_BANDS] {
        let mut smooth = self.spectrum_smooth.lock().unwrap();
        if !is_playing {
            *smooth = [0.0; SPECTRUM_BANDS];
            return *smooth;
        }

        let mut re = [0.0_f32; FFT_SIZE];
        let mut im = [0.0_f32; FFT_SIZE];
        self.tap.read_latest(&mut re);

        // Hann window agar tidak bocor antar frekuensi (spectral leakage)
        let denom = (FFT_SIZE - 1) as f32;
        for i in 0..FFT_SIZE {
            let w = 0.5 * (1.0 - (TAU * i as f32 / denom).cos());
            re[i] *= w;
        }

        fft_radix2(&mut re, &mut im);

        let sample_rate = self.tap.sample_rate.load(Ordering::Relaxed).max(8000) as f32;
        let nyquist = sample_rate * 0.5;
        let max_bin = FFT_SIZE / 2 - 1;
        let f_min = 45.0_f32;
        let f_max = 16000.0_f32.min(nyquist * 0.92);
        let ratio = (f_max / f_min).max(1.01);

        for band in 0..SPECTRUM_BANDS {
            let t0 = band as f32 / SPECTRUM_BANDS as f32;
            let t1 = (band + 1) as f32 / SPECTRUM_BANDS as f32;
            let freq0 = f_min * ratio.powf(t0);
            let freq1 = f_min * ratio.powf(t1);
            let b0 = ((freq0 / nyquist) * max_bin as f32).floor() as usize;
            let b1 = ((freq1 / nyquist) * max_bin as f32).ceil() as usize;
            let lo = b0.clamp(1, max_bin);
            let hi = b1.clamp(lo, max_bin);

            let mut sum_sq = 0.0_f32;
            let mut count = 0usize;
            for k in lo..=hi {
                let mag = (re[k] * re[k] + im[k] * im[k]).sqrt() / (FFT_SIZE as f32 * 0.25);
                sum_sq += mag * mag;
                count += 1;
            }
            let rms = if count > 0 { (sum_sq / count as f32).sqrt() } else { 0.0 };

            // Kompensasi treble agar frekuensi tinggi tetap responsif mengikuti hi-hat/vokal
            let tilt = 0.85 + t0 * 2.6;
            let scaled = (rms * tilt * 4.2).ln_1p() / 1.55;
            let target = scaled.clamp(0.0, 1.0);

            // Fast attack saat beat masuk, smooth decay saat turun
            let prev = smooth[band];
            smooth[band] = if target > prev {
                prev + (target - prev) * 0.72
            } else {
                prev + (target - prev) * 0.22
            };
        }

        *smooth
    }
}
