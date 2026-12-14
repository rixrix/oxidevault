//! The cover over an idle vault that has unsaved changes, in the real window: when it comes up,
//! what it hides and refuses, and what the right master key brings back.
//!
//! The test platform builds no accessibility tree. An element that is not drawn has no node in
//! it, so these tests check that no view of the vault is drawn.
//!
//! @see docs/specs/900-sprint/10-agent-ready-local-access/10-agent-ready-local-access.md [FR-33] [DES-DESKTOP] [DES-TEST]
// The clock these tests move can be replaced in debug builds only.
#![cfg(debug_assertions)]

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

use gpui::{AppContext as _, ClipboardItem, Entity, Modifiers, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::cover::CoverView;
use oxidevault_app::dialogs::Prompt;
use oxidevault_app::entry_detail::EntryDetailView;
use oxidevault_app::entry_editor::EntryEditor;
use oxidevault_app::session::{Session, SessionEvent};
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, EntryEdit, EntryId, Outcome, SecretString, VaultService};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";
/// The default idle time.
const IDLE_SECONDS: u64 = 300;
const DRAFT: &str = "synthetic-draft-password";

/// Preferences are process-global in tests (one override file), so tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// The name of the Quit action.
const QUIT: &str = "oxidevault::Quit";

/// How often Quit got past the desktop's check, or the session left in order to quit.
#[derive(Default)]
struct Quits(usize);

impl gpui::Global for Quits {}

struct Rig<'a> {
    dir: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
    path: PathBuf,
    original: Vec<u8>,
    app: Entity<OxideVault>,
    session: Entity<Session>,
    shell: Entity<Shell>,
    cx: &'a mut VisualTestContext,
}

fn key(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/keys")
        .join(name)
}

impl<'a> Rig<'a> {
    fn new(cx: &'a mut TestAppContext) -> Self {
        Self::with_prefs("", cx)
    }

