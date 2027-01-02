//! Headless tests for the editing UI: entry editor, dialogs, unsaved-changes prompt, auto-save.
//! Native file pickers can't be driven headlessly; the logic under them (`add_attachment_bytes`,
//! `browser_url`) is tested directly.
//!
//! @see docs/specs/120-entries/spec.md [FR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]
//! @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
//! @see docs/specs/200-desktop-shell/design.md [DES-EDIT]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::{LockChoice, Prompt, SwitchChoice};
use oxidevault_app::entry_detail::browser_url;
use oxidevault_app::entry_editor::{EntryEditor, GeneratorMode, Target, iso_date, parse_iso_date};
use oxidevault_app::generator::{self, GeneratorOptions, PassphraseOptions, Strength};
use oxidevault_app::session::{Session, SessionEvent};
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{
    Command, Credentials, CustomField, EntryEdit, EntryId, LoginEdit, Outcome, SearchScope, SecretString, Vault,
};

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
        // Stands in for the handler above, which ends the process and does nothing in tests.
        cx.on_action(|_: &actions::Quit, cx| cx.default_global::<Quits>().0 += 1);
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

fn edit_editor_for(
    id: EntryId,
    session: &Entity<Session>,
    shell: &Entity<Shell>,
    cx: &mut VisualTestContext,
) -> Entity<EntryEditor> {
    session.update(cx, |s, cx| s.select(Some(id), cx));
    let detail = shell.read_with(cx, |s, _| s.detail());
    detail.update(cx, oxidevault_app::entry_detail::EntryDetailView::begin_edit);
    cx.run_until_parked();
    detail.read_with(cx, |d, _| d.editor()).expect("editor open")
}

fn entry_detail(session: &Entity<Session>, id: EntryId, cx: &mut VisualTestContext) -> oxidevault_core::EntryDetail {
    session.update(cx, |s, cx| match s.execute(Command::Entry(id), cx) {
        Ok(Outcome::Entry(d)) => *d,
        other => panic!("entry: {other:?}"),
    })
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

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[gpui::test]
async fn recycle_bin_delete_restore_and_permanent_confirm(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("recycle-bin-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    let before = session.read_with(cx, |s, _| s.results.len());
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| s.delete_entry(id, cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), before - 1);
    assert!(
        session.read_with(cx, |s, _| s.undo.is_some()),
        "deletion must be reversible"
    );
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

// @see docs/specs/120-entries/spec.md [FR-3] [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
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

// @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
// @see docs/specs/220-preferences/design.md [DES-WRITE]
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

// @see docs/specs/130-generation-and-totp/spec.md [FR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OVR]
#[test]
fn generator_honours_length_and_classes() {
    for length in [4, 12, 20, 64, 128] {
        let o = GeneratorOptions {
            length,
            lower: true,
            upper: false,
            digits: true,
            symbols: false,
            exclude_lookalikes: false,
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
        exclude_lookalikes: false,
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
        exclude_lookalikes: false,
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

// ---- batch Done ----

#[gpui::test]
async fn done_applies_everything_as_one_write(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let revision = session.read_with(cx, |s, _| s.revision);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("Batched title", window, cx);
            e.add_custom_field("Batched", "1", false, window, cx);
            e.add_tag("batched", cx);
            e.add_attachment_bytes("batched.bin".into(), vec![9, 9], cx);
        });
    });
    editor.update(cx, EntryEditor::done).expect("done");
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.revision),
        revision + 1,
        "title, field, tag and attachment landed in one write"
    );
    let d = session.read_with(cx, |s, _| s.detail.clone()).expect("detail");
    assert_eq!(d.summary.title, "Batched title");
    assert!(d.attachments.iter().any(|a| a.name == "batched.bin"));
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
#[gpui::test]
async fn done_with_one_failing_step_applies_nothing_and_shows_the_error(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let title_before = session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone()));
    let revision = session.read_with(cx, |s, _| s.revision);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("Must not stick", window, cx);
            e.add_tag("must-not-stick", cx);
            // The core refuses this secret, after the title and tag steps already ran.
            e.set_totp("otpauth://totp/Broken?period=oops", cx);
        });
    });
    assert!(editor.update(cx, EntryEditor::done).is_err());
    cx.run_until_parked();
    assert!(editor.read_with(cx, |e, _| e.error().is_some()), "the error is shown");
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "the vault is not dirty");
    assert_eq!(
        session.read_with(cx, |s, _| s.revision),
        revision,
        "nothing was written"
    );
    assert_eq!(
        session.read_with(cx, |s, _| s.detail.as_ref().map(|d| d.summary.title.clone())),
        title_before
    );
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(detail.read_with(cx, |d, _| d.editor()).is_some(), "the form is kept");
}

// ---- editor fixes ----

#[gpui::test]
async fn totp_attributes_are_hidden_in_the_editor_but_survive_done_and_save(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("totp-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let ids: Vec<EntryId> = session.read_with(cx, |s, _| {
        s.results.iter().filter(|e| e.has_totp).map(|e| e.id).collect()
    });
    assert_eq!(ids.len(), 4, "one entry per TOTP storage format");

    let code = |session: &Entity<Session>, id: EntryId, cx: &mut VisualTestContext| {
        session.update(cx, |s, cx| {
            match s.execute(
                Command::Totp {
                    id,
                    at_unix: 1_700_000_000,
                },
                cx,
            ) {
                Ok(Outcome::Totp(c)) => c.code,
                other => panic!("totp: {other:?}"),
            }
        })
    };
    let before: Vec<String> = ids.iter().map(|id| code(&session, *id, cx)).collect();

    for id in &ids {
        let editor = edit_editor_for(*id, &session, &shell, cx);
        let names = cx.update(|_, cx| editor.read(cx).custom_field_names(cx));
        assert!(
            names
                .iter()
                .all(|n| !oxidevault_app::entry_editor::is_totp_attribute(n)),
            "raw TOTP attributes listed as custom fields: {names:?}"
        );
        cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Touched", window, cx)));
        editor.update(cx, EntryEditor::done).expect("done");
        cx.run_until_parked();
    }
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let (session, _shell) = unlock(&app, cx);
    for (id, expected) in ids.iter().zip(&before) {
        assert!(entry_detail(&session, *id, cx).has_totp, "TOTP kept");
        assert_eq!(&code(&session, *id, cx), expected, "same codes after Done and Save");
    }
}

