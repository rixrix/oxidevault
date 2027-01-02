//! Headless tests for the import flow, CSV export, the vault settings dialog and the Argon2
//! option on the upgrade banner. Native file dialogs can't be driven headlessly; the logic under
//! them (`ImportView::open_path`, `Dialogs::export_to`) is tested directly.
//!
//! @see docs/specs/140-import-export/spec.md [FR-1]
//! @see docs/specs/140-import-export/design.md [DES-OVR]
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]

use std::io::{BufWriter, Write as _};
use std::path::{Path, PathBuf};

use gpui::{AppContext as _, Entity, TestAppContext, VisualTestContext};
use oxidevault_app::app::OxideVault;
use oxidevault_app::dialogs::{Dialogs, Prompt};
use oxidevault_app::import_ui::{CsvField, ImportView, Step, format_label, suggest_mapping, summarize};
use oxidevault_app::session::{Session, Undo};
use oxidevault_app::settings_ui::{
    Estimate, KdfKind, KdfPreset, STANDARD_ARGON2, STRONG_ARGON2, SettingsForm, describe_estimate, estimate_unlock,
};
use oxidevault_app::shell::Shell;
use oxidevault_app::{actions, prefs};
use oxidevault_core::{
    Command, ImportFormat, KdfSettings, Outcome, SearchScope, csv_headers, detect_format, read_export,
};

const FIXTURE_PASSWORD: &str = "ov-fixture-password";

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

fn copy_vault(scratch: &Scratch, name: &str) -> PathBuf {
    let path = scratch.dir.path().join("vault.kdbx");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name);
    std::fs::copy(fixture, &path).expect("copy fixture");
    path
}