    fn with_prefs(settings: &str, cx: &'a mut TestAppContext) -> Self {
        let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vault.kdbx");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx");
        std::fs::copy(fixture, &path).expect("copy fixture");
        std::fs::write(dir.path().join("prefs.conf"), settings).expect("preferences");
        prefs::set_file_override(dir.path().join("prefs.conf"));
        let original = std::fs::read(&path).expect("vault");
        cx.update(|cx| {
            gpui_component::init(cx);
            actions::init(cx);
            // Stands in for the handler above, which ends the process and does nothing in tests.
            cx.on_action(|_: &actions::Quit, cx| cx.default_global::<Quits>().0 += 1);
        });
        let mut opened = None;
        let window = cx.add_window(|window, cx| {
            let view = cx.new(|cx| OxideVault::new(Some(path.clone()), window, cx));
            opened = Some(view.clone());
            gpui_component::Root::new(view, window, cx)
        });
        let app = opened.expect("root view");
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        cx.simulate_input(FIXTURE_PASSWORD);
        cx.simulate_keystrokes("enter");
        cx.run_until_parked();
        let session = app.read_with(cx, |a, _| a.session()).expect("unlocked");
        let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
        cx.update(|_, cx| {
            cx.default_global::<Quits>();
            cx.subscribe(&session, |_, event: &SessionEvent, cx| {
                if matches!(event, SessionEvent::Quit) {
                    cx.default_global::<Quits>().0 += 1;
                }
            })
            .detach();
        });
        Self {
            dir,
            _guard: guard,
            path,
            original,
            app,
            session,
            shell,
            cx,
        }
    }

    fn draw(&mut self) {
        self.cx.run_until_parked();
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    fn shown(&mut self, selector: &'static str) -> bool {
        self.draw();
        self.cx.debug_bounds(selector).is_some()
    }

    fn click(&mut self, selector: &'static str) {
        self.draw();
        let bounds = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"));
        self.cx.simulate_click(bounds.center(), Modifiers::none());
        self.cx.run_until_parked();
    }

    fn elapse(&mut self, seconds: u64) {
        self.cx.background_executor.advance_clock(Duration::from_secs(seconds));
        self.cx.run_until_parked();
    }

    fn select_first(&mut self) -> EntryId {
        let id = self.session.read_with(self.cx, |s, _| s.results[0].id);
        self.session.update(self.cx, |s, cx| s.select(Some(id), cx));
        self.cx.run_until_parked();
        id
    }

    /// Open the editor of the first entry and type a password into it, without applying it.
    fn draft(&mut self) -> Entity<EntryEditor> {
        self.select_first();
        let detail = self.shell.read_with(self.cx, |s, _| s.detail());
        detail.update(self.cx, EntryDetailView::begin_edit);
        self.cx.run_until_parked();
        let editor = detail.read_with(self.cx, |d, _| d.editor()).expect("editor open");
        self.cx
            .update(|window, cx| editor.update(cx, |e, cx| e.set_password(DRAFT, window, cx)));
        self.cx.run_until_parked();
        editor
    }

    /// Change the first entry's title in the open vault, without saving.
    fn rename(&mut self, title: &str) -> EntryId {
        let id = self.select_first();
        self.session.update(self.cx, |s, cx| {
            let mut edit = EntryEdit::from(s.detail.as_ref().expect("detail"));
            edit.title = title.into();
            s.execute(Command::UpdateEntry { id, edit }, cx).expect("update");
        });
        self.cx.run_until_parked();
        id
    }

    fn cover(&mut self) -> Option<Entity<CoverView>> {
        self.app.read_with(self.cx, |a, _| a.cover_view())
    }

    /// The cover is the only thing in the window, and the file is what it was.
    fn assert_covered(&mut self) {
        assert!(self.cover().is_some(), "the cover is up");
        assert!(self.shown("cover") && self.shown("cover-unlock"));
        for hidden in ["vault-shell", "footer-health", "footer-about", "about-content"] {
            assert!(!self.shown(hidden), "{hidden} is drawn under the cover");
        }
        assert!(
            self.cx
                .update(|window, cx| !gpui_component::WindowExt::has_active_dialog(window, cx)),
            "no dialog above the cover"
        );
        assert!(self.session.read_with(self.cx, |s, _| s.is_covered()));
        assert_eq!(std::fs::read(&self.path).expect("vault"), self.original);
    }

    fn assert_open(&mut self) {
        assert!(self.cover().is_none(), "the cover is gone");
        assert!(self.shown("vault-shell") && !self.shown("cover"));
        assert!(!self.session.read_with(self.cx, |s, _| s.is_covered()));
    }

    fn locked(&mut self) -> bool {
        self.app
            .read_with(self.cx, |a, _| a.session().is_none() && a.unlock_view().is_some())
    }

    /// Type into the cover's password field and press Enter, as a person would.
    fn answer(&mut self, password: &str) {
        self.draw();
        self.cx.simulate_input(password);
        self.cx.simulate_keystrokes("enter");
        self.cx.run_until_parked();
    }

    fn message(&mut self) -> Option<String> {
        let cover = self.cover().expect("cover");
        cover.update(self.cx, |cover, cx| cover.message(cx).map(|text| text.to_string()))
    }

    fn clipboard(&mut self) -> String {
        self.cx
            .read_from_clipboard()
            .and_then(|item| item.text())
            .unwrap_or_default()
    }

    fn quits(&mut self) -> usize {
        self.cx.update(|_, cx| cx.default_global::<Quits>().0)
    }

    /// Put a test clock in place of the one that counts sleep. `u64::MAX` is a failed reading.
    fn sleep_clock(&mut self) -> Arc<AtomicU64> {
        let seconds = Arc::new(AtomicU64::new(1_000));
        let source = seconds.clone();
        self.app.update(self.cx, |app, cx| {
            app.set_sleep_clock(
                Box::new(move || {
                    let now = source.load(Ordering::Acquire);
                    (now != u64::MAX).then(|| Duration::from_secs(now))
                }),
                cx,
            );
        });
        seconds
    }
}

