#![windows_subsystem = "windows"]

use gpui::{
    div, img, prelude::*, px, relative, rgb, rgba, size, App, AppContext, Bounds, Context,
    IntoElement, ParentElement, QuitMode, Render, TitlebarOptions, Window, WindowBounds,
    WindowKind, WindowOptions,
};
use gpui_platform::application;
use std::fs::{self, File};
use std::io::{self, Cursor};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::Duration;
use zip::ZipArchive;

const APP_NAME: &str = "MVT Music Station";
const APP_VERSION: &str = "4.1.1";
const APP_DIR_NAME: &str = "MVTMusicStation";
const APP_EXE_NAME: &str = "mvt-music-station.exe";
const UNINSTALL_REG_KEY: &str =
    r"HKCU\Software\Microsoft\Windows\CurrentVersion\Uninstall\MVTMusicStation";

const PAYLOAD_ZIP: &[u8] = include_bytes!("../payload.zip");
const APP_ICON_PNG: &[u8] = include_bytes!("../../assets/mvt-icon.png");

enum SetupMsg {
    DefaultDir(PathBuf),
    FolderPicked(PathBuf),
    Progress { percent: f32, status: String },
    Done { app_exe: PathBuf },
    Error(String),
}

struct InstallerApp {
    tx: Sender<SetupMsg>,
    rx: Receiver<SetupMsg>,
    icon_path: PathBuf,
    install_dir: PathBuf,
    picking_folder: bool,
    installing: bool,
    percent: f32,
    status: String,
    error: Option<String>,
    done: bool,
    closing: bool,
}

impl InstallerApp {
    fn new(cx: &mut Context<Self>) -> Self {
        let (tx, rx) = mpsc::channel::<SetupMsg>();
        let icon_path = std::env::temp_dir().join("mvt-setup-icon.png");
        let _ = fs::write(&icon_path, APP_ICON_PNG);
        let install_dir = fast_default_install_root();
        let tx_reg = tx.clone();
        thread::spawn(move || {
            if let Some(existing) = query_installed_root() {
                let _ = tx_reg.send(SetupMsg::DefaultDir(existing));
            }
        });

        cx.spawn(async move |this, cx| loop {
            cx.background_executor()
                .timer(Duration::from_millis(60))
                .await;
            let keep_going = cx.update(|cx| {
                if let Some(entity) = this.upgrade() {
                    entity.update(cx, |app, cx| {
                        let mut dirty = false;
                        while let Ok(msg) = app.rx.try_recv() {
                            dirty = true;
                            match msg {
                                SetupMsg::DefaultDir(dir) => {
                                    if !app.installing && !app.done {
                                        app.install_dir = dir;
                                    }
                                }
                                SetupMsg::FolderPicked(dir) => {
                                    app.picking_folder = false;
                                    app.install_dir = dir;
                                    app.error = None;
                                    app.status = "Folder instalasi diperbarui.".to_string();
                                }
                                SetupMsg::Progress { percent, status } => {
                                    app.percent = percent.clamp(0.0, 100.0);
                                    app.status = status;
                                }
                                SetupMsg::Done { app_exe } => {
                                    app.installing = false;
                                    app.percent = 100.0;
                                    app.status =
                                        "Selesai! Membuka MVT Music Station...".to_string();
                                    app.done = true;
                                    let _ = Command::new(&app_exe)
                                        .current_dir(app_exe.parent().unwrap_or(Path::new(".")))
                                        .spawn();
                                    if !app.closing {
                                        app.closing = true;
                                        cx.spawn(async move |_, cx| {
                                            cx.background_executor()
                                                .timer(Duration::from_millis(900))
                                                .await;
                                            let _ = cx.update(|cx| cx.quit());
                                        })
                                        .detach();
                                    }
                                }
                                SetupMsg::Error(err) => {
                                    app.installing = false;
                                    app.status = "Instalasi gagal.".to_string();
                                    app.error = Some(err);
                                }
                            }
                        }
                        if dirty {
                            cx.notify();
                        }
                    });
                    true
                } else {
                    false
                }
            });
            if !keep_going {
                break;
            }
        })
        .detach();

        Self {
            tx,
            rx,
            icon_path,
            install_dir,
            picking_folder: false,
            installing: false,
            percent: 0.0,
            status: "Pilih folder instalasi lalu klik Install.".to_string(),
            error: None,
            done: false,
            closing: false,
        }
    }

