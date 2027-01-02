//! The cover over an idle vault that has unsaved changes, in the real window: when it comes up,
//! what it hides and refuses, and what the right master key brings back.
//!
//! The test platform builds no accessibility tree. An element that is not drawn has no node in
//! it, so these tests check that no view of the vault is drawn. Some run with a text system that
//! records every line of text the window lays out, and compare all of them with what the cover
//! may show. Pictures are not recorded.
//!
//! @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
//! @see docs/specs/230-session-safeguards/design.md [DES-COVER]
//! @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
//! @see docs/specs/230-session-safeguards/design.md [DES-OVR]
// The clock these tests move can be replaced in debug builds only.
#![cfg(debug_assertions)]

use std::borrow::Cow;
use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use gpui::{
    AppContext as _, Bounds, ClipboardItem, DevicePixels, Entity, EntityInputHandler as _, FontId, GlyphId, Modifiers,
    NoopTextSystem, PlatformTextSystem, RenderGlyphParams, Size, TestAppContext, VisualTestContext,
};
use gpui_component::input::{InputState, TextareaState};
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
const READ_ONLY_REASON: &str = "Group[Synthetic group]/EnableAutoType would change";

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
        Self::open("interop-sample.kdbx", None, FIXTURE_PASSWORD, settings, cx)
    }

    /// Unlock a copy of a fixture. A key file is remembered for the vault, as after an earlier
    /// unlock, so the unlock screen offers both.
    fn open(
        fixture: &str,
        key_file: Option<&Path>,
        password: &str,
        settings: &str,
        cx: &'a mut TestAppContext,
    ) -> Self {
        let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("vault.kdbx");
        let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/kdbx")
            .join(fixture);
        std::fs::copy(fixture, &path).expect("copy fixture");
        let remembered = key_file.map_or_else(String::new, |file| {
            format!("last_vault={}\nlast_key_file={}\n", path.display(), file.display())
        });
        std::fs::write(dir.path().join("prefs.conf"), remembered + settings).expect("preferences");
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
            let initial = key_file.is_none().then(|| path.clone());
            let view = cx.new(|cx| OxideVault::new(initial, window, cx));
            opened = Some(view.clone());
            gpui_component::Root::new(view, window, cx)
        });
        let app = opened.expect("root view");
        let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
        cx.run_until_parked();
        cx.simulate_input(password);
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

    /// Click without letting any background work run, before or after.
    fn click_at_once(&mut self, selector: &'static str) {
        self.cx.update(|window, cx| window.draw(cx).clear(cx));
        let position = self
            .cx
            .debug_bounds(selector)
            .unwrap_or_else(|| panic!("missing {selector}"))
            .center();
        self.cx.update(|window, cx| {
            let down = gpui::MouseDownEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(gpui::PlatformInput::MouseDown(down), cx);
            let up = gpui::MouseUpEvent {
                position,
                click_count: 1,
                ..Default::default()
            };
            window.dispatch_event(gpui::PlatformInput::MouseUp(up), cx);
        });
    }

    fn set_prompt(&mut self, prompt: Prompt) -> Entity<oxidevault_app::dialogs::Dialogs> {
        self.session.update(self.cx, |s, cx| s.set_prompt(Some(prompt), cx));
        self.cx.run_until_parked();
        self.shell.read_with(self.cx, |s, _| s.dialogs())
    }

    /// Open the real Details dialog about a read-only vault, with a reason that names a group.
    fn open_details(&mut self) {
        self.session.update(self.cx, |s, cx| {
            s.read_only_reason = Some(READ_ONLY_REASON.into());
            cx.notify();
        });
        self.click("vault-read-only-details");
        assert!(self.shown("vault-read-only-diagnostic"));
    }

    fn offered_key_file(&mut self) -> Option<PathBuf> {
        let cover = self.cover().expect("cover");
        cover.read_with(self.cx, |cover, _| cover.key_file().map(Path::to_path_buf))
    }

    fn choose_key_file(&mut self, file: Option<PathBuf>) {
        let cover = self.cover().expect("cover");
        self.cx
            .update(|window, cx| cover.update(cx, |cover, cx| cover.set_key_file(file, window, cx)));
    }

    fn blank(&mut self) -> bool {
        let cover = self.cover().expect("cover");
        cover.read_with(self.cx, CoverView::is_blank)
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

// @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
// @see docs/specs/230-session-safeguards/design.md [DES-COVER]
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

// @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
// @see docs/specs/230-session-safeguards/design.md [DES-COVER]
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
        assert!(rig.blank(), "what was typed during the wait is gone");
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
        rig.choose_key_file(file);
        rig.answer(password);
        rig.assert_covered();
        rig.elapse(30);
        assert_eq!(rig.message().as_deref(), Some("Wrong password or key file."));
    }
    rig.choose_key_file(Some(key("hex64.key")));
    rig.answer("synthetic-new-master");
    rig.assert_open();
    // The file still has the old master key: nothing was saved.
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
    drop(reopen(&rig.path, FIXTURE_PASSWORD));
}

