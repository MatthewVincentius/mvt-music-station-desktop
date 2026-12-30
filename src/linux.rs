use std::{
    fs::{self, File},
    io,
    os::unix::net::UnixDatagram,
    path::PathBuf,
    sync::{
        atomic::{AtomicBool, Ordering},
        OnceLock,
    },
};

pub static VISIBLE: AtomicBool = AtomicBool::new(true);
static ACTIVATE: OnceLock<UnixDatagram> = OnceLock::new();

fn runtime_dir() -> PathBuf {
    std::env::var_os("XDG_RUNTIME_DIR")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| crate::app::default_db_path().parent().unwrap().to_owned())
        .join("mvt-music-station")
}

pub fn claim() -> io::Result<Option<File>> {
    use std::os::unix::fs::DirBuilderExt;
    let root = runtime_dir();
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(&root)?;
    let path = root.join("activate.sock");
    let lock = File::options()
        .create(true)
        .read(true)
        .write(true)
        .truncate(false)
        .open(root.join("instance.lock"))?;
    match lock.try_lock() {
        Ok(()) => {
            if path.exists() {
                fs::remove_file(&path)?;
            }
            let socket = UnixDatagram::bind(path)?;
            socket.set_nonblocking(true)?;
            let _ = ACTIVATE.set(socket);
            Ok(Some(lock))
        }
        Err(std::fs::TryLockError::WouldBlock) => {
            let notify = UnixDatagram::unbound()?;
            notify.set_nonblocking(true)?;
            let _ = notify.send_to(b"open", path);
            Ok(None)
        }
        Err(std::fs::TryLockError::Error(err)) => Err(err),
    }
}

pub fn poll(cx: &mut gpui::App) {
    let Some(socket) = ACTIVATE.get() else { return };
    let mut message = [0; 8];
    if socket.recv(&mut message).ok() != Some(4) || &message[..4] != b"open" {
        return;
    }
    if let Some(handle) = cx.windows().first().copied() {
        let _ = handle.update(cx, |_, window, cx| {
            cx.activate(true);
            window.activate_window();
            window.refresh();
        });
    }
}

pub fn visible() -> bool {
    VISIBLE.load(Ordering::Relaxed)
}
