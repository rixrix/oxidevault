//! OxideVault desktop app.
//!
//! Usage: `oxidevault [path/to/vault.kdbx]`
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [DES-UI]

#![cfg_attr(not(test), deny(clippy::expect_used, clippy::panic))]

use std::path::PathBuf;

use gpui::{App, AppContext as _, Bounds, WindowBounds, WindowOptions, px, size};
use oxidevault_app::{actions, app::OxideVault, theme};

fn main() {
    let initial_path = std::env::args_os().nth(1).map(PathBuf::from);

    gpui_platform::application()
        .with_assets(oxidevault_app::icons::Assets)
        .run(move |cx: &mut App| {
            gpui_component::init(cx);
            actions::init(cx);
            let bounds = Bounds::centered(None, size(px(1120.), px(720.)), cx);
            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(bounds)),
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