/// Every action of the app's table but Quit, which has its own tests. Read from the table, so
/// that a new action is tried here too.
fn dispatch_every_action(cx: &mut VisualTestContext) {
    for def in actions::table().filter(|def| def.name() != QUIT) {
        dispatch(def, cx);
    }
}

fn dispatch(def: &actions::ActionDef, cx: &mut VisualTestContext) {
    cx.update(|window, cx| window.dispatch_action(def.action(), cx));
    cx.run_until_parked();
}

#[gpui::test]
fn an_open_draft_is_covered_and_comes_back_as_it_was(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let editor = rig.draft();
    let id = rig.session.read_with(rig.cx, |s, _| s.selected).expect("selected");
    let before = rig.session.read_with(rig.cx, |s, _| {
        (s.revision, s.scope.clone(), s.query.clone(), s.results.len())
    });
    let focus = rig.cx.update(|window, cx| window.focused(cx));
    assert!(focus.is_some());
    rig.elapse(IDLE_SECONDS - 1);
    rig.assert_open();
    rig.elapse(1);
    rig.assert_covered();
    assert!(rig.cx.update(|window, cx| window.focused(cx)) != focus);
    assert!(!rig.locked());
    // Staying away longer changes nothing.
    rig.elapse(7 * 3600);
    rig.assert_covered();

    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    let detail = rig.shell.read_with(rig.cx, |s, _| s.detail());
    assert_eq!(
        detail.read_with(rig.cx, |d, _| d.editor()).map(|e| e.entity_id()),
        Some(editor.entity_id()),
        "the same editor"
    );
    assert!(
        rig.cx.update(|window, cx| window.focused(cx)) == focus,
        "the same keyboard focus"
    );
    assert_eq!(editor.read_with(rig.cx, EntryEditor::password_text), DRAFT);
    assert!(rig.shell.read_with(rig.cx, Shell::has_unsaved));
    rig.session.read_with(rig.cx, |s, _| {
        assert_eq!(s.selected, Some(id));
        assert!(!s.is_dirty(), "the draft was not applied");
        assert_eq!((s.revision, s.scope.clone(), s.query.clone(), s.results.len()), before);
    });
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
    // The draft is a normal draft again: it can be applied and saved.
    editor.update(rig.cx, EntryEditor::done).expect("apply");
    rig.session.update(rig.cx, Session::save);
    rig.cx.run_until_parked();
    let mut saved = reopen(&rig.path, FIXTURE_PASSWORD);
    let Ok(Outcome::Entry(entry)) = saved.execute(Command::Entry(id)) else {
        panic!("entry")
    };
    assert_eq!(entry.password.as_str(), DRAFT);
}

fn reopen(path: &Path, password: &str) -> VaultService {
    VaultService::unlock(path, Credentials::password(SecretString::new(password.into()))).expect("reopen")
}

#[gpui::test]
fn an_unsaved_change_is_covered_with_its_open_dialog(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let id = rig.rename("Synthetic unsaved title");
    rig.session
        .update(rig.cx, |s, cx| s.set_prompt(Some(Prompt::History(id)), cx));
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    rig.session.read_with(rig.cx, |s, _| {
        assert_eq!(s.prompt, Some(Prompt::History(id)), "the same dialog");
        assert_eq!(
            s.detail.as_ref().map(|d| d.summary.title.as_str()),
            Some("Synthetic unsaved title")
        );
        assert!(s.is_dirty());
    });
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
    // The idle time starts again, and the cover with it.
    rig.elapse(IDLE_SECONDS - 1);
    rig.assert_open();
    rig.elapse(1);
    rig.assert_covered();
}

#[gpui::test]
fn a_clean_vault_locks_also_with_an_untouched_editor(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.select_first();
    let detail = rig.shell.read_with(rig.cx, |s, _| s.detail());
    detail.update(rig.cx, EntryDetailView::begin_edit);
    rig.elapse(IDLE_SECONDS);
    assert!(rig.locked());
    assert!(rig.cover().is_none() && !rig.shown("cover"));
    assert!(rig.session.read_with(rig.cx, |s, _| s.detail.is_none()));
}

