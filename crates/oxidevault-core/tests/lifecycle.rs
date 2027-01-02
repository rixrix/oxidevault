//! Vault lifecycle through the service: create, upgrade KDBX 3.x, change the master key.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

mod common;

use std::fs;
use std::path::{Path, PathBuf};

use oxidevault_core::{
    Command, Credentials, EntryEdit, EntrySummary, Outcome, SearchScope, UnlockError, VaultError, VaultService,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

const NEW_PASSWORD: &str = "ov-test-new-password";

fn creds(password_text: Option<&str>, key_file: Option<&Path>) -> Credentials {
    Credentials {
        password: password_text.map(password),
        key_file: key_file.map(Path::to_path_buf),
    }
}

fn write_key_file(dir: &Path, name: &str, bytes: &[u8]) -> PathBuf {
    let path = dir.join(name);
    fs::write(&path, bytes).expect("write key file");
    path
}

fn list(service: &mut VaultService) -> Vec<EntrySummary> {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e,
        other => panic!("unexpected {other:?}"),
    }
}

/// Title, username, url and password of every entry, sorted: the content users care about.
fn content(service: &mut VaultService) -> Vec<(String, String, String, String)> {
    let mut rows: Vec<_> = list(service)
        .into_iter()
        .map(|s| match service.execute(Command::Entry(s.id)).expect("entry") {
            Outcome::Entry(d) => (s.title, s.username, s.url, d.password.to_string()),
            other => panic!("unexpected {other:?}"),
        })
        .collect();
    rows.sort();
    rows
}

fn save(service: &mut VaultService) {
    assert!(matches!(service.execute(Command::Save).expect("save"), Outcome::Saved));
}

/// KDBX major version from the file header (signature 8 bytes, minor u16, major u16).
fn major_version(path: &Path) -> u16 {
    let bytes = fs::read(path).expect("read");
    u16::from_le_bytes([bytes[10], bytes[11]])
}

/// The KDF UUID of Argon2d, which KDBX 4 stores in the clear in the header.
const ARGON2D_UUID: [u8; 16] = [
    0xef, 0x63, 0x6d, 0xdf, 0x8c, 0x29, 0x44, 0x4b, 0x91, 0xf7, 0xa9, 0xa4, 0x03, 0xe3, 0x0a, 0x0c,
];

fn contains(haystack: &[u8], needle: &[u8]) -> bool {
    haystack.windows(needle.len()).any(|w| w == needle)
}

fn files_in(dir: &Path) -> usize {
    fs::read_dir(dir).expect("ls").count()
}

fn add_entry(service: &mut VaultService, title: &str, secret: &str) {
    let root = match service.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t.id,
        other => panic!("unexpected {other:?}"),
    };
    let edit = EntryEdit {
        title: title.into(),
        username: "alice".into(),
        password: password(secret),
        url: "https://new.example.com".into(),
        ..EntryEdit::default()
    };
    service
        .execute(Command::CreateEntry { group: root, edit })
        .expect("create entry");
}