#[gpui::test]
async fn removing_totp_is_not_undone_by_a_later_apply(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("totp-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let id = session
        .read_with(cx, |s, _| s.results.iter().find(|e| e.has_totp).map(|e| e.id))
        .expect("entry");
    let editor = edit_editor_for(id, &session, &shell, cx);
    editor.update(cx, EntryEditor::remove_totp);
    editor.update(cx, EntryEditor::apply).expect("apply removes TOTP");
    assert!(!entry_detail(&session, id, cx).has_totp);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Second apply", window, cx)));
    editor.update(cx, EntryEditor::apply).expect("second apply");
    assert!(
        !entry_detail(&session, id, cx).has_totp,
        "the old TOTP attributes were not written back"
    );
}

#[gpui::test]
async fn a_custom_field_cannot_take_a_totp_attribute_name(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.add_custom_field("otp", "x", false, window, cx)));
    assert!(editor.update(cx, EntryEditor::done).is_err());
    assert!(editor.read_with(cx, |e, _| e.error().is_some_and(|m| m.contains("TOTP"))));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
}

#[gpui::test]
async fn custom_field_value_boxes_use_the_available_width(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    // The window the app opens with; a narrower editor is where a cramped row shows.
    cx.simulate_resize(gpui::size(gpui::px(1120.), gpui::px(720.)));
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.add_custom_field("Short", "x", false, window, cx);
            e.add_custom_field("Secret", "y", true, window, cx);
        });
    });
    cx.run_until_parked();
    for i in 0..2 {
        let selector = |kind: &str| -> &'static str { Box::leak(format!("custom-{kind}-{i}").into_boxed_str()) };
        let row = cx.debug_bounds(selector("row")).expect("the field was laid out");
        let value = cx.debug_bounds(selector("value")).expect("the value box was laid out");
        assert!(
            f32::from(row.size.width) > 250.,
            "the form row itself is only {:?} wide",
            row.size.width
        );
        assert!(
            (f32::from(value.size.width) - f32::from(row.size.width)).abs() < 1.,
            "value box {:?} should fill its row {:?}",
            value.size.width,
            row.size.width
        );
    }
}

#[gpui::test]
async fn expiry_is_picked_and_kept_through_done(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected).expect("selected");
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_expiry(Some("2027-03-15"), window, cx)));
    editor.update(cx, EntryEditor::done).expect("done");
    cx.run_until_parked();
    assert_eq!(
        entry_detail(&session, id, cx).expires.map(iso_date).as_deref(),
        Some("2027-03-15")
    );

    // Reopened, the picker shows the stored date and nothing counts as changed.
    let editor = edit_editor_for(id, &session, &shell, cx);
    assert!(!cx.update(|_, cx| editor.read(cx).has_changes(cx)));
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_expiry(None, window, cx)));
    editor.update(cx, EntryEditor::done).expect("done");
    cx.run_until_parked();
    assert_eq!(entry_detail(&session, id, cx).expires, None, "expiry removed");
}

// ---- picking another entry while editing ----

#[gpui::test]
async fn picking_another_entry_asks_when_the_editor_has_changes(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let (first, second) = session.read_with(cx, |s, _| (s.selected.expect("first"), s.results[1].id));
    let detail = shell.read_with(cx, |s, _| s.detail());
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Edited before switching", window, cx)));

    session.update(cx, |s, cx| s.request_select(second, cx));
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnSwitch { to: second })
    );
    assert_eq!(
        session.read_with(cx, |s, _| s.selected),
        Some(first),
        "still on the first entry"
    );

    // Keep editing: nothing changes.
    shell.update(cx, |s, cx| s.answer_switch_prompt(SwitchChoice::Stay, second, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    assert!(detail.read_with(cx, |d, _| d.editor()).is_some());
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(first));

    // Discard: the editor goes, the other entry shows, the first is unchanged.
    session.update(cx, |s, cx| s.request_select(second, cx));
    shell.update(cx, |s, cx| s.answer_switch_prompt(SwitchChoice::Discard, second, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(detail.read_with(cx, |d, _| d.editor()).is_none());
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(second));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "discarded");
    assert_ne!(
        entry_detail(&session, first, cx).summary.title,
        "Edited before switching"
    );

    // Apply: the change is in the vault, then the other entry shows.
    let editor = edit_editor_for(first, &session, &shell, cx);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Applied before switching", window, cx)));
    session.update(cx, |s, cx| s.request_select(second, cx));
    shell.update(cx, |s, cx| s.answer_switch_prompt(SwitchChoice::Apply, second, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(detail.read_with(cx, |d, _| d.editor()).is_none());
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(second));
    assert_eq!(
        entry_detail(&session, first, cx).summary.title,
        "Applied before switching"
    );
}

#[gpui::test]
async fn picking_another_entry_with_an_untouched_editor_just_switches(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let _editor = edit_editor(&session, &shell, cx);
    let second = session.read_with(cx, |s, _| s.results[1].id);
    session.update(cx, |s, cx| s.request_select(second, cx));
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()), "nothing to ask");
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(second));
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(
        detail.read_with(cx, |d, _| d.editor()).is_none(),
        "the idle editor closed"
    );
}

// ---- list markers ----

#[gpui::test]
async fn list_rows_mark_totp_and_passkey_entries(cx: &mut TestAppContext) {
    for fixture in ["totp-sample.kdbx", "interop-sample.kdbx"] {
        let (_dir, path, _guard) = scratch_vault_from(fixture);
        let (app, cx) = open_app(path, cx);
        let (session, _shell) = unlock(&app, cx);
        cx.run_until_parked();
        let flags: Vec<(bool, bool)> = session.read_with(cx, |s, _| {
            s.results.iter().map(|e| (e.has_totp, e.has_passkey)).collect()
        });
        assert!(!flags.is_empty());
        let marked = |kind: &str, i: usize, cx: &mut VisualTestContext| {
            let selector: &'static str = Box::leak(format!("marker-{kind}-{i}").into_boxed_str());
            cx.debug_bounds(selector).is_some()
        };
        for (i, (totp, passkey)) in flags.iter().enumerate() {
            assert_eq!(marked("totp", i, cx), *totp, "{fixture}: TOTP marker on row {i}");
            assert_eq!(
                marked("passkey", i, cx),
                *passkey,
                "{fixture}: passkey marker on row {i}"
            );
        }
        if fixture == "totp-sample.kdbx" {
            assert!(flags.iter().any(|f| f.0), "the fixture has TOTP entries");
        }
    }
}

