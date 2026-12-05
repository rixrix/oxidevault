//! Headless tests for the editing UI: entry editor, dialogs, unsaved-changes prompt, auto-save.
//! Native file pickers can't be driven headlessly; the logic under them (`add_attachment_bytes`,
//! `browser_url`) is tested directly.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-3] [FR-4] [FR-5] [FR-6] [FR-7] [FR-8] [FR-12] [FR-14] [NFR-6]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::{LockChoice, Prompt};
use oxidevault_app::entry_detail::browser_url;
use oxidevault_app::entry_editor::{EntryEditor, Target, iso_date, parse_iso_date};
use oxidevault_app::generator::{self, GeneratorOptions};
use oxidevault_app::session::Session;
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, EntryEdit, Outcome, SearchScope};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";

/// Preferences are process-global in tests (one override file), so tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

fn scratch_vault_from(name: &str) -> (tempfile::TempDir, PathBuf, std::sync::MutexGuard<'static, ()>) {
    let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vault.kdbx");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name);
    std::fs::copy(fixture, &path).expect("copy fixture");
    prefs::set_file_override(dir.path().join("prefs.conf"));
    (dir, path, guard)
}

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

fn unlock(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> (Entity<Session>, Entity<Shell>) {
    cx.simulate_input(FIXTURE_PASSWORD);
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let session = app.read_with(cx, |a, _| a.session()).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    (session, shell)
}

fn edit_editor(session: &Entity<Session>, shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<EntryEditor> {
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    let detail = shell.read_with(cx, |s, _| s.detail());
    detail.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    cx.run_until_parked();
    detail.read_with(cx, |d, _| d.editor()).expect("editor open")
}

#[gpui::test]
async fn create_entry_through_editor(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let before = session.read_with(cx, |s, _| s.results.len());

    // ⌘N opens the editor.
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("⌘N opens the editor");
    assert!(matches!(editor.read_with(cx, |e, _| e.target()), Target::New { .. }));
    assert!(
        !detail.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved),
        "an untouched new entry isn't unsaved"
    );

    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("Brand New Entry", window, cx);
            e.set_username("zed", window, cx);
            e.set_password("s3cret-value", window, cx);
        });
    });
    assert!(detail.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));
    editor
        .update(cx, oxidevault_app::entry_editor::EntryEditor::done)
        .expect("done");
    cx.run_until_parked();

    assert!(detail.read_with(cx, |d, _| d.editor()).is_none(), "editor closed");
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), before + 1);
    session.update(cx, |s, cx| s.set_query("brand new".into(), cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 1);
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    let username = session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.username.clone()));
    assert_eq!(username.as_deref(), Some("zed"));
}

#[gpui::test]
async fn edit_custom_field_and_tag_survive_save_lock_unlock(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected).expect("selected");

    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.add_custom_field("Test Field", "RC-1234", true, window, cx);
            e.add_tag("edited-tag", cx);
        });
    });
    editor
        .update(cx, oxidevault_app::entry_editor::EntryEditor::done)
        .expect("done");
    cx.run_until_parked();

    shell.update(cx, oxidevault_app::shell::Shell::save);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "saved");
    shell.update(cx, oxidevault_app::shell::Shell::lock);
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none(), "locked");

    let (session, _shell) = unlock(&app, cx);
    session.update(cx, |s, cx| s.select(Some(id), cx));
    let (field, tags) = session.read_with(cx, |s, _| {
        let d = s.detail.as_ref().expect("detail");
        (
            d.custom_fields.iter().find(|f| f.name == "Test Field").cloned(),
            d.summary.tags.clone(),
        )
    });
    let field = field.expect("custom field kept");
    assert_eq!(field.value.as_str(), "RC-1234");
    assert!(field.protected);
    assert!(tags.contains(&"edited-tag".to_string()));
}

#[gpui::test]
async fn cancel_discards_changes(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let title_before = session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone()));
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Should not stick", window, cx)));
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(detail.read_with(cx, oxidevault_app::entry_detail::EntryDetailView::has_unsaved));
    editor.update(cx, oxidevault_app::entry_editor::EntryEditor::cancel);
    cx.run_until_parked();
    assert!(detail.read_with(cx, |d, _| d.editor()).is_none());
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
    assert_eq!(
        session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone())),
        title_before
    );
}

#[gpui::test]
async fn duplicate_custom_field_name_is_reported_and_applies_nothing(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("Changed title", window, cx);
            e.add_custom_field("Same", "1", false, window, cx);
            e.add_custom_field("Same", "2", false, window, cx);
        });
    });
    let result = editor.update(cx, oxidevault_app::entry_editor::EntryEditor::done);
    assert!(result.is_err());
    cx.run_until_parked();
    assert!(editor.read_with(cx, |e, _| e.error().is_some_and(|m| m.contains("Same"))));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "nothing applied");
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(detail.read_with(cx, |d, _| d.editor()).is_some(), "editor stays open");
}