#[gpui::test]
fn no_action_key_or_picker_reaches_a_covered_vault(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let id = rig.rename("Synthetic unsaved title");
    let editor = rig.draft();
    // A save dialog for a plaintext export that was open before the idle time.
    rig.session
        .update(rig.cx, |s, cx| s.set_prompt(Some(Prompt::ExportCsv), cx));
    rig.cx.run_until_parked();
    let dialogs = rig.shell.read_with(rig.cx, |s, _| s.dialogs());
    rig.cx
        .update(|window, cx| dialogs.update(cx, |d, cx| d.accept(window, cx)));
    assert!(rig.cx.did_prompt_for_new_path());
    rig.cx
        .write_to_clipboard(ClipboardItem::new_string("synthetic-marker".into()));
    let state = |rig: &mut Rig<'_>| {
        let text = editor.read_with(rig.cx, EntryEditor::password_text);
        rig.session.read_with(rig.cx, |s, _| {
            (
                s.prompt.clone(),
                s.selected,
                s.revision,
                s.query.clone(),
                s.results.len(),
                s.undo.clone(),
                text,
            )
        })
    };
    let before = state(&mut rig);
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();

    dispatch_every_action(rig.cx);
    for keys in [
        "cmd-o",
        "cmd-s",
        "cmd-l",
        "cmd-f",
        "cmd-n",
        "cmd-e",
        "cmd-backspace",
        "cmd-b",
        "cmd-shift-c",
        "cmd-t",
        "escape",
        "down",
    ] {
        rig.cx.simulate_keystrokes(keys);
    }
    rig.cx.run_until_parked();
    rig.assert_covered();
    assert!(!rig.cx.did_prompt_for_paths(), "no file picker opened");

    // The old picker answers now. Nothing is written.
    let export = rig.dir.path().join("export.csv");
    let target = export.clone();
    rig.cx.simulate_new_path_selection(move |_| Some(target));
    rig.cx.run_until_parked();
    assert!(!export.exists(), "a covered vault exports nothing");

    // The calls behind the views are refused as well, whatever reaches them.
    let detail = rig.shell.read_with(rig.cx, |s, _| s.detail());
    detail.update(rig.cx, |d, cx| d.copy(true, cx));
    rig.session.update(rig.cx, |s, cx| {
        s.copy_secret("synthetic-value".into(), "Password", cx);
        assert!(s.execute(Command::Entry(id), cx).is_err());
        assert!(s.execute(Command::DeleteEntry(id), cx).is_err());
        assert!(s.export_csv(&export, cx).is_err());
        assert!(
            s.change_credentials(Credentials::password(SecretString::new("other".into())), cx)
                .is_err()
        );
        assert!(s.settings().is_none());
        s.save(cx);
    });
    rig.shell.update(rig.cx, |s, cx| {
        s.save(cx);
        s.lock(cx);
        s.switch_vault("/synthetic/other.kdbx".into(), cx);
    });
    rig.cx.run_until_parked();
    assert_eq!(rig.clipboard(), "synthetic-marker");
    assert_eq!(state(&mut rig), before);
    rig.assert_covered();
    let files = std::fs::read_dir(rig.dir.path()).expect("list").count();
    assert_eq!(files, 2, "only the vault and the preferences");

    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert_eq!(state(&mut rig), before);
}