    fn browse_folder(&mut self) {
        if self.installing || self.picking_folder {
            return;
        }
        self.picking_folder = true;
        let tx = self.tx.clone();
        let initial = self.install_dir.to_string_lossy().to_string();

        thread::spawn(move || {
            if let Some(chosen) = open_folder_dialog(&initial) {
                let mut target = PathBuf::from(chosen);
                // Jika user memilih root drive/folder umum, rapikan ke subfolder MVTMusicStation
                let name = target
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("")
                    .to_ascii_lowercase();
                if !name.contains("mvt") {
                    target = target.join(APP_DIR_NAME);
                }
                let _ = tx.send(SetupMsg::FolderPicked(target));
            } else {
                let _ = tx.send(SetupMsg::FolderPicked(PathBuf::from(initial)));
            }
        });
    }

    fn start_install(&mut self) {
        if self.installing || self.done {
            return;
        }
        self.installing = true;
        self.error = None;
        self.percent = 4.0;
        self.status = "Menyiapkan instalasi...".to_string();
        let tx = self.tx.clone();
        let root = self.install_dir.clone();

        thread::spawn(move || {
            log_setup(&format!("Install thread started -> {}", root.display()));
            if let Err(err) = run_install(&tx, &root) {
                log_setup(&format!("Install error: {}", err));
                let _ = tx.send(SetupMsg::Error(err));
            } else {
                log_setup("Install finished OK");
            }
        });
    }
}

impl Render for InstallerApp {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let bar_ratio = (self.percent.clamp(0.0, 100.0) / 100.0).max(if self.installing { 0.02 } else { 0.0 });
        let pct_label = format!("{}%", self.percent.round() as i32);
        let dir_text = self.install_dir.to_string_lossy().to_string();

