use reqwest::blocking::Client;
use sha1::{Digest, Sha1};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, OnceLock};
use std::thread;

fn shared_http_client() -> Option<&'static Client> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    CLIENT
        .get_or_init(|| {
            Client::builder()
                .timeout(std::time::Duration::from_secs(10))
                .pool_max_idle_per_host(4)
                .build()
                .ok()
        })
        .as_ref()
}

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
    resolved: Arc<Mutex<HashMap<String, PathBuf>>>,
}

impl ThumbLoader {
    /// Mengembalikan path lokal jika thumbnail sudah ada di cache memori/disk.
    /// Jika belum, mengunduh secara asinkron dengan shared HTTP client lalu memanggil callback.
    pub fn get_or_fetch(&self, url: &str, on_done: Arc<dyn Fn() + Send + Sync>) -> Option<PathBuf> {
        if url.is_empty() {
            return None;
        }
        // Cek cache memori terlebih dahulu agar render loop tidak melakukan SHA1 & fs::metadata berulang
        if let Ok(map) = self.resolved.lock() {
            if let Some(p) = map.get(url) {
                return Some(p.clone());
            }
        }

        let path = thumb_path_for(url);
        if path.exists() {
            if let Ok(meta) = std::fs::metadata(&path) {
                if meta.len() > 256 {
                    if let Ok(mut map) = self.resolved.lock() {
                        if map.len() > 96 {
                            map.clear();
                        }
                        map.insert(url.to_string(), path.clone());
                    }
                    return Some(path);
                }
            }
        }

        if !crate::app::UI_VISIBLE.load(std::sync::atomic::Ordering::Relaxed) {return None}
        let mut set = self.in_flight.lock().unwrap();
        if set.len() >= 4 || set.contains(url) {
            return None;
        }
        set.insert(url.to_string());
        drop(set);

        let url_owned = url.to_string();
        let in_flight = self.in_flight.clone();
        let resolved = self.resolved.clone();
        thread::spawn(move || {
            if let Some(c) = shared_http_client() {
                if let Ok(resp) = c.get(&url_owned).send() {
                    if let Ok(bytes) = resp.bytes() {
                        if bytes.len() > 256 {
                            let tmp = path.with_extension("tmp");
                            if std::fs::write(&tmp, &bytes).is_ok() {
                                if std::fs::rename(&tmp, &path).is_ok() {
                                    if let Ok(mut map) = resolved.lock() {
                                        if map.len() > 96 {
                                            map.clear();
                                        }
                                        map.insert(url_owned.clone(), path);
                                    }
                                }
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

    /// Mengunduh thumbnail tersembunyi (di dalam "Show more") ke disk saja di 1 thread latar
    /// tanpa decode ke RAM/GPU dan tanpa memicu re-render, agar klik "Show more" terasa instan.
    pub fn prefetch_to_disk(&self, urls: Vec<String>) {
        let pending: Vec<String> = urls
            .into_iter()
            .filter(|u| !u.is_empty())
            .filter(|u| {
                let path = thumb_path_for(u);
                if path.exists() {
                    if let Ok(meta) = std::fs::metadata(&path) {
                        if meta.len() > 256 {
                            return false;
                        }
                    }
                }
                true
            })
            .collect();
        if pending.is_empty() {
            return;
        }
        let in_flight = self.in_flight.clone();
        thread::spawn(move || {
            let Some(c) = shared_http_client() else {
                return;
            };
            for url in pending {
                if !crate::app::UI_VISIBLE.load(std::sync::atomic::Ordering::Relaxed){ break; }
                {
                    let mut set = in_flight.lock().unwrap();
                    if set.contains(&url) {
                        continue;
                    }
                    set.insert(url.clone());
                }
                let path = thumb_path_for(&url);
                if let Ok(resp) = c.get(&url).send() {
                    if let Ok(bytes) = resp.bytes() {
                        if bytes.len() > 256 {
                            let tmp = path.with_extension("tmp");
                            if std::fs::write(&tmp, &bytes).is_ok() {
                                let _ = std::fs::rename(&tmp, &path);
                            }
                        }
                    }
                }
                in_flight.lock().unwrap().remove(&url);
            }
        });
    }
}