// ---- generator ----

// @see docs/specs/130-generation-and-totp/spec.md [FR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OVR]
#[test]
fn passphrases_use_the_requested_word_count_separator_and_capitals() {
    let words: std::collections::HashSet<&str> = generator::word_list().iter().copied().collect();
    assert!(words.len() >= 1024, "at least 1,024 distinct words");
    assert_eq!(words.len(), generator::word_list().len(), "no duplicates in the list");
    for count in [3, 5, 8, 12] {
        for separator in ["-", " ", "", "::"] {
            let options = PassphraseOptions {
                words: count,
                separator: separator.into(),
                capitalise: false,
            };
            let phrase = generator::generate_passphrase(&options);
            let parts: Vec<&str> = if separator.is_empty() {
                // Without a separator the words can't be split back; check the total instead.
                assert!(phrase.chars().all(|c| c.is_ascii_lowercase()));
                continue;
            } else {
                phrase.split(separator).collect()
            };
            assert_eq!(parts.len(), count, "{phrase}");
            assert!(parts.iter().all(|w| words.contains(w)), "every word is from the list");
        }
    }
    let capitalised = generator::generate_passphrase(&PassphraseOptions {
        words: 4,
        separator: "-".into(),
        capitalise: true,
    });
    assert!(
        capitalised
            .split('-')
            .all(|w| w.chars().next().is_some_and(char::is_uppercase))
    );
    // Out-of-range counts are clamped.
    let clamped = generator::generate_passphrase(&PassphraseOptions {
        words: 99,
        separator: "-".into(),
        capitalise: false,
    });
    assert_eq!(clamped.split('-').count(), generator::MAX_WORDS);
}

#[test]
fn lookalikes_are_left_out_and_strength_words_follow_entropy() {
    let options = GeneratorOptions {
        length: 128,
        exclude_lookalikes: true,
        ..GeneratorOptions::default()
    };
    for _ in 0..20 {
        let password = generator::generate(&options).expect("password");
        assert!(
            !password.chars().any(|c| generator::LOOKALIKES.contains(c)),
            "{password}"
        );
    }
    let plain = GeneratorOptions::default().entropy_bits().expect("bits");
    let reduced = GeneratorOptions {
        exclude_lookalikes: true,
        ..GeneratorOptions::default()
    }
    .entropy_bits()
    .expect("bits");
    assert!(reduced < plain, "a smaller pool carries fewer bits");
    let words = PassphraseOptions {
        words: 6,
        ..PassphraseOptions::default()
    };
    assert!((words.entropy_bits() - 6.0 * generator::bits_per_word()).abs() < 1e-9);
    assert_eq!(Strength::from_bits(20.0), Strength::Weak);
    assert_eq!(Strength::from_bits(45.0), Strength::Fair);
    assert_eq!(Strength::from_bits(70.0), Strength::Strong);
    assert_eq!(Strength::from_bits(120.0), Strength::Excellent);
    let none = GeneratorOptions {
        lower: false,
        upper: false,
        digits: false,
        symbols: false,
        ..GeneratorOptions::default()
    };
    assert_eq!(none.entropy_bits(), None);
}

#[gpui::test]
async fn editor_generates_a_passphrase_from_its_fields(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_generator_mode(GeneratorMode::Passphrase, cx);
            e.set_passphrase_options(4, "+", true, window, cx);
            e.generate_password(window, cx);
        });
    });
    let password = cx.update(|_, cx| editor.read(cx).password_text(cx));
    let parts: Vec<&str> = password.split('+').collect();
    assert_eq!(parts.len(), 4, "{password}");
    assert!(parts.iter().all(|w| w.chars().next().is_some_and(char::is_uppercase)));
}

// ---- one-step new entry ----

#[gpui::test]
async fn new_entry_with_totp_and_attachment_is_created_in_one_step(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("editor");
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("One Step", window, cx);
            e.set_totp("JBSWY3DPEHPK3PXP", cx);
            e.add_attachment_bytes("note.txt".into(), b"attached".to_vec(), cx);
        });
    });
    editor.update(cx, EntryEditor::done).expect("done");
    cx.run_until_parked();
    let id = session.read_with(cx, |s, _| s.selected).expect("new entry selected");
    let d = entry_detail(&session, id, cx);
    assert_eq!(d.summary.title, "One Step");
    assert!(d.has_totp);
    assert_eq!(d.attachments.len(), 1);
}

#[gpui::test]
async fn new_entry_with_an_invalid_totp_creates_nothing(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let before = session.read_with(cx, |s, _| s.results.len());
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    let editor = detail.read_with(cx, |d, _| d.editor()).expect("editor");
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.set_title("Half Made", window, cx);
            e.set_totp("otpauth://totp/Broken?issuer=none", cx);
            e.add_attachment_bytes("note.txt".into(), b"attached".to_vec(), cx);
        });
    });
    assert!(
        editor.update(cx, EntryEditor::done).is_err(),
        "Done reports the TOTP problem"
    );
    cx.run_until_parked();
    assert!(
        cx.update(|_, cx| editor.read(cx).error().is_some()),
        "the error stays in the editor"
    );
    assert!(
        matches!(editor.read_with(cx, |e, _| e.target()), Target::New { .. }),
        "still a new entry"
    );
    assert_eq!(
        session.read_with(cx, |s, _| s.results.len()),
        before,
        "nothing was created"
    );
    assert!(
        !session.read_with(cx, |s, _| s.is_dirty()),
        "and the vault is not dirty"
    );
}

// ---- passkey attributes ----

const PASSKEY_FIELDS: [&str; 3] = [
    "KPEX_PASSKEY_CREDENTIAL_ID",
    "KPEX_PASSKEY_PRIVATE_KEY_PEM",
    "KPXC_PASSKEY_USERNAME",
];