        div()
            .size_full()
            .overflow_hidden()
            .bg(rgb(0x090b10))
            .border_1()
            .border_color(rgb(0x252038))
            .flex()
            .flex_col()
            .justify_between()
            .p_6()
            .gap_4()
            // Header
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_4()
                    .child(
                        img(self.icon_path.clone())
                            .w(px(56.0))
                            .h(px(56.0))
                            .rounded_xl(),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xl()
                                    .font_weight(gpui::FontWeight::BOLD)
                                    .text_color(rgb(0xf4f4f5))
                                    .child(APP_NAME),
                            )
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xa1a1aa))
                                    .child(format!("Setup Native GPUI • v{}", APP_VERSION)),
                            ),
                    ),
            )
            // Tengah: Pilihan folder & progress bar
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_4()
                    // Kotak folder instalasi
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1p5()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(rgb(0xa1a1aa))
                                    .child("Lokasi Instalasi"),
                            )
                            .child(
                                div()
                                    .flex()
                                    .items_center()
                                    .gap_2()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .px_3()
                                            .py_2()
                                            .rounded_xl()
                                            .bg(rgb(0x141821))
                                            .border_1()
                                            .border_color(rgb(0x252038))
                                            .text_xs()
                                            .text_color(rgb(0xf4f4f5))
                                            .truncate()
                                            .child(dir_text),
                                    )
                                    .child(
                                        div()
                                            .id("btn-browse")
                                            .flex_shrink_0()
                                            .cursor_pointer()
                                            .px_3p5()
                                            .py_2()
                                            .rounded_xl()
                                            .bg(if self.installing {
                                                rgb(0x1f2430)
                                            } else {
                                                rgb(0x252038)
                                            })
                                            .border_1()
                                            .border_color(rgb(0x3f3f46))
                                            .text_xs()
                                            .text_color(if self.installing {
                                                rgb(0x71717a)
                                            } else {
                                                rgb(0xf4f4f5)
                                            })
                                            .hover(|s| s.bg(rgb(0x3f3f46)))
                                            .on_click(cx.listener(|this, _, _, cx| {
                                                this.browse_folder();
                                                cx.notify();
                                            }))
                                            .child(if self.picking_folder {
                                                "Membuka..."
                                            } else {
                                                "Ubah Folder"
                                            }),
                                    ),
                            ),
                    )
                    // Status + Progress bar
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_2()
                            .child(
                                div()
                                    .w_full()
                                    .flex()
                                    .items_center()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w(px(0.0))
                                            .overflow_hidden()
                                            .truncate()
                                            .text_xs()
                                            .text_color(if self.error.is_some() {
                                                rgb(0xfb7185)
                                            } else {
                                                rgb(0xe4e4e7)
                                            })
                                            .child(self.status.clone()),
                                    )
                                    .child(
                                        div()
                                            .flex_shrink_0()
                                            .text_xs()
                                            .text_color(rgb(0x30c0e0))
                                            .child(pct_label),
                                    ),
                            )
                            .child(
                                div()
                                    .w_full()
                                    .h(px(8.0))
                                    .rounded_full()
                                    .bg(rgb(0x252038))
                                    .overflow_hidden()
                                    .child(
                                        div()
                                            .h_full()
                                            .w(relative(if self.installing || self.done {
                                                bar_ratio
                                            } else {
                                                0.0
                                            }))
                                            .rounded_full()
                                            .bg(if self.error.is_some() {
                                                rgb(0x9040c0)
                                            } else if self.done {
                                                rgb(0x30c0e0)
                                            } else {
                                                rgb(0xf03098)
                                            }),
                                    ),
                            )
                            .when_some(self.error.clone(), |el, err| {
                                el.child(
                                    div()
                                        .p_2p5()
                                        .rounded_lg()
                                        .bg(rgba(0x4c0519cc))
                                        .border_1()
                                        .border_color(rgb(0xf03098))
                                        .text_xs()
                                        .text_color(rgb(0xfecdd3))
                                        .child(err),
                                )
                            }),
                    ),
            )
            // Footer tombol aksi
            .child(
                div()
                    .w_full()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(
                        div()
                            .flex_1()
                            .min_w(px(0.0))
                            .text_xs()
                            .text_color(rgb(0x71717a))
                            .child("Tanpa izin Admin • Shortcut Desktop & Start Menu otomatis"),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .flex()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .id("btn-cancel")
                                    .cursor_pointer()
                                    .px_4()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(rgb(0x161229))
                                    .border_1()
                                    .border_color(rgb(0x252038))
                                    .text_xs()
                                    .text_color(rgb(0xa1a1aa))
                                    .hover(|s| s.bg(rgb(0x252038)).text_color(rgb(0xf4f4f5)))
                                    .on_click(cx.listener(|_, _, _, cx| {
                                        cx.quit();
                                    }))
                                    .child("Batal"),
                            )
                            .child(
                                div()
                                    .id("btn-install")
                                    .cursor_pointer()
                                    .px_5()
                                    .py_2()
                                    .rounded_xl()
                                    .bg(if self.installing {
                                        rgb(0x9040c0)
                                    } else if self.done {
                                        rgb(0x30c0e0)
                                    } else {
                                        rgb(0xf03098)
                                    })
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(rgb(0xffffff))
                                    .hover(|s| s.bg(rgb(0x9040c0)))
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        this.start_install();
                                        cx.notify();
                                    }))
                                    .child(if self.installing {
                                        "Menginstal..."
                                    } else if self.done {
                                        "Selesai"
                                    } else if self.error.is_some() {
                                        "Coba Lagi"
                                    } else {
                                        "Install"
                                    }),
                            ),
                    ),
            )
    }
}

fn fast_default_install_root() -> PathBuf {
    let drive = Path::new("D:\\");
    if drive.is_dir() {
        return drive.join(APP_DIR_NAME);
    }
    if let Ok(local) = std::env::var("LOCALAPPDATA") {
        return PathBuf::from(local).join(APP_DIR_NAME);
    }
    PathBuf::from(format!(r"C:\{}", APP_DIR_NAME))
}