// @see docs/specs/230-session-safeguards/spec.md [FR-1] [FR-2]
// @see docs/specs/230-session-safeguards/design.md [DES-OVR]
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
            window.dispatch_keystroke(gpui::Keystroke::parse("x").expect("key"), cx);
            window.dispatch_keystroke(gpui::Keystroke::parse("enter").expect("key"), cx);
        });
        assert!(rig.blank(), "the answer does not stay in the field");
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

// @see docs/specs/230-session-safeguards/spec.md [FR-4] [FR-5]
// @see docs/specs/230-session-safeguards/design.md [DES-CLIP]
#[gpui::test]
fn the_clipboard_is_cleared_on_its_own_timer_behind_the_cover(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let seconds = rig.sleep_clock();
    rig.draft();
    rig.session
        .update(rig.cx, |s, cx| s.copy_secret("synthetic-copy".into(), "Password", cx));
    assert!(rig.shown("copy-clear-now"));
    seconds.fetch_add(IDLE_SECONDS, Ordering::AcqRel);
    rig.elapse(1);
    rig.assert_covered();
    assert!(!rig.shown("copy-clear-now"));
    assert!(rig.app.read_with(rig.cx, |app, _| app.last_announcement().is_none()));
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

/// A file picker that was open before the idle time answers under the cover. No hidden form takes
/// the file, and after the right answer the same steps work.
#[gpui::test]
fn no_hidden_form_takes_a_file_from_an_old_picker(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.rename("Synthetic unsaved title");
    let pick = |rig: &mut Rig<'_>, file: PathBuf| {
        assert!(rig.cx.did_prompt_for_paths());
        rig.cx.simulate_path_prompt_response(move |_| Some(vec![file]));
        rig.cx.run_until_parked();
    };

    // The key file of a new master key.
    let dialogs = rig.set_prompt(Prompt::ChangeKey);
    let form = dialogs.read_with(rig.cx, |d, _| d.key_form()).expect("key form");
    let chosen = |rig: &mut Rig<'_>| form.read_with(rig.cx, |form, _| form.key_file().map(Path::to_path_buf));
    rig.click("key-file-choose");
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    pick(&mut rig, key("hex64.key"));
    assert_eq!(chosen(&mut rig), None);
    rig.answer(FIXTURE_PASSWORD);
    assert_eq!(chosen(&mut rig), None);
    rig.click("key-file-choose");
    pick(&mut rig, key("hex64.key"));
    assert_eq!(chosen(&mut rig), Some(key("hex64.key")));

    // An export to import.
    let export = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/imports/bitwarden-rich.json");
    let dialogs = rig.set_prompt(Prompt::Import);
    let import = dialogs.read_with(rig.cx, |d, _| d.import_view()).expect("import");
    let choose = |rig: &mut Rig<'_>| {
        rig.cx
            .update(|window, cx| import.update(cx, |view, cx| view.proceed(window, cx)));
    };
    choose(&mut rig);
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    pick(&mut rig, export.clone());
    import.read_with(rig.cx, |view, _| {
        assert!(view.summary().is_none() && !view.is_loading(), "nothing was read");
        assert!(view.error().is_some_and(|error| error.contains("Choose it again")));
    });
    rig.answer(FIXTURE_PASSWORD);
    choose(&mut rig);
    pick(&mut rig, export);
    assert!(import.read_with(rig.cx, |view, _| view.summary().is_some()));
    rig.session.update(rig.cx, |s, cx| s.set_prompt(None, cx));

    // A file to attach to an entry.
    let editor = rig.draft();
    let attached = |rig: &mut Rig<'_>| editor.read_with(rig.cx, |e, _| e.visible_attachment_names().len());
    let before = attached(&mut rig);
    editor.update(rig.cx, EntryEditor::add_file);
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    pick(&mut rig, key("hex64.key"));
    rig.answer(FIXTURE_PASSWORD);
    assert_eq!(attached(&mut rig), before);
    editor.update(rig.cx, EntryEditor::add_file);
    pick(&mut rig, key("hex64.key"));
    assert_eq!(attached(&mut rig), before + 1);
}

