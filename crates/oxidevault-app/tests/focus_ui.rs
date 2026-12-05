//! Keyboard focus: shortcuts and menu actions need a focused element to dispatch from.
//! Kept in its own test binary because the preferences override is process-wide.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-6] [DES-TEST]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";

fn scratch_vault() -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vault.kdbx");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
    std::fs::copy(fixture, &path).expect("copy fixture");
    prefs::set_file_override(dir.path().join("prefs.conf"));
    (dir, path)
}

/// Open the app window on `path` and return the root view with a context to drive it.
fn open_app(path: PathBuf, cx: &mut TestAppContext) -> (Entity<OxideVault>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut app = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| OxideVault::new(Some(path), window, cx));
        app = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    (app.expect("root view"), cx)
}

fn unlock(app: &Entity<OxideVault>, password: &str, cx: &mut VisualTestContext) -> Option<Entity<Session>> {
    cx.simulate_input(password);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    app.read_with(cx, |app, _| app.session())
}

/// With nothing focused (as after closing the editor or a dialog), shortcuts must still reach
/// the shell.
#[gpui::test]
async fn shortcuts_work_when_nothing_is_focused(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");

    cx.update(gpui::Window::blur);
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-l");
    cx.run_until_parked();
    assert!(
        app.read_with(cx, |app, _| app.session()).is_none(),
        "cmd-l locked the vault"
    );
}