fn query_installed_root() -> Option<PathBuf> {
    let mut cmd = Command::new("reg");
    cmd.args(["query", UNINSTALL_REG_KEY, "/v", "InstallLocation"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    if let Ok(out) = cmd.output() {
        if out.status.success() {
            let text = String::from_utf8_lossy(&out.stdout);
            for line in text.lines() {
                if let Some(idx) = line.find("REG_SZ") {
                    let val = line[idx + 6..].trim();
                    if !val.is_empty() {
                        return Some(PathBuf::from(val));
                    }
                }
            }
        }
    }
    None
}

fn default_install_root() -> PathBuf {
    query_installed_root().unwrap_or_else(fast_default_install_root)
}

fn open_folder_dialog(initial: &str) -> Option<String> {
    let esc = initial.replace('\'', "''");
    let script = format!(
        "Add-Type -AssemblyName System.Windows.Forms; \
         $d = New-Object System.Windows.Forms.FolderBrowserDialog; \
         $d.Description = 'Pilih folder instalasi MVT Music Station'; \
         $d.ShowNewFolderButton = $true; \
         if (Test-Path '{init}') {{ $d.SelectedPath = '{init}' }}; \
         if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) {{ \
             Write-Output $d.SelectedPath \
         }}",
        init = esc
    );
    let mut cmd = Command::new("powershell");
    cmd.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x08000000);
    }
    let out = cmd.output().ok()?;
    let s = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if s.is_empty() {
        None
    } else {
        Some(s)
    }
}

fn run_install(tx: &Sender<SetupMsg>, root: &Path) -> Result<(), String> {
    let version_dir = root.join(format!("app-{}", APP_VERSION));

    let _ = tx.send(SetupMsg::Progress {
        percent: 8.0,
        status: "Menutup proses MVT Music Station yang aktif...".to_string(),
    });
    let mut kill = Command::new("taskkill");
    kill.args(["/F", "/IM", APP_EXE_NAME, "/T"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        kill.creation_flags(0x08000000);
    }
    let _ = kill.status();
    thread::sleep(Duration::from_millis(350));

    let _ = tx.send(SetupMsg::Progress {
        percent: 12.0,
        status: "Menyiapkan folder aplikasi...".to_string(),
    });

    if version_dir.exists() {
        let _ = fs::remove_dir_all(&version_dir);
    }
    fs::create_dir_all(&version_dir)
        .map_err(|e| format!("Gagal membuat folder install: {}", e))?;

    let cursor = Cursor::new(PAYLOAD_ZIP);
    let mut archive =
        ZipArchive::new(cursor).map_err(|e| format!("Payload ZIP rusak: {}", e))?;
    let total = archive.len().max(1);

    for i in 0..total {
        let mut entry = archive
            .by_index(i)
            .map_err(|e| format!("Gagal membaca file dalam ZIP: {}", e))?;
        let Some(rel_path) = entry.enclosed_name().map(|p| p.to_path_buf()) else {
            continue;
        };
        let out_path = version_dir.join(&rel_path);

        if entry.is_dir() {
            fs::create_dir_all(&out_path)
                .map_err(|e| format!("Gagal membuat subfolder: {}", e))?;
        } else {
            if let Some(parent) = out_path.parent() {
                fs::create_dir_all(parent)
                    .map_err(|e| format!("Gagal membuat folder tujuan: {}", e))?;
            }
            let mut out_file = File::create(&out_path)
                .map_err(|e| format!("Gagal menulis {}: {}", out_path.display(), e))?;
            io::copy(&mut entry, &mut out_file)
                .map_err(|e| format!("Gagal mengekstrak {}: {}", out_path.display(), e))?;
        }

        let pct = 14.0 + ((i + 1) as f32 / total as f32) * 68.0;
        let _ = tx.send(SetupMsg::Progress {
            percent: pct,
            status: format!("Mengekstrak file ({}/{})...", i + 1, total),
        });
    }

    let app_exe = version_dir.join(APP_EXE_NAME);
    if !app_exe.exists() {
        return Err(format!("{} tidak ditemukan di dalam payload.", APP_EXE_NAME));
    }

    let _ = tx.send(SetupMsg::Progress {
        percent: 86.0,
        status: "Membuat uninstaller...".to_string(),
    });
    let uninstaller_exe = root.join("MVT-Music-Station-Uninstaller.exe");
    if let Ok(cur_exe) = std::env::current_exe() {
        if cur_exe != uninstaller_exe {
            let _ = fs::copy(&cur_exe, &uninstaller_exe);
        }
    }

    let _ = tx.send(SetupMsg::Progress {
        percent: 93.0,
        status: "Membuat shortcut Desktop & Start Menu...".to_string(),
    });
    let icon_path = version_dir.join("assets").join("icon.ico");
    #[cfg(windows)]
    update_startup(root, Some(&app_exe));
    create_shortcuts(&app_exe, &version_dir, &icon_path);
    register_uninstaller(&uninstaller_exe, &icon_path, root);

    let _ = tx.send(SetupMsg::Done { app_exe });
    Ok(())
}

// Each update installs into a new app-<version> directory.
#[cfg(windows)]
fn update_startup(root: &Path, target: Option<&Path>) {
    use winreg::{enums::*, RegKey};
    let Ok(key) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(
        r"Software\Microsoft\Windows\CurrentVersion\Run",
        KEY_QUERY_VALUE | KEY_SET_VALUE,
    ) else {
        return;
    };
    let Ok(command) = key.get_value::<String, _>(APP_NAME) else {
        return;
    };
    let old = Path::new(command.trim_matches('"'));
    if old.file_name() != Some(APP_EXE_NAME.as_ref())
        || old.parent().and_then(Path::parent) != Some(root)
    {
        return;
    }
    if let Some(exe) = target {
        let _ = key.set_value(APP_NAME, &format!("\"{}\"", exe.display()));
    } else {
        let _ = key.delete_value(APP_NAME);
    }
}

fn create_shortcuts(target_exe: &Path, work_dir: &Path, icon_path: &Path) {
    let icon = if icon_path.exists() {
        icon_path.to_string_lossy().to_string()
    } else {
        target_exe.to_string_lossy().to_string()
    };
    let esc = |s: &str| s.replace('\'', "''");
    let script = format!(
        "$ws = New-Object -ComObject WScript.Shell; \
         $desktop = [Environment]::GetFolderPath('Desktop'); \
         $programs = [Environment]::GetFolderPath('Programs'); \
         foreach ($dir in @($desktop, $programs)) {{ \
           $lnk = $ws.CreateShortcut((Join-Path $dir '{name}.lnk')); \
           $lnk.TargetPath = '{target}'; \
           $lnk.WorkingDirectory = '{workdir}'; \
           $lnk.IconLocation = '{icon}'; \
           $lnk.Save(); \
         }}",
        name = esc(APP_NAME),
        target = esc(&target_exe.to_string_lossy()),
        workdir = esc(&work_dir.to_string_lossy()),
        icon = esc(&icon),
    );
    let mut ps = Command::new("powershell");
    ps.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        ps.creation_flags(0x08000000);
    }
    let _ = ps.status();
}