// @see docs/specs/230-session-safeguards/spec.md [FR-2] [FR-3]
// @see docs/specs/230-session-safeguards/design.md [DES-COVER]
/// The save dialog for a copy of conflicting edits is open at the idle time. Its answer neither
/// applies the open draft nor writes a file.
#[gpui::test]
fn an_old_picker_saves_no_recovery_copy(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.rename("Synthetic unsaved title");
    std::fs::write(&rig.path, b"synthetic replacement").expect("replace");
    rig.original = b"synthetic replacement".to_vec();
    rig.session.update(rig.cx, Session::save);
    rig.cx.run_until_parked();
    let editor = rig.draft();
    rig.click("recovery-save-copy");
    assert!(rig.cx.did_prompt_for_new_path());
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    let copy = rig.dir.path().join("copy.kdbx");
    let target = copy.clone();
    rig.cx.simulate_new_path_selection(move |_| Some(target));
    rig.cx.run_until_parked();
    assert!(!copy.exists());
    assert_eq!(
        rig.session
            .read_with(rig.cx, |s, _| s.status.clone())
            .as_ref()
            .map(AsRef::as_ref),
        Some("The vault was idle, so no copy was saved. Save the copy again.")
    );
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
    assert_eq!(editor.read_with(rig.cx, EntryEditor::password_text), DRAFT);
    assert!(rig.shell.read_with(rig.cx, Shell::has_unsaved));
}

/// The key file alone opens this vault, so the cover must not offer it: Unlock would then need
/// nothing from the person in front of it.
#[gpui::test]
fn the_cover_offers_no_key_file_that_is_the_whole_key(cx: &mut TestAppContext) {
    let file = key("xml2.keyx");
    let mut rig = Rig::open("keyfile-xml2.kdbx", Some(&file), "", "", cx);
    rig.rename("Synthetic unsaved title");
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    assert_eq!(rig.offered_key_file(), None);
    rig.click("cover-unlock");
    rig.assert_covered();
    rig.elapse(1);
    rig.answer("");
    rig.assert_covered();
    rig.elapse(2);
    // A file that the person chose and did not use does not stay either.
    rig.choose_key_file(Some(file.clone()));
    rig.elapse(29);
    assert_eq!(rig.offered_key_file(), Some(file.clone()));
    rig.elapse(1);
    assert_eq!(rig.offered_key_file(), None);
    rig.choose_key_file(Some(file));
    rig.click("cover-unlock");
    rig.assert_open();
}

/// With a password in the key the cover offers the file that the unlock screen offers. A file
/// from a master-key change that is not saved yet would show that there was a change.
#[gpui::test]
fn the_cover_offers_the_remembered_key_file_and_not_a_new_one(cx: &mut TestAppContext) {
    let file = key("xml2.keyx");
    let mut rig = Rig::open("keyfile-xml2-password.kdbx", Some(&file), FIXTURE_PASSWORD, "", cx);
    rig.rename("Synthetic unsaved title");
    rig.elapse(IDLE_SECONDS);
    rig.assert_covered();
    assert_eq!(rig.offered_key_file(), Some(file.clone()));
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();

    let change = |rig: &mut Rig<'_>, password: Option<&str>| {
        let new = Credentials {
            password: password.map(|text| SecretString::new(text.into())),
            key_file: Some(key("hex64.key")),
        };
        rig.session
            .update(rig.cx, |s, cx| s.change_credentials(new, cx))
            .expect("change");
        rig.elapse(IDLE_SECONDS);
        rig.assert_covered();
    };
    change(&mut rig, Some("synthetic-new-master"));
    assert_eq!(rig.offered_key_file(), Some(file), "as before the change");
    rig.choose_key_file(Some(key("hex64.key")));
    rig.answer("synthetic-new-master");
    rig.assert_open();

    // After a change to a key file alone, the open vault's credentials count and not the file's.
    change(&mut rig, None);
    assert_eq!(rig.offered_key_file(), None);
}