#[gpui::test]
fn an_attachment_picker_open_at_the_idle_time_writes_nothing(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let id = rig.rename("Synthetic unsaved title");
    rig.session.update(rig.cx, |s, cx| {
        let (name, data) = ("notes.txt".to_owned(), b"synthetic attachment".to_vec());
        s.execute(Command::AddAttachment { id, name, data }, cx)
            .expect("attach");
    });
    let detail = rig.shell.read_with(rig.cx, |s, _| s.detail());
    detail.update(rig.cx, |d, cx| d.save_attachment(id, "notes.txt", cx));
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    let target = rig.dir.path().join("notes.txt");
    let chosen = target.clone();
    rig.cx.simulate_new_path_selection(move |_| Some(chosen));
    rig.cx.run_until_parked();
    assert!(!target.exists(), "a covered vault writes no attachment");

    // Uncovered, the same steps write it.
    rig.answer(FIXTURE_PASSWORD);
    detail.update(rig.cx, |d, cx| d.save_attachment(id, "notes.txt", cx));
    let chosen = target.clone();
    rig.cx.simulate_new_path_selection(move |_| Some(chosen));
    rig.cx.run_until_parked();
    assert_eq!(std::fs::read(&target).expect("attachment"), b"synthetic attachment");
}

#[gpui::test]
fn wrong_answers_keep_the_cover_and_wait_longer_each_time(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    rig.elapse(IDLE_SECONDS);
    assert_eq!(rig.message(), None);
    for seconds in [1, 2, 4, 8, 16, 30, 30] {
        rig.answer("synthetic-wrong");
        rig.assert_covered();
        assert_eq!(
            rig.message().as_deref(),
            Some(format!("Wrong password or key file. You can try again in {seconds} s.").as_str())
        );
        // During the wait even the right answer is not taken. Opening and closing the question
        // about quitting does not shorten the wait.
        assert!(!rig.cx.simulate_close());
        rig.click("cover-stay");
        rig.cx
            .background_executor
            .advance_clock(Duration::from_secs(seconds) - Duration::from_millis(1));
        rig.answer(FIXTURE_PASSWORD);
        rig.click("cover-unlock");
        rig.assert_covered();
        rig.cx.background_executor.advance_clock(Duration::from_millis(1));
        rig.cx.run_until_parked();
        assert_eq!(rig.message().as_deref(), Some("Wrong password or key file."));
        // Clear what was typed during the wait.
        rig.cx.simulate_keystrokes(if cfg!(target_os = "macos") {
            "cmd-a backspace"
        } else {
            "ctrl-a backspace"
        });
    }
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
}

#[gpui::test]
fn a_missing_or_extra_key_file_is_a_wrong_answer(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    // An unsaved master-key change: from now on the new credentials are the vault's.
    let new = Credentials {
        password: Some(SecretString::new("synthetic-new-master".into())),
        key_file: Some(key("hex64.key")),
    };
    rig.session
        .update(rig.cx, |s, cx| s.change_credentials(new, cx))
        .expect("change");
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    let cover = rig.cover().expect("cover");
    // The old password with the new key file, then the new password without the key file, then
    // with another one, then with one that cannot be read. The answer is always the same.
    for (password, file) in [
        (FIXTURE_PASSWORD, Some(key("hex64.key"))),
        ("synthetic-new-master", None),
        ("synthetic-new-master", Some(key("binary32.key"))),
        ("synthetic-new-master", Some(rig.dir.path().join("gone.key"))),
        ("", Some(key("hex64.key"))),
        ("", None),
    ] {
        cover.update(rig.cx, |cover, cx| cover.set_key_file(file, cx));
        rig.answer(password);
        rig.assert_covered();
        rig.elapse(30);
        assert_eq!(rig.message().as_deref(), Some("Wrong password or key file."));
    }
    cover.update(rig.cx, |cover, cx| cover.set_key_file(Some(key("hex64.key")), cx));
    rig.answer("synthetic-new-master");
    rig.assert_open();
    // The file still has the old master key: nothing was saved.
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
    drop(reopen(&rig.path, FIXTURE_PASSWORD));
}