fn register_uninstaller(uninstaller_exe: &Path, icon_path: &Path, root: &Path) {
    let uninstall_cmd = format!("\"{}\" --uninstall", uninstaller_exe.to_string_lossy());
    let pairs = [
        ("DisplayName", APP_NAME.to_string()),
        ("DisplayVersion", APP_VERSION.to_string()),
        ("Publisher", APP_NAME.to_string()),
        ("InstallLocation", root.to_string_lossy().to_string()),
        ("DisplayIcon", icon_path.to_string_lossy().to_string()),
        ("UninstallString", uninstall_cmd),
        ("NoModify", "1".to_string()),
        ("NoRepair", "1".to_string()),
    ];
    for (name, val) in pairs {
        let mut reg = Command::new("reg");
        reg.args([
            "add",
            UNINSTALL_REG_KEY,
            "/v",
            name,
            "/t",
            if name == "NoModify" || name == "NoRepair" {
                "REG_DWORD"
            } else {
                "REG_SZ"
            },
            "/d",
            &val,
            "/f",
        ]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            reg.creation_flags(0x08000000);
        }
        let _ = reg.status();
    }
}

fn is_uninstall_invocation() -> bool {
    if std::env::args().any(|a| {
        let l = a.to_ascii_lowercase();
        l == "--uninstall" || l == "/uninstall" || l == "-uninstall" || l == "uninstall"
    }) {
        return true;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(name) = exe.file_name().and_then(|n| n.to_str()) {
            if name.to_ascii_lowercase().contains("uninstall") {
                return true;
            }
        }
    }
    false
}

