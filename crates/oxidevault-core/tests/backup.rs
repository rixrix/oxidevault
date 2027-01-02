//! Backup of the previous file before a save, and the vault warnings read from fixtures.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-3]
//! @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]

mod common;

use std::fs;
use std::path::Path;

use oxidevault_core::{Credentials, KdfSettings, LoginEdit, SaveError, Vault, VaultService, VaultWarning};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

const SAMPLE: &str = "interop-sample.kdbx";

fn backup_of(path: &Path) -> std::path::PathBuf {
    path.with_file_name("interop-sample.old.kdbx")
}

fn open(path: &Path) -> Vault {
    Vault::unlock(path, password(FIXTURE_PASSWORD)).expect("unlock")
}

fn rename_first_entry(vault: &mut Vault, title: &str) {
    let id = vault.entries()[0].id;
    let edit = LoginEdit {
        title: title.into(),
        ..LoginEdit::default()
    };
    vault.update_login(id, &edit).expect("edit");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn backup_is_the_previous_file_byte_for_byte_and_opens_with_the_old_state() {
    let (dir, path) = scratch_copy(SAMPLE);
    let previous = fs::read(&path).expect("read");
    let old_title = open(&path).entries()[0].title.clone();

    let mut vault = open(&path);
    rename_first_entry(&mut vault, "after the save");
    vault.save().expect("save");

    assert_eq!(fs::read(backup_of(&path)).expect("backup"), previous);
    assert_ne!(fs::read(&path).expect("vault"), previous);
    assert_eq!(open(&backup_of(&path)).entries()[0].title, old_title);
    assert_eq!(open(&path).entries()[0].title, "after the save");
    let names: Vec<_> = fs::read_dir(dir.path())
        .expect("ls")
        .map(|e| e.expect("entry").file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names.len(), 2, "only the vault and its backup remain: {names:?}");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn second_save_replaces_the_backup() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let mut vault = open(&path);
    rename_first_entry(&mut vault, "first");
    vault.save().expect("first save");
    let after_first = fs::read(&path).expect("read");

    rename_first_entry(&mut vault, "second");
    vault.save().expect("second save");

    assert_eq!(fs::read(backup_of(&path)).expect("backup"), after_first);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn disabled_backup_writes_no_file() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let mut vault = open(&path);
    vault.set_backup_before_save(false);
    rename_first_entry(&mut vault, "no backup");
    vault.save().expect("save");
    assert!(!backup_of(&path).exists());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn creating_a_new_vault_makes_no_backup() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("fresh.kdbx");
    VaultService::create(&path, Credentials::password(password("a new password")), "Fresh").expect("create");
    assert!(!dir.path().join("fresh.old.kdbx").exists());
    assert_eq!(fs::read_dir(dir.path()).expect("ls").count(), 1);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn refused_save_leaves_the_backup_alone() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let mut vault = open(&path);
    rename_first_entry(&mut vault, "mine");
    let mut other = open(&path);
    rename_first_entry(&mut other, "theirs");
    other.save().expect("other save");
    let backup = fs::read(backup_of(&path)).expect("backup");

    assert!(matches!(vault.save(), Err(SaveError::ChangedOnDisk)));
    assert_eq!(fs::read(backup_of(&path)).expect("backup"), backup);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn failed_backup_stops_the_save_and_leaves_the_vault_untouched() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let previous = fs::read(&path).expect("read");
    fs::create_dir(backup_of(&path)).expect("blocker");

    let mut vault = open(&path);
    rename_first_entry(&mut vault, "blocked");
    let err = vault.save().expect_err("must fail");
    assert!(matches!(err, SaveError::Backup(_)), "{err:?}");
    assert_eq!(fs::read(&path).expect("vault"), previous);
    assert!(vault.is_dirty(), "the change is still waiting to be saved");

    fs::remove_dir(backup_of(&path)).expect("unblock");
    vault.save().expect("retry");
    assert_eq!(fs::read(backup_of(&path)).expect("backup"), previous);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[cfg(unix)]
#[test]
fn backup_has_the_vault_permissions() {
    use std::os::unix::fs::PermissionsExt;

    let (_dir, path) = scratch_copy(SAMPLE);
    fs::set_permissions(&path, fs::Permissions::from_mode(0o640)).expect("chmod");
    let mut vault = open(&path);
    rename_first_entry(&mut vault, "perms");
    vault.save().expect("save");
    let mode = |p: &Path| fs::metadata(p).expect("meta").permissions().mode() & 0o777;
    assert_eq!(mode(&backup_of(&path)), 0o640);
    assert_eq!(mode(&path), 0o640);
}

fn service(name: &str) -> VaultService {
    VaultService::unlock(&fixture(name), Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx40_vault_reports_it_was_upgraded_in_memory() {
    assert!(service("kdbx40-sample.kdbx").opened_as_kdbx40());
    assert!(!service(SAMPLE).opened_as_kdbx40());
    assert!(!service("kdbx31-minimal.kdbx").opened_as_kdbx40());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx3_fixture_is_reported_with_its_aes_kdf() {
    let warnings = service("kdbx31-minimal.kdbx").warnings();
    assert!(warnings.contains(&VaultWarning::Kdbx3Format), "{warnings:?}");
    assert!(warnings.contains(&VaultWarning::AesKdf), "{warnings:?}");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-3]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn default_argon2_fixture_is_clean_until_the_cost_is_lowered() {
    let mut service = service("kdbx40-sample.kdbx");
    assert!(service.warnings().is_empty(), "{:?}", service.settings().kdf);

    let mut settings = service.settings();
    settings.kdf = KdfSettings::Argon2id {
        iterations: 2,
        memory_kib: 16 * 1024,
        parallelism: 2,
    };
    service.set_settings(&settings).expect("apply");
    assert_eq!(service.warnings(), vec![VaultWarning::Argon2BelowDefaults]);
}
