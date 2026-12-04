//! OxideVault desktop app.
//!
//! Usage: `oxidevault [path/to/vault.kdbx]`
//!
//! @see docs/specs/vault-first-slice/vault-first-slice.md [DES-UI]

mod app;

use gpui::{App, AppContext, Bounds, WindowBounds, WindowOptions, px, size};

fn main() {
    let initial_path = std::env::args().nth(1).unwrap_or_default();

    gpui_platform::application().run(move |cx: &mut App| {
        gpui_component::init(cx);
        let bounds = Bounds::centered(None, size(px(1000.), px(680.)), cx);
        let options = WindowOptions { window_bounds: Some(WindowBounds::Windowed(bounds)), ..Default::default() };
        let opened = cx.open_window(options, |window, cx| {
            let view = cx.new(|cx| app::OxideVault::new(initial_path.clone(), window, cx));
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        });
        if let Err(err) = opened {
            eprintln!("OxideVault: couldn't open a window: {err}");
            cx.quit();
        }
        cx.activate(true);
    });
}