/// Asleep: the clock that counts sleep moves and no timer runs. Each first event after the wake
/// hides the vault and does nothing else.
#[gpui::test]
fn sleep_counts_and_the_first_event_after_a_wake_does_not_reach_the_vault(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    let seconds = rig.sleep_clock();
    let asleep = IDLE_SECONDS;
    type Event = fn(&mut Rig<'_>);
    let events: [(&str, Event); 6] = [
        ("the timer", |rig| rig.elapse(1)),
        ("the window comes forward", |rig| {
            rig.cx.deactivate_window();
            rig.cx.update(|window, _| window.activate_window());
            rig.cx.run_until_parked();
        }),
        ("a shortcut", |rig| rig.cx.simulate_keystrokes("cmd-shift-c")),
        ("a plain key", |rig| rig.cx.simulate_keystrokes("x")),
        ("a menu action", |rig| rig.cx.dispatch_action(actions::CopyPassword)),
        ("a click", |rig| {
            let health = rig.cx.debug_bounds("footer-health").expect("footer");
            rig.cx.simulate_click(health.center(), Modifiers::none());
        }),
    ];
    for (name, event) in events {
        rig.assert_open();
        rig.cx.write_to_clipboard(ClipboardItem::new_string("marker".into()));
        seconds.fetch_add(asleep - 1, Ordering::AcqRel);
        rig.elapse(1);
        assert!(rig.cover().is_none(), "not yet: {name}");
        seconds.fetch_add(1, Ordering::AcqRel);
        event(&mut rig);
        rig.cx.run_until_parked();
        assert!(rig.cover().is_some(), "covered by {name}");
        assert_eq!(rig.clipboard(), "marker", "{name}");
        assert!(rig.session.read_with(rig.cx, |s, _| s.prompt.is_none()), "{name}");
        rig.assert_covered();
        rig.answer(FIXTURE_PASSWORD);
    }
    rig.assert_open();

    // A text field copies with its own shortcut, which is not one of the app's actions.
    rig.cx.dispatch_action(actions::Find);
    rig.draw();
    rig.cx.simulate_input("synthetic search");
    let (all, copy) = if cfg!(target_os = "macos") {
        ("cmd-a", "cmd-c")
    } else {
        ("ctrl-a", "ctrl-c")
    };
    rig.cx.simulate_keystrokes(all);
    rig.cx.simulate_keystrokes(copy);
    assert_eq!(rig.clipboard(), "synthetic search", "the shortcut works");
    rig.cx.write_to_clipboard(ClipboardItem::new_string("marker".into()));
    seconds.fetch_add(asleep, Ordering::AcqRel);
    rig.cx.simulate_keystrokes(copy);
    assert_eq!(rig.clipboard(), "marker");
    rig.assert_covered();
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();

    // A frame drawn before any of them shows no vault either.
    seconds.fetch_add(asleep, Ordering::AcqRel);
    rig.cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(rig.cx.debug_bounds("vault-shell").is_none());
    rig.assert_covered();
}

#[gpui::test]
fn a_clean_vault_locks_after_sleep_alone(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let seconds = rig.sleep_clock();
    rig.elapse(1);
    rig.assert_open();
    seconds.fetch_add(IDLE_SECONDS, Ordering::AcqRel);
    rig.elapse(1);
    assert!(rig.locked());
}

#[gpui::test]
fn a_clock_that_cannot_be_read_hides_the_vault(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let seconds = rig.sleep_clock();
    rig.draft();
    rig.elapse(1);
    rig.assert_open();
    seconds.store(u64::MAX, Ordering::Release);
    rig.elapse(1);
    rig.assert_covered();
    // Readable again, the right answer works as ever.
    seconds.store(2_000, Ordering::Release);
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    // A clock that goes back measures nothing.
    seconds.store(1_000, Ordering::Release);
    rig.elapse(1);
    rig.assert_covered();
}

#[gpui::test]
fn quit_and_close_under_the_cover_show_no_vault_and_never_save(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.rename("Synthetic unsaved title");
    rig.elapse(IDLE_SECONDS);
    assert!(!rig.shown("cover-quit"));

    rig.cx.dispatch_action(actions::Quit);
    rig.assert_covered();
    assert!(rig.shown("cover-quit") && rig.shown("cover-discard"));
    assert!(!rig.shown("cover-discard-confirm"));
    rig.click("cover-stay");
    assert!(!rig.shown("cover-quit"));
    assert!(!rig.cx.simulate_close(), "the window stays open");
    rig.assert_covered();
    assert!(rig.shown("cover-discard"));
    // The vault's own question, which offers to save, is not open behind the cover.
    assert!(rig.session.read_with(rig.cx, |s, _| s.prompt.is_none()));

    // Discarding asks once more, and can still be called off.
    rig.click("cover-discard");
    assert!(rig.shown("cover-discard-confirm") && !rig.shown("cover-discard"));
    rig.click("cover-stay");
    rig.assert_covered();
    assert_eq!(rig.quits(), 0);
    assert!(rig.session.read_with(rig.cx, |s, _| s.is_dirty()));

    rig.cx.dispatch_action(actions::Quit);
    rig.click("cover-discard");
    rig.click("cover-discard-confirm");
    assert_eq!(rig.quits(), 1);
    assert!(rig.locked(), "the vault is gone before the app ends");
    assert!(!rig.shown("vault-shell") && !rig.shown("cover"));
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
}

#[gpui::test]
fn a_question_about_quitting_does_not_stop_the_right_answer(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    rig.elapse(IDLE_SECONDS);
    rig.cx.dispatch_action(actions::Quit);
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert_eq!(rig.quits(), 0);
    // Now Quit asks the usual question, which can save.
    rig.cx.dispatch_action(actions::Quit);
    rig.cx.run_until_parked();
    assert_eq!(
        rig.session.read_with(rig.cx, |s, _| s.prompt.clone()),
        Some(Prompt::UnsavedOnQuit)
    );
}

/// The idle time can pass while a save runs. The vault is hidden at once, the save finishes, and
/// what follows depends on its result.
#[gpui::test]
fn a_save_running_at_the_idle_time_finishes_behind_the_cover(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let seconds = rig.sleep_clock();
    let id = rig.rename("Saved behind the cover");
    let save_and_sleep = |rig: &mut Rig<'_>| {
        let session = rig.session.clone();
        let seconds = seconds.clone();
        rig.cx.update(|window, cx| {
            session.update(cx, Session::save);
            assert!(session.read(cx).is_saving());
            seconds.fetch_add(IDLE_SECONDS, Ordering::AcqRel);
            window.dispatch_keystroke(gpui::Keystroke::parse("cmd-b").expect("key"), cx);
            assert!(session.read(cx).is_covered() && session.read(cx).is_saving());
            // An answer during the save is not looked at and does not count as wrong.
            window.draw(cx).clear(cx);
            window.dispatch_keystroke(gpui::Keystroke::parse("enter").expect("key"), cx);
        });
        assert_eq!(
            rig.message().as_deref(),
            Some("The vault is still being saved. Try again in a moment.")
        );
        rig.cx.run_until_parked();
    };

    // Another program changed the file: the save fails and the cover keeps the edit.
    let mut other = reopen(&rig.path, FIXTURE_PASSWORD);
    let Ok(Outcome::Entry(entry)) = other.execute(Command::Entry(id)) else {
        panic!("entry")
    };
    let mut edit = EntryEdit::from(&*entry);
    edit.title = "External edit".into();
    other.execute(Command::UpdateEntry { id, edit }).expect("external edit");
    other.execute(Command::Save).expect("external save");
    drop(other);
    rig.original = std::fs::read(&rig.path).expect("vault");
    save_and_sleep(&mut rig);
    rig.elapse(5);
    rig.assert_covered();
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert!(rig.session.read_with(rig.cx, |s, _| s.is_dirty()), "the edit is kept");
    assert!(rig.shown("save-conflict"), "with the way to recover it");

    // Without a conflict the save succeeds, nothing is left to keep, and the vault locks.
    std::fs::copy(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/kdbx/interop-sample.kdbx"),
        &rig.path,
    )
    .expect("restore the file");
    save_and_sleep(&mut rig);
    rig.elapse(1);
    assert!(rig.locked());
    let mut saved = reopen(&rig.path, FIXTURE_PASSWORD);
    let Ok(Outcome::Entry(entry)) = saved.execute(Command::Entry(id)) else {
        panic!("entry")
    };
    assert_eq!(entry.summary.title, "Saved behind the cover");
}

