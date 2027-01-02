//! Headless tests for the vault lifecycle screens: new vault, KDBX 3 upgrade, change master key.
//! Native file dialogs can't be driven headlessly; the logic under them (`plan_new_vault`,
//! `validate_new_key`, the form setters) is tested directly.
//!
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::Prompt;
use oxidevault_app::key_form::validate_new_key;
use oxidevault_app::session::Session;
use oxidevault_app::settings_ui::STANDARD_ARGON2;
use oxidevault_app::shell::Shell;
use oxidevault_app::unlock::{UnlockView, plan_new_vault};
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, Credentials, EntryEdit, KdfSettings, Outcome, SecretString, UnlockError, VaultService};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";
const NEW_PASSWORD: &str = "ov-test-new-password";

/// Preferences are process-global in tests (one override file), so tests here run one at a time.
static SERIAL: std::sync::Mutex<()> = std::sync::Mutex::new(());

struct Scratch {
    dir: tempfile::TempDir,
    _guard: std::sync::MutexGuard<'static, ()>,
}

fn scratch() -> Scratch {
    let guard = SERIAL.lock().unwrap_or_else(std::sync::PoisonError::into_inner);
    let dir = tempfile::tempdir().expect("tempdir");
    prefs::set_file_override(dir.path().join("prefs.conf"));
    Scratch { dir, _guard: guard }
}

fn copy_fixture(scratch: &Scratch, name: &str) -> PathBuf {
    let path = scratch.dir.path().join("vault.kdbx");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name);
    std::fs::copy(fixture, &path).expect("copy fixture");
    path
}

