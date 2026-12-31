#![windows_subsystem = "windows"]

pub mod app;
pub mod assets;
pub mod audio;
pub mod backend;
pub mod images;
#[cfg(target_os = "linux")]
mod linux;
pub mod logger;
pub mod playback_policy;
#[cfg(windows)]
mod startup;
#[cfg(target_os = "linux")]
#[path = "linux_startup.rs"]
mod startup;
pub mod theme;
pub mod tray;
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
        .with_quit_mode(QuitMode::Explicit)
        .run(|cx: &mut App| {
            #[cfg(target_os = "linux")]
            {
                let player = cx.new(MvtApp::new);
                let keep_alive = player.clone();
                cx.on_window_closed(move |cx, _| {
                    let _ = &keep_alive;
                    linux::VISIBLE.store(false, std::sync::atomic::Ordering::Relaxed);
                    if !linux::tray_ready() {
                        cx.quit();
                    }
                })
                .detach();
                open_player(cx, player);
            }
            #[cfg(not(target_os = "linux"))]
            open_player(cx);
        });

    tray::shutdown();
    ytdlp::clear_runtime_cache();
    images::clear_thumb_cache();
    let _ = std::fs::remove_file(std::env::temp_dir().join("mvt-audio.log"));
}

fn open_player(cx: &mut App, #[cfg(target_os = "linux")] player: gpui::Entity<MvtApp>) {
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
            {
                player.update(cx, |_, cx| {
                    cx.observe_window_visibility(window, |_, visible, _, _| {
                        linux::VISIBLE
                            .store(visible.is_visible(), std::sync::atomic::Ordering::Relaxed);
                    })
                    .detach();
                });
                player
            }
            #[cfg(not(target_os = "linux"))]
            cx.new(MvtApp::new)
        },
    )
    .detach();
    cx.activate(true);
}