fn import_sample(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/imports")
        .join(name)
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

fn open_import(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> Entity<ImportView> {
    shell.update(cx, Shell::import);
    cx.run_until_parked();
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    dialogs
        .read_with(cx, |d, _| d.import_view())
        .expect("import dialog open")
}

fn entry_count(session: &Entity<Session>, cx: &mut VisualTestContext) -> usize {
    session.update(cx, |s, cx| {
        match s.execute(
            Command::List {
                scope: SearchScope::All,
                query: String::new(),
            },
            cx,
        ) {
            Ok(Outcome::Entries(e)) => e.len(),
            other => panic!("list: {other:?}"),
        }
    })
}

// ---- pure logic ----

#[test]
fn column_suggestions_follow_header_names() {
    let headers: Vec<String> = ["Name", "Account", "Secret", "Address", "Comment", "Folder", "OneTime"]
        .map(String::from)
        .to_vec();
    let m = suggest_mapping(&headers);
    assert_eq!((m.title, m.url, m.notes, m.group), (Some(0), Some(3), Some(4), Some(5)));
    assert_eq!(m.password, None, "\"Secret\" isn't guessed");
    let named: Vec<String> = ["login", "pwd", "website", "folder", "otp"].map(String::from).to_vec();
    let m = suggest_mapping(&named);
    assert_eq!(
        (m.username, m.password, m.url, m.group, m.totp),
        (Some(0), Some(1), Some(2), Some(3), Some(4))
    );
}

#[test]
fn preview_counts_come_from_the_plan_without_reading_values() {
    let path = import_sample("keepassxc-sample.csv");
    let format = detect_format(&path).expect("detect");
    assert_eq!(format, ImportFormat::KeePassXcCsv);
    assert_eq!(format_label(format), "KeePassXC (CSV)");
    let plan = read_export(&path, format, None).expect("read");
    let summary = summarize(&plan);
    assert_eq!(summary.total, plan.entries.len());
    assert_eq!(
        summary.item_types.into_iter().collect::<Vec<_>>(),
        [("Entry", summary.total)]
    );
    assert_eq!(summary.groups.iter().map(|(_, n)| n).sum::<usize>(), summary.total);
    assert!(summary.groups.len() >= 2, "several groups: {:?}", summary.groups);
}

#[test]
fn preview_keeps_ambiguous_paths_separate() {
    let mut plan =
        read_export(&import_sample("keepassxc-sample.csv"), ImportFormat::KeePassXcCsv, None).expect("read sample");
    let entry = plan.entries.pop().expect("sample entry");
    plan.groups = vec![vec!["A / B".into()], vec!["Empty".into()]];
    plan.entries.clear();
    for path in [vec!["A".into(), "B".into()], vec!["A / B".into()], vec!["A / B".into()]] {
        let mut imported = entry.clone();
        imported.group_path = path;
        plan.entries.push(imported);
    }
    let summary = summarize(&plan);
    assert_eq!(summary.total, 3);
    assert_eq!(summary.groups.len(), 3);
    assert!(summary.groups.contains(&(r#""A / B""#.into(), 2)));
    assert!(summary.groups.contains(&("A / B".into(), 1)));
    assert!(summary.groups.contains(&("Empty".into(), 0)));
}

#[test]
fn onepassword_preview_distinguishes_categories() {
    let plan = read_export(
        &import_sample("onepassword-sample.1pux"),
        ImportFormat::OnePassword1pux,
        None,
    )
    .expect("read archive");
    let summary = summarize(&plan);
    assert!(summary.item_types.contains_key("Login"));
    assert!(summary.item_types.len() > 1);
    assert_eq!(summary.item_types.values().sum::<usize>(), summary.total);
}

#[test]
fn unlock_time_estimates_exist_for_argon2_only() {
    let small = KdfSettings::Argon2id {
        iterations: 1,
        memory_kib: 8 * 1024,
        parallelism: 1,
    };
    assert!(estimate_unlock(&small).is_some());
    assert!(estimate_unlock(&KdfSettings::AesKdf { rounds: 1000 }).is_none());
    assert_eq!(describe_estimate(Estimate::None), "Not measured yet.");
}

// ---- import flow ----

// @see docs/specs/140-import-export/spec.md [FR-2] [FR-3]
// @see docs/specs/140-import-export/design.md [DES-APPLY]
#[gpui::test]
async fn bitwarden_import_previews_then_applies_in_memory_and_can_be_discarded(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let before = entry_count(&session, cx);
    let on_disk = std::fs::read(&path).expect("read");
    let existing: Vec<String> = session.read_with(cx, |s, _| s.results.iter().map(|e| e.title.clone()).collect());

    let view = open_import(&shell, cx);
    assert_eq!(session.read_with(cx, |s, _| s.prompt.clone()), Some(Prompt::Import));
    assert_eq!(view.read_with(cx, |v, _| v.step()), Step::Pick);
    view.update(cx, |v, cx| v.open_path(import_sample("bitwarden-sample.json"), cx));
    cx.run_until_parked();
    assert_eq!(
        view.read_with(cx, |v, _| v.step()),
        Step::Preview,
        "known format goes straight to the preview"
    );
    let summary = view.read_with(cx, |v, _| v.summary().cloned()).expect("summary");
    assert_eq!(summary.total, 5);
    assert_eq!(
        summary
            .item_types
            .iter()
            .map(|(&kind, &count)| (kind, count))
            .collect::<Vec<_>>(),
        [("Card", 1), ("Identity", 1), ("Login", 2), ("Secure note", 1)]
    );
    assert!(view.read_with(cx, |v, _| {
        v.warnings()
            .iter()
            .any(|w| w.contains("unsupported item type, skipped"))
    }));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "previewing writes nothing");
    assert_eq!(entry_count(&session, cx), before);

    // Cancel: the vault stays untouched and clean.
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(
        shell
            .read_with(cx, |s, _| s.dialogs())
            .read_with(cx, |d, _| d.import_view())
            .is_none()
    );
    assert!(
        !session.read_with(cx, |s, _| s.is_dirty()),
        "cancelled import leaves the vault clean"
    );
    assert_eq!(entry_count(&session, cx), before);

    // Import for real.
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(import_sample("bitwarden-sample.json"), cx));
    cx.run_until_parked();
    let applied = cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx)));
    assert!(
        applied,
        "the import was applied: {:?}",
        view.read_with(cx, |v, _| v.error().map(str::to_string))
    );
    cx.run_until_parked();
    assert_eq!(entry_count(&session, cx), before + summary.total);
    assert!(session.read_with(cx, |s, _| s.is_dirty()), "in memory until Save");
    assert_eq!(std::fs::read(&path).expect("read"), on_disk, "the file is untouched");
    let status = app.read_with(cx, |app, _| app.last_announcement().expect("import notice").to_owned());
    assert!(status.contains(&summary.total.to_string()), "{status}");
    let undo = session.read_with(cx, |s, _| s.undo.clone());
    assert_eq!(undo.as_ref().map(Undo::label), Some("Discard import"));

    let imported_title = session
        .read_with(cx, |s, _| {
            s.results
                .iter()
                .map(|e| e.title.clone())
                .find(|t| !existing.contains(t))
        })
        .expect("an imported title");
    // Select something the import added, so discarding has a selection to repair.
    let imported_id = session
        .read_with(cx, |s, _| {
            s.results.iter().find(|e| e.title == imported_title).map(|e| e.id)
        })
        .expect("an imported entry is listed");
    session.update(cx, |s, cx| s.select(Some(imported_id), cx));

    // Discard import: an exact revert, not a trip through the recycle bin.
    session.update(cx, Session::undo);
    cx.run_until_parked();
    assert_eq!(
        entry_count(&session, cx),
        before,
        "imported entries removed from the vault"
    );
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "the vault is clean again");
    assert!(
        session.read_with(cx, |s, _| s.undo.is_none()),
        "nothing left to discard"
    );
    assert!(
        session.read_with(cx, |s, _| s.selected.is_none() && s.detail.is_none()),
        "selection is consistent"
    );
}