fn run_uninstall() {
    log_setup("=== Starting MVT Music Station Uninstall ===");
    // Prioritaskan folder lokasi uninstaller jika dijalankan langsung dari folder instalasi,
    // selain itu baca registry InstallLocation.
    let mut root = default_install_root();
    if let Ok(exe) = std::env::current_exe() {
        if let Some(parent) = exe.parent() {
            let name = exe
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("")
                .to_ascii_lowercase();
            if name.contains("uninstall") {
                root = parent.to_path_buf();
            }
        }
    }
    log_setup(&format!("Uninstalling from: {}", root.display()));

    let mut kill = Command::new("taskkill");
    kill.args(["/F", "/IM", APP_EXE_NAME, "/T"]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        kill.creation_flags(0x08000000);
    }
    let _ = kill.status();
    thread::sleep(Duration::from_millis(300));

    let _ = Command::new("reg")
        .args(["delete", UNINSTALL_REG_KEY, "/f"])
        .status();

    #[cfg(windows)]
    update_startup(&root, None);
    let esc_name = APP_NAME.replace('\'', "''");
    let script = format!(
        "$desktop = [Environment]::GetFolderPath('Desktop'); \
         $programs = [Environment]::GetFolderPath('Programs'); \
         Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $desktop '{name}.lnk'); \
         Remove-Item -Force -ErrorAction SilentlyContinue (Join-Path $programs '{name}.lnk');",
        name = esc_name
    );
    let mut ps = Command::new("powershell");
    ps.args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", &script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        ps.creation_flags(0x08000000);
    }
    let _ = ps.status();

    let is_safe_root = root
        .file_name()
        .and_then(|n| n.to_str())
        .map(|n| n.to_ascii_lowercase().contains("mvt"))
        .unwrap_or(false)
        || root.join(format!("app-{}", APP_VERSION)).exists()
        || root.join("MVT-Music-Station-Uninstaller.exe").exists();

    if is_safe_root {
        let root_str = root.to_string_lossy().to_string();
        let cmd = format!(
            "cd /d \"%TEMP%\" && ping 127.0.0.1 -n 3 >nul && rmdir /s /q \"{}\"",
            root_str
        );
        let mut cleanup = Command::new("cmd");
        cleanup.args(["/C", &cmd]);
        #[cfg(target_os = "windows")]
        {
            use std::os::windows::process::CommandExt;
            cleanup.creation_flags(0x08000000);
        }
        let _ = cleanup.spawn();
    }

    let msg_script = "Add-Type -AssemblyName System.Windows.Forms; \
         [System.Windows.Forms.MessageBox]::Show(\
         'MVT Music Station berhasil dihapus dari komputer Anda.', \
         'Uninstall Selesai', \
         [System.Windows.Forms.MessageBoxButtons]::OK, \
         [System.Windows.Forms.MessageBoxIcon]::Information) | Out-Null;";
    let mut msg = Command::new("powershell");
    msg.args(["-NoProfile", "-STA", "-WindowStyle", "Hidden", "-Command", msg_script]);
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        msg.creation_flags(0x08000000);
    }
    let _ = msg.status();
}

fn log_setup(msg: &str) {
    if let Ok(tmp) = std::env::var("TEMP") {
        let path = PathBuf::from(tmp).join("mvt-setup.log");
        let _ = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
            .and_then(|mut f| {
                use std::io::Write;
                writeln!(f, "{}", msg)
            });
    }
}

fn main() {
    if is_uninstall_invocation() {
        run_uninstall();
        return;
    }

    log_setup("=== Starting MVT Music Station Setup v4.1.1 ===");

    application()
        .with_quit_mode(QuitMode::LastWindowClosed)
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(580.0), px(390.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    kind: WindowKind::Normal,
                    titlebar: Some(TitlebarOptions {
                        title: Some("MVT Music Station Setup".into()),
                        ..Default::default()
                    }),
                    is_movable: true,
                    is_resizable: false,
                    ..Default::default()
                },
                |_, cx| cx.new(InstallerApp::new),
            )
            .detach();
            cx.activate(true);
            log_setup("open_window task detached");
        });
}