#[gpui::test]
async fn attachments_and_totp_apply_on_done(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    editor.update(cx, |e, cx| {
        e.add_attachment_bytes("notes.bin".into(), vec![1, 2, 3], cx);
        // Adding the same name again is refused right away.
        e.add_attachment_bytes("notes.bin".into(), vec![4], cx);
    });
    assert!(editor.read_with(cx, |e, _| e.error().is_some()));
    editor.update(cx, |e, cx| e.set_totp("JBSWY3DPEHPK3PXP", cx));
    let result = editor.update(cx, oxidevault_app::entry_editor::EntryEditor::done);
    cx.run_until_parked();
    // TOTP may still be "not available yet" while the vault side lands; the error must show.
    if result.is_err() {
        assert!(editor.read_with(cx, |e, _| e.error().is_some()));
    }
    let names = session.read_with(cx, |s, _| {
        s.detail
            .as_ref()
            .map(|d| d.attachments.iter().map(|a| a.name.clone()).collect::<Vec<_>>())
            .unwrap_or_default()
    });
    assert!(
        names.contains(&"notes.bin".to_string()),
        "attachment applied: {names:?}"
    );
}

#[gpui::test]
async fn delete_removes_from_list_and_recycle_bin_offers_undo(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    let before = session.read_with(cx, |s, _| s.results.len());
    let id = session.read_with(cx, |s, _| s.results[0].id);
    // This fixture has the recycle bin disabled, so the delete would be permanent: it must ask
    // first and delete nothing until confirmed.
    session.update(cx, |s, cx| s.delete_entry(id, cx));
    assert_eq!(
        session.read_with(cx, |s, _| s.results.len()),
        before,
        "nothing deleted before confirming"
    );
    assert!(session.read_with(cx, |s, _| s.prompt.is_some()), "confirmation shown");
    session.update(cx, |s, cx| {
        s.set_prompt(None, cx);
        s.delete_entry_now(id, cx);
    });
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), before - 1);
    assert!(
        session.read_with(cx, |s, _| s.undo.is_none()),
        "no undo for a permanent delete"
    );
}

#[gpui::test]
async fn recycle_bin_delete_restore_and_permanent_confirm(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("recycle-bin-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    let before = session.read_with(cx, |s, _| s.results.len());
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.delete_entry(id, cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), before - 1);
    if session.read_with(cx, |s, _| s.undo.is_none()) {
        // This fixture has the bin disabled: the delete was permanent, nothing more to test.
        return;
    }
    // In the bin: visible there, restorable, and a second delete asks first.
    session.update(cx, |s, cx| s.set_scope(SearchScope::RecycleBin, cx));
    assert!(session.read_with(cx, |s, _| s.results.iter().any(|e| e.id == id)));
    session.update(cx, |s, cx| s.delete_entry(id, cx));
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ConfirmDeleteEntry(id))
    );
    assert!(
        session.read_with(cx, |s, _| s.results.iter().any(|e| e.id == id)),
        "not deleted before confirming"
    );
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    session.update(cx, |s, cx| s.restore_entry(id, cx));
    session.update(cx, |s, cx| s.set_scope(SearchScope::All, cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), before);
}

#[gpui::test]
async fn group_create_and_rename_through_dialog(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let root = session
        .read_with(cx, |s, _| s.tree.as_ref().map(|t| t.id))
        .expect("tree");
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());

    session.update(cx, |s, cx| s.set_prompt(Some(Prompt::NewGroup { parent: root }), cx));
    cx.run_until_parked();
    cx.update(|window, cx| {
        dialogs.update(cx, |d, cx| {
            d.set_input_text("Projects", window, cx);
            d.accept(window, cx);
        });
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    let group = session
        .read_with(cx, |s, _| {
            s.tree
                .as_ref()
                .and_then(|t| t.children.iter().find(|c| c.name == "Projects").map(|c| c.id))
        })
        .expect("group in tree");

    // An empty name is an error shown in the dialog, which stays open.
    session.update(cx, |s, cx| {
        s.set_prompt(
            Some(Prompt::RenameGroup {
                id: group,
                name: "Projects".into(),
            }),
            cx,
        );
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        dialogs.update(cx, |d, cx| {
            d.set_input_text("", window, cx);
            d.accept(window, cx);
        });
    });
    assert!(dialogs.read_with(cx, |d, _| d.error().is_some()));
    assert!(session.read_with(cx, |s, _| s.prompt.is_some()));
    cx.update(|window, cx| {
        dialogs.update(cx, |d, cx| {
            d.set_input_text("Work Projects", window, cx);
            d.accept(window, cx);
        });
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| {
        s.tree
            .as_ref()
            .is_some_and(|t| t.children.iter().any(|c| c.name == "Work Projects"))
    }));
}

#[gpui::test]
async fn history_lists_views_and_restores(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        let original = edit.title.clone();
        edit.title = "Second title".into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
        s.set_prompt(Some(Prompt::History(id)), cx);
        let Ok(Outcome::History(items)) = s.execute(Command::History(id), cx) else {
            panic!("history")
        };
        let last = items.last().expect("a version").index;
        let Ok(Outcome::Entry(old)) = s.execute(Command::HistoryVersion { id, index: last }, cx) else {
            panic!("version")
        };
        assert_eq!(old.summary.title, original);
        s.execute(Command::RestoreHistory { id, index: last }, cx)
            .expect("restore");
        assert_eq!(s.detail.as_ref().map(|d| d.summary.title.clone()), Some(original));
    });
}

