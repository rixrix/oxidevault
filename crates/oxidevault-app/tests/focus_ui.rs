//! Keyboard focus: shortcuts and menu actions need a focused element to dispatch from.
//! Kept in its own test binary because the preferences override is process-wide.
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-5]
//! @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]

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

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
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
async fn change_key_actions_stay_reachable_after_validation_and_resize(cx: &mut TestAppContext) {
    use gpui_component::{Theme, ThemeMode};
    use oxidevault_app::dialogs::Prompt;

    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    for mode in [ThemeMode::Light, ThemeMode::Dark] {
        cx.update(|_, cx| Theme::change(mode, None, cx));
        session.update(cx, |s, cx| s.set_prompt(Some(Prompt::ChangeKey), cx));
        cx.run_until_parked();
        for (width, height) in [(800., 600.), (960., 720.), (1120., 720.), (800., 600.)] {
            let size = gpui::size(gpui::px(width), gpui::px(height));
            cx.simulate_resize(size);
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let ok = cx.debug_bounds("change-key-ok").expect("change master key");
            cx.simulate_click(ok.center(), gpui::Modifiers::none());
            cx.run_until_parked();
            cx.update(|window, cx| window.draw(cx).clear(cx));
            let view = gpui::Bounds::new(gpui::Point::default(), size);
            let error = cx.debug_bounds("dialog-error").expect("empty form refused");
            let cancel = cx.debug_bounds("change-key-cancel").expect("cancel");
            let ok = cx.debug_bounds("change-key-ok").expect("change master key");
            assert!(cancel.right() <= ok.left() && error.bottom() <= cancel.top());
            for bounds in [cancel, ok, error] {
                assert!(
                    view.contains(&bounds.origin) && view.contains(&bounds.bottom_right()),
                    "{bounds:?} in {view:?}"
                );
            }
        }
        // From the password, traverse reveal, confirmation and key file to Cancel.
        traverse(cx, 4);
        activate(cx);
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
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

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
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

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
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

#[gpui::test]
async fn folder_startup_enter_activates_only_the_focused_button(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    for save in [false, true] {
        cx.dispatch_action(actions::Preferences);
        cx.run_until_parked();
        // Three appearances, then Expanded and Collapsed.
        cx.simulate_keystrokes("tab tab tab tab");
        activate(cx);
        cx.run_until_parked();
        assert!(cx.debug_bounds("save-folders").is_some(), "selection is pending");
        assert!(!prefs::Prefs::load().folders_collapsed);
        // Four idle timers, four clipboard timers, two switches, cancel and save.
        for _ in 0..if save { 12 } else { 11 } {
            cx.simulate_keystrokes("tab");
        }
        activate(cx);
        cx.run_until_parked();
        assert!(session.read_with(cx, |s, _| s.prompt.is_none()), "closed");
        assert_eq!(prefs::Prefs::load().folders_collapsed, save);
    }
}

#[gpui::test]
async fn preferences_returns_to_search_after_keyboard_dismissal(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let search = cx.update(|w, cx| w.focused(cx).expect("initial search"));
    cx.dispatch_action(actions::Preferences);
    cx.run_until_parked();
    traverse(cx, 4);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(cx.update(|w, _| search.is_focused(w)));
    cx.simulate_input("mail account");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 1);
    session.update(cx, Session::lock);
    cx.run_until_parked();
    assert!(!cx.update(|w, _| search.is_rendered(w)));
    unlock(&app, FIXTURE_PASSWORD, cx).expect("unlock regained focus");
}

#[gpui::test]
async fn sidebar_sibling_folders_keep_focus_and_independent_disclosure(cx: &mut TestAppContext) {
    use oxidevault_core::{GroupId, GroupNode, SearchScope};

    fn folder(children: Vec<GroupNode>) -> GroupNode {
        GroupNode {
            id: GroupId::new(),
            name: "Same name".into(),
            entry_count: 0,
            is_recycle_bin: false,
            children,
        }
    }
    fn locate(cx: &mut VisualTestContext, selector: &'static str) -> gpui::Bounds<gpui::Pixels> {
        cx.run_until_parked();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.debug_bounds(selector).expect(selector)
    }

    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    cx.simulate_resize(gpui::size(gpui::px(800.), gpui::px(600.)));
    session.update(cx, |s, cx| {
        s.tree = Some(folder(vec![
            folder(vec![folder(vec![])]),
            folder(vec![folder(vec![]), folder(vec![])]),
        ]));
        s.tags = vec!["synthetic".into()];
        cx.notify();
    });
    let expanded = locate(cx, "tags-heading").top();
    let first = locate(cx, "folder-toggle-1").center();
    cx.simulate_click(first, gpui::Modifiers::none());
    let one_hidden = locate(cx, "tags-heading").top();
    assert!(one_hidden < expanded);
    let second = locate(cx, "folder-toggle-2").center();
    cx.simulate_click(second, gpui::Modifiers::none());
    let both_hidden = locate(cx, "tags-heading").top();
    assert!(both_hidden < one_hidden);
    assert!(cx.debug_bounds("folder-depth-2").is_none());
    let focused = cx.update(|window, cx| window.focused(cx).expect("collapsed disclosure"));
    let tags = locate(cx, "tags-heading").center();
    cx.simulate_click(tags, gpui::Modifiers::none());
    session.update(cx, |_, cx| cx.notify());
    assert_eq!(locate(cx, "tags-heading").top(), both_hidden);
    assert!(prefs::Prefs::load().tags_collapsed);
    cx.simulate_click(second, gpui::Modifiers::none());
    assert_eq!(locate(cx, "tags-heading").top(), one_hidden);
    cx.simulate_click(second, gpui::Modifiers::none());
    assert_eq!(locate(cx, "tags-heading").top(), both_hidden);
    assert!(cx.update(|window, _| focused.is_focused(window)));
    activate(cx);
    assert_eq!(locate(cx, "tags-heading").top(), one_hidden);
    cx.simulate_keystrokes("tab");
    assert!(!cx.update(|window, _| focused.is_focused(window)));
    cx.simulate_click(second, gpui::Modifiers::none());
    assert_eq!(locate(cx, "tags-heading").top(), both_hidden);
    assert!(cx.update(|window, _| focused.is_focused(window)));
    activate(cx);
    assert_eq!(locate(cx, "tags-heading").top(), one_hidden);
    cx.simulate_click(first, gpui::Modifiers::none());
    assert_eq!(locate(cx, "tags-heading").top(), expanded);
    assert!(prefs::Prefs::load().tags_collapsed);
    assert!(!prefs::Prefs::load().folders_collapsed);
    assert_eq!(session.read_with(cx, |s, _| s.scope.clone()), SearchScope::All);
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
#[gpui::test]
async fn sidebar_tag_focus_stays_on_the_same_tag_after_insertion(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    session.update(cx, |s, cx| {
        s.tags = vec!["blue".into(), "green".into()];
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-f shift-tab shift-tab shift-tab");
    let original = cx.update(|window, cx| window.focused(cx).expect("last tag"));
    session.update(cx, |s, cx| {
        s.tags.insert(0, "amber".into());
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.update(|window, _| original.is_focused(window)));
    activate(cx);
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.scope.clone()),
        oxidevault_core::SearchScope::Tag("green".into())
    );
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-5]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
#[gpui::test]
async fn preferences_returns_to_shell_when_the_invoking_tag_disappears(cx: &mut TestAppContext) {
    let _guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let (_dir, path) = scratch_vault();
    let (app, cx) = open_app(path, cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |app, cx| {
        app.shell().expect("shell").read(cx).focus_handle().clone()
    });
    let search = cx.update(|window, cx| window.focused(cx).expect("initial search"));
    session.update(cx, |s, cx| {
        s.tags = vec!["blue".into(), "green".into()];
        cx.notify();
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-f shift-tab shift-tab shift-tab");
    let tag = cx.update(|window, cx| window.focused(cx).expect("last tag"));
    cx.dispatch_action(actions::Preferences);
    cx.run_until_parked();
    assert!(cx.update(|window, _| tag.is_rendered(window) && !tag.is_focused(window)));

    session.update(cx, |s, cx| {
        s.tags.retain(|tag| tag != "green");
        cx.notify();
    });
    cx.run_until_parked();
    assert!(!cx.update(|window, _| tag.is_rendered(window)));
    assert!(session.read_with(cx, |s, _| s.prompt.is_some()));
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    assert!(cx.update(|window, _| shell.is_focused(window)));
    cx.simulate_keystrokes("cmd-f");
    cx.run_until_parked();
    assert!(cx.update(|window, _| search.is_focused(window)));
}
