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

pub fn poll(cx: &mut gpui::App, player: &gpui::Entity<crate::MvtApp>) {
    let mut message = [0; 8];
    let open = RESTORE.swap(false, Ordering::Relaxed)
        || (ACTIVATE.get().and_then(|s| s.recv(&mut message).ok()) == Some(4)
            && &message[..4] == b"open");
    if cx.windows().is_empty() {
        if open || !tray_ready() {
            VISIBLE.store(true, Ordering::Relaxed);
            crate::open_player(cx, player.clone());
        }
        return;
    }
    if !open {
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

static RESTORE: AtomicBool = AtomicBool::new(false);
static READY: AtomicBool = AtomicBool::new(false);
type Callback = std::sync::Arc<dyn Fn() + Send + Sync>;
struct Tray(Callback, Callback, Callback);

pub fn tray_ready() -> bool {
    READY.load(Ordering::Acquire)
}

impl ksni::Tray for Tray {
    fn id(&self) -> String {
        "mvt-music-station".into()
    }
    fn title(&self) -> String {
        "MVT Music Station".into()
    }
    fn icon_name(&self) -> String {
        self.id()
    }
    fn activate(&mut self, _: i32, _: i32, _: Option<String>) {
        RESTORE.store(true, Ordering::Relaxed);
    }
    fn tray_available(&self) {
        READY.store(true, Ordering::Release);
    }
    fn tray_unavailable(&self, _: ksni::Error) -> bool {
        READY.store(false, Ordering::Release);
        true
    }
    fn menu(&self) -> Vec<ksni::MenuItem<Self>> {
        use ksni::menu::StandardItem;
        vec![
            StandardItem {
                label: "MVT Music Station".into(),
                activate: Box::new(|_, _| RESTORE.store(true, Ordering::Relaxed)),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Play / Pause".into(),
                activate: Box::new(|s: &mut Self, _| (s.0)()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Next".into(),
                activate: Box::new(|s: &mut Self, _| (s.1)()),
                ..Default::default()
            }
            .into(),
            StandardItem {
                label: "Quit".into(),
                activate: Box::new(|s: &mut Self, _| (s.2)()),
                ..Default::default()
            }
            .into(),
        ]
    }
}

pub fn init_tray(toggle: Callback, next: Callback, quit: Callback) {
    use ksni::blocking::TrayMethods;
    static HANDLE: OnceLock<ksni::blocking::Handle<Tray>> = OnceLock::new();
    std::thread::spawn(move || {
        if let Ok(handle) = Tray(toggle, next, quit).spawn() {
            let _ = HANDLE.set(handle);
            READY.store(true, Ordering::Release);
        }
    });
}
