use super::*;
use lyrics::LyricsResult;
use std::sync::atomic::AtomicUsize;
use std::time::Instant;

#[derive(Default)]
pub(super) struct Guide {
    pub audio: Option<(Track, PathBuf)>,
    pub latin: Vec<String>,
    pub ai: bool,
    pub running: bool,
    pub offset: f64,
    pub original: bool,
    pub sync_off: bool,
    pub active: Option<usize>,
    pub task: Option<tokio::task::JoinHandle<()>>,
    pub stop: Arc<AtomicBool>,
    pub progress: Arc<AtomicUsize>,
    pub scroll: ScrollHandle,
    pub manual: Option<Instant>,
    pub installed: bool,
}
impl Guide {
    pub fn cancel(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(task) = self.task.take() {
            task.abort()
        }
        self.running = false;
    }
    pub fn key(&self) -> String {
        self.audio
            .as_ref()
            .map(|(tr, _)| {
                format!(
                    "lrc3:{}:{}",
                    tr.track_key,
                    tr.youtube_id.as_deref().unwrap_or("")
                )
            })
            .unwrap_or_default()
    }
}
impl Drop for Guide {
    fn drop(&mut self) {
        self.cancel();
    }
}

impl MvtApp {
    pub(super) fn toggle_guide(&mut self) {
        self.show_lyrics = !self.show_lyrics;
        if !self.show_lyrics {
            self.guide.cancel();
            self.lyrics_loading = false;
            self.guide.ai = false;
        } else if self.lyrics_data.is_none() {
            self.lyrics_key.clear()
        }
    }
    pub(super) fn reset_guide(&mut self) {
        self.guide = Guide::default();
        self.lyrics_loading = false;
        self.lyrics_key.clear();
        self.lyrics_data = None;
        self.editing_lyrics = false;
        self.show_lyrics = false;
    }
    pub(super) fn receive_lyrics(
        &mut self,
        stop: Arc<AtomicBool>,
        result: Result<Option<LyricsResult>, String>,
        latin: Vec<String>,
    ) {
        if stop.load(Ordering::Relaxed) || !Arc::ptr_eq(&stop, &self.guide.stop) {
            return;
        }
        let ai = self.guide.ai;
        if ai && !self.current_track().is_some_and(|current|
            self.lyrics_key==current.track_key && self.guide.audio.as_ref()
                .is_some_and(|(loaded,_)|loaded.track_key==current.track_key)) {
            self.guide.running=false;
            self.guide.ai=false;
            self.lyrics_loading=false;
            return;
        }
        self.guide.running = false;
        self.lyrics_loading = false;
        self.guide.ai = false;
        self.guide.installed = align::ready();
        match result {
            Ok(Some(data)) => {
                let key = self.guide.key();
                if !key.is_empty() {
                    if let Ok(json) = serde_json::to_string(&data) {
                        if let Ok(conn) = self.db.lock() {
                            let _ = db::set_setting(&conn, &key, &json);
                            if data.source=="Tersimpan" {
                                if let Some((tr,_))=self.guide.audio.as_ref(){
                                    if self.lyrics_key==tr.track_key {
                                        if let Some(raw)=db::get_custom_lyric(&conn,&tr.track_key){
                                            if let Some(backup)=lyric_edits::encode_timing(&key,&raw,&data){
                                                let _=db::set_setting(&conn,&lyric_edits::timing_key(&tr.track_key),&backup);
                                            }
                                        }
                                    }
                                }
                            }
                        }
                    }
                }
                if ai && data.source != "Tersimpan" {
                    self.guide.offset = 0.;
                    if let Ok(conn) = self.db.lock() {
                        let _ = db::set_setting(&conn, &format!("{key}:offset"), "0");
                    }
                }
                self.guide.latin = latin;
                self.guide.sync_off = false;
                self.lyrics_data = Some(data);
            }
            Err(msg) => {
                let note = if msg == "No reliable match" {
                    self.tr(
                        "Vokal kurang cocok. Lirik sebelumnya dipertahankan.",
                        "No reliable vocal match. Previous lyrics kept.",
                    )
                    .to_owned()
                } else {
                    msg
                };
                self.set_toast(note, true)
            }
            Ok(None) => {
                if ai {
                    self.set_toast("AI: no match", true)
                }
            }
        }
    }
    pub(super) fn start_ai(&mut self) {
        if self.guide.running {
            self.guide.cancel();
            self.guide.ai = false;
            return;
        }
        let Some((track, path)) = self.guide.audio.clone() else {
            return;
        };
        let Some(data) = self.lyrics_data.clone() else {
            return;
        };
        if !path.is_file() || !self.current_track().is_some_and(|current|
            current.track_key==track.track_key && self.lyrics_key==current.track_key) {
            self.set_toast(self.tr("Pilih lirik lagu yang sedang diputar sebelum AI Sync.",
                "Open the current track's lyrics before AI Sync."),true);
            return;
        }
        self.guide.cancel();
        self.guide.stop = Arc::default();
        self.guide.ai = true;
        self.guide.running = true;
        self.guide.progress = Arc::default();
        let progress = self.guide.progress.clone();
        let stop = self.guide.stop.clone();
        let tx = self.tx.clone();
        let http = self.http.clone();
        let duration = self.current_dur;
        self.guide.task = Some(tokio_rt().spawn(async move {
            let token = stop.clone();
            let result = async {
                let data = if data.source == "Tersimpan"
                    && data.lines.iter().all(|l| l.time_sec.is_none())
                {
                    lyric_edits::recover(&http, &track, duration, data.clone())
                        .await
                        .unwrap_or(data)
                } else {
                    data
                };
                align::setup(&http, &stop).await?;
                tokio::task::spawn_blocking(move || {
                    align::analyze(path, duration, data, token, progress)
                })
                .await
                .map_err(|e| e.to_string())?
            }
            .await;
            let latin = result
                .as_ref()
                .map(|d| lyrics::latin(&d.lines))
                .unwrap_or_default();
            let _ = tx.send(AppEvent::GuideDone(stop, result.map(Some), latin));
        }));
    }
    pub(super) fn guide_tick(&mut self, visible: bool) -> bool {
        let visible = visible
            && self.show_lyrics
            && !self.editing_lyrics
            && (!self.queue_open || self.active_view == ActiveView::NowPlaying);
        if !visible {
            if self.guide.running || self.lyrics_loading {
                self.guide.cancel();
                if self.lyrics_loading {
                    self.lyrics_key.clear();
                    self.lyrics_loading = false
                }
                self.guide.ai = false;
            }
            return false;
        }
        if self.lyrics_key.is_empty() && !self.lyrics_loading {
            if let Some((tr, _)) = self.guide.audio.clone() {
                self.guide.installed = align::ready();
                let key = self.guide.key();
                let saved = self
                    .db
                    .lock()
                    .ok()
                    .map(|db| {
                        (
                            db::get_setting(&db, &key),
                            db::get_setting(&db, &format!("{key}:offset")),
                        )
                    })
                    .unwrap_or_default();
                self.guide.offset = saved.1.parse::<f64>().unwrap_or(0.);
                if let Ok(data) = serde_json::from_str::<LyricsResult>(&saved.0) {
                    self.lyrics_key = tr.track_key;
                    self.guide.stop = Arc::default();
                    self.lyrics_loading = true;
                    let tx = self.tx.clone();
                    let stop = self.guide.stop.clone();
                    self.guide.task = Some(tokio_rt().spawn_blocking(move || {
                        let latin = lyrics::latin(&data.lines);
                        let _ = tx.send(AppEvent::GuideDone(stop, Ok(Some(data)), latin));
                    }));
                } else {
                    self.fetch_lyrics_for(&tr)
                }
                return true;
            }
        }
        let Some(d) = &self.lyrics_data else {
            return false;
        };
        if !d.synced || self.guide.sync_off {
            self.guide.active = None;
            return self.guide.running;
        }
        // Interpolate between audio snapshots without increasing the audio thread's wake rate.
        let snap = self.audio.snapshot();
        let position = if !self.dragging_seek && snap.is_playing && !snap.pending_start {
            snap.position_sec
                + snap
                    .sampled_at
                    .map(|t| t.elapsed().as_secs_f64().min(0.15))
                    .unwrap_or_default()
        } else {
            self.current_sec
        };
        let now = position - self.guide.offset;
        let active = lyrics::active_line(d, now);
        if active.is_none()
            && self.guide.active.is_some()
            && d.lines
                .iter()
                .filter_map(|l| l.time_sec)
                .next()
                .is_some_and(|s| s > now)
        {
            self.guide.scroll.set_offset(point(px(0.), px(0.)));
        }
        let changed = active != self.guide.active;
        self.guide.active = active;
        if self
            .guide
            .manual
            .is_some_and(|t| t.elapsed() < Duration::from_secs(5))
        {
            return changed;
        }
        let scroll = &self.guide.scroll;
        if let Some(item) = scroll.bounds_for_item(active.unwrap_or(0)) {
            let bounds = scroll.bounds();
            let y = f32::from(scroll.offset().y);
            let target = (-f32::from(item.top() - bounds.top())
                + f32::from(bounds.size.height - item.size.height) * 0.4)
                .clamp(-f32::from(scroll.max_offset().y).max(0.), 0.);
            if (target - y).abs() > 0.5 && active.is_some() {
                scroll.set_offset(point(
                    px(0.),
                    px(y + (target - y) * if self.lite_mode { 1. } else { 0.16 }),
                ));
                return true;
            }
        }
        changed || self.guide.running
    }
    pub(super) fn guide_controls(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let mut row = div().flex().flex_wrap().items_center().gap_2();
        let Some(d) = self.lyrics_data.as_ref() else {
            return row;
        };
        let mut actions = vec![(
            0,
            if self.guide.original {
                "Latin"
            } else {
                self.tr("Asli", "Original")
            }
            .to_string(),
        )];
        if d.source != "YouTube CC"
            && self.guide.audio.is_some()
            && cfg!(all(windows, target_arch = "x86_64"))
        {
            actions.push((
                1,
                if self.guide.running {
                    format!(
                        "{} {}%",
                        self.tr("Batal", "Cancel"),
                        self.guide.progress.load(Ordering::Relaxed)
                    )
                } else if !self.guide.installed {
                    self.tr("Unduh AI lokal (40 MB)", "Get local AI (40 MB)")
                        .into()
                } else {
                    self.tr("Sinkron AI", "AI Sync").into()
                },
            ));
        }
        // Blank edited separators do not invalidate verified timing.
        // A plain/unverified timeline must not be forced into Sync On.
        if super::lyric_edit_policy::controls_available(d.synced,d.lines.iter().any(|l|
            !l.text.trim().is_empty()&&l.time_sec.is_some_and(|t|t.is_finite()&&t>=0.)))
        {
            actions.push((
                2,
                if d.synced && !self.guide.sync_off {
                    "Sync on"
                } else {
                    "Sync off"
                }
                .into(),
            ));
            actions.push((3, "-0.5s".into()));
            actions.push((4, format!("{:+.1}s", self.guide.offset)));
            actions.push((5, "+0.5s".into()));
        }
        for (id, label) in actions {
            row = row.child(
                div()
                    .id(("guide-action", id as usize))
                    .px_2p5()
                    .py_1()
                    .rounded_full()
                    .cursor_pointer()
                    .border_1()
                    .border_color(t.border)
                    .bg(if id == 1 {
                        t.accent_rose_soft
                    } else {
                        t.bg_card
                    })
                    .text_xs()
                    .text_color(t.text)
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_click(cx.listener(move |this, _, _, cx| {
                        match id {
                            0 => this.guide.original = !this.guide.original,
                            1 => this.start_ai(),
                            2 => {
                                if this.lyrics_data.as_ref().is_some_and(|d|d.synced) {
                                    this.guide.sync_off = !this.guide.sync_off;
                                    if this.guide.sync_off {this.guide.active=None;}
                                }
                            }
                            _ => {
                                this.guide.offset = match id {
                                    3 => this.guide.offset - 0.5,
                                    5 => this.guide.offset + 0.5,
                                    _ => 0.,
                                }
                                .clamp(-300., 300.);
                                if let Ok(conn) = this.db.lock() {
                                    let _ = db::set_setting(
                                        &conn,
                                        &format!("{}:offset", this.guide.key()),
                                        &this.guide.offset.to_string(),
                                    );
                                }
                            }
                        }
                        cx.notify()
                    }))
                    .child(label),
            );
        }
        row
    }
    pub(super) fn guide_list(
        &self,
        small: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let data = self.lyrics_data.as_ref().unwrap();
        let sync = data.synced && !self.guide.sync_off;
        let mut list = div()
            .id("timed-lines")
            .track_scroll(&self.guide.scroll)
            .overflow_y_scroll()
            .min_h(px(0.))
            .flex()
            .flex_col()
            .gap_1()
            .on_scroll(cx.listener(|this, _, _, cx| {
                this.guide.manual = Some(Instant::now());
                cx.stop_propagation()
            }));
        if small {
            list = list.flex_1()
        } else {
            list = list.h(px(360.))
        }
        let waiting = sync && self.guide.active.is_none() && self.is_playing;
        let next = if waiting {
            data.lines.iter().position(|l| {
                !l.text.is_empty()
                    && l.time_sec
                        .is_some_and(|s| s + self.guide.offset > self.current_sec)
            })
        } else {
            None
        };
        list.children(data.lines.iter().enumerate().map(|(i, l)| {
            let active = sync && self.guide.active == Some(i);
            let text = if self.guide.original {
                &l.text
            } else {
                self.guide.latin.get(i).unwrap_or(&l.text)
            };
            let ts = l
                .time_sec
                .filter(|_| sync)
                .map(|s| (s + self.guide.offset).max(0.));
            div()
                .id(("guide-line", i))
                .flex_shrink_0()
                .w_full()
                .rounded_lg()
                .px_2p5()
                .py_1p5()
                .text_size(px(match (small, active) {
                    (true, true) => 14.,
                    (true, false) => 12.,
                    (false, true) => 19.,
                    _ => 16.,
                }))
                .font_weight(if active {
                    gpui::FontWeight::BOLD
                } else {
                    gpui::FontWeight::MEDIUM
                })
                .text_color(if active {
                    t.text
                } else if sync {
                    t.text_dim
                } else {
                    t.text_muted
                })
                .when(active, |el| {
                    el.bg(t.accent_rose_soft)
                        .border_l_2()
                        .border_color(t.accent_rose)
                })
                .when_some(ts, |el, s| {
                    el.cursor_pointer()
                        .hover(|h| h.bg(t.bg_card_hover))
                        .on_click(cx.listener(move |this, _, _, cx| {
                            this.guide.manual = None;
                            this.audio.seek(s);
                            this.current_sec = s;
                            cx.notify()
                        }))
                })
                .when(next == Some(i), |el| {
                    el.child(div().flex().gap_1().py_1().children((0..3u64).map(|k| {
                        let lit = (self.anim_tick / 20) % 3 == k;
                        div().size(px(5.)).rounded_full().bg(if lit {
                            t.accent_rose
                        } else {
                            t.text_dim
                        })
                    })))
                })
                .child(text.clone())
        }))
    }
}