#[gpui::test]
fn an_answer_that_nobody_submits_is_forgotten(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    rig.elapse(IDLE_SECONDS);
    rig.draw();
    rig.cx.simulate_input("ov-fixture");
    rig.elapse(29);
    assert!(!rig.blank());
    // More input starts the time again.
    rig.cx.simulate_input("-passwor");
    rig.elapse(29);
    assert!(!rig.blank());
    rig.elapse(1);
    assert!(rig.blank());
    rig.answer("d");
    rig.assert_covered();
    rig.elapse(1);
    rig.answer(FIXTURE_PASSWORD);
    rig.assert_open();
}

/// A check of the answer can hang, for example on a key file on a disk that does not answer. The
/// person can still leave. The test holds the check by not running any background work.
#[gpui::test]
fn the_app_can_quit_while_an_answer_is_checked(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.rename("Synthetic unsaved title");
    rig.elapse(IDLE_SECONDS);
    rig.draw();
    rig.cx.update(|window, cx| {
        for name in ["x", "enter"] {
            window.dispatch_keystroke(gpui::Keystroke::parse(name).expect("key"), cx);
        }
    });
    let checking = |rig: &mut Rig<'_>| rig.session.read_with(rig.cx, |s, _| s.is_covered() && s.is_busy());
    assert!(checking(&mut rig));
    rig.cx.update(|window, cx| {
        window.draw(cx).clear(cx);
        window.dispatch_action(Box::new(actions::Quit), cx);
    });
    rig.click_at_once("cover-discard");
    assert!(checking(&mut rig), "nothing is discarded yet");
    assert_eq!(rig.quits(), 0);
    rig.click_at_once("cover-discard-confirm");
    assert_eq!(rig.quits(), 1);
    assert!(rig.locked());
    // The check ends after all. The vault does not come back.
    rig.cx.run_until_parked();
    rig.session.read_with(rig.cx, |s, _| {
        assert!(!s.is_covered() && !s.is_busy() && !s.is_dirty());
        assert!(s.settings().is_none(), "no vault in the session");
    });
    assert_eq!(std::fs::read(&rig.path).expect("vault"), rig.original);
}

/// The system reports the wake before any timer runs. The test platform has no such report, so
/// this calls what the report calls. That the report arrives is not tested.
#[gpui::test]
fn the_wake_hides_the_vault_before_any_timer(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    rig.draft();
    let seconds = rig.sleep_clock();
    let wake = |rig: &mut Rig<'_>| {
        let app = rig.app.clone();
        rig.cx
            .update(|window, cx| app.update(cx, |app, cx| app.system_woke(window, cx)));
    };
    seconds.fetch_add(IDLE_SECONDS - 1, Ordering::AcqRel);
    wake(&mut rig);
    assert!(rig.cover().is_none());
    seconds.fetch_add(1, Ordering::AcqRel);
    wake(&mut rig);
    assert!(rig.cover().is_some());
    rig.assert_covered();
}

