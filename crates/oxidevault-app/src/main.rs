//! OxideVault desktop app.
//!
//! Usage: `oxidevault [path/to/vault.kdbx]`
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [DES-UI]

#![cfg_attr(not(test), deny(clippy::expect_used, clippy::panic))]
#![cfg_attr(all(target_os = "windows", not(test)), windows_subsystem = "windows")]

use std::path::PathBuf;

use gpui::{App, AppContext as _, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size};
use oxidevault_app::{actions, app::OxideVault, theme};

fn main() {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);
    #[cfg(target_os = "macos")]
    let initial_path = initial_path.or_else(dev_vault);

    gpui_platform::application()
        .with_assets(oxidevault_app::icons::Assets)
        .run(move |cx: &mut App| {
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            const APP_ID: &str = "dev.oxidevault.app";
            #[cfg(any(target_os = "linux", target_os = "windows"))]
            cx.set_app_identity(APP_ID, "OxideVault");
            gpui_component::init(cx);
            actions::init(cx);
            let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
                titlebar: Some(TitlebarOptions {
                    title: Some("OxideVault".into()),
                    ..Default::default()
                }),
                #[cfg(target_os = "linux")]
                app_id: Some(APP_ID.into()),
                ..Default::default()
            };
            let opened = cx.open_window(options, |window, cx| {
                theme::init(window, cx);
                let view = cx.new(|cx| OxideVault::new(initial_path.clone(), window, cx));
                cx.new(|cx| gpui_component::Root::new(view, window, cx))
            });
            if let Err(err) = opened {
                #[allow(
                    clippy::print_stderr,
                    reason = "Window creation failed, so the UI cannot report the error"
                )]
                {
                    eprintln!("OxideVault: couldn't open a window: {err}");
                }
                cx.quit();
            }
            cx.activate(true);
        });
}

#[cfg(target_os = "macos")]
fn dev_vault() -> Option<PathBuf> {
    use std::ffi::OsString;
    use std::os::unix::ffi::OsStringExt as _;

    let executable = std::env::current_exe().ok()?;
    let marker = executable.parent()?.join("../Resources/demo-path");
    let demo = std::fs::read(marker).ok()?;
    let path = std::env::var_os("OV_VAULT")
        .filter(|path| !path.is_empty())
        .unwrap_or_else(|| OsString::from_vec(demo));
    let path = PathBuf::from(path);
    path.is_file().then_some(path)
}
