#![windows_subsystem = "windows"]

pub mod app;
pub mod assets;
pub mod audio;
pub mod backend;
pub mod images;
pub mod logger;
pub mod theme;
pub mod tray;
#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod startup;
pub mod ytdlp;

pub use backend::models;

use app::MvtApp;
use assets::AppAssets;
use gpui::{px, size, App, AppContext, Bounds, QuitMode, WindowBounds, WindowOptions};
use gpui_platform::application;

fn main() {
    logger::install_panic_hook();
    #[cfg(windows)]
    let Some(_instance) = tray::claim_instance() else {
        return;
    };
    #[cfg(target_os = "linux")]
    let _instance = match linux::claim() {
        Ok(None) => return,
        Ok(guard) => guard,
        Err(err) => {
            logger::log_info("APP", &format!("Linux single instance unavailable: {err}"));
            None
        }
    };
    logger::log_info("APP", "MVT Music Station started");
    application()
        .with_assets(AppAssets)
        .with_quit_mode(if cfg!(target_os = "linux") { QuitMode::LastWindowClosed } else { QuitMode::Explicit })
        .run(|cx: &mut App| {
            let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
            cx.open_window(
                WindowOptions {
                    window_bounds: Some(WindowBounds::Windowed(bounds)),
                    titlebar: Some(gpui::TitlebarOptions {
                        title: Some("MVT Music Station".into()),
                        appears_transparent: true,
                        ..Default::default()
                    }),
                    window_background: gpui::WindowBackgroundAppearance::Opaque,
                    ..Default::default()
                },
                |window, cx| {
                    window.on_window_should_close(cx, |_window, _cx| {
                        if tray::should_allow_exit() {
                            true
                        } else {
                            tray::hide_main_window();
                            false
                        }
                    });
                    #[cfg(target_os = "linux")]
                    return cx.new(|cx| {
                        cx.observe_window_visibility(window, |_, visible, _, _| {
                            linux::VISIBLE.store(visible.is_visible(), std::sync::atomic::Ordering::Relaxed);
                        }).detach();
                        MvtApp::new(cx)
                    });
                    #[cfg(not(target_os = "linux"))]
                    cx.new(MvtApp::new)
                },
            )
            .detach();
            cx.activate(true);
        });

    tray::shutdown();
    ytdlp::clear_runtime_cache();
    images::clear_thumb_cache();
    let _ = std::fs::remove_file(std::env::temp_dir().join("mvt-audio.log"));
}