/// Typing is use of the app, also when a shortcut takes the key or an input method writes the
/// text without one. A held key and a value that the app sets are not.
#[gpui::test]
fn every_way_of_typing_counts_and_nothing_automatic_does(cx: &mut TestAppContext) {
    let mut rig = Rig::new(cx);
    let editor = rig.draft();
    let field = rig.cx.update(|window, cx| cx.new(|cx| InputState::new(window, cx)));
    let notes = rig.cx.update(|window, cx| cx.new(|cx| TextareaState::new(window, cx)));
    rig.cx.run_until_parked();
    let most = IDLE_SECONDS - 1;
    type Typing<'a> = (&'a str, &'a dyn Fn(&mut Rig<'_>));
    let typing: [Typing<'_>; 5] = [
        ("a shortcut", &|rig| rig.cx.simulate_keystrokes("cmd-b")),
        ("a key that the text field takes as a command", &|rig| {
            rig.cx.simulate_keystrokes("left");
        }),
        ("a plain key", &|rig| rig.cx.simulate_keystrokes("x")),
        ("an input method", &|rig| {
            rig.cx.update(|window, cx| {
                field.update(cx, |field, cx| field.replace_text_in_range(None, "語", window, cx));
            });
        }),
        ("an input method, in a longer text", &|rig| {
            rig.cx.update(|window, cx| {
                notes.update(cx, |notes, cx| notes.replace_text_in_range(None, "語", window, cx));
            });
        }),
    ];
    for (name, input) in &typing {
        rig.elapse(most);
        input(&mut rig);
        rig.elapse(most);
        assert!(rig.cover().is_none(), "covered after {name}");
        // Start again for the next one.
        rig.cx.simulate_keystrokes("f9");
        rig.cx.simulate_keystrokes("f10");
    }

    // The app fills in a field: nobody is there.
    let uncover = |rig: &mut Rig<'_>| {
        rig.assert_covered();
        rig.answer(FIXTURE_PASSWORD);
        rig.assert_open();
    };
    for _ in 0..IDLE_SECONDS / 20 {
        rig.cx
            .update(|window, cx| editor.update(cx, |e, cx| e.set_password(DRAFT, window, cx)));
        rig.elapse(20);
    }
    uncover(&mut rig);

    // Something lies on a key. It counts once, whether it moves the cursor or types.
    for held in ["left", "y"] {
        for _ in 0..IDLE_SECONDS / 20 {
            rig.cx.simulate_keystrokes(held);
            rig.elapse(20);
        }
        uncover(&mut rig);
    }
}

/// Records every line of text that a window lays out.
#[derive(Default)]
struct Painted {
    lines: Mutex<BTreeSet<String>>,
    frames: AtomicU64,
}

impl Painted {
    /// All text in the next frame. Lines of the same size are kept from one frame to the next and
    /// not laid out again, so this changes the text size first.
    fn next_frame(&self, rig: &mut Rig<'_>) -> BTreeSet<String> {
        let frame = self.frames.fetch_add(1, Ordering::AcqRel) + 1;
        rig.cx.update(|window, cx| {
            let size = 16. + f32::from(u16::try_from(frame).expect("few frames")) / 64.;
            gpui_component::Theme::global_mut(cx).font_size = gpui::px(size);
            self.lines.lock().expect("lines").clear();
            window.refresh();
            window.draw(cx).clear(cx);
        });
        let lines = self.lines.lock().expect("lines");
        lines.iter().filter(|line| !line.trim().is_empty()).cloned().collect()
    }
}

struct RecordingText(Arc<Painted>);

