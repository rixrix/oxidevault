//! Headless tests for the action table, the command palette, the keyboard list and keyboard
//! focus. Only synthetic vaults and marker values.
//!
//! @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
//! @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
//! @see docs/specs/210-search-and-navigation/spec.md [FR-2]
//! @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, MenuItem, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::{Prompt, SwitchChoice};
use oxidevault_app::session::{EntryUse, Session};
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, CustomField, EntryEdit, EntryId, SecretString};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";
const PASSWORD_MARKER: &str = "PW-MARKER-9f3a41";
const FIELD_MARKER: &str = "FIELD-MARKER-9f3a41";
const NOTES_MARKER: &str = "NOTES-MARKER-9f3a41";
const URL_CREDENTIAL: &str = "hunter2-9f3a41";

/// Preferences are process-global in tests (one override file), so tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Desk {
    _dir: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    path: PathBuf,
    prefs: PathBuf,
}

fn scratch(fixture: &str) -> Desk {
    let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vault.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kdbx")
            .join(fixture),
        &path,
    )
    .expect("copy fixture");
    let prefs = dir.path().join("prefs.conf");
    prefs::set_file_override(prefs.clone());
    Desk {
        _dir: dir,
        _guard: guard,
        path,
        prefs,
    }
}

fn open_app(
    path: PathBuf,
    access_root: Option<PathBuf>,
    cx: &mut TestAppContext,
) -> (Entity<OxideVault>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut app = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| match access_root {
            Some(root) => OxideVault::with_access_root(Some(path), root, window, cx),
            None => OxideVault::new(Some(path), window, cx),
        });
        app = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    (app.expect("root view"), cx)
}

fn unlock(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> (Entity<Session>, Entity<Shell>) {
    cx.simulate_input(FIXTURE_PASSWORD);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let session = app.read_with(cx, |a, _| a.session()).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    (session, shell)
}

/// Give the first entry known searchable text and marker values in every protected place.
fn mark_first_entry(session: &Entity<Session>, cx: &mut VisualTestContext) -> EntryId {
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.title = "Zephyr Ledger".into();
        edit.username = "quill.user".into();
        edit.url = format!("https://quill:{URL_CREDENTIAL}@Ledger.Zephyr.example:8443/path?q=1");
        edit.password = SecretString::new(PASSWORD_MARKER.to_string());
        edit.notes = NOTES_MARKER.into();
        edit.tags = vec!["blue-tag".into()];
        edit.custom_fields.push(CustomField {
            name: "api".into(),
            value: SecretString::new(FIELD_MARKER.to_string()),
            protected: true,
        });
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
        s.select(None, cx);
    });
    cx.run_until_parked();
    id
}

fn palette_is_open(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> bool {
    let palette = shell.read_with(cx, |s, _| s.palette());
    palette.read_with(cx, |p, _| p.is_open())
}

fn open_palette(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    assert!(palette_is_open(shell, cx), "cmd-k opens the palette");
}

fn shown(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Vec<String> {
    let palette = shell.read_with(cx, |s, _| s.palette());
    palette.read_with(cx, |p, _| p.shown_labels())
}

fn clipboard(cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| {
        cx.read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    })
}

fn focused(cx: &mut VisualTestContext) -> Option<gpui::FocusHandle> {
    cx.update(|window, cx| window.focused(cx))
}

fn primary() -> &'static str {
    if cfg!(target_os = "macos") { "cmd" } else { "ctrl" }
}

// ---- the action table ----

#[test]
fn the_table_gives_each_action_one_name_one_key_and_a_parsable_shortcut() {
    let mut names = std::collections::HashSet::new();
    let mut keys = std::collections::HashSet::new();
    for def in actions::table() {
        assert!(names.insert(def.name()), "{} appears twice", def.name());
        if let Some(keystroke) = def.keystroke() {
            // `Keystroke::parse` wants a static string; a few leaked bytes in a test are harmless.
            let leaked: &'static str = Box::leak(keystroke.clone().into_boxed_str());
            assert!(gpui::Keystroke::parse(leaked).is_ok(), "{keystroke} parses");
            assert!(keys.insert(keystroke.clone()), "{keystroke} is bound twice");
            assert!(def.shortcut_label().is_some());
        }
    }
    // Existing shortcuts keep their keys.
    for (label, key) in [
        ("Open Vault…", "o"),
        ("Save", "s"),
        ("Lock", "l"),
        ("Find", "f"),
        ("New Entry", "n"),
        ("Edit", "e"),
        ("Delete", "backspace"),
        ("Copy Username", "b"),
        ("Copy Password", "shift-c"),
        ("Copy TOTP", "t"),
        ("Quit OxideVault", "q"),
    ] {
        let def = actions::table().find(|def| def.label == label).expect(label);
        assert_eq!(def.keystroke(), Some(format!("{}-{key}", primary())), "{label}");
    }
}

