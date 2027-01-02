//! Headless tests for the browsing panes (sidebar, list, detail).
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-1]
//! @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
//! @see docs/specs/210-search-and-navigation/spec.md [FR-2]
//! @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::entry_detail::EntryDetailView;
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

// @see docs/specs/210-search-and-navigation/spec.md [FR-1]
// @see docs/specs/210-search-and-navigation/design.md [DES-OVR]
#[gpui::test]
async fn list_shows_entries_and_search_filters(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 5);

    cx.simulate_input("mail account");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 1);
}

#[gpui::test]
async fn selecting_shows_detail_without_unsaved(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.detail.is_some()));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-2]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
#[gpui::test]
async fn arrow_keys_move_selection(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let first = session.read_with(cx, |s, _| (s.selected, s.results[0].id));
    assert_eq!(first.0, Some(first.1));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let second = session.read_with(cx, |s, _| (s.selected, s.results[1].id));
    assert_eq!(second.0, Some(second.1));
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(first.1));
}

#[gpui::test]
async fn edit_toggle_makes_changes_and_commit_pushes_them(cx: &mut TestAppContext) {
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(id), cx));

    // A second window hosts a detail view over the same session.
    let mut view = None;
    let window = cx.add_window(|window, cx| {
        let v = cx.new(|cx| EntryDetailView::new(session.clone(), window, cx));
        view = Some(v.clone());
        gpui_component::Root::new(v, window, cx)
    });
    let view = view.expect("detail view");
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();

    assert!(
        !view.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved),
        "read-only view has no edits"
    );
    view.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    assert!(view.read_with(cx, |v, _| v.is_editing()));
    assert!(!view.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));

    cx.update(|window, cx| view.update(cx, |v, cx| v.set_title_draft("Renamed Entry", window, cx)));
    cx.run_until_parked();
    assert!(view.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));

    view.update(cx, oxidevault_app::entry_detail::EntryDetailView::commit)
        .expect("commit");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    assert_eq!(
        session
            .read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone()))
            .as_deref(),
        Some("Renamed Entry")
    );
    assert!(!view.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));
}