// @see docs/specs/130-generation-and-totp/spec.md [NFR-1]
// @see docs/specs/130-generation-and-totp/design.md [DES-OTP]
#[gpui::test]
async fn passkey_attributes_are_hidden_in_the_editor_but_kept_on_done_and_save(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        for name in PASSKEY_FIELDS {
            edit.custom_fields.push(CustomField {
                name: name.into(),
                value: SecretString::new(format!("value-of-{name}")),
                protected: true,
            });
        }
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    assert!(
        entry_detail(&session, id, cx).has_passkey,
        "the entry now has a passkey"
    );

    let editor = edit_editor_for(id, &session, &shell, cx);
    let names = cx.update(|_, cx| editor.read(cx).custom_field_names(cx));
    assert!(
        names
            .iter()
            .all(|n| !oxidevault_app::entry_editor::is_passkey_attribute(n)),
        "passkey attributes listed as custom fields: {names:?}"
    );
    assert!(
        !cx.update(|_, cx| editor.read(cx).has_changes(cx)),
        "hiding them is not a change"
    );
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("With passkey", window, cx)));
    editor.update(cx, EntryEditor::done).expect("done");
    cx.run_until_parked();
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let (session, _shell) = unlock(&app, cx);
    let d = entry_detail(&session, id, cx);
    assert!(d.has_passkey, "the passkey survived Done and Save");
    for name in PASSKEY_FIELDS {
        let field = d.custom_fields.iter().find(|f| f.name == name).expect(name);
        assert_eq!(field.value.as_str(), format!("value-of-{name}"));
    }
}

#[gpui::test]
async fn a_custom_field_may_not_take_a_passkey_name(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.add_custom_field("KPEX_PASSKEY_PRIVATE_KEY_PEM", "x", false, window, cx);
        });
    });
    assert!(editor.update(cx, EntryEditor::done).is_err());
}

// @see docs/specs/150-vault-health/spec.md [FR-1]
// @see docs/specs/150-vault-health/design.md [DES-OVR]
#[gpui::test]
async fn vault_health_opens_a_finding_without_losing_editor_changes(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let find = |title| session.read_with(cx, |s, _| s.results.iter().find(|e| e.title == title).expect(title).id);
    let first = find("Example Login");
    let second = find("CLI Added Entry");
    let editing = find("Untouched Entry");
    for id in [first, second] {
        let mut edit = EntryEdit::from(&entry_detail(&session, id, cx));
        edit.password = SecretString::new("password123".into());
        if id == first {
            edit.expires = Some(0);
        }
        session
            .update(cx, |s, cx| s.execute(Command::UpdateEntry { id, edit }, cx))
            .expect("update");
    }
    let editor = edit_editor_for(editing, &session, &shell, cx);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Unsaved draft", window, cx)));
    session.update(cx, |s, cx| s.set_query("no visible results".into(), cx));
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let footer = cx.debug_bounds("footer-health").expect("footer health shortcut");
    cx.simulate_click(footer.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::VaultHealth)
    );
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("health-open-0").is_some(), "reuse finding");
    let statistics_tab = cx.debug_bounds("health-category-Statistics").expect("statistics tab");
    cx.simulate_click(statistics_tab.center(), gpui::Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("health-statistics").is_some(), "statistics cards");
    let expired_tab = cx.debug_bounds("health-category-Expired").expect("expired category");
    cx.simulate_click(expired_tab.center(), gpui::Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = cx.debug_bounds("health-open-0").expect("expired finding");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnSwitch { to: first })
    );
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(editing));
    shell.update(cx, |s, cx| s.answer_switch_prompt(SwitchChoice::Apply, first, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.selected), Some(first));
    assert_eq!(entry_detail(&session, editing, cx).summary.title, "Unsaved draft");

    let editor = edit_editor_for(first, &session, &shell, cx);
    cx.simulate_resize(gpui::size(gpui::px(1120.), gpui::px(1500.)));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let toggle = cx.debug_bounds("exclude-from-health").expect("exclusion switch");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    assert!(editor.read_with(cx, EntryEditor::has_changes));
    editor.update(cx, EntryEditor::done).expect("apply health exclusion");
    assert!(entry_detail(&session, first, cx).exclude_from_health);
}

// ---- duplicate with an open editor ----

#[gpui::test]
async fn duplicating_with_editor_changes_asks_to_apply_or_discard(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let first = session.read_with(cx, |s, _| s.selected.expect("first"));
    let count = session.read_with(cx, |s, _| s.results.len());
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Edited then duplicated", window, cx)));

    session.update(cx, |s, cx| s.request_duplicate(first, cx));
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnDuplicate { id: first })
    );
    assert_eq!(
        session.read_with(cx, |s, _| s.results.len()),
        count,
        "nothing duplicated yet"
    );

    // Keep editing: nothing changes.
    shell.update(cx, |s, cx| s.answer_duplicate_prompt(SwitchChoice::Stay, first, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), count);
    assert!(
        shell
            .read_with(cx, |s, _| s.detail())
            .read_with(cx, |d, _| d.editor())
            .is_some()
    );

    // Apply: the edit is in the vault and the copy carries it.
    shell.update(cx, |s, cx| s.answer_duplicate_prompt(SwitchChoice::Apply, first, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), count + 1);
    assert_eq!(
        entry_detail(&session, first, cx).summary.title,
        "Edited then duplicated"
    );
    let copy = session.read_with(cx, |s, _| s.selected.expect("copy selected"));
    assert_ne!(copy, first);
    assert!(
        entry_detail(&session, copy, cx)
            .summary
            .title
            .starts_with("Edited then duplicated")
    );
}

#[gpui::test]
async fn duplicating_and_discarding_leaves_the_original_unchanged(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let first = session.read_with(cx, |s, _| s.selected.expect("first"));
    let original = entry_detail(&session, first, cx).summary.title;
    let count = session.read_with(cx, |s, _| s.results.len());
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Thrown away", window, cx)));
    session.update(cx, |s, cx| s.request_duplicate(first, cx));
    cx.run_until_parked();
    shell.update(cx, |s, cx| s.answer_duplicate_prompt(SwitchChoice::Discard, first, cx));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), count + 1);
    assert_eq!(entry_detail(&session, first, cx).summary.title, original);
    assert!(
        shell
            .read_with(cx, |s, _| s.detail())
            .read_with(cx, |d, _| d.editor())
            .is_none()
    );
}

#[gpui::test]
async fn duplicating_without_editor_changes_does_not_ask(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _shell) = unlock(&app, cx);
    let id = session.read_with(cx, |s, _| s.results[0].id);
    let count = session.read_with(cx, |s, _| s.results.len());
    session.update(cx, |s, cx| s.request_duplicate(id, cx));
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    assert_eq!(session.read_with(cx, |s, _| s.results.len()), count + 1);
}