fn open_app(path: Option<PathBuf>, cx: &mut TestAppContext) -> (Entity<OxideVault>, &mut VisualTestContext) {
    cx.update(|cx| {
        gpui_component::init(cx);
        actions::init(cx);
    });
    let mut app = None;
    let window = cx.add_window(|window, cx| {
        let view = cx.new(|cx| OxideVault::new(path, window, cx));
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
    app.read_with(cx, |a, _| a.session())
}

fn unlock_view(app: &Entity<OxideVault>, cx: &mut VisualTestContext) -> Entity<UnlockView> {
    app.read_with(cx, |a, _| a.unlock_view()).expect("the unlock screen")
}

/// Fill the new-vault form and press Create.
fn create_vault(
    app: &Entity<OxideVault>,
    file: &Path,
    name: &str,
    password: &str,
    confirm: &str,
    key_file: Option<PathBuf>,
    cx: &mut VisualTestContext,
) {
    let view = unlock_view(app, cx);
    let form = view.read_with(cx, |v, _| v.key_form());
    let file = file.to_string_lossy().into_owned();
    cx.update(|window, cx| {
        view.update(cx, |v, cx| {
            v.begin_new_vault(window, cx);
            v.set_new_vault_fields(&file, name, window, cx);
        });
        form.update(cx, |f, cx| {
            f.set_passwords(password, confirm, window, cx);
            f.set_key_file(key_file, cx);
        });
        view.update(cx, |v, cx| v.create(window, cx));
    });
    cx.run_until_parked();
}

fn creds(password: &str) -> Credentials {
    Credentials::password(SecretString::new(password.to_string()))
}

fn titles(session: &Entity<Session>, cx: &mut VisualTestContext) -> Vec<String> {
    session.read_with(cx, |s, _| s.results.iter().map(|e| e.title.clone()).collect())
}

fn add_entry(session: &Entity<Session>, title: &str, cx: &mut VisualTestContext) {
    session.update(cx, |s, cx| {
        let group = s.target_group().expect("root group");
        let edit = EntryEdit {
            title: title.into(),
            ..EntryEdit::default()
        };
        s.execute(Command::CreateEntry { group, edit }, cx)
            .expect("create entry");
    });
}

// ---- the logic under the new-vault form ----

#[test]
fn key_form_rules_never_echo_the_password() {
    assert!(validate_new_key("", "", None).is_err(), "something is required");
    let mismatch = validate_new_key("alpha-secret", "beta-secret", None).expect_err("mismatch");
    assert!(!mismatch.contains("alpha") && !mismatch.contains("beta"));
    assert!(validate_new_key("pw", "pw", None).is_ok());
    let key = tempfile::NamedTempFile::new().expect("key file");
    let only_key = validate_new_key("", "", Some(key.path())).expect("key file only");
    assert!(only_key.password.is_none() && only_key.key_file.is_some());
    assert!(
        validate_new_key("", "stray", Some(key.path())).is_err(),
        "confirm without password"
    );
    assert!(validate_new_key("pw", "pw", Some(Path::new("/definitely/not/here.key"))).is_err());
}

#[test]
fn plan_checks_file_name_and_never_overwrites() {
    let s = scratch();
    let ok = Ok(creds("pw"));
    let path = s.dir.path().join("Family");
    let plan = plan_new_vault(&path.to_string_lossy(), "", ok.clone()).expect("plan");
    assert_eq!(
        plan.path.extension().and_then(|e| e.to_str()),
        Some("kdbx"),
        "extension added"
    );
    assert_eq!(plan.name, "Family", "name defaults to the file name");
    let plan = plan_new_vault(&path.to_string_lossy(), "  Home  ", ok.clone()).expect("plan");
    assert_eq!(plan.name, "Home");

    assert!(plan_new_vault("   ", "", ok.clone()).is_err(), "no file chosen");
    let existing = copy_fixture(&s, "interop-sample.kdbx");
    let err = plan_new_vault(&existing.to_string_lossy(), "", ok.clone()).expect_err("exists");
    assert!(err.contains("already exists"));
    let missing = s.dir.path().join("no-such-folder").join("v.kdbx");
    assert!(plan_new_vault(&missing.to_string_lossy(), "", ok).is_err());
    let bad_key = plan_new_vault(
        &path.to_string_lossy(),
        "",
        Err("The two passwords don't match.".into()),
    );
    assert_eq!(
        bad_key.expect_err("credentials error"),
        "The two passwords don't match."
    );
}

// ---- new vault ----

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[gpui::test]
async fn new_vault_is_created_opened_saved_and_reopened(cx: &mut TestAppContext) {
    let s = scratch();
    let (app, cx) = open_app(None, cx);
    let file = s.dir.path().join("Family.kdbx");

    create_vault(&app, &file, "Family", NEW_PASSWORD, NEW_PASSWORD, None, cx);
    let session = app.read_with(cx, |a, _| a.session()).expect("the new vault is open");
    assert!(file.exists(), "the file was written");
    assert_eq!(session.read_with(cx, |s, _| s.name.to_string()), "Family");
    assert!(session.read_with(cx, |s, _| s.is_writable()));
    assert!(titles(&session, cx).is_empty(), "a new vault is empty");
    let status = session.read_with(cx, |s, _| s.status.clone().map(|t| t.to_string()).unwrap_or_default());
    assert!(!status.contains(NEW_PASSWORD));

    add_entry(&session, "First", cx);
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "saved");
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    assert!(app.read_with(cx, |a, _| a.session()).is_none(), "locked");

    // The new vault is the remembered one: unlocking with the new password shows the entry.
    let session = unlock(&app, NEW_PASSWORD, cx).expect("reopened with the new password");
    assert_eq!(titles(&session, cx), vec!["First".to_string()]);
}

#[gpui::test]
async fn new_vault_with_a_key_file_only_opens_with_it(cx: &mut TestAppContext) {
    let s = scratch();
    let (app, cx) = open_app(None, cx);
    let key = s.dir.path().join("family.key");
    std::fs::write(&key, b"synthetic key file contents for tests").expect("key file");
    let file = s.dir.path().join("KeyOnly.kdbx");

    create_vault(&app, &file, "", "", "", Some(key.clone()), cx);
    assert!(
        app.read_with(cx, |a, _| a.session()).is_some(),
        "created with a key file only"
    );

    let ok = VaultService::unlock(
        &file,
        Credentials {
            password: None,
            key_file: Some(key),
        },
    );
    assert!(ok.is_ok());
    assert!(matches!(
        VaultService::unlock(&file, creds("anything")),
        Err(UnlockError::WrongPassword)
    ));
}

#[gpui::test]
async fn creating_over_an_existing_file_is_refused_and_leaves_it_alone(cx: &mut TestAppContext) {
    let s = scratch();
    let existing = copy_fixture(&s, "interop-sample.kdbx");
    let before = std::fs::read(&existing).expect("read");
    let (app, cx) = open_app(None, cx);

    create_vault(&app, &existing, "Oops", NEW_PASSWORD, NEW_PASSWORD, None, cx);
    assert!(app.read_with(cx, |a, _| a.session()).is_none(), "nothing opened");
    let view = unlock_view(&app, cx);
    assert!(view.read_with(cx, |v, _| v.error().is_some_and(|e| e.contains("already exists"))));
    assert!(
        view.read_with(cx, |v, _| v.is_new_vault()),
        "the form stays so the name can be fixed"
    );
    assert_eq!(std::fs::read(&existing).expect("read"), before, "file untouched");
}

#[gpui::test]
async fn mismatched_passwords_create_nothing(cx: &mut TestAppContext) {
    let s = scratch();
    let (app, cx) = open_app(None, cx);
    let file = s.dir.path().join("Never.kdbx");

    create_vault(&app, &file, "Never", NEW_PASSWORD, "something-else", None, cx);
    assert!(!file.exists());
    let view = unlock_view(&app, cx);
    let error = view
        .read_with(cx, |v, _| v.error().map(str::to_string))
        .expect("an error");
    assert!(error.contains("don't match"));
    assert!(!error.contains(NEW_PASSWORD));
}

#[gpui::test]
async fn new_vault_form_goes_back_to_unlock(cx: &mut TestAppContext) {
    let _s = scratch();
    let (app, cx) = open_app(None, cx);
    let view = unlock_view(&app, cx);
    cx.update(|window, cx| view.update(cx, |v, cx| v.begin_new_vault(window, cx)));
    assert!(view.read_with(cx, |v, _| v.is_new_vault()));
    cx.update(|window, cx| view.update(cx, |v, cx| v.back_to_unlock(window, cx)));
    assert!(!view.read_with(cx, |v, _| v.is_new_vault()));
}

// ---- upgrade ----

#[gpui::test]
fn read_only_notice_sits_above_the_footer_and_opens_details(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("vault-read-only-notice").is_none());

    // Simulate a failed preservation check without tying this UI test to a writer bug.
    session.update(cx, |s, cx| {
        s.read_only_reason = Some("Group[g]/EnableAutoType — would change".into());
        cx.notify();
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let notice = cx.debug_bounds("vault-read-only-notice").expect("read-only notice");
    let footer = cx.debug_bounds("footer-about").expect("app footer");
    assert!(notice.bottom() <= footer.top());
    let details = cx.debug_bounds("vault-read-only-details").expect("Details button");
    cx.simulate_click(details.center(), gpui::Modifiers::none());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("vault-read-only-diagnostic").is_some());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[gpui::test]
async fn kdbx3_vault_offers_an_upgrade_that_makes_it_writable(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "kdbx31-minimal.kdbx");
    let (app, cx) = open_app(Some(path.clone()), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    let before = titles(&session, cx);
    let on_disk = std::fs::read(&path).expect("read");

    assert!(!session.read_with(cx, |s, _| s.is_writable()), "KDBX 3 opens read-only");
    assert!(session.read_with(cx, |s, _| s.can_upgrade()), "and offers the upgrade");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let notice = cx.debug_bounds("vault-upgrade-notice").expect("upgrade notice");
    let footer = cx.debug_bounds("footer-about").expect("app footer");
    assert!(notice.bottom() <= footer.top());

    shell.update(cx, Shell::upgrade_format);
    cx.run_until_parked();
    assert!(
        session.read_with(cx, |s, _| s.is_writable()),
        "writable after the upgrade"
    );
    assert!(!session.read_with(cx, |s, _| s.can_upgrade()));
    assert!(session.read_with(cx, |s, _| s.is_dirty()), "nothing written until Save");
    cx.update(|window, cx| window.draw(cx).clear(cx));
    assert!(cx.debug_bounds("vault-upgrade-notice").is_none());
    assert_eq!(std::fs::read(&path).expect("read"), on_disk, "the file is untouched");
    assert_eq!(titles(&session, cx), before, "same entries");

    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("reopened");
    assert!(!session.read_with(cx, |s, _| s.can_upgrade()), "now KDBX 4");
    assert!(session.read_with(cx, |s, _| s.is_writable()));
    assert_eq!(titles(&session, cx), before);
}

#[gpui::test]
async fn upgrade_with_argon2_ticked_saves_as_kdbx4_with_argon2(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "kdbx31-minimal.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    assert!(shell.read_with(cx, |s, _| s.upgrade_argon2()), "ticked by default");
    assert!(
        matches!(
            session.read_with(cx, |s, _| s.settings()).expect("settings").kdf,
            KdfSettings::AesKdf { .. }
        ),
        "KDBX 3 starts on AES-KDF"
    );

    shell.update(cx, Shell::upgrade_format);
    cx.run_until_parked();
    let status = session
        .read_with(cx, |s, _| s.status.clone())
        .map(|t| t.to_string())
        .unwrap_or_default();
    assert!(session.read_with(cx, |s, _| s.is_writable()), "{status}");
    assert_eq!(
        session.read_with(cx, |s, _| s.settings()).expect("settings").kdf,
        STANDARD_ARGON2,
        "{status}"
    );
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("reopened");
    assert!(!session.read_with(cx, |s, _| s.can_upgrade()), "KDBX 4");
    assert_eq!(
        session.read_with(cx, |s, _| s.settings()).expect("settings").kdf,
        STANDARD_ARGON2
    );
}

#[gpui::test]
async fn upgrade_with_argon2_unticked_keeps_the_key_derivation(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "kdbx31-minimal.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    shell.update(cx, |s, cx| s.set_upgrade_argon2(false, cx));
    shell.update(cx, Shell::upgrade_format);
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.is_writable()));
    assert!(matches!(
        session.read_with(cx, |s, _| s.settings()).expect("settings").kdf,
        KdfSettings::AesKdf { .. }
    ));
}

