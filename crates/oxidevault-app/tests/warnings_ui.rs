//! Headless tests for the KDBX 4.0 notice, the key-derivation warnings in Vault settings and the
//! backup preference. Kept in its own test binary because the preferences override is
//! process-wide.
//!
//! @see docs/specs/110-kdbx-storage/spec.md [FR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]

use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::session::Session;
use oxidevault_app::settings_ui::{KdfKind, KdfPreset, SettingsForm};
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{Command, EntryEdit, SearchScope, VaultWarning};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";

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

fn copy_vault(scratch: &Scratch, name: &str) -> PathBuf {
    let path = scratch.dir.path().join("vault.kdbx");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name);
    std::fs::copy(fixture, &path).expect("copy fixture");
    path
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

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<SettingsForm> {
    shell.update(cx, Shell::vault_settings);
    cx.run_until_parked();
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    dialogs
        .read_with(cx, |d, _| d.settings_form())
        .expect("settings dialog open")
}

fn notice(session: &Entity<Session>, cx: &mut VisualTestContext) -> bool {
    session.read_with(cx, |s, _| s.kdbx40_notice())
}

/// Change one entry so the vault is dirty, then save through the session (a background task).
fn edit_and_save(session: &Entity<Session>, cx: &mut VisualTestContext) {
    session.update(cx, |s, cx| {
        let id = s
            .execute(
                Command::List {
                    scope: SearchScope::All,
                    query: String::new(),
                },
                cx,
            )
            .map(|o| match o {
                oxidevault_core::Outcome::Entries(e) => e[0].id,
                other => panic!("list: {other:?}"),
            })
            .expect("list");
        let edit = EntryEdit {
            title: "edited".into(),
            ..EntryEdit::default()
        };
        s.execute(Command::UpdateEntry { id, edit }, cx).expect("edit");
        s.save(cx);
    });
    cx.run_until_parked();
}

#[gpui::test]
async fn kdbx40_notice_shows_once_and_dismissal_is_remembered_for_that_vault(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "kdbx40-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    assert!(notice(&session, cx), "shown for a KDBX 4.0 vault");

    shell.update(cx, Shell::dismiss_kdbx40_notice);
    cx.run_until_parked();
    assert!(!notice(&session, cx));
    let remembered = prefs::Prefs::load().kdbx40_notice_dismissed;
    assert_eq!(remembered, Some(std::fs::canonicalize(&path).expect("canonical")));
}

#[gpui::test]
async fn kdbx40_notice_stays_hidden_for_a_vault_already_dismissed(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "kdbx40-sample.kdbx");
    prefs::Prefs {
        kdbx40_notice_dismissed: Some(std::fs::canonicalize(&path).expect("canonical")),
        ..prefs::Prefs::load()
    }
    .save();
    let (app, cx) = open_app(path, cx);
    let (session, _) = unlock(&app, cx);
    assert!(!notice(&session, cx));
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[gpui::test]
async fn kdbx40_notice_goes_away_after_the_vault_is_saved(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "kdbx40-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _) = unlock(&app, cx);
    assert!(notice(&session, cx));
    edit_and_save(&session, cx);
    assert!(!notice(&session, cx));
}

#[gpui::test]
async fn no_kdbx40_notice_for_a_41_vault(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, _) = unlock(&app, cx);
    assert!(!notice(&session, cx));
}

#[gpui::test]
async fn settings_warn_about_weak_key_derivation_as_it_is_chosen(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "kdbx40-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (_, shell) = unlock(&app, cx);
    let form = open_settings(&shell, cx);
    let warnings = |cx: &mut VisualTestContext| cx.update(|_, cx| form.read(cx).warnings(cx));

    assert!(warnings(cx).is_empty(), "the fixture uses KeePassXC's defaults");

    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_custom_kdf(KdfKind::Argon2id, "2", "16", "2", window, cx);
        });
    });
    assert_eq!(warnings(cx), vec![VaultWarning::Argon2BelowDefaults]);

    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_custom_kdf(KdfKind::Aes, "60000", "16", "2", window, cx);
        });
    });
    assert_eq!(warnings(cx), vec![VaultWarning::AesKdf]);

    cx.update(|window, cx| form.update(cx, |f, cx| f.set_preset(KdfPreset::Standard, window, cx)));
    assert!(warnings(cx).is_empty());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2] [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
// @see docs/specs/220-preferences/spec.md [FR-1]
// @see docs/specs/220-preferences/design.md [DES-WRITE]
#[gpui::test]
async fn backup_is_on_by_default_and_the_switch_turns_it_off(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let backup = path.with_file_name("vault.old.kdbx");
    let previous = std::fs::read(&path).expect("read");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, _) = unlock(&app, cx);
    assert!(prefs::Prefs::load().backup_before_save, "on by default");

    edit_and_save(&session, cx);
    assert_eq!(std::fs::read(&backup).expect("backup written"), previous);

    std::fs::remove_file(&backup).expect("remove");
    cx.update(|window, cx| window.dispatch_action(Box::new(oxidevault_app::actions::Preferences), cx));
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let toggle = cx.debug_bounds("preferences-backup").expect("backup preference");
    cx.simulate_click(toggle.center(), gpui::Modifiers::none());
    cx.run_until_parked();
    assert!(!prefs::Prefs::load().backup_before_save, "remembered");
    edit_and_save(&session, cx);
    assert!(!backup.exists(), "no backup when switched off");
}