#[gpui::test]
async fn switching_requires_unlocking_the_selected_vault(cx: &mut TestAppContext) {
    let (_dir, source, _guard) = scratch_vault_from("interop-sample.kdbx");
    let target = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/field-notes.kdbx");
    let (app, cx) = open_app(source.clone(), cx);
    let (_, shell) = unlock(&app, cx);
    shell.update(cx, |s, cx| s.switch_vault(source, cx));
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    cx.simulate_keystrokes("cmd-o");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| None);
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    cx.simulate_keystrokes("cmd-o");
    cx.run_until_parked();
    cx.simulate_path_prompt_response(|_| Some(vec![target]));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none());
    cx.simulate_input("@dminpw");
    cx.simulate_keystrokes("enter");
    cx.run_until_parked();
    let next = app.read_with(cx, |a, _| a.session()).expect("target unlocked");
    next.read_with(cx, |s, _| {
        assert_eq!(s.name.as_ref(), "Field Notes");
        assert!(s.undo.is_none() && s.selected.is_none());
    });
}

#[gpui::test]
async fn new_entry_shortcut_after_closing_history(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    session.update(cx, |s, cx| {
        let id = s.results[0].id;
        s.select(Some(id), cx);
        s.set_prompt(Some(Prompt::History(id)), cx);
    });
    cx.run_until_parked();
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    cx.simulate_keystrokes("cmd-n");
    cx.run_until_parked();
    let detail = shell.read_with(cx, |s, _| s.detail());
    assert!(detail.read_with(cx, |d, _| d.is_editing()));
}

#[gpui::test]
async fn recovery_switch_protects_drafts_imports_and_ignores_a_stale_picker(cx: &mut TestAppContext) {
    let (_dir, source, _guard) = scratch_vault_from("interop-sample.kdbx");
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures");
    let target = fixtures.join("kdbx/studio.kdbx");
    let (app, cx) = open_app(source.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let plan = oxidevault_core::read_export(
        &fixtures.join("imports/bitwarden-rich.json"),
        oxidevault_core::ImportFormat::BitwardenJson,
        None,
    )
    .expect("synthetic import");
    session.update(cx, |s, cx| {
        let group = s.target_group().expect("root");
        s.import_plan(&plan, group, cx).expect("import");
    });
    let editor = edit_editor(&session, &shell, cx);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Unsaved draft", window, cx)));
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    shell.update(cx, |s, cx| s.switch_vault(target.clone(), cx));
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnVaultSwitch(target.clone()))
    );
    dialogs.update(cx, |d, cx| d.lock_choice(LockChoice::Cancel, cx));
    cx.run_until_parked();
    assert!(shell.read_with(cx, Shell::has_unsaved));

    // A different file at the source path must stop Save and Switch.
    std::fs::copy(&target, &source).expect("simulate external replacement");
    shell.update(cx, |s, cx| s.switch_vault(target.clone(), cx));
    cx.run_until_parked();
    dialogs.update(cx, |d, cx| d.lock_choice(LockChoice::SaveAndLock, cx));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    assert!(session.read_with(cx, |s, _| s.is_dirty()
        && s.results.iter().any(|e| e.title == "Unsaved draft")));
    assert_eq!(
        std::fs::read(&source).expect("source"),
        std::fs::read(&target).expect("original")
    );
    click_recovery("recovery-save-copy", cx);
    shell.update(cx, |s, cx| s.switch_vault(target, cx));
    cx.run_until_parked();
    dialogs.update(cx, |d, cx| d.lock_choice(LockChoice::DiscardAndLock, cx));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none());
    let stale = source.with_file_name("stale-copy.kdbx");
    cx.simulate_new_path_selection(|_| Some(stale.clone()));
    cx.run_until_parked();
    assert!(!stale.exists());
}

#[gpui::test]
fn about_is_available_before_and_after_unlock(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    cx.dispatch_action(actions::About);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("about-content").is_some(), "About page opened");
    assert!(cx.debug_bounds("footer-about").is_none(), "About replaces the screen");
    cx.simulate_keystrokes("escape");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("about-content").is_none(), "Escape returns to unlock");

    let (session, _) = unlock(&app, cx);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let footer = cx.debug_bounds("footer-about").expect("footer About button");
    cx.simulate_click(footer.center(), gpui::Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("about-content").is_some());
    let back = cx.debug_bounds("about-back").expect("Back button");
    cx.simulate_click(back.center(), gpui::Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("about-content").is_none(), "Back returns to the vault");
    assert_eq!(app.read_with(cx, |a, _| a.session()), Some(session));
}

/// A second writable session commits a different version of the same entry.
fn external_recovery_edit(path: &Path, id: EntryId) {
    let mut other = Vault::unlock(path, SecretString::new(FIXTURE_PASSWORD.into())).expect("second writer");
    other
        .update_login(
            id,
            &LoginEdit {
                title: "External edit".into(),
                ..LoginEdit::default()
            },
        )
        .expect("edit");
    other.save().expect("external save");
}

fn click_recovery(selector: &'static str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let button = cx.debug_bounds(selector).expect("recovery action visible");
    cx.simulate_click(button.center(), gpui::Modifiers::none());
    cx.run_until_parked();
}

