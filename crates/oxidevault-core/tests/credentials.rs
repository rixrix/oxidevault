//! Unlocking with a key file, alone or with a password; every key-file format KeePassXC reads.
//! The fixtures were written by keepassxc-cli (see fixtures/README.md).
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]

mod common;

use std::path::{Path, PathBuf};

use oxidevault_core::{Command, Credentials, EntryEdit, Outcome, SearchScope, UnlockError, VaultService};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

fn key(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/keys")
        .join(name)
}

fn key_only(key_file: PathBuf) -> Credentials {
    Credentials {
        password: None,
        key_file: Some(key_file),
    }
}

fn both(key_file: PathBuf) -> Credentials {
    Credentials {
        password: Some(password(FIXTURE_PASSWORD)),
        key_file: Some(key_file),
    }
}

fn first_entry(service: &mut VaultService) -> oxidevault_core::EntrySummary {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: "Example Login".into(),
        })
        .expect("list")
    {
        Outcome::Entries(mut e) => e.remove(0),
        other => panic!("unexpected {other:?}"),
    }
}

/// (vault fixture, key file) for each key-file format.
const KEY_ONLY: &[(&str, &str)] = &[
    ("keyfile-xml2.kdbx", "xml2.keyx"),
    ("keyfile-xml1.kdbx", "xml1.keyx"),
    ("keyfile-binary.kdbx", "binary32.key"),
    ("keyfile-hex.kdbx", "hex64.key"),
    ("keyfile-arbitrary.kdbx", "arbitrary.txt"),
];

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn every_key_file_format_unlocks_stays_writable_and_survives_a_save() {
    for (vault, key_file) in KEY_ONLY {
        let (_dir, path) = scratch_copy(vault);
        let credentials = key_only(key(key_file));
        let mut service = VaultService::unlock(&path, credentials.clone()).unwrap_or_else(|e| panic!("{vault}: {e:?}"));
        assert!(service.is_writable(), "{vault}: {:?}", service.preservation());
        let entry = first_entry(&mut service);
        let id = entry.id;
        let mut edit = match service.execute(Command::Entry(id)).expect("entry") {
            Outcome::Entry(d) => EntryEdit::from(&*d),
            other => panic!("unexpected {other:?}"),
        };
        edit.notes = "edited with a key file".into();
        service.execute(Command::UpdateEntry { id, edit }).expect("update");
        assert!(
            matches!(service.execute(Command::Save).expect("save"), Outcome::Saved),
            "{vault}"
        );
        service.lock();

        let mut service = VaultService::unlock(&path, credentials).unwrap_or_else(|e| panic!("{vault} reopen: {e:?}"));
        assert!(service.is_writable(), "{vault}: {:?}", service.preservation());
        match service.execute(Command::Entry(id)).expect("entry") {
            Outcome::Entry(d) => assert_eq!(d.notes, "edited with a key file", "{vault}"),
            other => panic!("unexpected {other:?}"),
        }
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn password_and_key_file_together_unlock_and_both_are_required() {
    let (_dir, path) = scratch_copy("keyfile-xml2-password.kdbx");
    let service = VaultService::unlock(&path, both(key("xml2.keyx"))).expect("unlock with both");
    assert!(service.is_writable(), "{:?}", service.preservation());
    service.lock();

    let err = VaultService::unlock(&path, key_only(key("xml2.keyx"))).expect_err("key file alone");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
    let err =
        VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect_err("password alone");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");

    // Save and reopen with both.
    let mut service = VaultService::unlock(&path, both(key("xml2.keyx"))).expect("unlock");
    let id = first_entry(&mut service).id;
    let mut edit = match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => EntryEdit::from(&*d),
        other => panic!("unexpected {other:?}"),
    };
    edit.title = "Example Login (edited)".into();
    service.execute(Command::UpdateEntry { id, edit }).expect("update");
    service.execute(Command::Save).expect("save");
    service.lock();
    let service = VaultService::unlock(&path, both(key("xml2.keyx"))).expect("reopen");
    assert!(service.is_writable(), "{:?}", service.preservation());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn a_wrong_key_file_or_an_extra_password_is_wrong_password() {
    let (_dir, path) = scratch_copy("keyfile-xml2.kdbx");
    for wrong in ["binary32.key", "xml1.keyx", "hex64.key", "arbitrary.txt"] {
        let err = VaultService::unlock(&path, key_only(key(wrong))).expect_err(wrong);
        assert!(matches!(err, UnlockError::WrongPassword), "{wrong}: {err:?}");
    }
    let err = VaultService::unlock(&path, both(key("xml2.keyx"))).expect_err("extra password");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
    // Password-only vaults reject a key file the vault doesn't use.
    let (_dir2, plain) = scratch_copy("interop-sample.kdbx");
    let err = VaultService::unlock(&plain, both(key("xml2.keyx"))).expect_err("unneeded key file");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn a_missing_unreadable_or_empty_key_file_is_a_key_file_error() {
    let (dir, path) = scratch_copy("keyfile-xml2.kdbx");
    let missing = dir.path().join("does-not-exist.key");
    let err = VaultService::unlock(&path, key_only(missing.clone())).expect_err("missing");
    assert!(
        matches!(&err, UnlockError::KeyFile { path, .. } if *path == missing),
        "{err:?}"
    );
    assert!(err.to_string().contains("does-not-exist.key"));

    // A directory can't be read as a key file.
    let err = VaultService::unlock(&path, key_only(dir.path().to_path_buf())).expect_err("directory");
    assert!(matches!(err, UnlockError::KeyFile { .. }), "{err:?}");

    // KeePassXC rejects an empty key file rather than hashing nothing.
    let empty = dir.path().join("empty.key");
    std::fs::write(&empty, b"").expect("write");
    let err = VaultService::unlock(&path, key_only(empty)).expect_err("empty");
    assert!(matches!(err, UnlockError::KeyFile { .. }), "{err:?}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn key_material_never_appears_in_errors_or_debug_output() {
    let (dir, path) = scratch_copy("keyfile-arbitrary.kdbx");
    let secret_key = dir.path().join("secret.key");
    std::fs::write(&secret_key, b"KEYFILE-SECRET-CONTENT-12345").expect("write");
    let credentials = key_only(secret_key);
    let err = VaultService::unlock(&path, credentials.clone()).expect_err("wrong key");
    let text = format!("{err} {err:?} {credentials:?}");
    assert!(!text.contains("KEYFILE-SECRET-CONTENT"), "{text}");
    assert!(!text.contains("12345"), "{text}");

    let service = VaultService::unlock(&path, key_only(key("arbitrary.txt"))).expect("unlock");
    let text = format!("{service:?}");
    assert!(!text.contains("arbitrary synthetic key file"), "{text}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn key_file_content_is_read_when_unlocking_not_just_the_path() {
    // Same path, different content afterwards: the key is what the file holds at unlock time.
    let (dir, path) = scratch_copy("keyfile-binary.kdbx");
    let copy = dir.path().join("copy.key");
    std::fs::copy(key("binary32.key"), &copy).expect("copy");
    VaultService::unlock(&path, key_only(copy.clone()))
        .expect("unlock")
        .lock();
    std::fs::write(&copy, [0u8; 32]).expect("overwrite");
    let err = VaultService::unlock(&path, key_only(copy)).expect_err("changed key file");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
}

/// The one answer the check of an open vault gives to every wrong input.
fn assert_refused(service: &VaultService, given: Credentials, what: &str) {
    let err = service.verify_credentials(given).expect_err(what);
    assert!(matches!(err, UnlockError::WrongPassword), "{what}: {err:?}");
    assert_eq!(err.to_string(), "Wrong password or key file.", "{what}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn an_open_vault_accepts_only_its_own_password_and_key_file() {
    // Both parts.
    let (dir, path) = scratch_copy("keyfile-xml2-password.kdbx");
    let service = VaultService::unlock(&path, both(key("xml2.keyx"))).expect("unlock");
    service
        .verify_credentials(both(key("xml2.keyx")))
        .expect("the same parts");
    // The same key file from another place is the same key file.
    let moved = dir.path().join("moved.keyx");
    std::fs::copy(key("xml2.keyx"), &moved).expect("copy key file");
    service.verify_credentials(both(moved)).expect("a copy of the key file");
    let wrong_password = Credentials {
        password: Some(password("ov-fixture-passwore")),
        key_file: Some(key("xml2.keyx")),
    };
    assert_refused(&service, wrong_password, "wrong password");
    assert_refused(&service, both(key("xml1.keyx")), "wrong key file");
    assert_refused(&service, key_only(key("xml2.keyx")), "missing password");
    assert_refused(
        &service,
        Credentials::password(password(FIXTURE_PASSWORD)),
        "missing key file",
    );
    assert_refused(&service, Credentials::default(), "nothing");
    assert_refused(&service, both(dir.path().join("gone.keyx")), "unreadable key file");
    let empty = dir.path().join("empty.keyx");
    std::fs::write(&empty, b"").expect("write");
    assert_refused(&service, both(empty), "empty key file");

    // A key file only: an extra password is refused, an empty one too.
    let (_dir, path) = scratch_copy("keyfile-xml2.kdbx");
    let service = VaultService::unlock(&path, key_only(key("xml2.keyx"))).expect("unlock");
    service
        .verify_credentials(key_only(key("xml2.keyx")))
        .expect("the same key file");
    assert_refused(&service, both(key("xml2.keyx")), "extra password");
    let empty_password = Credentials {
        password: Some(password("")),
        key_file: Some(key("xml2.keyx")),
    };
    assert_refused(&service, empty_password, "extra empty password");

    // A password only: an extra key file is refused.
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    service
        .verify_credentials(Credentials::password(password(FIXTURE_PASSWORD)))
        .expect("the same password");
    assert_refused(&service, both(key("xml2.keyx")), "extra key file");
    assert_refused(
        &service,
        Credentials::password(password("ov-fixture-password ")),
        "longer password",
    );
    assert_refused(&service, Credentials::password(password("")), "empty password");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn checking_an_open_vault_reads_no_vault_file_and_changes_nothing() {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let original = std::fs::read(&path).expect("vault");
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    let names = |dir: &Path| {
        let mut names: Vec<_> = std::fs::read_dir(dir)
            .expect("list")
            .map(|entry| entry.expect("entry").file_name())
            .collect();
        names.sort();
        names
    };
    let before = names(dir.path());
    service
        .verify_credentials(Credentials::password(password(FIXTURE_PASSWORD)))
        .expect("accepted");
    assert_refused(&service, Credentials::password(password("wrong")), "wrong");
    assert!(!service.is_dirty());
    assert_eq!(std::fs::read(&path).expect("vault"), original);
    assert_eq!(names(dir.path()), before);

    // An unsaved edit stays, and a vault file that another program replaced or removed cannot
    // keep the person out of it.
    let id = first_entry(&mut service).id;
    let mut edit = match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => EntryEdit::from(&*d),
        other => panic!("unexpected {other:?}"),
    };
    edit.title = "Example Login draft".into();
    service.execute(Command::UpdateEntry { id, edit }).expect("update");
    std::fs::write(&path, b"replaced by another program").expect("replace");
    service
        .verify_credentials(Credentials::password(password(FIXTURE_PASSWORD)))
        .expect("accepted with a replaced file");
    std::fs::remove_file(&path).expect("remove");
    service
        .verify_credentials(Credentials::password(password(FIXTURE_PASSWORD)))
        .expect("accepted without a file");
    assert!(!path.exists(), "nothing was written");
    assert!(service.is_dirty());
    assert_eq!(first_entry(&mut service).title, "Example Login draft");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
/// A changed master key that is not saved yet: the open vault's current credentials count.
#[test]
fn an_unsaved_key_change_is_what_an_open_vault_accepts() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let old = || Credentials::password(password(FIXTURE_PASSWORD));
    let mut service = VaultService::unlock(&path, old()).expect("unlock");
    service.change_credentials(both(key("hex64.key"))).expect("change");
    service
        .verify_credentials(both(key("hex64.key")))
        .expect("the new credentials");
    assert_refused(&service, old(), "the old credentials");
    // The file on disk still opens with the old ones: the check did not save.
    drop(VaultService::unlock(&path, old()).expect("the file keeps the old key"));

    service.execute(Command::Save).expect("save");
    service
        .verify_credentials(both(key("hex64.key")))
        .expect("the new credentials after a save");
    assert_refused(&service, old(), "the old credentials after a save");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
/// Whether a password is part of the credentials, also after a change that is not saved yet.
#[test]
fn an_open_vault_says_whether_a_password_protects_it() {
    let open = |vault: &str, credentials: Credentials| {
        let (dir, path) = scratch_copy(vault);
        (dir, VaultService::unlock(&path, credentials).expect(vault))
    };
    let (_dir, mut service) = open("keyfile-xml2.kdbx", key_only(key("xml2.keyx")));
    assert!(!service.has_password(), "a key file alone");
    service.change_credentials(both(key("hex64.key"))).expect("change");
    assert!(service.has_password(), "the new credentials count at once");
    service.change_credentials(key_only(key("hex64.key"))).expect("change");
    assert!(!service.has_password());
    let (_dir, service) = open("keyfile-xml2-password.kdbx", both(key("xml2.keyx")));
    assert!(service.has_password(), "a password and a key file");
    let (_dir, service) = open("interop-sample.kdbx", Credentials::password(password(FIXTURE_PASSWORD)));
    assert!(service.has_password(), "a password alone");
}

/// The largest key file that is read, as `credentials.rs` states it.
const LARGEST_KEY_FILE: u64 = 64 * 1024 * 1024;

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn a_key_file_over_the_size_limit_is_refused() {
    let (dir, path) = scratch_copy("keyfile-xml2.kdbx");
    let large = dir.path().join("large.key");
    let file = std::fs::File::create(&large).expect("create");
    file.set_len(LARGEST_KEY_FILE + 1).expect("one byte too many");
    let err = VaultService::unlock(&path, key_only(large.clone())).expect_err("too large");
    assert!(matches!(err, UnlockError::KeyFile { .. }), "{err:?}");
    assert!(err.to_string().ends_with("it is larger than 64 MB"), "{err}");

    // At the limit it is read, and it is not this vault's key.
    file.set_len(LARGEST_KEY_FILE).expect("the limit");
    let err = VaultService::unlock(&path, key_only(large)).expect_err("another key");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
/// Opening a named pipe waits for a writer, which never comes. The answer must not wait for it.
#[cfg(unix)]
#[test]
fn a_key_file_that_is_not_a_regular_file_is_refused_at_once() {
    let (dir, path) = scratch_copy("keyfile-xml2.kdbx");
    let pipe = dir.path().join("pipe.key");
    let made = std::process::Command::new("mkfifo")
        .arg(&pipe)
        .status()
        .expect("mkfifo");
    assert!(made.success());
    let link = dir.path().join("link.key");
    std::os::unix::fs::symlink(&pipe, &link).expect("link");
    let (done, answers) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        let open = VaultService::unlock(&path, key_only(key("xml2.keyx"))).expect("unlock");
        for file in [pipe, link, PathBuf::from("/dev/zero")] {
            let unlock = VaultService::unlock(&path, key_only(file.clone())).expect_err("not a key file");
            assert!(matches!(unlock, UnlockError::KeyFile { .. }), "{unlock:?}");
            assert!(unlock.to_string().ends_with("it is not a regular file"), "{unlock}");
            // The check of an open vault gives its one answer for this too.
            assert_refused(&open, key_only(file), "not a regular file");
        }
        done.send(()).ok();
    });
    answers
        .recv_timeout(std::time::Duration::from_secs(60))
        .expect("an answer for each, without waiting for a writer");
    drop(dir);
}
