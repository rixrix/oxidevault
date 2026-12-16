//! Keyboard focus: shortcuts and menu actions need a focused element to dispatch from.
//! Kept in its own test binary because the preferences override is process-wide.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [NFR-6] [DES-TEST]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::{actions, prefs};

static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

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
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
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

/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-19] [DES-TEST]
#[gpui::test]
async fn tab_traverses_unlock_and_new_vault_in_both_directions(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let view = app.read_with(cx, |app, _| app.unlock_view().expect("locked"));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Password -> choose key file -> Unlock -> New vault.
    traverse(cx, 3);
    activate(cx);
    cx.run_until_parked();
    assert!(view.read_with(cx, |view, _| view.is_new_vault()));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // File, chooser, name, password, reveal, confirmation, key file, create, back.
    traverse(cx, 8);
    activate(cx);
    cx.run_until_parked();
    assert!(!view.read_with(cx, |view, _| view.is_new_vault()));
    unlock(&app, FIXTURE_PASSWORD, cx).expect("password regained focus");
}

fn traverse(cx: &mut VisualTestContext, count: usize) {
    let mut stops = Vec::new();
    for _ in 0..count {
        let current = cx.update(|window, cx| window.focused(cx).expect("focused control"));
        assert!(!stops.contains(&current), "focus cycled early");
        stops.push(current);
        cx.simulate_keystrokes("tab");
    }
    for previous in stops.iter().rev() {
        cx.simulate_keystrokes("shift-tab");
        assert!(cx.update(|window, _| previous.is_focused(window)), "reverse order");
    }
    for _ in stops {
        cx.simulate_keystrokes("tab");
    }
}

// Buttons activate on release. The keystroke helper alone omits key-up.
fn activate(cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let keystroke = gpui::Keystroke::parse("enter").expect("enter");
    cx.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(gpui::KeyUpEvent { keystroke });
}

#[gpui::test]
async fn tab_stays_inside_the_change_key_dialog(cx: &mut TestAppContext) {
    use oxidevault_app::dialogs::Prompt;
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let dialogs = app.read_with(cx, |app, cx| app.shell().expect("shell").read(cx).dialogs());
    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::ChangeKey), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let scope = dialogs.read_with(cx, gpui::Focusable::focus_handle);
    for key in ["tab", "shift-tab"] {
        for step in 1..=8 {
            cx.simulate_keystrokes(key);
            assert!(
                cx.update(|window, cx| scope.contains_focused(window, cx)),
                "{key} escaped the dialog at step {step}"
            );
        }
    }
}

#[gpui::test]
async fn tab_keeps_escape_working_in_the_palette_and_generator(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |app, _| app.shell().expect("shell"));
    let palette = shell.read_with(cx, |s, _| s.palette());
    let generator = shell.read_with(cx, |s, _| s.generator());
    for key in ["shift-tab", "tab"] {
        cx.dispatch_action(actions::OpenPalette);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(palette.read_with(cx, |p, _| p.is_open()));
        cx.simulate_keystrokes(key);
        cx.simulate_keystrokes("escape");
        assert!(!palette.read_with(cx, |p, _| p.is_open()), "{key} left the palette");
        cx.dispatch_action(actions::OpenGenerator);
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert!(generator.read_with(cx, |g, _| g.is_open()));
        cx.simulate_keystrokes(key);
        cx.simulate_keystrokes("escape");
        assert!(!generator.read_with(cx, |g, _| g.is_open()), "{key} left the generator");
    }
}

/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-19]
#[gpui::test]
async fn sidebar_filters_are_reachable_from_search(cx: &mut TestAppContext) {
    use oxidevault_core::SearchScope;
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let last_tag = session.read_with(cx, |s, _| s.tags.last().expect("fixture has tags").clone());
    cx.simulate_keystrokes("cmd-f");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Search -> Vault -> New group -> last visible tag.
    cx.simulate_keystrokes("shift-tab shift-tab shift-tab");
    activate(cx);
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.scope.clone()),
        SearchScope::Tag(last_tag)
    );
}

/// @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-19]
#[gpui::test]
async fn sidebar_group_disclosure_skips_hidden_children_without_changing_scope(cx: &mut TestAppContext) {
    use oxidevault_core::SearchScope;
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let (tags, parent) = session.read_with(cx, |s, _| {
        let root = s.tree.as_ref().expect("fixture tree");
        let group = root
            .children
            .iter()
            .rev()
            .find(|g| !g.is_recycle_bin)
            .expect("fixture group");
        (s.tags.len(), group.id)
    });
    let result = session.update(cx, |s, cx| {
        s.execute(
            oxidevault_core::Command::CreateGroup {
                parent,
                name: "Projects".into(),
            },
            cx,
        )
    });
    let oxidevault_core::Outcome::GroupCreated(child) = result.expect("create subgroup") else {
        panic!("expected a new group");
    };
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-f");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    // Pass Vault, New group, the tags and their heading to reach Projects.
    for _ in 0..tags + 4 {
        cx.simulate_keystrokes("shift-tab");
    }
    activate(cx);
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.scope.clone()), SearchScope::Group(child));
    cx.simulate_keystrokes("shift-tab");
    activate(cx);
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.scope.clone()), SearchScope::Group(child));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    traverse(cx, 1);
    activate(cx);
    cx.run_until_parked();
    assert!(
        prefs::Prefs::load().tags_collapsed,
        "Tags immediately follows the collapsed group"
    );
}
