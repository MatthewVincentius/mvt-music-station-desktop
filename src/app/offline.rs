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
pub fn load(conn: &Connection) -> Vec<Track> {
    let mut tracks: Vec<Track> =
        serde_json::from_str(&db::get_setting(conn, "offline_tracks")).unwrap_or_default();
    tracks.retain(|x| path(&x.track_key).is_file());
    tracks
}
fn copy(src: &Path, dest: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dest.parent().unwrap())?;
    let temp = dest.with_extension("part");
    let result = (|| {
        let bytes = fs::copy(src, &temp)?;
        if bytes == 0 || bytes != fs::metadata(src)?.len() {
            return Err(std::io::Error::other("Incomplete audio"));
        }
        fs::rename(&temp, dest)
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
}
fn remove_copy(conn: &Connection, file: &Path, remaining: &[Track]) -> Result<(), String> {
    let json = serde_json::to_string(remaining).map_err(|e| e.to_string())?;
    let tx = conn.unchecked_transaction().map_err(|e| e.to_string())?;
    db::set_setting(&tx, "offline_tracks", &json).map_err(|e| e.to_string())?;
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
        let file = path(key);
        let local = self
            .guide
            .audio
            .as_ref()
            .is_some_and(|(_, src)| src == &file);
        let mut remaining = self.offline.clone();
        remaining.retain(|x| x.track_key != key);
        let result = remove_copy(&self.db.lock().unwrap(), &file, &remaining);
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

    pub(super) fn download(&mut self) {
        let Some((track, src)) = self.guide.audio.clone() else {
            return;
        };
        if self.saving || self.offline.iter().any(|x| x.track_key == track.track_key) {
            return;
        }
        self.saving = true;
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            let result = copy(&src, &path(&track.track_key)).map_err(|e| e.to_string());
            let _ = tx.send(AppEvent::Downloaded(track, result));
        });
    }
    pub(super) fn downloaded(&mut self, tr: Track, res: Result<(), String>) {
        self.saving = false;
        let result = res.and_then(|_| {
            let mut list = self.offline.clone();
            list.insert(0, tr);
            let json = serde_json::to_string(&list).map_err(|e| e.to_string())?;
            db::set_setting(&self.db.lock().unwrap(), "offline_tracks", &json)
                .map_err(|e| e.to_string())?;
            self.offline = list;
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
                        this.download();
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
        assert!(remove_copy(&db, dir.path(), &[]).is_err());
        assert_eq!(db::get_setting(&db, "offline_tracks"), "previous");
        remove_copy(&db, &file, &[]).unwrap();
        assert!(!file.exists() && other.exists());
        assert_eq!(db::get_setting(&db, "offline_tracks"), "[]");
        remove_copy(&db, &file, &[]).unwrap();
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