#[test]
fn tooltips_carry_the_shortcut_from_the_table() {
    let save = actions::tooltip::<actions::Save>("Save").to_string();
    let label = actions::find::<actions::Save>().and_then(actions::ActionDef::shortcut_label);
    assert_eq!(save, format!("Save ({})", label.expect("Save has a shortcut")));
    // An action without a shortcut gets its plain text.
    assert_eq!(actions::tooltip::<actions::VaultHealth>("Health").to_string(), "Health");
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-3] [FR-4]
// @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
#[gpui::test]
async fn the_table_the_menus_and_the_palette_list_the_same_actions(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let table: Vec<&str> = actions::table().map(actions::ActionDef::name).collect();

    // Menus: every item is a table row, in table order, and every table row is in a menu.
    let mut in_menus = Vec::new();
    let mut labels = Vec::new();
    for menu in actions::menus() {
        for item in menu.items {
            if let MenuItem::Action { name, action, .. } = item {
                in_menus.push(action.name());
                labels.push(name.to_string());
            }
        }
    }
    assert_eq!(in_menus, table);
    let table_labels: Vec<String> = actions::table().map(|def| def.label.to_string()).collect();
    assert_eq!(labels, table_labels);

    // Palette: with an entry selected it lists each menu command but itself.
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    session.update(cx, |s, cx| {
        let id = s.results[0].id;
        s.select(Some(id), cx);
    });
    open_palette(&shell, cx);
    let commands: Vec<String> = shown(&shell, cx)
        .into_iter()
        .filter(|label| table_labels.contains(label))
        .collect();
    let expected: Vec<String> = actions::palette_commands().map(|def| def.label.to_string()).collect();
    assert_eq!(commands, expected);
    assert_eq!(expected.len() + 1, table.len(), "only the palette itself is left out");
}

// ---- the palette ----

#[gpui::test]
async fn the_palette_opens_from_the_list_detail_and_editor_but_not_the_lock_screen(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.shell()).is_none(), "still locked");
    let (session, shell) = unlock(&app, cx);
    assert!(!palette_is_open(&shell, cx), "lock screen opened nothing");

    // From the list (focus is in the search field after unlocking).
    let before = focused(cx);
    open_palette(&shell, cx);
    assert_ne!(focused(cx), before, "focus moved into the palette");
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
    assert_eq!(focused(cx), before, "Escape puts focus back");

    // From the detail.
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    cx.update(|window, cx| detail.update(cx, |d, cx| d.focus(window, cx)));
    cx.run_until_parked();
    let before = focused(cx);
    assert_eq!(
        before.as_ref(),
        Some(&detail.read_with(cx, |d, _| d.focus_target().clone()))
    );
    open_palette(&shell, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_eq!(focused(cx), before);

    // From the editor.
    detail.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    cx.run_until_parked();
    assert!(detail.read_with(cx, |d, _| d.is_editing()));
    open_palette(&shell, cx);
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
    assert!(detail.read_with(cx, |d, _| d.is_editing()), "the editor stays open");
    cx.simulate_keystrokes("cmd-l");
    cx.run_until_parked();
}

#[gpui::test]
async fn the_palette_does_not_open_over_a_prompt(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::VaultHealth), cx));
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
    // A prompt that arrives while it is open takes over.
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    open_palette(&shell, cx);
    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::VaultHealth), cx));
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
}