// ---- create ----

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn created_vault_is_kdbx4_argon2_writable_with_recycle_bin_and_survives_edit_and_save() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("new.kdbx");
    let mut service = VaultService::create(&path, creds(Some(NEW_PASSWORD), None), "  My Vault ").expect("create");

    assert_eq!(service.name(), "My Vault");
    assert!(service.is_writable(), "{:?}", service.preservation());
    assert!(!service.is_dirty());
    assert!(service.recycle_bin_enabled());
    assert!(!service.can_upgrade());
    assert!(list(&mut service).is_empty());
    assert_eq!(major_version(&path), 4);
    assert!(contains(&fs::read(&path).expect("read"), &ARGON2D_UUID), "Argon2d KDF");

    add_entry(&mut service, "First", "s3cret-one");
    save(&mut service);
    service.lock();

    let mut reopened = VaultService::unlock(&path, creds(Some(NEW_PASSWORD), None)).expect("unlock");
    assert!(reopened.is_writable());
    assert_eq!(reopened.name(), "My Vault");
    assert_eq!(
        content(&mut reopened),
        vec![(
            "First".into(),
            "alice".into(),
            "https://new.example.com".into(),
            "s3cret-one".into()
        )]
    );
    // Deleting recycles, as the bin is enabled.
    let id = list(&mut reopened)[0].id;
    reopened.execute(Command::DeleteEntry(id)).expect("delete");
    assert!(list(&mut reopened).is_empty());
    save(&mut reopened);
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn created_vault_rejects_the_wrong_password_and_leaves_no_temp_files() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("new.kdbx");
    VaultService::create(&path, creds(Some(NEW_PASSWORD), None), "V")
        .expect("create")
        .lock();
    assert_eq!(files_in(dir.path()), 1, "only the vault file");
    let err = VaultService::unlock(&path, creds(Some("wrong"), None)).expect_err("wrong password");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn created_vault_with_key_file_alone_and_with_both() {
    let dir = tempfile::tempdir().expect("tempdir");
    let key = write_key_file(dir.path(), "a.key", b"synthetic key file contents for tests");

    let key_only = dir.path().join("key-only.kdbx");
    VaultService::create(&key_only, creds(None, Some(&key)), "K")
        .expect("create")
        .lock();
    assert!(
        VaultService::unlock(&key_only, creds(None, Some(&key)))
            .expect("unlock")
            .is_writable()
    );
    assert!(matches!(
        VaultService::unlock(&key_only, creds(Some(NEW_PASSWORD), None)),
        Err(UnlockError::NoCredentials | UnlockError::WrongPassword)
    ));

    let both = dir.path().join("both.kdbx");
    VaultService::create(&both, creds(Some(NEW_PASSWORD), Some(&key)), "B")
        .expect("create")
        .lock();
    assert!(
        VaultService::unlock(&both, creds(Some(NEW_PASSWORD), Some(&key)))
            .expect("unlock")
            .is_writable()
    );
    // Either part alone is not enough.
    assert!(matches!(
        VaultService::unlock(&both, creds(Some(NEW_PASSWORD), None)),
        Err(UnlockError::WrongPassword)
    ));
    assert!(matches!(
        VaultService::unlock(&both, creds(None, Some(&key))),
        Err(UnlockError::WrongPassword)
    ));
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn create_refuses_an_existing_file_and_leaves_it_untouched() {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let before = fs::read(&path).expect("read");
    let err = VaultService::create(&path, creds(Some(NEW_PASSWORD), None), "Over").expect_err("must refuse");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    assert_eq!(fs::read(&path).expect("read"), before, "file untouched");
    assert_eq!(files_in(dir.path()), 1, "no temp file left");
    // The original still opens with its own password.
    VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock original");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn create_refuses_a_dangling_symlink_target_and_bad_input_without_writing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("new.kdbx");

    let no_creds = VaultService::create(&path, Credentials::default(), "V").expect_err("no credentials");
    assert!(matches!(no_creds, VaultError::InvalidOperation(_)), "{no_creds:?}");
    let blank = VaultService::create(&path, creds(Some(NEW_PASSWORD), None), "   ").expect_err("blank name");
    assert!(matches!(blank, VaultError::InvalidOperation(_)), "{blank:?}");
    let missing_key = dir.path().join("absent.key");
    let bad_key = VaultService::create(&path, creds(None, Some(&missing_key)), "V").expect_err("missing key file");
    assert!(matches!(bad_key, VaultError::InvalidOperation(_)), "{bad_key:?}");
    let empty_key = write_key_file(dir.path(), "empty.key", b"");
    assert!(VaultService::create(&path, creds(None, Some(&empty_key)), "V").is_err());
    let no_dir = dir.path().join("no-such-dir").join("new.kdbx");
    assert!(VaultService::create(&no_dir, creds(Some(NEW_PASSWORD), None), "V").is_err());
    assert!(!path.exists());
    assert!(!no_dir.exists());
    assert_eq!(files_in(dir.path()), 1, "only the empty key file");

    #[cfg(unix)]
    {
        let link = dir.path().join("link.kdbx");
        std::os::unix::fs::symlink(dir.path().join("nowhere"), &link).expect("symlink");
        assert!(VaultService::create(&link, creds(Some(NEW_PASSWORD), None), "V").is_err());
        assert!(!dir.path().join("nowhere").exists(), "didn't write through the link");
    }
}

// ---- upgrade ----

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx3_vault_upgrades_in_memory_then_saves_as_kdbx4_with_the_same_content() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let original = fs::read(&path).expect("read");
    assert_eq!(major_version(&path), 3);

    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    assert!(!service.is_writable());
    assert!(service.can_upgrade());
    let before = content(&mut service);
    assert_eq!(before.len(), 1);
    assert!(matches!(
        service.execute(Command::Save),
        Err(VaultError::ReadOnly | VaultError::Save(_))
    ));

    service.upgrade_format().expect("upgrade");
    assert!(service.is_writable(), "{:?}", service.preservation());
    assert!(service.is_dirty());
    assert!(!service.can_upgrade());
    assert_eq!(fs::read(&path).expect("read"), original, "nothing written before Save");
    assert_eq!(content(&mut service), before);

    save(&mut service);
    assert!(!service.is_dirty());
    assert_eq!(major_version(&path), 4);
    service.lock();

    let mut reopened = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    assert!(reopened.is_writable(), "{:?}", reopened.preservation());
    assert!(!reopened.can_upgrade());
    assert_eq!(content(&mut reopened), before);
    // And it takes further edits.
    add_entry(&mut reopened, "After upgrade", "pw");
    save(&mut reopened);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn upgrade_is_refused_for_vaults_that_are_not_kdbx3() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    assert!(service.is_writable());
    assert!(!service.can_upgrade());
    let err = service.upgrade_format().expect_err("not KDBX 3");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    assert!(!service.is_dirty());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn upgrade_is_refused_if_the_file_changed_on_disk_and_the_vault_stays_as_it_was() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    let mut bytes = fs::read(&path).expect("read");
    bytes.push(0);
    fs::write(&path, &bytes).expect("modify");

    let err = service.upgrade_format().expect_err("changed on disk");
    assert!(matches!(err, VaultError::Save(_)), "{err:?}");
    assert!(!service.is_writable());
    assert!(!service.is_dirty());
    assert!(service.can_upgrade(), "still upgradable once reopened");
    assert_eq!(fs::read(&path).expect("read"), bytes);
}