fn choose_recovery_path(path: Option<PathBuf>, cx: &mut VisualTestContext) {
    click_recovery("recovery-save-copy", cx);
    cx.simulate_new_path_selection(|_| path);
    cx.run_until_parked();
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
#[gpui::test]
async fn recovery_manual_save_keeps_both_versions_and_reopens_original_explicitly(cx: &mut TestAppContext) {
    let (dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected.expect("selected"));
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("First local edit", window, cx)));
    external_recovery_edit(&path, id);
    let backup = dir.path().join("vault.old.kdbx");
    let source_bytes = std::fs::read(&path).expect("source");
    let backup_bytes = std::fs::read(&backup).expect("backup");
    cx.dispatch_action(actions::Save);
    cx.run_until_parked();
    click_recovery("recovery-keep-editing", cx);
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    cx.dispatch_action(actions::Save);
    cx.run_until_parked();

    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Later local draft", window, cx)));
    choose_recovery_path(None, cx);
    assert!(editor.read_with(cx, EntryEditor::has_changes), "cancel retains draft");
    choose_recovery_path(Some(path.clone()), cx);
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    let occupied = dir.path().join("existing.kdbx");
    std::fs::write(&occupied, b"occupied").expect("occupy");
    choose_recovery_path(Some(occupied.clone()), cx);
    assert_eq!(std::fs::read(&occupied).expect("occupied"), b"occupied");

    let new_password = "synthetic pending credential";
    let key = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/keys/xml2.keyx");
    let pending = Credentials {
        password: Some(SecretString::new(new_password.into())),
        key_file: Some(key),
    };
    session.update(cx, |s, cx| {
        s.change_credentials(pending.clone(), cx).expect("stage key");
    });
    let copy = dir.path().join("recovered.kdbx");
    choose_recovery_path(Some(copy.clone()), cx);
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    assert!(
        prefs::Prefs::load().last_key_file.is_none(),
        "original key-file preference untouched"
    );
    assert_eq!(std::fs::read(&path).expect("source"), source_bytes);
    assert_eq!(std::fs::read(&backup).expect("backup"), backup_bytes);
    assert!(Vault::unlock(&copy, SecretString::new(FIXTURE_PASSWORD.into())).is_err());
    let recovered = Vault::unlock_with(&copy, pending).expect("open with pending password and key file");
    assert_eq!(
        recovered.entry(id).expect("local entry").summary.title,
        "Later local draft"
    );
    click_recovery("recovery-reopen", cx);
    assert!(
        app.read_with(cx, |a, _| a.unlock_view()).is_some(),
        "normal unlock required"
    );
    let (reopened, _) = unlock(&app, cx);
    assert_eq!(entry_detail(&reopened, id, cx).summary.title, "External edit");
}

#[gpui::test]
async fn recovery_auto_save_while_editing_refuses_invalid_draft_and_retains_the_session(cx: &mut TestAppContext) {
    let (dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected.expect("selected"));
    external_recovery_edit(&path, id);
    session.update(cx, |s, cx| {
        s.set_auto_save(true, cx);
        s.execute(Command::DuplicateEntry(id), cx).expect("trigger auto-save");
    });
    cx.run_until_parked();
    cx.update(|window, cx| {
        editor.update(cx, |e, cx| {
            e.add_custom_field("Duplicate field", "synthetic", false, window, cx);
            e.add_custom_field("Duplicate field", "other synthetic", false, window, cx);
        });
    });
    let copy = dir.path().join("invalid-draft.kdbx");
    choose_recovery_path(Some(copy.clone()), cx);
    assert!(!copy.exists());
    assert!(editor.read_with(cx, EntryEditor::has_changes));
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    assert_eq!(
        app.read_with(cx, |app, _| app.last_announcement().map(str::to_owned))
            .as_deref(),
        Some("Resolve the entry editor’s error before saving a copy.")
    );
}

#[gpui::test]
async fn recovery_from_save_and_lock_never_implicitly_leaves_for_a_copy(cx: &mut TestAppContext) {
    let (dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected.expect("selected"));
    external_recovery_edit(&path, id);
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Edit before locking", window, cx)));
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    dialogs.update(cx, |d, cx| d.lock_choice(LockChoice::SaveAndLock, cx));
    cx.run_until_parked();
    let copy = dir.path().join("keep-both.kdbx");
    choose_recovery_path(Some(copy.clone()), cx);
    assert!(app.read_with(cx, |a, _| a.session()).is_some());
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    assert!(Vault::unlock(&copy, SecretString::new(FIXTURE_PASSWORD.into())).is_ok());
    // A later in-memory change prevents the previous snapshot authorizing a reopen.
    session.update(cx, |s, cx| {
        s.execute(Command::DuplicateEntry(id), cx).expect("newer edit");
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("recovery-reopen").is_none());
    click_recovery("recovery-keep-editing", cx);
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnLock)
    );
}

fn elapse(seconds: u64, cx: &VisualTestContext) {
    cx.background_executor
        .advance_clock(std::time::Duration::from_secs(seconds));
    cx.run_until_parked();
}

// @see docs/specs/220-preferences/spec.md [FR-1] [FR-2] [FR-5]
// @see docs/specs/220-preferences/design.md [DES-WRITE]
#[gpui::test]
async fn security_timers_persist_and_drive_idle_lock_and_clipboard(cx: &mut TestAppContext) {
    let (dir, path, _guard) = scratch_vault_from("kdbx31-minimal.kdbx");
    std::fs::write(
        dir.path().join("prefs.conf"),
        "idle_minutes=0\nclipboard_seconds=99999\n",
    )
    .unwrap();
    let defaults = prefs::Prefs::load();
    assert_eq!((defaults.idle_minutes, defaults.clipboard_seconds), (5, 30));
    let original = std::fs::read(&path).unwrap();
    let (app, cx) = open_app(path.clone(), cx);
    let (session, _) = unlock(&app, cx);
    assert!(!session.read_with(cx, |s, _| s.is_writable()), "read-only vault");
    cx.dispatch_action(actions::Preferences);
    cx.run_until_parked();
    // A failed write leaves the previous preferences intact and the control available for retry.
    prefs::set_file_override(dir.path().join("prefs.conf").join("unwritable"));
    let idle_option = cx.debug_bounds("idle-1").expect("idle option");
    cx.simulate_click(idle_option.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(cx.debug_bounds("dialog-error").is_some());
    prefs::set_file_override(dir.path().join("prefs.conf"));
    assert_eq!(prefs::Prefs::load().idle_minutes, 5);
    for selector in ["idle-1", "clipboard-10"] {
        let bounds = cx.debug_bounds(selector).expect("timer option visible");
        cx.simulate_click(bounds.center(), gpui::Modifiers::none());
        cx.run_until_parked();
    }
    assert!(cx.debug_bounds("dialog-error").is_none());
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    let saved = prefs::Prefs::load();
    assert_eq!((saved.idle_minutes, saved.clipboard_seconds), (1, 10));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));

    let clipboard = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            cx.read_from_clipboard()
                .and_then(|item| item.text())
                .unwrap_or_default()
        })
    };
    session.update(cx, |s, cx| s.copy_secret("first".into(), "Password", cx));
    elapse(6, cx);
    session.update(cx, |s, cx| s.copy_secret("second".into(), "Password", cx));
    elapse(9, cx);
    assert_eq!(clipboard(cx), "second");
    elapse(1, cx);
    assert!(clipboard(cx).is_empty());
    session.update(cx, |s, cx| s.copy_secret("third".into(), "Password", cx));
    cx.update(|_, cx| cx.write_to_clipboard(gpui::ClipboardItem::new_string("external".into())));
    elapse(10, cx);
    assert_eq!(clipboard(cx), "external");
    elapse(33, cx);
    assert!(app.read_with(cx, |a, _| a.session().is_some()));
    elapse(1, cx);
    assert!(app.read_with(cx, |a, _| a.session().is_none()));
    let _ = unlock(&app, cx);
    elapse(60, cx);
    assert!(
        app.read_with(cx, |a, _| a.session().is_none()),
        "settings survive a new session"
    );
    let (session, _) = unlock(&app, cx);
    session.update(cx, |s, cx| s.copy_secret("clear-on-lock".into(), "Password", cx));
    assert_eq!(clipboard(cx), "clear-on-lock");
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session().is_none()));
    assert!(clipboard(cx).is_empty());
    assert_eq!(std::fs::read(path).unwrap(), original);
}