#[gpui::test]
async fn the_palette_finds_entries_by_title_user_host_group_and_tag(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let id = mark_first_entry(&session, cx);
    let group = session.read_with(cx, |s, _| {
        s.results
            .iter()
            .find(|e| e.id == id)
            .map(|e| e.group_path.join(" / "))
            .expect("entry")
    });
    open_palette(&shell, cx);
    let palette = shell.read_with(cx, |s, _| s.palette());
    let mut terms = vec!["zephyr", "QUILL", "ledger.zephyr", "blue-tag"];
    if !group.is_empty() {
        terms.push(group.as_str());
    }
    for term in terms {
        cx.update(|window, cx| palette.update(cx, |p, cx| p.set_query(term, window, cx)));
        cx.run_until_parked();
        assert!(
            shown(&shell, cx).contains(&"Zephyr Ledger".to_string()),
            "{term} finds the entry"
        );
    }
    // Every term has to match, and a miss lists no entry.
    cx.update(|window, cx| palette.update(cx, |p, cx| p.set_query("zephyr nothing-like-it", window, cx)));
    cx.run_until_parked();
    assert!(!shown(&shell, cx).contains(&"Zephyr Ledger".to_string()));
    // Commands are found by label.
    cx.update(|window, cx| palette.update(cx, |p, cx| p.set_query("lock", window, cx)));
    cx.run_until_parked();
    assert!(shown(&shell, cx).contains(&"Lock".to_string()));
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-3] [NFR-1]
// @see docs/specs/210-search-and-navigation/design.md [DES-PALETTE]
#[gpui::test]
async fn the_palette_index_holds_no_protected_value(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    mark_first_entry(&session, cx);
    open_palette(&shell, cx);
    let palette = shell.read_with(cx, |s, _| s.palette());
    let text = palette.read_with(cx, |p, _| p.index_text());
    assert!(text.contains("Zephyr Ledger"), "the index has the entry");
    assert!(text.contains("ledger.zephyr.example"), "the URL host is indexed");
    for secret in [
        PASSWORD_MARKER,
        FIELD_MARKER,
        NOTES_MARKER,
        URL_CREDENTIAL,
        "8443",
        "path",
    ] {
        assert!(!text.contains(secret), "{secret} must not be indexed");
    }
    // Searching for them finds nothing.
    for secret in [PASSWORD_MARKER, FIELD_MARKER, NOTES_MARKER, URL_CREDENTIAL] {
        cx.update(|window, cx| palette.update(cx, |p, cx| p.set_query(secret, window, cx)));
        cx.run_until_parked();
        assert!(shown(&shell, cx).is_empty(), "{secret} finds nothing");
    }
}

#[gpui::test]
async fn choosing_copy_password_for_a_found_entry_uses_the_clipboard_timer(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let id = mark_first_entry(&session, cx);
    assert_eq!(session.read_with(cx, |s, _| s.selected), None);
    open_palette(&shell, cx);
    cx.simulate_input("zephyr");
    cx.run_until_parked();
    assert_eq!(shown(&shell, cx).first().map(String::as_str), Some("Zephyr Ledger"));

    cx.simulate_keystrokes("cmd-shift-c");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx), "choosing an action closes the palette");
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(id));
    assert_eq!(clipboard(cx), PASSWORD_MARKER);
    let status = app.read_with(cx, |a, _| a.last_announcement().expect("copy notice").to_owned());
    assert_eq!(status, "Password copied.");
    assert!(!status.contains(PASSWORD_MARKER));
    // The timer clears it, as for a click.
    cx.background_executor.advance_clock(std::time::Duration::from_secs(31));
    cx.run_until_parked();
    assert!(clipboard(cx).is_empty(), "the clipboard timer ran");

    // Copy user name and edit take the same route.
    open_palette(&shell, cx);
    cx.simulate_input("zephyr");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-b");
    cx.run_until_parked();
    assert_eq!(clipboard(cx), "quill.user");
    open_palette(&shell, cx);
    cx.simulate_input("zephyr");
    cx.run_until_parked();
    cx.simulate_keystrokes("cmd-e");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(detail.read_with(cx, |d, _| d.is_editing()), "edit opens the editor");
}

#[gpui::test]
async fn enter_on_an_entry_selects_it_and_enter_on_a_command_runs_it(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let id = mark_first_entry(&session, cx);
    open_palette(&shell, cx);
    cx.simulate_input("zephyr");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(id));

    open_palette(&shell, cx);
    cx.simulate_input("health");
    cx.run_until_parked();
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert!(!palette_is_open(&shell, cx));
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::VaultHealth)
    );
}