/// Auto-save writes each change at once, so a vault that is still dirty at the idle time had a
/// failed save. The idle time does not try again: the cover comes up and nothing is written.
#[gpui::test]
fn auto_save_does_not_write_at_the_idle_time(cx: &mut TestAppContext) {
    let mut rig = Rig::with_prefs("auto_save=true\n", cx);
    assert!(rig.session.read_with(rig.cx, |s, _| s.auto_save), "auto-save is on");
    // Another program replaced the file, so the automatic save is refused.
    std::fs::write(&rig.path, b"synthetic replacement").expect("replace");
    rig.original = b"synthetic replacement".to_vec();
    rig.rename("Synthetic unsaved title");
    assert!(rig.session.read_with(rig.cx, |s, _| s.is_dirty() && !s.is_saving()));
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    rig.elapse(600);
    rig.assert_covered();
    // The replaced file does not keep the person out of their changes.
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
}

#[gpui::test]
fn the_clipboard_is_cleared_on_its_own_timer_behind_the_cover(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let seconds = rig.sleep_clock();
    rig.draft();
    rig.session
        .update(rig.cx, |s, cx| s.copy_secret("synthetic-copy".into(), "Password", cx));
    seconds.fetch_add(IDLE_SECONDS, Ordering::AcqRel);
    rig.elapse(1);
    rig.assert_covered();
    assert_eq!(rig.clipboard(), "synthetic-copy");
    rig.elapse(28);
    assert_eq!(rig.clipboard(), "synthetic-copy");
    rig.elapse(1);
    assert!(rig.clipboard().is_empty());
    rig.assert_covered();
}