// ---- change credentials ----

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn changed_password_applies_on_save_and_the_old_one_stops_working() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    let before = content(&mut service);
    let on_disk = fs::read(&path).expect("read");

    service
        .change_credentials(creds(Some(NEW_PASSWORD), None))
        .expect("change");
    assert!(service.is_dirty());
    assert_eq!(fs::read(&path).expect("read"), on_disk, "nothing written before Save");
    // Until saved, the file still opens with the old password only.
    VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("old still works before save");

    save(&mut service);
    assert!(!service.is_dirty());
    service.lock();

    assert!(matches!(
        VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)),
        Err(UnlockError::WrongPassword)
    ));
    let mut reopened = VaultService::unlock(&path, creds(Some(NEW_PASSWORD), None)).expect("new works");
    assert!(reopened.is_writable());
    assert_eq!(content(&mut reopened), before);
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn credentials_can_move_between_password_key_file_and_both() {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join("v.kdbx");
    let key_a = write_key_file(dir.path(), "a.key", b"synthetic key A");
    let key_b = write_key_file(dir.path(), "b.key", b"synthetic key B");
    let mut service = VaultService::create(&path, creds(Some(NEW_PASSWORD), None), "V").expect("create");
    add_entry(&mut service, "Keep me", "pw-1");
    save(&mut service);
    let before = content(&mut service);

    let steps: [(Credentials, Credentials); 3] = [
        (creds(Some(NEW_PASSWORD), None), creds(Some(NEW_PASSWORD), Some(&key_a))),
        (creds(Some(NEW_PASSWORD), Some(&key_a)), creds(None, Some(&key_b))),
        (creds(None, Some(&key_b)), creds(Some("third-password"), None)),
    ];
    for (old, new) in steps {
        service.change_credentials(new.clone()).expect("change");
        save(&mut service);
        assert!(
            VaultService::unlock(&path, old).is_err(),
            "old credentials must no longer open the vault"
        );
        let mut reopened = VaultService::unlock(&path, new).expect("new credentials open it");
        assert_eq!(content(&mut reopened), before);
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn invalid_new_credentials_are_refused_and_the_old_key_keeps_working() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    let missing = path.with_file_name("absent.key");

    for bad in [Credentials::default(), creds(None, Some(&missing))] {
        let err = service.change_credentials(bad).expect_err("refused");
        assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
        assert!(!service.is_dirty());
    }
    add_entry(&mut service, "Still saves", "pw");
    save(&mut service);
    service.lock();
    VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("old password still opens it");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn a_failed_save_after_a_key_change_leaves_the_file_opening_with_the_old_credentials() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    service
        .change_credentials(creds(Some(NEW_PASSWORD), None))
        .expect("change");

    // Someone else saves the vault first, so our save is refused.
    let mut other = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    add_entry(&mut other, "Other writer", "pw");
    save(&mut other);
    let theirs = fs::read(&path).expect("read");

    let err = service.execute(Command::Save).expect_err("save refused");
    assert!(matches!(err, VaultError::Save(_)), "{err:?}");
    assert!(service.is_dirty(), "the key change is still pending");
    assert_eq!(
        fs::read(&path).expect("read"),
        theirs,
        "file untouched by the failed save"
    );
    VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("old credentials still open it");
    assert!(VaultService::unlock(&path, creds(Some(NEW_PASSWORD), None)).is_err());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn changing_credentials_needs_a_writable_vault() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    let err = service
        .change_credentials(creds(Some(NEW_PASSWORD), None))
        .expect_err("read-only");
    assert!(matches!(err, VaultError::ReadOnly), "{err:?}");
    assert!(!service.is_dirty());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn upgrade_then_rekey_in_one_session_saves_once_with_the_new_key() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut service = VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).expect("unlock");
    let before = content(&mut service);
    service.upgrade_format().expect("upgrade");
    service
        .change_credentials(creds(Some(NEW_PASSWORD), None))
        .expect("change");
    save(&mut service);
    service.lock();
    assert_eq!(major_version(&path), 4);
    assert!(VaultService::unlock(&path, creds(Some(FIXTURE_PASSWORD), None)).is_err());
    let mut reopened = VaultService::unlock(&path, creds(Some(NEW_PASSWORD), None)).expect("unlock");
    assert_eq!(content(&mut reopened), before);
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
/// KeePassXC writes KDBX 4.0 for most vaults; the `keepass` crate can only write 4.1. Such a
/// vault must open writable, save, and reopen with nothing lost.
#[test]
fn a_kdbx_4_0_vault_written_by_keepassxc_is_writable_and_saves_as_4_1() {
    let (_dir, path) = scratch_copy("kdbx40-sample.kdbx");
    let before = std::fs::read(&path).expect("read");
    assert_eq!(&before[8..12], &[0, 0, 4, 0], "fixture is KDBX 4.0");

    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(service.is_writable(), "{:?}", service.preservation());
    assert!(!service.can_upgrade(), "no explicit upgrade step for 4.0");
    let Outcome::Entries(entries) = service
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    else {
        panic!("unexpected outcome")
    };
    let id = entries.iter().find(|e| e.title == "KDBX 4.0 Login").expect("entry").id;
    let Outcome::Entry(detail) = service.execute(Command::Entry(id)).expect("entry") else {
        panic!("unexpected outcome")
    };
    assert_eq!(detail.summary.username, "grace");
    let mut edit = EntryEdit::from(&*detail);
    edit.username = "grace.hopper".into();
    service.execute(Command::UpdateEntry { id, edit }).expect("update");
    service.execute(Command::Save).expect("save");
    service.lock();

    let after = std::fs::read(&path).expect("read");
    assert_eq!(&after[8..12], &[1, 0, 4, 0], "saved as KDBX 4.1");
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(service.is_writable(), "{:?}", service.preservation());
    let Outcome::Entry(detail) = service.execute(Command::Entry(id)).expect("entry") else {
        panic!("unexpected outcome")
    };
    assert_eq!(detail.summary.username, "grace.hopper");
    assert_eq!(detail.password.as_str(), "kdbx40-secret");
}