#[gpui::test]
async fn the_palette_finds_an_entry_of_another_group_and_the_list_then_shows_it(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let email = session.read_with(cx, |s, _| {
        let tree = s.tree.as_ref().expect("tree");
        tree.children
            .iter()
            .find(|group| group.name == "Email")
            .expect("Email")
            .id
    });
    session.update(cx, |s, cx| s.set_scope(oxidevault_core::SearchScope::Group(email), cx));
    cx.run_until_parked();
    let listed = |cx: &mut VisualTestContext| {
        session.read_with(cx, |s, _| s.results.iter().map(|e| e.title.clone()).collect::<Vec<_>>())
    };
    assert!(!listed(cx).contains(&"Example Login".to_string()), "{:?}", listed(cx));

    open_palette(&shell, cx);
    cx.simulate_input("example login");
    cx.run_until_parked();
    assert!(shown(&shell, cx).contains(&"Example Login".to_string()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let chosen = session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone()));
    assert_eq!(chosen.as_deref(), Some("Example Login"));
    assert!(listed(cx).contains(&"Example Login".to_string()), "{:?}", listed(cx));
}

#[gpui::test]
async fn a_new_entry_is_ready_to_type_its_title(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    cx.dispatch_action(actions::NewEntry);
    cx.run_until_parked();
    cx.simulate_input("Typed title");
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.query.clone()),
        "",
        "the search stays empty"
    );
    cx.update(|_, cx| shell.update(cx, Shell::save));
    cx.run_until_parked();
    let titles = session.read_with(cx, |s, _| s.results.iter().map(|e| e.title.clone()).collect::<Vec<_>>());
    assert!(titles.contains(&"Typed title".to_string()), "{titles:?}");
}

#[gpui::test]
async fn locking_clears_the_palette_index_and_query(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    mark_first_entry(&session, cx);
    open_palette(&shell, cx);
    cx.simulate_input("zeph");
    cx.run_until_parked();
    let palette = shell.read_with(cx, |s, _| s.palette());
    assert!(palette.read_with(cx, |p, _| p.index_len() > 0 && p.query() == "zeph"));

    // Save first, so that locking asks nothing and the lock itself closes the palette.
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert!(palette_is_open(&shell, cx));
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none(), "locked");
    palette.read_with(cx, |p, _| {
        assert!(!p.is_open());
        assert_eq!(p.index_len(), 0);
        assert_eq!(p.query(), "");
        assert!(p.index_text().is_empty());
    });
    // And the shortcut does nothing on the lock screen.
    cx.simulate_keystrokes("cmd-k");
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.shell()).is_none());
}

#[gpui::test]
async fn using_the_palette_changes_neither_the_vault_nor_the_preferences(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let vault_before = std::fs::read(&desk.path).expect("vault");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    // Unlocking remembers the vault in the preferences; the palette must add nothing to that.
    let prefs_before = std::fs::read(&desk.prefs).ok();
    // Prepare the entry the way a person would have it, in memory only, then compare to disk.
    let id = session.read_with(cx, |s, _| s.results[0].id);
    for query in ["a", "mail", "zzz-no-match", ""] {
        open_palette(&shell, cx);
        if !query.is_empty() {
            cx.simulate_input(query);
        }
        cx.run_until_parked();
        cx.simulate_keystrokes("cmd-shift-c");
        cx.run_until_parked();
        // The first Escape clears a typed query, the second closes.
        for _ in 0..2 {
            if palette_is_open(&shell, cx) {
                cx.simulate_keystrokes("escape");
                cx.run_until_parked();
            }
        }
        assert!(!palette_is_open(&shell, cx));
    }
    assert!(session.read_with(cx, |s, _| s.results.iter().any(|e| e.id == id)));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "no vault change");
    assert_eq!(std::fs::read(&desk.path).expect("vault"), vault_before);
    assert_eq!(std::fs::read(&desk.prefs).ok(), prefs_before);
}

#[gpui::test]
async fn move_to_group_is_in_the_menu_table_and_palette_and_warns_about_a_bound_entry_first(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let def = actions::find::<actions::MoveToGroup>().expect("in the table");
    assert_eq!(def.menu, actions::MenuName::Entry);
    assert!(def.needs_entry);
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.run_until_parked();

    // Not bound: the move dialog.
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::MoveEntry { id })
    );
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();

    // Bound to a project: the warning comes first, from the keyboard and from the palette.
    session.update(cx, |s, _| {
        s.entry_uses = vec![EntryUse {
            entry: id,
            project: Some((PathBuf::from("/synthetic/project"), None)),
            name: "TOKEN".into(),
            field: "password".into(),
        }];
    });
    cx.simulate_keystrokes("cmd-shift-m");
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ConfirmBoundEntry { id, moving: true })
    );
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    open_palette(&shell, cx);
    cx.simulate_input("move to group");
    cx.run_until_parked();
    assert!(shown(&shell, cx).contains(&"Move to Group…".to_string()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ConfirmBoundEntry { id, moving: true })
    );
}

