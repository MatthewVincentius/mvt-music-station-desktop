use sha1::{Digest, Sha1};
use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::thread;

pub fn get_thumb_cache_dir() -> PathBuf {
    let dir = std::env::temp_dir().join("mvt-gpui-thumbs");
    let _ = std::fs::create_dir_all(&dir);
    dir
}

/// Menghapus seluruh cache thumbnail runtime di %TEMP%\mvt-gpui-thumbs.
pub fn clear_thumb_cache() {
    let dir = std::env::temp_dir().join("mvt-gpui-thumbs");
    if !dir.exists() {
        return;
    }
    if std::fs::remove_dir_all(&dir).is_err() {
        if let Ok(entries) = std::fs::read_dir(&dir) {
            for entry in entries.flatten() {
                let path = entry.path();
                if path.is_dir() {
                    let _ = std::fs::remove_dir_all(&path);
                } else {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
    }
}

pub fn thumb_path_for(url: &str) -> PathBuf {
    let mut hasher = Sha1::new();
    hasher.update(url.as_bytes());
    let hex = format!("{:x}", hasher.finalize());
    let ext = if url.contains(".png") {
        "png"
    } else if url.contains(".webp") {
        "webp"
    } else {
        "jpg"
    };
    get_thumb_cache_dir().join(format!("{}.{}", hex, ext))
}

#[derive(Clone, Default)]
pub struct ThumbLoader {
    in_flight: Arc<Mutex<HashSet<String>>>,
}

impl ThumbLoader {
    /// Mengembalikan path lokal jika thumbnail sudah ada di cache disk.
    /// Jika belum, mengunduh secara asinkron di background thread lalu memanggil callback.
    pub fn get_or_fetch(&self, url: &str, on_done: Arc<dyn Fn() + Send + Sync>) -> Option<PathBuf> {
        if url.is_empty() {
            return None;
        }
        let path = thumb_path_for(url);
        if path.exists() {
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.len() > 256 {
                    return Some(path);
                }
            }
        }

        let mut set = self.in_flight.lock().unwrap();
        if set.contains(url) {
            return None;
        }
        set.insert(url.to_string());
        drop(set);

        let url_owned = url.to_string();
        let in_flight = self.in_flight.clone();
        thread::spawn(move || {
            let client = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .build();
            if let Ok(c) = client {
                if let Ok(resp) = c.get(&url_owned).send() {
                    if let Ok(bytes) = resp.bytes() {
                        if bytes.len() > 256 {
                            let tmp = path.with_extension("tmp");
                            if std::fs::write(&tmp, &bytes).is_ok() {
                                let _ = std::fs::rename(&tmp, &path);
                            }
                        }
                    }
                }
            }
            in_flight.lock().unwrap().remove(&url_owned);
            on_done();
        });
        None
    }
}