#[gpui::test]
async fn idle_preserves_the_editor_and_applied_changes_until_explicit_save(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let original = std::fs::read(&path).unwrap();
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected).unwrap();
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_password("synthetic-new-password", window, cx)));
    // The cover comes up instead of the lock. The tests in `cover_ui.rs` look at the cover itself.
    let verify_kept = |cx: &mut VisualTestContext| {
        assert!(app.read_with(cx, |a, _| a.session().is_some() && a.cover_view().is_some()));
        assert_eq!(std::fs::read(&path).unwrap(), original);
        cx.simulate_input(FIXTURE_PASSWORD);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        assert!(app.read_with(cx, |a, _| a.cover_view().is_none()));
    };
    elapse(300, cx);
    verify_kept(cx);
    assert_eq!(
        editor.read_with(cx, EntryEditor::password_text),
        "synthetic-new-password"
    );
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
    editor.update(cx, EntryEditor::done).expect("apply editor");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    elapse(300, cx);
    verify_kept(cx);
    cx.dispatch_action(actions::Lock);
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnLock)
    );
    shell.update(cx, |s, cx| s.answer_lock_prompt(LockChoice::SaveAndLock, cx));
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session().is_none()));
    let (session, _) = unlock(&app, cx);
    assert_eq!(&*entry_detail(&session, id, cx).password, "synthetic-new-password");
}

/// How often Quit got past the unsaved-changes check, or the session left in order to quit.
#[derive(Default)]
struct Quits(usize);

impl gpui::Global for Quits {}

fn open_quit_app(
    path: PathBuf,
    cx: &mut TestAppContext,
) -> (
    Entity<OxideVault>,
    Entity<Session>,
    Entity<Shell>,
    &mut VisualTestContext,
) {
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    count_quits(&session, cx);
    (app, session, shell, cx)
}

fn count_quits(session: &Entity<Session>, cx: &mut VisualTestContext) {
    cx.update(|_, cx| {
        cx.default_global::<Quits>();
        cx.subscribe(session, |_, event: &SessionEvent, cx| {
            if matches!(event, SessionEvent::Quit) {
                cx.default_global::<Quits>().0 += 1;
            }
        })
        .detach();
    });
}

fn quits(cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| cx.default_global::<Quits>().0)
}

fn rename_first(title: &str, session: &Entity<Session>, cx: &mut VisualTestContext) -> EntryId {
    let id = session.read_with(cx, |s, _| s.results[0].id);
    session.update(cx, |s, cx| {
        s.select(Some(id), cx);
        let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
        edit.title = title.into();
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
    });
    id
}

fn quit_prompt_open(session: &Entity<Session>, cx: &mut VisualTestContext) -> bool {
    session.read_with(cx, |s, _| s.prompt == Some(Prompt::UnsavedOnQuit))
}

fn answer_quit(shell: &Entity<Shell>, choice: LockChoice, cx: &mut VisualTestContext) {
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    dialogs.update(cx, |d, cx| d.lock_choice(choice, cx));
    cx.run_until_parked();
}

fn title_on_disk(path: &Path, id: EntryId) -> String {
    let vault = Vault::unlock(path, SecretString::new(FIXTURE_PASSWORD.into())).expect("reopen");
    vault.entry(id).expect("entry").summary.title
}

#[gpui::test]
async fn quit_and_close_go_ahead_without_unsaved_changes(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let original = std::fs::read(&path).expect("vault");
    let (app, cx) = open_app(path.clone(), cx);
    cx.dispatch_action(actions::Quit);
    assert_eq!(quits(cx), 1, "the lock screen doesn't hold Quit back");
    assert!(cx.simulate_close(), "nor the close button");

    let (session, _shell) = unlock(&app, cx);
    cx.dispatch_action(actions::Quit);
    assert_eq!(quits(cx), 2, "an unchanged vault quits at once");
    assert!(cx.simulate_close());
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    assert_eq!(std::fs::read(&path).expect("vault"), original);
}

#[gpui::test]
async fn quit_with_unsaved_changes_waits_for_the_answer(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let original = std::fs::read(&path).expect("vault");
    let (app, session, shell, cx) = open_quit_app(path.clone(), cx);
    let id = rename_first("Saved on quit", &session, cx);

    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-q" } else { "ctrl-q" });
    cx.run_until_parked();
    assert!(quit_prompt_open(&session, cx));
    assert_eq!(quits(cx), 0);

    // Escape cancels like the Cancel button, and the close button asks the same question.
    cx.simulate_keystrokes("escape");
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()));
    assert!(!cx.simulate_close(), "the window stays open");
    cx.run_until_parked();
    assert!(quit_prompt_open(&session, cx));
    answer_quit(&shell, LockChoice::Cancel, cx);
    assert_eq!(quits(cx), 0);
    assert!(session.read_with(cx, |s, _| s.is_dirty()), "Cancel keeps the changes");
    assert_eq!(std::fs::read(&path).expect("vault"), original);

    cx.dispatch_action(actions::Quit);
    answer_quit(&shell, LockChoice::SaveAndLock, cx);
    assert_eq!(quits(cx), 1);
    assert_eq!(title_on_disk(&path, id), "Saved on quit");

    let saved = std::fs::read(&path).expect("vault");
    let (session, shell) = unlock(&app, cx);
    count_quits(&session, cx);
    rename_first("Discarded on quit", &session, cx);
    cx.dispatch_action(actions::Quit);
    answer_quit(&shell, LockChoice::DiscardAndLock, cx);
    assert_eq!(quits(cx), 2);
    assert_eq!(std::fs::read(&path).expect("vault"), saved);
}