// ---- the keyboard list ----

fn selected(session: &Entity<Session>, cx: &mut VisualTestContext) -> Option<EntryId> {
    session.read_with(cx, |s, _| s.selected)
}

fn result_id(session: &Entity<Session>, index: usize, cx: &mut VisualTestContext) -> EntryId {
    session.read_with(cx, |s, _| s.results[index].id)
}

fn focus_list(shell: &Entity<Shell>, cx: &mut VisualTestContext) {
    let handle = shell
        .read_with(cx, |s, _| s.list())
        .read_with(cx, |l, _| l.list_focus().clone());
    cx.update(|window, cx| window.focus(&handle, cx));
    cx.run_until_parked();
}

#[gpui::test]
async fn the_list_answers_its_navigation_keys(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let count = session.read_with(cx, |s, _| s.results.len());
    assert!(count >= 3);

    // From the search field: up, down, page keys move; home and end stay with the text cursor.
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, 0, cx)));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, 1, cx)));
    cx.simulate_keystrokes("pagedown");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, count - 1, cx)));
    cx.simulate_keystrokes("pageup");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, 0, cx)));
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    assert_eq!(
        selected(&session, cx),
        Some(result_id(&session, 0, cx)),
        "end belongs to the text field"
    );

    // With the rows focused, home and end move too.
    focus_list(&shell, cx);
    cx.simulate_keystrokes("end");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, count - 1, cx)));
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, count - 2, cx)));
    cx.simulate_keystrokes("home");
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(result_id(&session, 0, cx)));
    cx.simulate_keystrokes("up");
    cx.run_until_parked();
    assert_eq!(
        selected(&session, cx),
        Some(result_id(&session, 0, cx)),
        "clamped at the top"
    );
}

#[gpui::test]
async fn enter_moves_focus_to_the_entry_detail(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let detail = shell.read_with(cx, |s, _| s.detail());
    let target = detail.read_with(cx, |d, _| d.focus_target().clone());

    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    assert!(selected(&session, cx).is_some());
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(focused(cx), Some(target.clone()), "Enter in the search field");

    focus_list(&shell, cx);
    assert_ne!(focused(cx), Some(target.clone()));
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    assert_eq!(focused(cx), Some(target), "Enter with the rows focused");
}

#[gpui::test]
async fn typing_outside_a_text_field_starts_a_search(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let total = session.read_with(cx, |s, _| s.results.len());

    // Rows focused.
    focus_list(&shell, cx);
    cx.simulate_input("mail");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.query.clone()), "mail");
    assert!(session.read_with(cx, |s, _| s.results.len()) < total);

    // The shell itself focused (as after a dialog closes) and the detail focused.
    session.update(cx, |s, cx| s.set_query(String::new(), cx));
    let handle = shell.read_with(cx, |s, _| s.focus_handle().clone());
    cx.update(|window, cx| window.focus(&handle, cx));
    cx.run_until_parked();
    cx.simulate_input("mail");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.query.clone()), "mail");

    session.update(cx, |s, cx| s.set_query(String::new(), cx));
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    cx.update(|window, cx| detail.update(cx, |d, cx| d.focus(window, cx)));
    cx.run_until_parked();
    cx.simulate_input("x");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.query.clone()), "x");
}

#[gpui::test]
async fn typing_in_the_search_field_is_left_to_the_field(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, _shell) = unlock(&app, cx);
    // Focus starts in the search field. The first character must not be applied twice.
    cx.simulate_input("qz");
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.query.clone()), "qz");
}

// @see docs/specs/210-search-and-navigation/spec.md [FR-2]
// @see docs/specs/210-search-and-navigation/design.md [DES-FOCUS]
#[gpui::test]
async fn moving_the_selection_with_editor_changes_asks_first(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, shell) = unlock(&app, cx);
    let first = result_id(&session, 0, cx);
    session.update(cx, |s, cx| s.select(Some(first), cx));
    let detail = shell.read_with(cx, |s, _| s.detail());
    detail.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    cx.run_until_parked();
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("editor");
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Draft title", window, cx)));
    assert!(detail.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));

    focus_list(&shell, cx);
    for key in ["down", "end", "pagedown"] {
        cx.simulate_keystrokes(key);
        cx.run_until_parked();
        assert_eq!(
            selected(&session, cx),
            Some(first),
            "{key} did not move past the editor"
        );
        assert!(matches!(
            session.read_with(cx, |s, _| s.prompt.clone()),
            Some(Prompt::UnsavedOnSwitch { .. })
        ));
        session.update(cx, |s, cx| s.set_prompt(None, cx));
        cx.run_until_parked();
    }
    // Answering the question is the only way on.
    cx.simulate_keystrokes("down");
    cx.run_until_parked();
    let to = match session.read_with(cx, |s, _| s.prompt.clone()) {
        Some(Prompt::UnsavedOnSwitch { to }) => to,
        other => panic!("expected the apply-or-discard question, got {other:?}"),
    };
    shell.update(cx, |s, cx| s.answer_switch_prompt(SwitchChoice::Discard, to, cx));
    cx.run_until_parked();
    assert_eq!(selected(&session, cx), Some(to));
}

