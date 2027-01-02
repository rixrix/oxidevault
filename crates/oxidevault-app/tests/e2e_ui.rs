//! Headless UI tests: the real views in a GPUI test window, driven by simulated input.
//!
//! @see docs/specs/200-desktop-shell/spec.md [FR-1]
//! @see docs/specs/200-desktop-shell/design.md [DES-OVR]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, EntryEdit};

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

// @see docs/specs/200-desktop-shell/spec.md [FR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-OVR]
#[gpui::test]
async fn wrong_password_stays_locked(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    assert!(unlock(&app, "not-the-password", cx).is_none());
}

// @see docs/specs/200-desktop-shell/spec.md [FR-1]
// @see docs/specs/200-desktop-shell/design.md [DES-OVR]
#[gpui::test]
async fn unlock_search_edit_save_lock_reopen(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path.clone(), cx);

    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 5);

    // The search field has focus after unlock: typing filters the list.
    cx.simulate_input("mail account");
    cx.run_until_parked();
    let (hits, id) = session.read_with(cx, |s, _| (s.results.len(), s.results[0].id));
    assert_eq!(hits, 1);

    // Edit through the same command the editor uses, then save with the shortcut.
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.username = "carol.edited@mail.example.net".into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    cx.simulate_keystrokes("cmd-s");
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "saved");

    cx.simulate_keystrokes("cmd-l");
    cx.run_until_parked();
    assert!(app.read_with(cx, |app, _| app.session()).is_none(), "locked");

    // The vault path is remembered; unlocking again shows the saved edit.
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked again");
    session.update(cx, |s, cx| s.set_query("carol.edited".into(), cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 1);
}