#[gpui::test]
async fn import_notice_contains_no_vault_data(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (_, shell) = unlock(&app, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(import_sample("keepassxc-sample.csv"), cx));
    cx.run_until_parked();
    cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx)));
    cx.run_until_parked();
    let status = app.read_with(cx, |app, _| app.last_announcement().expect("import notice").to_owned());
    for secret in [
        "kx-root-pass-001",
        "kx-mail-pass-002",
        "Root Entry",
        "Example Mail",
        "dave@example.com",
    ] {
        assert!(!status.contains(secret), "status leaks an imported value: {status}");
    }
}

#[gpui::test]
async fn large_import_preview_remains_usable_when_changing_the_destination(cx: &mut TestAppContext) {
    let scratch = scratch();
    let export = scratch.dir.path().join("large.csv");
    let mut out = BufWriter::new(std::fs::File::create(&export).expect("create export"));
    writeln!(
        out,
        "Group,Title,Username,Password,URL,Notes,TOTP,Icon,Last Modified,Created"
    )
    .expect("headers");
    for n in 0..25_000 {
        writeln!(out, "Root/Folder {n},Sample,,,,,,0,,").expect("row");
    }
    out.flush().expect("flush");
    let (app, cx) = open_app(copy_vault(&scratch, "interop-sample.kdbx"), cx);
    let (session, shell) = unlock(&app, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(export, cx));
    cx.run_until_parked();
    let (group, root) = session.read_with(cx, |s, _| {
        let tree = s.tree.as_ref().expect("vault tree");
        (tree.children.first().expect("existing group").id, tree.id)
    });
    for destination in [group, root] {
        view.update(cx, |v, cx| v.set_destination(destination, cx));
        cx.run_until_parked();
        view.read_with(cx, |v, _| {
            let summary = v.summary().expect("preview");
            assert_eq!((summary.total, summary.groups.len()), (25_000, 25_000));
            assert_eq!(v.destination(), Some(destination));
            assert!(v.can_proceed());
        });
    }
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
}

#[gpui::test]
async fn empty_groups_can_be_previewed_cancelled_and_applied(cx: &mut TestAppContext) {
    let scratch = scratch();
    let path = copy_vault(&scratch, "interop-sample.kdbx");
    let export = scratch.dir.path().join("groups.json");
    std::fs::write(&export, r#"{"folders":[{"id":"f","name":"Design/Empty"}],"items":[]}"#).expect("write");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(export.clone(), cx));
    cx.run_until_parked();
    view.read_with(cx, |v, _| {
        let summary = v.summary().expect("group-only preview");
        assert_eq!(summary.total, 0);
        assert!(summary.groups.contains(&("Design / Empty".into(), 0)));
        assert!(v.can_proceed());
        assert_eq!(v.primary_label(), "Import groups");
    });
    session.update(cx, |s, cx| s.set_prompt(None, cx));
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(export, cx));
    cx.run_until_parked();
    assert!(cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx))));
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    session.update(cx, Session::undo);
    cx.run_until_parked();
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
}

