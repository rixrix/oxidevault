//! Unlocking with a key file, alone or with a password; every key-file format KeePassXC reads.
//! The fixtures were written by keepassxc-cli (see fixtures/README.md).
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-2] [DES-SEC]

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