#[gpui::test]
async fn upgrade_is_not_offered_for_a_kdbx4_vault(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    assert!(!session.read_with(cx, |s, _| s.can_upgrade()));
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    shell.update(cx, Shell::upgrade_format);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "nothing happened");
}

// ---- change master key ----

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[gpui::test]
async fn change_master_key_applies_on_save_and_old_password_stops_working(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(Some(path.clone()), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());

    shell.update(cx, Shell::change_master_key);
    cx.run_until_parked();
    assert_eq!(session.read_with(cx, |s, _| s.prompt.clone()), Some(Prompt::ChangeKey));
    let form = dialogs.read_with(cx, |d, _| d.key_form()).expect("the form is open");

    // Blank, then mismatched: each stays open with a message.
    cx.update(|window, cx| dialogs.update(cx, |d, cx| d.accept(window, cx)));
    assert!(dialogs.read_with(cx, |d, _| d.error().is_some()));
    cx.update(|window, cx| {
        form.update(cx, |f, cx| f.set_passwords(NEW_PASSWORD, "different", window, cx));
        dialogs.update(cx, |d, cx| d.accept(window, cx));
    });
    assert!(dialogs.read_with(cx, |d, _| d.error().is_some_and(|e| e.contains("don't match"))));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "nothing changed yet");

    cx.update(|window, cx| {
        form.update(cx, |f, cx| f.set_passwords(NEW_PASSWORD, NEW_PASSWORD, window, cx));
        dialogs.update(cx, |d, cx| d.accept(window, cx));
    });
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()), "dialog closed");
    assert!(
        session.read_with(cx, |s, _| s.is_dirty()),
        "the key change is a pending save"
    );
    let status = session.read_with(cx, |s, _| s.status.clone().map(|t| t.to_string()).unwrap_or_default());
    assert!(status.contains("Save") && !status.contains(NEW_PASSWORD));
    assert!(
        VaultService::unlock(&path, creds(FIXTURE_PASSWORD)).is_ok(),
        "the file on disk still has the old key until Save"
    );

    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "saved");
    assert!(
        VaultService::unlock(&path, creds(NEW_PASSWORD)).is_ok(),
        "new password opens it"
    );
    assert!(
        matches!(
            VaultService::unlock(&path, creds(FIXTURE_PASSWORD)),
            Err(UnlockError::WrongPassword)
        ),
        "old password no longer does"
    );
}

#[gpui::test]
async fn change_master_key_is_refused_on_a_read_only_vault(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "kdbx31-minimal.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");

    shell.update(cx, Shell::change_master_key);
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()), "no dialog");
    assert!(
        app.read_with(cx, |app, _| app.last_announcement().is_some()),
        "the user is told why"
    );
}

#[gpui::test]
async fn closing_the_key_dialog_drops_the_form_and_what_was_typed(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_fixture(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(Some(path), cx);
    let session = unlock(&app, FIXTURE_PASSWORD, cx).expect("unlocked");
    let shell = app.read_with(cx, |a, _| a.shell()).expect("shell");
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    shell.update(cx, Shell::change_master_key);
    cx.run_until_parked();
    let form = dialogs.read_with(cx, |d, _| d.key_form()).expect("form");
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_passwords(NEW_PASSWORD, NEW_PASSWORD, window, cx)));
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(
        dialogs.read_with(cx, |d, _| d.key_form()).is_none(),
        "the form is dropped with the dialog"
    );
    assert!(matches!(
        session.update(cx, |s, cx| s.execute(Command::Tags, cx)),
        Ok(Outcome::Tags(_))
    ));
}