#[gpui::test]
async fn saving_after_an_import_makes_it_permanent(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let before = entry_count(&session, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(import_sample("lastpass-sample.csv"), cx));
    cx.run_until_parked();
    let total = view.read_with(cx, |v, _| v.summary().cloned()).expect("summary").total;
    cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx)));
    shell.update(cx, Shell::save);
    cx.run_until_parked();
    assert!(
        session.read_with(cx, |s, _| s.undo.is_none()),
        "no discard after a save"
    );
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let (session, _shell) = unlock(&app, cx);
    assert_eq!(
        entry_count(&session, cx),
        before + total,
        "the import survived save, lock and reopen"
    );
}

// @see docs/specs/140-import-export/spec.md [FR-1]
// @see docs/specs/140-import-export/design.md [DES-OVR]
#[gpui::test]
async fn unknown_csv_headers_lead_to_column_mapping(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let before = entry_count(&session, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(import_sample("generic-sample.csv"), cx));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.step()), Step::Mapping);
    assert_eq!(view.read_with(cx, |v, _| v.headers().len()), 7);
    assert!(
        view.read_with(cx, |v, _| v.mapping().title.is_some()),
        "title column guessed"
    );

    // "Secret" holds the passwords; the guess left it out, so assign it.
    view.update(cx, |v, cx| v.set_column(CsvField::Password, Some(2), cx));
    view.update(cx, |v, cx| v.set_column(CsvField::Username, Some(1), cx));
    let applied = cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx)));
    assert!(!applied, "Continue moves to the preview, it doesn't import");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.step()), Step::Preview);
    assert_eq!(entry_count(&session, cx), before, "still nothing written");
    let applied = cx.update(|window, cx| view.update(cx, |v, cx| v.proceed(window, cx)));
    assert!(applied);
    cx.run_until_parked();
    assert_eq!(entry_count(&session, cx), before + 2);
}

#[gpui::test]
async fn an_unreadable_file_shows_an_error_and_changes_nothing(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let junk = s.dir.path().join("junk.json");
    std::fs::write(&junk, b"{ this is not an export").expect("write");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let view = open_import(&shell, cx);
    view.update(cx, |v, cx| v.open_path(junk, cx));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |v, _| v.step()), Step::Pick);
    assert!(view.read_with(cx, |v, _| v.error().is_some()));
    assert!(!session.read_with(cx, |s, _| s.is_dirty()));
    view.update(cx, |v, cx| v.open_path(s.dir.path().join("missing.csv"), cx));
    cx.run_until_parked();
    assert!(
        view.read_with(cx, |v, _| v.error().is_some()),
        "a missing file is an error, not a panic"
    );
}

#[gpui::test]
async fn import_is_refused_on_a_read_only_vault(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "kdbx31-minimal.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    shell.update(cx, Shell::import);
    cx.run_until_parked();
    assert!(
        session.read_with(cx, |s, _| s.prompt.is_none()),
        "no import dialog on a read-only vault"
    );
    assert!(app.read_with(cx, |app, _| app.last_announcement().is_some()));
}

// ---- CSV export ----

// @see docs/specs/140-import-export/spec.md [FR-4]
// @see docs/specs/140-import-export/design.md [DES-CSV]
#[gpui::test]
async fn csv_export_warns_first_then_writes_only_where_chosen_and_round_trips(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let before = entry_count(&session, cx);

    shell.update(cx, Shell::export_csv);
    cx.run_until_parked();
    assert_eq!(
        session.read_with(cx, |s, _| s.prompt.clone()),
        Some(Prompt::ExportCsv),
        "the warning comes first"
    );
    let dialogs: Entity<Dialogs> = shell.read_with(cx, |s, _| s.dialogs());
    assert!(
        std::fs::read_dir(s.dir.path())
            .expect("dir")
            .all(|e| { !e.expect("entry").file_name().to_string_lossy().ends_with(".csv") }),
        "nothing is written before a path is chosen"
    );

    let out = s.dir.path().join("export.csv");
    dialogs.update(cx, |d, cx| d.export_to(&out, cx));
    cx.run_until_parked();
    assert!(out.is_file());
    assert!(
        session.read_with(cx, |s, _| s.prompt.is_none()),
        "dialog closes after exporting"
    );
    let status = session
        .read_with(cx, |s, _| s.status.clone().map(|t| t.to_string()))
        .unwrap_or_default();
    assert!(
        status.contains("not encrypted") && status.contains("export.csv"),
        "{status}"
    );
    assert!(
        !status.contains(s.dir.path().to_string_lossy().as_ref()),
        "only the file name is shown"
    );

    // The exported file reads back as the same number of entries.
    let plan = read_export(&out, detect_format(&out).expect("detect"), None).expect("read back");
    assert_eq!(plan.entries.len(), before);
    assert!(csv_headers(&out).expect("headers").len() > 3);

    // Writing over an existing file is refused, and the error stays in the dialog.
    shell.update(cx, Shell::export_csv);
    cx.run_until_parked();
    let before_bytes = std::fs::read(&out).expect("read");
    dialogs.update(cx, |d, cx| d.export_to(&out, cx));
    assert!(dialogs.read_with(cx, |d, _| d.error().is_some()));
    assert_eq!(session.read_with(cx, |s, _| s.prompt.clone()), Some(Prompt::ExportCsv));
    assert_eq!(
        std::fs::read(&out).expect("read"),
        before_bytes,
        "existing file untouched"
    );
}