impl PlatformTextSystem for RecordingText {
    fn add_fonts(&self, fonts: Vec<Cow<'static, [u8]>>) -> gpui::Result<()> {
        NoopTextSystem.add_fonts(fonts)
    }
    fn all_font_names(&self) -> Vec<String> {
        NoopTextSystem.all_font_names()
    }
    fn font_id(&self, font: &gpui::Font) -> gpui::Result<FontId> {
        NoopTextSystem.font_id(font)
    }
    fn font_metrics(&self, font: FontId) -> gpui::FontMetrics {
        NoopTextSystem.font_metrics(font)
    }
    fn typographic_bounds(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Bounds<f32>> {
        NoopTextSystem.typographic_bounds(font, glyph)
    }
    fn advance(&self, font: FontId, glyph: GlyphId) -> gpui::Result<Size<f32>> {
        NoopTextSystem.advance(font, glyph)
    }
    fn glyph_for_char(&self, font: FontId, ch: char) -> Option<GlyphId> {
        NoopTextSystem.glyph_for_char(font, ch)
    }
    fn glyph_raster_bounds(&self, params: &RenderGlyphParams) -> gpui::Result<Bounds<DevicePixels>> {
        NoopTextSystem.glyph_raster_bounds(params)
    }
    fn rasterize_glyph(
        &self,
        params: &RenderGlyphParams,
        bounds: Bounds<DevicePixels>,
    ) -> gpui::Result<(Size<DevicePixels>, Vec<u8>)> {
        NoopTextSystem.rasterize_glyph(params, bounds)
    }
    fn recommended_rendering_mode(&self, font: FontId, size: gpui::Pixels) -> gpui::TextRenderingMode {
        NoopTextSystem.recommended_rendering_mode(font, size)
    }
    fn layout_line(&self, text: &str, font_size: gpui::Pixels, runs: &[gpui::FontRun]) -> gpui::LineLayout {
        self.0.lines.lock().expect("lines").insert(text.to_owned());
        NoopTextSystem.layout_line(text, font_size, runs)
    }
}

/// Run a test with a window whose text is recorded.
fn with_painted_text(test: fn(&mut TestAppContext, &Painted)) {
    gpui::run_test_once(
        0,
        Box::new(move |dispatcher| {
            let painted = Arc::new(Painted::default());
            let text = Arc::new(RecordingText(painted.clone()));
            let mut cx = TestAppContext::build_with_text_system(dispatcher, None, text);
            test(&mut cx, &painted);
            cx.run_until_parked();
            cx.update(|cx| {
                cx.background_executor().forbid_parking();
                cx.quit();
            });
            cx.run_until_parked();
        }),
    );
}

/// Everything the cover says, whatever is behind it. With a dialog of the component library open
/// above the vault, which the cover has to close.
#[test]
fn the_cover_paints_its_own_words_and_nothing_else() {
    with_painted_text(|cx, painted| {
        let file = key("xml2.keyx");
        let mut rig = Rig::open("keyfile-xml2-password.kdbx", Some(&file), FIXTURE_PASSWORD, "", cx);
        rig.rename("Synthetic unsaved title");
        rig.draft();
        let new = Credentials {
            password: Some(SecretString::new("synthetic-new-master".into())),
            key_file: Some(key("hex64.key")),
        };
        rig.session
            .update(rig.cx, |s, cx| s.change_credentials(new, cx))
            .expect("change");
        rig.open_details();
        let open = painted.next_frame(&mut rig);
        for text in ["Synthetic unsaved title", READ_ONLY_REASON] {
            assert!(
                open.iter().any(|line| line.contains(text)),
                "the recorder sees {text:?}"
            );
        }

        rig.elapse(IDLE_SECONDS);
        // The first frame under the cover already has nothing else in it.
        let covered = painted.next_frame(&mut rig);
        let words: BTreeSet<String> = [
            "Your unsaved changes are kept",
            "The vault was idle, so its content is hidden. Enter your master password, key file or both to continue.",
            "If you changed the master key and have not saved yet, enter the new one.",
            "Password",
            "Master password",
            "Key file",
            "xml2.keyx",
            "Clear",
            "Choose…",
            "Unlock",
        ]
        .map(String::from)
        .into();
        assert_eq!(covered, words);
        rig.assert_covered();
    });
}

/// The Details dialog is drawn above the whole window, the unlock screen included.
#[test]
fn a_lock_takes_the_open_details_dialog_with_it() {
    with_painted_text(|cx, painted| {
        let mut rig = Rig::new(cx);
        rig.open_details();
        let open = painted.next_frame(&mut rig);
        assert!(open.iter().any(|line| line.contains(READ_ONLY_REASON)));
        rig.elapse(IDLE_SECONDS);
        assert!(rig.locked());
        let locked = painted.next_frame(&mut rig);
        assert!(locked.iter().any(|line| line == "Unlock your vault"), "{locked:?}");
        assert!(!locked.iter().any(|line| line.contains(READ_ONLY_REASON)), "{locked:?}");
        assert!(!rig.shown("vault-read-only-diagnostic"));
        // The unlock screen has the keyboard.
        rig.cx.simulate_input(FIXTURE_PASSWORD);
        rig.cx.simulate_keystrokes("enter");
        rig.cx.run_until_parked();
        assert!(!rig.locked());
    });
}