/// Each action in turn is the first thing to happen after the idle time. None may act first.
#[gpui::test]
fn no_action_acts_before_the_cover_comes_up(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    let seconds = rig.sleep_clock();
    let names: Vec<&str> = actions::table().map(actions::ActionDef::name).collect();
    assert!(names.contains(&QUIT), "{names:?}");
    for def in actions::table().filter(|def| def.name() != QUIT) {
        rig.assert_open();
        rig.cx.write_to_clipboard(ClipboardItem::new_string("marker".into()));
        seconds.fetch_add(IDLE_SECONDS, Ordering::AcqRel);
        dispatch(def, rig.cx);
        let name = def.name();
        rig.assert_covered();
        assert_eq!(rig.clipboard(), "marker", "{name}");
        assert!(rig.session.read_with(rig.cx, |s, _| s.prompt.is_none()), "{name}");
        let palette = rig.shell.read_with(rig.cx, |s, _| s.palette());
        assert!(
            palette.read_with(rig.cx, |p, _| !p.is_open() && p.index_len() == 0),
            "{name}"
        );
        rig.answer(FIXTURE_PASSWORD);
    }
    rig.assert_open();
}

#[gpui::test]
fn the_cover_drops_an_open_palette(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.rename("Synthetic renamed entry");
    rig.cx.dispatch_action(actions::OpenPalette);
    rig.cx.simulate_input("synthetic");
    rig.cx.run_until_parked();
    let palette = rig.shell.read_with(rig.cx, |s, _| s.palette());
    assert!(palette.read_with(rig.cx, |p, _| p.is_open()
        && p.index_len() > 0
        && p.query() == "synthetic"));
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    let empty = |rig: &mut Rig<'_>| {
        palette.read_with(rig.cx, |p, _| {
            !p.is_open() && p.index_len() == 0 && p.query().is_empty()
        })
    };
    assert!(empty(&mut rig), "the index and the query are gone under the cover");
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert!(empty(&mut rig), "the right answer does not bring them back");
}