// ---- vault settings ----

fn open_settings(shell: &Entity<Shell>, cx: &mut VisualTestContext) -> (Entity<Dialogs>, Entity<SettingsForm>) {
    shell.update(cx, Shell::vault_settings);
    cx.run_until_parked();
    let dialogs = shell.read_with(cx, |s, _| s.dialogs());
    let form = dialogs
        .read_with(cx, |d, _| d.settings_form())
        .expect("settings dialog open");
    (dialogs, form)
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[gpui::test]
async fn settings_dialog_applies_changes_in_memory_and_they_survive_save_and_reopen(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path.clone(), cx);
    let (session, shell) = unlock(&app, cx);
    let (dialogs, form) = open_settings(&shell, cx);

    // Untouched, the form reproduces the current settings: Apply changes nothing.
    let current = session.read_with(cx, |s, _| s.settings()).expect("settings");
    assert_eq!(cx.update(|_, cx| form.read(cx).settings(cx)).expect("form"), current);

    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_name("Renamed Vault", window, cx);
            f.set_recycle_bin(false, cx);
            f.set_history(" 7", "3", window, cx);
            f.set_preset(KdfPreset::Standard, window, cx);
        });
    });
    cx.update(|window, cx| dialogs.update(cx, |d, cx| d.accept(window, cx)));
    cx.run_until_parked();
    assert!(session.read_with(cx, |s, _| s.prompt.is_none()), "dialog closed");
    assert!(dialogs.read_with(cx, |d, _| d.error().is_none()));
    assert_eq!(session.read_with(cx, |s, _| s.name.to_string()), "Renamed Vault");
    assert!(session.read_with(cx, |s, _| s.is_dirty()));
    let applied = session.read_with(cx, |s, _| s.settings()).expect("settings");
    assert!(!applied.recycle_bin_enabled);
    assert_eq!(applied.history_max_items, Some(7));
    assert_eq!(applied.history_max_size, Some(3 * 1024 * 1024));
    assert_eq!(applied.kdf, STANDARD_ARGON2);

    shell.update(cx, Shell::save);
    cx.run_until_parked();
    shell.update(cx, Shell::lock);
    cx.run_until_parked();
    let (session, _shell) = unlock(&app, cx);
    assert_eq!(
        session.read_with(cx, |s, _| s.settings()).expect("settings"),
        applied,
        "settings survive reopen"
    );
}

