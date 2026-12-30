use super::*;
use sha2::{Digest, Sha256};
use std::{fs, path::Path};

pub fn path(key: &str) -> PathBuf {
    default_db_path().with_file_name("Offline").join(
        Sha256::digest(key.as_bytes())
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect::<String>()
            + ".audio",
    )
}
pub fn directory(conn: &Connection) -> PathBuf {
    let dir = PathBuf::from(db::get_setting(conn, "download_dir"));
    if dir.is_absolute() {
        dir
    } else {
        default_db_path().with_file_name("Offline")
    }
}
fn location_key(key: &str) -> String {
    format!("offline_file:{key}")
}
pub fn saved_path(conn: &Connection, key: &str) -> PathBuf {
    let dest = PathBuf::from(db::get_setting(conn, &location_key(key)));
    if dest.is_absolute() {
        dest
    } else {
        path(key)
    }
}
fn all(conn: &Connection) -> Vec<Track> {
    serde_json::from_str(&db::get_setting(conn, "offline_tracks")).unwrap_or_default()
}
pub fn load(conn: &Connection) -> Vec<Track> {
    all(conn)
        .into_iter()
        .filter(|x| saved_path(conn, &x.track_key).is_file())
        .collect()
}
fn filename(track: &Track, src: &Path) -> String {
    let title: String = format!("{} - {}", track.artist, track.title)
        .chars()
        .take(90)
        .map(|c| {
            if c.is_control() || r#"<>:"/\|?*"#.contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let ext = src
        .extension()
        .and_then(|v| v.to_str())
        .filter(|v| {
            matches!(
                *v,
                "mp3" | "m4a" | "wav" | "ogg" | "flac" | "webm" | "opus" | "aac"
            )
        })
        .unwrap_or("audio");
    format!("{}.{}", title.trim().trim_end_matches('.'), ext)
}
fn copy(src: &Path, dest: &Path) -> std::io::Result<()> {
    let dir = dest
        .parent()
        .ok_or_else(|| std::io::Error::other("Invalid download path"))?;
    fs::create_dir_all(dir)?;
    let mut tmp = tempfile::NamedTempFile::new_in(dir)?;
    let mut input = fs::File::open(src)?;
    let bytes = std::io::copy(&mut input, &mut tmp)?;
    if bytes == 0 || bytes != input.metadata()?.len() {
        return Err(std::io::Error::other("Incomplete audio"));
    }
    tmp.persist_noclobber(dest).map_err(|e| e.error)?;
    Ok(())
}
fn save_file(src: &Path, dest: &Path, interactive: bool) -> std::io::Result<PathBuf> {
    for n in 0..1000 {
        let candidate = if n == 0 {
            dest.to_owned()
        } else {
            let stem = dest.file_stem().unwrap_or_default().to_string_lossy();
            let ext = dest.extension().and_then(|v| v.to_str()).unwrap_or("audio");
            dest.with_file_name(format!("{stem} ({n}).{ext}"))
        };
        match copy(src, &candidate) {
            Err(e) if !interactive && e.kind() == std::io::ErrorKind::AlreadyExists => continue,
            result => return result.map(|_| candidate),
        }
    }
    Err(std::io::Error::other("Too many files with this name"))
}
fn remember(conn: &Connection, track: &Track, file: &Path) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut list = all(&tx);
    list.retain(|x| x.track_key != track.track_key);
    list.insert(0, track.clone());
    db::set_setting(
        &tx,
        "offline_tracks",
        &serde_json::to_string(&list).map_err(|e| e.to_string())?,
    )
    .map_err(|e| e.to_string())?;
    db::set_setting(
        &tx,
        &location_key(&track.track_key),
        file.to_str().ok_or("Invalid path")?,
    )
    .map_err(|e| e.to_string())?;
    tx.commit().map_err(|e| e.to_string())
}
fn remove_copy(conn: &Connection, file: &Path, key: &str) -> Result<(), String> {
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    let mut remaining = all(&tx);
    remaining.retain(|x| x.track_key != key);
    let json = serde_json::to_string(&remaining).map_err(|e| e.to_string())?;
    db::set_setting(&tx, "offline_tracks", &json).map_err(|e| e.to_string())?;
    db::set_setting(&tx, &location_key(key), "").map_err(|e| e.to_string())?;
    if let Err(e) = fs::remove_file(file) {
        if e.kind() != std::io::ErrorKind::NotFound {
            return Err(e.to_string());
        }
    }
    tx.commit().map_err(|e| e.to_string())
}
impl MvtApp {
    fn remove_download(&mut self, key: &str) {
        self.delete_download = None;
        if !self.offline.iter().any(|x| x.track_key == key) {
            return;
        }
        let current = self.current_track().is_some_and(|t| t.track_key == key);
        if current && self.is_loading_audio {
            self.set_toast(
                self.tr("Tunggu lagu selesai dimuat.", "Wait for the track to load."),
                true,
            );
            return;
        }
        let file = saved_path(&self.db.lock().unwrap(), key);
        let local = self
            .guide
            .audio
            .as_ref()
            .is_some_and(|(_, src)| src == &file);
        let mut remaining = self.offline.clone();
        remaining.retain(|x| x.track_key != key);
        let result = remove_copy(&self.db.lock().unwrap(), &file, key);
        if let Err(e) = result {
            self.set_toast(e, true);
            return;
        }
        self.offline = remaining;
        if local {
            self.audio.stop();
            self.reset_guide();
            self.is_playing = false;
            self.restored_unloaded = true;
            self.current_sec = 0.;
        }
        if self.offline_queue {
            for idx in (0..self.queue.len()).rev() {
                if self.queue[idx].track_key == key {
                    self.remove_from_queue(idx);
                }
            }
        }
        self.set_toast(self.tr("Unduhan dihapus", "Download deleted"), false);
    }
    pub(super) fn delete_download_button(
        &self,
        key: &str,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let confirm = self.delete_download.as_deref() == Some(key);
        let key = key.to_owned();
        div()
            .flex()
            .items_center()
            .gap_1()
            .when(confirm, |row| {
                row.child(
                    div()
                        .id(SharedString::from(format!("cancel-delete-{key}")))
                        .px_2()
                        .py_1p5()
                        .rounded_xl()
                        .text_xs()
                        .text_color(t.text_dim)
                        .hover(|s| s.bg(t.bg_card_hover))
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.delete_download = None;
                            cx.notify();
                        }))
                        .child(self.tr("Batal", "Cancel")),
                )
            })
            .child(
                div()
                    .id(SharedString::from(format!("delete-download-{key}")))
                    .px_2()
                    .py_1p5()
                    .rounded_xl()
                    .text_xs()
                    .text_color(t.accent_rose)
                    .bg(t.accent_rose_soft)
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        if confirm && this.delete_download.as_ref() == Some(&key) {
                            this.remove_download(&key);
                        } else {
                            this.delete_download = Some(key.clone());
                        }
                        cx.notify();
                    }))
                    .child(if confirm {
                        self.tr("Hapus unduhan?", "Delete download?")
                    } else {
                        self.tr("Hapus", "Delete")
                    }),
            )
    }

    fn choose_download_dir(&mut self, cx: &mut Context<Self>) {
        let dialog = cx.prompt_for_paths(gpui::PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(self.tr("Pilih folder", "Select folder").into()),
        });
        cx.spawn(async move |this, cx| {
            let selection = dialog.await;
            let _ = this.update(cx, |app, cx| {
                match selection {
                    Ok(Ok(Some(dirs))) => {
                        if let Some(dir) = dirs.first() {
                            let result = (|| -> Result<(), String> {
                                tempfile::NamedTempFile::new_in(dir).map_err(|e| e.to_string())?;
                                db::set_setting(
                                    &app.db.lock().unwrap(),
                                    "download_dir",
                                    dir.to_str().ok_or("Invalid path")?,
                                )
                                .map_err(|e| e.to_string())
                            })();
                            match result {
                                Ok(()) => app.download_dir = dir.clone(),
                                Err(e) => app.set_toast(e, true),
                            }
                        }
                    }
                    Ok(Ok(None)) => {}
                    _ => app.set_toast(
                        app.tr(
                            "Pemilih folder gagal dibuka.",
                            "Unable to open folder picker.",
                        ),
                        true,
                    ),
                }
                cx.notify();
            });
        })
        .detach();
    }

    pub(super) fn download_settings(&self, t: Theme, cx: &mut Context<Self>) -> impl IntoElement {
        let ask = self.ask_download;
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_5()
            .rounded_2xl()
            .bg(t.bg_surface)
            .border_1()
            .border_color(t.border_strong)
            .child(
                div()
                    .text_sm()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(t.text)
                    .child(self.tr("Unduhan", "Downloads")),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w(px(0.))
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text)
                                    .child(self.tr("Lokasi", "Location")),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(t.text_dim)
                                    .child(self.download_dir.to_string_lossy().into_owned()),
                            ),
                    )
                    .child(
                        div()
                            .id("change-download-folder")
                            .cursor_pointer()
                            .flex_shrink_0()
                            .px_3p5()
                            .py_2()
                            .rounded_xl()
                            .border_1()
                            .border_color(t.border)
                            .bg(t.bg_card)
                            .text_xs()
                            .text_color(t.text)
                            .hover(|s| s.bg(t.bg_card_hover))
                            .on_click(cx.listener(|app, _, _, cx| app.choose_download_dir(cx)))
                            .child(self.tr("Ubah", "Change")),
                    ),
            )
            .child(
                div()
                    .id("ask-download")
                    .cursor_pointer()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(div().flex_1().text_xs().text_color(t.text).child(self.tr(
                        "Tanyakan lokasi penyimpanan setiap kali mengunduh",
                        "Ask where to save each file before downloading",
                    )))
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .w(px(38.))
                            .h(px(22.))
                            .px(px(3.))
                            .rounded_full()
                            .border_1()
                            .border_color(if ask { t.accent_teal } else { t.border_strong })
                            .bg(if ask { t.accent_teal_soft } else { t.bg_card })
                            .when(ask, |x| x.justify_end())
                            .child(div().size(px(14.)).rounded_full().bg(if ask {
                                t.accent_teal
                            } else {
                                t.text_dim
                            })),
                    )
                    .on_click(cx.listener(|app, _, _, cx| {
                        let next = !app.ask_download;
                        let result = db::set_setting(
                            &app.db.lock().unwrap(),
                            "ask_download",
                            if next { "1" } else { "0" },
                        );
                        match result {
                            Ok(()) => app.ask_download = next,
                            Err(e) => app.set_toast(e.to_string(), true),
                        }
                        cx.notify();
                    })),
            )
    }

    fn download(&mut self, cx: &mut Context<Self>) {
        let Some((track, src)) = self.guide.audio.clone() else {
            return;
        };
        if self.saving || self.offline.iter().any(|t| t.track_key == track.track_key) {
            return;
        }
        self.saving = true;
        let name = filename(&track, &src);
        if !self.ask_download {
            self.write_download(track, src, self.download_dir.join(name), false);
            return;
        }
        if self.download_dir == default_db_path().with_file_name("Offline") {
            let _ = fs::create_dir_all(&self.download_dir);
        }
        let dialog = cx.prompt_for_new_path(&self.download_dir, Some(&name));
        cx.spawn(async move |this, cx| {
            let result = dialog.await;
            let _ = this.update(cx, |app, cx| {
                match result {
                    Ok(Ok(Some(mut dest))) => {
                        if dest.extension() != Path::new(&name).extension() {
                            dest.set_extension(Path::new(&name).extension().unwrap_or_default());
                        }
                        app.write_download(track, src, dest, true);
                    }
                    Ok(Ok(None)) => app.saving = false,
                    _ => {
                        app.saving = false;
                        app.set_toast(
                            app.tr("Dialog simpan gagal dibuka.", "Unable to open Save dialog."),
                            true,
                        );
                    }
                }
                cx.notify();
            });
        })
        .detach();
    }
    fn write_download(&self, track: Track, src: PathBuf, dest: PathBuf, interactive: bool) {
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let res = save_file(&src, &dest, interactive).map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::Downloaded(track, res));
        });
    }
    pub(super) fn downloaded(&mut self, tr: Track, res: Result<PathBuf, String>) {
        self.saving = false;
        let result = res.and_then(|file| {
            if let Err(e) = remember(&self.db.lock().unwrap(), &tr, &file) {
                let _ = fs::remove_file(file);
                return Err(e);
            }
            self.offline.insert(0, tr);
            Ok(())
        });
        match result {
            Ok(()) => self.set_toast(self.tr("Tersimpan di Offline", "Saved to Offline"), false),
            Err(e) => self.set_toast(e, true),
        }
    }
    pub(super) fn download_button(
        &self,
        compact: bool,
        t: Theme,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let saved = self
            .current_track()
            .is_some_and(|tr| self.offline.iter().any(|x| x.track_key == tr.track_key));
        let enabled = !saved
            && !self.saving
            && self.guide.audio.as_ref().is_some_and(|(tr, _)| {
                self.current_track()
                    .is_some_and(|x| x.track_key == tr.track_key)
            });
        div()
            .id("save-offline")
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py_1p5()
            .rounded_xl()
            .bg(if saved {
                t.accent_teal_soft
            } else {
                t.accent_rose_soft
            })
            .text_xs()
            .text_color(t.text)
            .when(enabled, |el| {
                el.cursor_pointer()
                    .hover(|s| s.bg(t.bg_card_hover))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.download(cx);
                        cx.notify()
                    }))
            })
            .when(!enabled && !saved, |el| el.opacity(0.5))
            .child(icon(
                if saved {
                    "icons/check-circle.svg"
                } else {
                    "icons/download.svg"
                },
                15.,
                if saved { t.accent_teal } else { t.accent_rose },
            ))
            .when(!compact, |el| {
                el.child(if saved {
                    "Offline"
                } else if self.saving {
                    "..."
                } else {
                    self.tr("Unduh", "Download")
                })
            })
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn delete_only_download_and_rollback_on_error() {
        let db = Connection::open_in_memory().unwrap();
        db.execute(
            "create table app_settings(key text primary key,value text)",
            [],
        )
        .unwrap();
        db::set_setting(&db, "offline_tracks", "previous").unwrap();
        let dir = tempfile::tempdir().unwrap();
        let file = dir.path().join("offline.audio");
        let other = dir.path().join("other.audio");
        fs::write(&file, b"data").unwrap();
        fs::write(&other, b"data").unwrap();
        assert!(remove_copy(&db, dir.path(), "test").is_err());
        assert_eq!(db::get_setting(&db, "offline_tracks"), "previous");
        remove_copy(&db, &file, "test").unwrap();
        assert!(!file.exists() && other.exists());
        assert_eq!(db::get_setting(&db, "offline_tracks"), "[]");
        remove_copy(&db, &file, "test").unwrap();
    }
    #[test]
    fn keeps_each_download_in_its_own_folder_after_restart() {
        let tmp = tempfile::tempdir().unwrap();
        let db_path = tmp.path().join("settings.sqlite");
        let conn = Connection::open(&db_path).unwrap();
        conn.execute(
            "create table app_settings(key text primary key,value text)",
            [],
        )
        .unwrap();
        assert_eq!(saved_path(&conn, "legacy"), path("legacy"));
        let mut track = Track {
            track_key: "a".into(),
            source: "youtube".into(),
            youtube_id: None,
            spotify_id: None,
            title: "One / Two?".into(),
            artist: "Test".into(),
            album: String::new(),
            duration_sec: 0,
            thumbnail: String::new(),
        };
        let src = tmp.path().join("audio.mp3");
        fs::write(&src, b"song").unwrap();
        let name = filename(&track, &src);
        assert_eq!(name, "Test - One _ Two_.mp3");
        let first = tmp.path().join("First folder").join(&name);
        save_file(&src, &first, false).unwrap();
        remember(&conn, &track, &first).unwrap();
        let next = tmp.path().join("Second folder");
        db::set_setting(&conn, "download_dir", next.to_str().unwrap()).unwrap();
        assert_eq!(saved_path(&conn, "legacy"), path("legacy"));
        track.track_key = "b".into();
        let second = save_file(&src, &directory(&conn).join(name), false).unwrap();
        remember(&conn, &track, &second).unwrap();
        drop(conn);
        let conn = Connection::open(&db_path).unwrap();
        assert_eq!(directory(&conn), next);
        assert_eq!(load(&conn).len(), 2);
        assert_eq!(saved_path(&conn, "a"), first);
        assert_eq!(saved_path(&conn, "b"), second);
        remove_copy(&conn, &first, "a").unwrap();
        assert!(!first.exists() && second.exists());
        assert_eq!(load(&conn).len(), 1);
    }
    #[test]
    fn name_collisions_never_replace_existing_files() {
        let tmp = tempfile::tempdir().unwrap();
        let src = tmp.path().join("input.mp3");
        let dest = tmp.path().join("song.mp3");
        fs::write(&src, b"new").unwrap();
        fs::write(&dest, b"keep").unwrap();
        assert!(save_file(&src, &dest, true).is_err());
        let saved = save_file(&src, &dest, false).unwrap();
        assert_eq!(saved, tmp.path().join("song (1).mp3"));
        assert_eq!(fs::read(saved).unwrap(), b"new");
        assert_eq!(fs::read(dest).unwrap(), b"keep");
    }
    #[test]
    fn durable_copy() {
        let dir = std::env::temp_dir().join(format!("mvt-test-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        let src = dir.join("source");
        let dest = dir.join("saved.audio");
        // A short mono 16-bit PCM file. Playback must not depend on a URL or extension.
        let mut wav = b"RIFF\x24\x01\0\0WAVEfmt \x10\0\0\0\x01\0\x01\0\x80\x3e\0\0\0\x7d\0\0\x02\0\x10\0data\0\x01\0\0".to_vec();
        wav.resize(44 + 256, 0);
        fs::write(&src, &wav).unwrap();
        copy(&src, &dest).unwrap();
        fs::remove_file(src).unwrap();
        assert_eq!(fs::read(&dest).unwrap(), wav);
        let stream = std::io::BufReader::new(fs::File::open(&dest).unwrap());
        let decoded = rodio::Decoder::new(stream).unwrap();
        assert_eq!(decoded.count(), 128);
        fs::remove_file(dest).unwrap();
        fs::remove_dir(dir).unwrap();
    }
}