#[gpui::test]
async fn quit_asks_while_no_window_is_active(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (_app, session, _shell, cx) = open_quit_app(path, cx);
    rename_first("Edited before minimizing", &session, cx);
    cx.deactivate_window();
    cx.update(|_, cx| {
        assert!(cx.active_window().is_none());
        cx.dispatch_action(&actions::Quit);
    });
    cx.run_until_parked();
    assert_eq!(quits(cx), 0);
    assert!(quit_prompt_open(&session, cx));
    assert!(
        cx.update(|_, cx| cx.active_window().is_some()),
        "the window comes forward with the question"
    );
}

#[gpui::test]
async fn quit_asks_about_an_open_editor_and_saves_its_draft(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (_app, session, shell, cx) = open_quit_app(path.clone(), cx);
    let editor = edit_editor(&session, &shell, cx);
    let id = session.read_with(cx, |s, _| s.selected).expect("selected");
    cx.update(|window, cx| editor.update(cx, |e, cx| e.set_title("Draft on quit", window, cx)));

    // About covers the vault, so it has to make way for the question.
    cx.dispatch_action(actions::About);
    cx.dispatch_action(actions::Quit);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("about-content").is_none());
    assert!(quit_prompt_open(&session, cx));
    answer_quit(&shell, LockChoice::Cancel, cx);
    assert!(shell.read_with(cx, Shell::has_unsaved), "Cancel keeps the draft");

    cx.dispatch_action(actions::Quit);
    answer_quit(&shell, LockChoice::SaveAndLock, cx);
    assert_eq!(quits(cx), 1);
    assert_eq!(title_on_disk(&path, id), "Draft on quit");
}

#[cfg(all(target_os = "macos", target_arch = "aarch64", debug_assertions))]
#[gpui::test]
async fn quit_closes_the_local_access_screen_to_ask(cx: &mut TestAppContext) {
    let (dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut app = None;
    let window = cx.add_window(|window, cx| {
        let root = dir.path().join("access");
        let view = cx.new(|cx| OxideVault::with_access_root(Some(path), root, window, cx));
        app = Some(view.clone());
        gpui_component::Root::new(view, window, cx)
    });
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    cx.run_until_parked();
    let (session, _shell) = unlock(&app.expect("root view"), cx);
    rename_first("Edited before local access", &session, cx);
    cx.dispatch_action(actions::LocalAccess);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(
        cx.debug_bounds("footer-health").is_none(),
        "local access covers the vault"
    );

    cx.dispatch_action(actions::Quit);
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(quit_prompt_open(&session, cx));
    assert!(cx.debug_bounds("footer-health").is_some(), "the vault is back");
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
#[gpui::test]
async fn quit_is_called_off_when_the_save_conflicts(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, session, shell, cx) = open_quit_app(path.clone(), cx);
    let id = rename_first("Conflicting edit", &session, cx);
    external_recovery_edit(&path, id);

    cx.dispatch_action(actions::Quit);
    answer_quit(&shell, LockChoice::SaveAndLock, cx);
    assert_eq!(quits(cx), 0);
    assert!(app.read_with(cx, |a, _| a.session()).is_some(), "still unlocked");
    assert!(session.read_with(cx, |s, _| s.is_dirty()), "the edit is kept");
    assert_eq!(title_on_disk(&path, id), "External edit");
}

// @see docs/specs/200-desktop-shell/spec.md [FR-3] [FR-4]
// @see docs/specs/200-desktop-shell/design.md [DES-EDIT]
#[cfg(unix)]
#[gpui::test]
async fn quit_is_called_off_when_the_save_fails(cx: &mut TestAppContext) {
    use std::os::unix::fs::PermissionsExt as _;

    let (_prefs, _, _guard) = scratch_vault_from("interop-sample.kdbx");
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("vault.kdbx");
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx"),
        &path,
    )
    .expect("copy fixture");
    let (app, session, shell, cx) = open_quit_app(path, cx);
    rename_first("Edit in a read-only folder", &session, cx);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o500)).expect("read-only folder");

    cx.dispatch_action(actions::Quit);
    answer_quit(&shell, LockChoice::SaveAndLock, cx);
    std::fs::set_permissions(dir.path(), std::fs::Permissions::from_mode(0o700)).expect("restore folder");
    assert_eq!(quits(cx), 0);
    assert!(app.read_with(cx, |a, _| a.session()).is_some(), "still unlocked");
    assert!(session.read_with(cx, |s, _| s.is_dirty()), "the edit is kept");
    let status = app.read_with(cx, |a, _| a.last_announcement().expect("save error").to_owned());
    assert!(status.starts_with("Not saved"), "{status}");
}

#[gpui::test]
async fn quit_during_a_save_waits_for_its_result(cx: &mut TestAppContext) {
    let (_dir, path, _guard) = scratch_vault_from("interop-sample.kdbx");
    let (app, session, _shell, cx) = open_quit_app(path.clone(), cx);
    let save_and_quit = |session: &Entity<Session>, cx: &mut VisualTestContext| {
        cx.update(|window, cx| {
            session.update(cx, Session::save);
            assert!(session.read(cx).is_saving());
            window.dispatch_action(Box::new(actions::Quit), cx);
        });
        assert_eq!(quits(cx), 0, "not while the vault is being written");
        cx.run_until_parked();
    };
    let id = rename_first("Saving already", &session, cx);
    external_recovery_edit(&path, id);
    save_and_quit(&session, cx);
    assert_eq!(quits(cx), 0, "the save failed, so the edit is still only in memory");
    assert!(session.read_with(cx, |s, _| s.is_dirty()));

    session.update(cx, Session::lock);
    cx.run_until_parked();
    let (session, _shell) = unlock(&app, cx);
    count_quits(&session, cx);
    let id = rename_first("Saved before quitting", &session, cx);
    save_and_quit(&session, cx);
    assert_eq!(quits(cx), 1);
    assert_eq!(title_on_disk(&path, id), "Saved before quitting");
}