#[gpui::test]
async fn settings_bounds_are_explained_in_the_dialog_and_nothing_is_applied(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (session, shell) = unlock(&app, cx);
    let (dialogs, form) = open_settings(&shell, cx);

    for (kind, iterations, memory, lanes) in [
        (KdfKind::Argon2id, "257", "1024", "2"),
        (KdfKind::Argon2id, "0", "64", "2"),
        (KdfKind::Argon2id, "3", "4", "2"),
        (KdfKind::Argon2id, "3", "2048", "2"),
        (KdfKind::Argon2d, "3", "64", "0"),
        (KdfKind::Argon2d, "three", "64", "2"),
        (KdfKind::Aes, "0", "64", "2"),
    ] {
        cx.update(|window, cx| {
            form.update(cx, |f, cx| {
                f.set_custom_kdf(kind, iterations, memory, lanes, window, cx);
            });
        });
        assert!(
            cx.update(|_, cx| form.read(cx).kdf(cx)).is_err(),
            "{kind:?} {iterations}/{memory}/{lanes} should be refused"
        );
        cx.update(|window, cx| dialogs.update(cx, |d, cx| d.accept(window, cx)));
        assert!(
            dialogs.read_with(cx, |d, _| d.error().is_some()),
            "error shown in the dialog"
        );
        assert_eq!(
            session.read_with(cx, |s, _| s.prompt.clone()),
            Some(Prompt::VaultSettings),
            "dialog stays open"
        );
    }
    assert!(!session.read_with(cx, |s, _| s.is_dirty()), "nothing was applied");

    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_custom_kdf(KdfKind::Argon2id, "2", "8", "1", window, cx);
        });
    });
    assert_eq!(
        cx.update(|_, cx| form.read(cx).kdf(cx)),
        Ok(KdfSettings::Argon2id {
            iterations: 2,
            memory_kib: 8 * 1024,
            parallelism: 1
        })
    );
    assert_eq!(
        cx.update(|_, cx| form.read(cx).settings(cx)).map(|s| s.kdf),
        cx.update(|_, cx| form.read(cx).kdf(cx))
    );
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_name("  ", window, cx)));
    assert!(
        cx.update(|_, cx| form.read(cx).settings(cx)).is_err(),
        "a blank name is refused"
    );
}

#[gpui::test]
async fn presets_and_the_measured_unlock_estimate(cx: &mut TestAppContext) {
    let s = scratch();
    let path = copy_vault(&s, "interop-sample.kdbx");
    let (app, cx) = open_app(path, cx);
    let (_session, shell) = unlock(&app, cx);
    let (_dialogs, form) = open_settings(&shell, cx);
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_preset(KdfPreset::Strong, window, cx)));
    assert_eq!(cx.update(|_, cx| form.read(cx).kdf(cx)), Ok(STRONG_ARGON2));
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_preset(KdfPreset::Standard, window, cx)));
    assert_eq!(cx.update(|_, cx| form.read(cx).kdf(cx)), Ok(STANDARD_ARGON2));
    assert_eq!(form.read_with(cx, |f, _| f.estimate()), Estimate::None);

    // A small custom cost keeps the test quick; the estimate is measured, so only its presence is checked.
    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_custom_kdf(KdfKind::Argon2id, "1", "8", "1", window, cx);
        });
    });
    form.update(cx, SettingsForm::measure);
    assert_eq!(form.read_with(cx, |f, _| f.estimate()), Estimate::Measuring);
    cx.executor().allow_parking();
    cx.run_until_parked();
    assert!(matches!(form.read_with(cx, |f, _| f.estimate()), Estimate::Done(_)));
    // Changing the cost drops a stale estimate.
    cx.update(|window, cx| {
        form.update(cx, |f, cx| {
            f.set_custom_kdf(KdfKind::Argon2id, "2", "8", "1", window, cx);
        });
    });
    assert_eq!(form.read_with(cx, |f, _| f.estimate()), Estimate::None);
    // AES-KDF can't be timed here.
    cx.update(|window, cx| form.update(cx, |f, cx| f.set_custom_kdf(KdfKind::Aes, "1000", "8", "1", window, cx)));
    form.update(cx, SettingsForm::measure);
    cx.run_until_parked();
    assert_eq!(form.read_with(cx, |f, _| f.estimate()), Estimate::Unavailable);
}

#[gpui::test]
async fn renaming_in_the_form_keeps_exact_custom_kdf_parameters(cx: &mut TestAppContext) {
    let s = scratch();
    let (app, cx) = open_app(copy_vault(&s, "interop-sample.kdbx"), cx);
    let (session, shell) = unlock(&app, cx);
    let mut original = session.read_with(cx, |s, _| s.settings()).expect("settings");
    original.kdf = KdfSettings::Argon2d {
        iterations: 2,
        memory_kib: 8193,
        parallelism: 1,
    };
    session
        .update(cx, |s, cx| s.apply_settings(&original, cx))
        .expect("set");
    let (dialogs, form) = open_settings(&shell, cx);
    cx.update(|window, cx| {
        form.update(cx, |f, cx| f.set_name("New name", window, cx));
        dialogs.update(cx, |d, cx| d.accept(window, cx));
    });
    let changed = session.read_with(cx, |s, _| s.settings()).expect("changed settings");
    assert_eq!(changed.kdf, original.kdf);
    assert_eq!(changed.name, "New name");
}