// ---- focus is never lost ----

/// Every action the menus offer that the shell answers. About, Quit and Local Access belong to
/// the window.
fn shell_actions() -> Vec<&'static actions::ActionDef> {
    let window_level = [
        gpui::Action::name(&actions::About),
        gpui::Action::name(&actions::Quit),
        gpui::Action::name(&actions::LocalAccess),
    ];
    actions::table()
        .filter(|def| !window_level.contains(&def.name()))
        .collect()
}

fn assert_menu_actions_available(when: &str, cx: &mut VisualTestContext) {
    assert!(focused(cx).is_some(), "{when}: something has focus");
    for def in shell_actions() {
        let action = def.action();
        let available = cx.update(|window, cx| window.is_action_available(action.as_ref(), cx));
        assert!(available, "{when}: {} is unavailable without a click", def.label);
    }
}

#[gpui::test]
async fn menu_actions_stay_available_after_save_cancel_delete_a_dialog_and_the_access_screen(cx: &mut TestAppContext) {
    let desk = scratch("recycle-bin-sample.kdbx");
    let access_root = desk.path.parent().expect("dir").join("access");
    let (app, cx) = open_app(desk.path.clone(), Some(access_root), cx);
    let (session, shell) = unlock(&app, cx);
    let detail = shell.read_with(cx, |s, _| s.detail());
    let id = result_id(&session, 0, cx);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.run_until_parked();
    assert_menu_actions_available("at the start", cx);

    // A new entry is saved: the editor's close drops its focused field.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("editor");
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Fresh entry", window, cx)));
    editor
        .update(cx, oxidevault_app::entry_editor::EntryEditor::done)
        .expect("done");
    cx.run_until_parked();
    assert!(detail.read_with(cx, |d, _| d.editor()).is_none());
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert_menu_actions_available("after a new entry is saved", cx);

    // Cancel.
    let id = result_id(&session, 0, cx);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    detail.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    cx.run_until_parked();
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("editor");
    editor.update(cx, oxidevault_app::entry_editor::EntryEditor::cancel);
    cx.run_until_parked();
    assert_menu_actions_available("after cancel", cx);

    // Delete (this vault has a recycle bin, so nothing is asked).
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.simulate_keystrokes("cmd-backspace");
    cx.run_until_parked();
    assert_menu_actions_available("after delete", cx);

    // A dialog closes.
    let id = result_id(&session, 0, cx);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        s.set_prompt(Some(Prompt::History(id)), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    assert_menu_actions_available("after a dialog closes", cx);

    // The local access screen closes.
    cx.dispatch_action(actions::LocalAccess);
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert_menu_actions_available("after the local access screen closes", cx);
}

/// The shell is hosted alone here, so nothing else (the app's own render) can hand focus back:
/// the shell's own focus-lost listener has to.
#[gpui::test]
async fn the_shell_takes_focus_back_when_a_focused_field_goes_away(cx: &mut TestAppContext) {
    let desk = scratch("interop-sample.kdbx");
    let (app, cx) = open_app(desk.path.clone(), None, cx);
    let (session, _) = unlock(&app, cx);
    let mut shell = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| Shell::new(session.clone(), window, cx));
        shell = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let shell = shell.expect("shell");
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    let id = result_id(&session, 0, cx);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    cx.run_until_parked();
    assert_menu_actions_available("when the shell opens", cx);

    // What closing the editor does to the focused field.
    cx.update(gpui::Window::blur);
    cx.run_until_parked();
    assert_eq!(
        focused(cx),
        Some(shell.read_with(cx, |s, _| s.focus_handle().clone())),
        "focus came back to the shell"
    );
    assert_menu_actions_available("after focus is lost", cx);
}
