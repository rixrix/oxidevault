//! Round-trip and failure-path tests against fixtures written by KeePassXC 2.8.0.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-2]
//! @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]

mod common;

use std::fs;

use keepass::{Database, DatabaseKey};
use oxidevault_core::{LoginEdit, Preservation, SaveError, UnlockError, Vault};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

const SAMPLE: &str = "interop-sample.kdbx";

fn open(path: &std::path::Path) -> Vault {
    Vault::unlock(path, password(FIXTURE_PASSWORD)).expect("unlock")
}

fn raw_db(path: &std::path::Path) -> Database {
    Database::open(
        &mut fs::File::open(path).expect("open"),
        DatabaseKey::new().with_password(FIXTURE_PASSWORD),
    )
    .expect("parse")
}

fn find(vault: &Vault, title: &str) -> oxidevault_core::EntryId {
    vault.entries().into_iter().find(|e| e.title == title).expect(title).id
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn wrong_password_is_reported_distinctly() {
    let err = Vault::unlock(fixture(SAMPLE), password("not-the-password")).expect_err("must fail");
    assert!(matches!(err, UnlockError::WrongPassword), "{err:?}");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn missing_file_is_an_io_error() {
    let err = Vault::unlock(fixture("does-not-exist.kdbx"), password("x")).expect_err("must fail");
    assert!(matches!(err, UnlockError::Io { .. }), "{err:?}");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn browse_and_search() {
    let vault = open(&fixture(SAMPLE));
    let titles: Vec<_> = vault.entries().into_iter().map(|e| e.title).collect();
    assert_eq!(
        titles,
        [
            "Example Login",
            "Untouched Entry",
            "CLI Added Entry",
            "Mail Account",
            "Passkey Storage Sample"
        ]
    );
    let hits = |q: &str| vault.search(q).into_iter().map(|e| e.title).collect::<Vec<_>>();
    assert_eq!(hits("MAIL"), ["Mail Account", "Passkey Storage Sample"]); // title or group "Email"
    assert_eq!(hits("email carol"), ["Mail Account"]); // all terms must match
    assert_eq!(hits("untouched"), ["Untouched Entry"]); // tag + title
    assert_eq!(hits("login.example"), ["Example Login"]); // URL
    assert!(hits("fixture-password").is_empty(), "passwords must not be searched");

    let detail = vault.entry(find(&vault, "Untouched Entry")).expect("detail");
    let names: Vec<_> = detail.attachments.iter().map(|a| a.name.as_str()).collect();
    assert_eq!(names, ["added-by-cli.txt", "readme.txt"]);
    assert!(detail.has_totp);
    assert!(
        detail
            .custom_fields
            .iter()
            .any(|f| f.name == "Custom Plain" && !f.protected)
    );
    let passkey = vault.entry(find(&vault, "Passkey Storage Sample")).expect("detail");
    assert!(passkey.has_passkey);
    assert!(
        !format!("{detail:?}").contains("untouched-fixture-secret"),
        "Debug must redact"
    );
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn edit_save_lock_reopen_preserves_everything_else() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let before = raw_db(&path);
    let original_bytes = fs::read(&path).expect("read");

    let mut vault = open(&path);
    assert!(vault.is_writable(), "{:?}", vault.preservation());
    let id = find(&vault, "Example Login");
    let old = vault.entry(id).expect("detail");
    assert_eq!(old.history_len, 1);

    let edit = LoginEdit {
        title: "Example Login (edited)".into(),
        username: "alice.new@example.com".into(),
        password: password("edited-in-oxidevault"),
        url: old.summary.url.clone(),
        notes: format!("{}\nEdited by OxideVault.", old.notes),
    };
    assert!(vault.update_login(id, &edit).expect("edit"));
    assert!(vault.is_dirty());
    vault.save().expect("save");
    assert!(!vault.is_dirty());
    vault.lock();

    assert_ne!(fs::read(&path).expect("read"), original_bytes);
    let reopened = open(&path);
    let detail = reopened.entry(id).expect("edited entry");
    assert_eq!(detail.summary.title, "Example Login (edited)");
    assert_eq!(detail.summary.username, "alice.new@example.com");
    assert_eq!(detail.password.as_str(), "edited-in-oxidevault");
    assert!(detail.notes.ends_with("Edited by OxideVault."));
    assert_eq!(detail.history_len, 2, "previous version kept in history");
    assert!(
        detail
            .custom_fields
            .iter()
            .any(|f| f.name == "Recovery Code" && f.protected)
    );
    assert!(
        reopened.is_writable(),
        "a vault we saved must stay writable: {:?}",
        reopened.preservation()
    );

    // Everything except the edited entry is identical at the model level, including
    // attachment bytes, custom data, deleted objects, groups and the edited entry's custom fields.
    let after = raw_db(&path);
    assert_eq!(after.meta, before.meta);
    assert_eq!(after.deleted_objects, before.deleted_objects);
    assert_eq!(after.num_attachments(), before.num_attachments());
    for e in before.iter_all_entries() {
        let a = after.entry(e.id()).expect("entry survives");
        if e.id() == id {
            for (k, v) in &e.fields {
                if !["Title", "UserName", "Password", "Notes"].contains(&k.as_str()) {
                    assert_eq!(a.fields.get(k), Some(v), "field {k} changed");
                }
            }
        } else {
            assert_eq!(*a, *e, "untouched entry {} changed", e.get_title().unwrap_or_default());
            let att = |x: &keepass::db::EntryRef<'_>| {
                let mut v: Vec<(String, Vec<u8>)> = x
                    .attachments_named()
                    .map(|(n, r)| (n.to_string(), r.data.get().clone()))
                    .collect();
                v.sort();
                v
            };
            assert_eq!(att(&a), att(&e), "attachments changed");
        }
    }
    for g in before.iter_all_groups() {
        let a = after.group(g.id()).expect("group survives");
        assert_eq!(a.name, g.name);
        assert_eq!(a.custom_data, g.custom_data);
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn unchanged_edit_is_a_no_op() {
    let vault_path = fixture(SAMPLE);
    let mut vault = open(&vault_path);
    let id = find(&vault, "Mail Account");
    let d = vault.entry(id).expect("detail");
    let same = LoginEdit {
        title: d.summary.title.clone(),
        username: d.summary.username.clone(),
        password: d.password.clone(),
        url: d.summary.url.clone(),
        notes: d.notes.clone(),
    };
    assert!(!vault.update_login(id, &same).expect("edit"));
    assert!(!vault.is_dirty());
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn kdbx3_vault_opens_read_only_and_refuses_to_save() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let original = fs::read(&path).expect("read");
    let mut vault = open(&path);
    assert!(matches!(vault.preservation(), Preservation::ReadOnly { .. }));
    let id = find(&vault, "Minimal Login");
    let mut edit = LoginEdit {
        title: "changed".into(),
        ..LoginEdit::default()
    };
    edit.password = password("x");
    vault.update_login(id, &edit).expect("edits are allowed in memory");
    let err = vault.save().expect_err("must refuse");
    assert!(matches!(err, SaveError::ReadOnly(_)), "{err:?}");
    assert_eq!(fs::read(&path).expect("read"), original, "file untouched");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[test]
fn save_refuses_when_file_changed_on_disk() {
    let (_dir, path) = scratch_copy(SAMPLE);
    let mut vault = open(&path);
    // Someone else (e.g. KeePassXC) saves the vault while we have it open.
    let other = fs::read(fixture("kdbx31-minimal.kdbx")).expect("read");
    fs::write(&path, &other).expect("write");
    let id = find(&vault, "Example Login");
    let edit = LoginEdit {
        title: "x".into(),
        ..LoginEdit::default()
    };
    vault.update_login(id, &edit).expect("edit");
    let err = vault.save().expect_err("must refuse");
    assert!(matches!(err, SaveError::ChangedOnDisk), "{err:?}");
    assert_eq!(fs::read(&path).expect("read"), other, "other writer's file untouched");
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-2]
// @see docs/specs/110-kdbx-storage/design.md [DES-SAVE]
#[cfg(unix)]
#[test]
fn failed_save_in_read_only_directory_leaves_original_intact() {
    use std::os::unix::fs::PermissionsExt;
    let (dir, path) = scratch_copy(SAMPLE);
    let original = fs::read(&path).expect("read");
    let mut vault = open(&path);
    let id = find(&vault, "Example Login");
    let edit = LoginEdit {
        title: "x".into(),
        ..LoginEdit::default()
    };
    vault.update_login(id, &edit).expect("edit");

    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o555)).expect("chmod");
    let result = vault.save();
    fs::set_permissions(dir.path(), fs::Permissions::from_mode(0o755)).expect("chmod back");

    assert!(matches!(result, Err(SaveError::Io(_))), "{result:?}");
    assert_eq!(fs::read(&path).expect("read"), original, "original intact");
    assert_eq!(
        fs::read_dir(dir.path()).expect("ls").count(),
        1,
        "no temp files left behind"
    );
    assert!(vault.is_dirty(), "edit is kept so the user can retry");
    let _ = raw_db(&path); // still opens
}