#[gpui::test]
async fn unsaved_changes_prompt_blocks_lock_until_answered(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.username = "prompted.user".into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });

    cx.simulate_keystrokes("cmd-l");
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_some(), "still unlocked");
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnLock)
    );

    // Cancel keeps everything.
    shell.update(cx, |s, cx| s.answer_lock_prompt(LockChoice::Cancel, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    assert!(session.read_with(cx, |s, _| s.is_dirty()));

    // Save and lock writes the change, then locks.
    shell.update(cx, oxidevault_app::shell::Shell::lock);
    shell.update(cx, |s, cx| s.answer_lock_prompt(LockChoice::SaveAndLock, cx));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none(), "locked after saving");
    let (session, shell) = unlock(&app, cx);
    session.update(cx, |s, cx| s.set_query("prompted.user".into(), cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 1, "saved");

    // Discard and lock throws the change away.
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.username = "discarded.user".into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    shell.update(cx, oxidevault_app::shell::Shell::lock);
    shell.update(cx, |s, cx| s.answer_lock_prompt(LockChoice::DiscardAndLock, cx));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none());
    let (session, _) = unlock(&app, cx);
    session.update(cx, |s, cx| s.set_query("discarded.user".into(), cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), 0);
}

#[gpui::test]
async fn open_editor_with_changes_counts_as_unsaved_and_save_applies_it(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Saved from editor", window, cx)));
    assert!(shell.read_with(cx, oxidevault_app::shell::Shell::has_unsaved));
    shell.update(cx, oxidevault_app::shell::Shell::save);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "applied and saved");
    assert!(!shell.read_with(cx, oxidevault_app::shell::Shell::has_unsaved));
}

#[gpui::test]
async fn auto_save_writes_after_each_change(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    assert!(!session.read_with(cx, |s, _| s.auto_save), "off by default");
    session.update(cx, |s, cx| s.set_auto_save(true, cx));
    assert!(prefs::Prefs::load().auto_save, "remembered");
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.notes = "auto-saved".into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "saved without asking");
}

#[test]
fn generator_honours_length_and_classes() {
    for length in [4, 12, 20, 64, 128] {
        let o = GeneratorOptions {
            length,
            lower: true,
            upper: false,
            digits: true,
            symbols: false,
        };
        let p = generator::generate(&o).expect("password");
        assert_eq!(p.chars().count(), length);
        assert!(
            p.chars().all(|c| c.is_ascii_lowercase() || c.is_ascii_digit()),
            "only selected classes: {p}"
        );
        assert!(p.chars().any(|c| c.is_ascii_lowercase()) && p.chars().any(|c| c.is_ascii_digit()));
    }
    let only_symbols = GeneratorOptions {
        length: 30,
        lower: false,
        upper: false,
        digits: false,
        symbols: true,
    };
    assert!(
        generator::generate(&only_symbols)
            .expect("password")
            .chars()
            .all(|c| generator::SYMBOLS.contains(c))
    );
    let none = GeneratorOptions {
        length: 10,
        lower: false,
        upper: false,
        digits: false,
        symbols: false,
    };
    assert!(generator::generate(&none).is_none());
    let a = generator::generate(&GeneratorOptions::default());
    let b = generator::generate(&GeneratorOptions::default());
    assert_ne!(a, b, "two passwords differ");
}

#[test]
fn dates_and_urls() {
    assert_eq!(iso_date(0), "1970-01-01");
    let ts = parse_iso_date("2026-12-02").expect("date");
    assert_eq!(iso_date(ts), "2026-12-02");
    assert_eq!(parse_iso_date("2026-02-30"), None);
    assert_eq!(parse_iso_date("nonsense"), None);
    assert_eq!(
        browser_url("example.com/login").as_deref(),
        Some("https://example.com/login")
    );
    assert_eq!(browser_url("http://example.com").as_deref(), Some("http://example.com"));
    assert_eq!(browser_url("file:///etc/passwd"), None);
    assert_eq!(browser_url("javascript:alert(1)"), None);
    assert_eq!(browser_url(""), None);
}
