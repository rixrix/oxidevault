//! Attachments through the command interface.
//! @see docs/specs/120-entries/spec.md [FR-4]
//! @see docs/specs/120-entries/design.md [DES-HISTORY]

mod common;

use oxidevault_core::{Command, Credentials, EntryDetail, EntryId, Outcome, SearchScope, VaultError, VaultService};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

fn unlock(path: &std::path::Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

fn find(service: &mut VaultService, query: &str) -> EntryId {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: query.into(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e[0].id,
        other => panic!("unexpected {other:?}"),
    }
}

fn detail(service: &mut VaultService, id: EntryId) -> EntryDetail {
    match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
fn read(service: &mut VaultService, id: EntryId, name: &str) -> Result<Vec<u8>, VaultError> {
    match service.execute(Command::ReadAttachment { id, name: name.into() })? {
        Outcome::Bytes(b) => Ok(b),
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
fn add(service: &mut VaultService, id: EntryId, name: &str, data: &[u8]) -> Result<bool, VaultError> {
    match service.execute(Command::AddAttachment {
        id,
        name: name.into(),
        data: data.to_vec(),
    })? {
        Outcome::Changed(c) => Ok(c),
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
fn remove(service: &mut VaultService, id: EntryId, name: &str) -> Result<bool, VaultError> {
    match service.execute(Command::RemoveAttachment { id, name: name.into() })? {
        Outcome::Changed(c) => Ok(c),
        other => panic!("unexpected {other:?}"),
    }
}

fn save(service: &mut VaultService) {
    assert!(matches!(service.execute(Command::Save).expect("save"), Outcome::Saved));
}

/// Every byte value, so binary-unsafe handling would show.
fn binary_blob() -> Vec<u8> {
    (0..=255u8).cycle().take(5000).collect()
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn existing_attachments_read_back() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Untouched Entry");
    let d = detail(&mut service, id);
    assert!(d.attachments.len() >= 2, "{d:?}");
    for info in &d.attachments {
        let bytes = read(&mut service, id, &info.name).expect("read");
        assert_eq!(bytes.len(), info.size, "{}", info.name);
    }
    let err = read(&mut service, id, "no-such-file").expect_err("unknown name");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn add_attachment_survives_save_and_reopen() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "Mail Account");
    let before = detail(&mut service, id);
    let blob = binary_blob();

    assert!(add(&mut service, id, "blob.bin", &blob).expect("add"));
    assert!(service.is_dirty());
    let mid = detail(&mut service, id);
    assert_eq!(mid.attachments.len(), before.attachments.len() + 1);
    assert_eq!(
        mid.history_len,
        before.history_len + 1,
        "an attachment change is an edit and goes into history"
    );
    assert!(mid.modified > before.modified, "modification time is updated");
    save(&mut service);
    service.lock();

    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let after = detail(&mut service, id);
    assert_eq!(
        after.attachments.iter().find(|a| a.name == "blob.bin").map(|a| a.size),
        Some(blob.len())
    );
    assert_eq!(read(&mut service, id, "blob.bin").expect("read"), blob);
    assert_eq!(after.history_len, before.history_len + 1);
    // Untouched attachments of other entries are intact.
    let other = find(&mut service, "Untouched Entry");
    for info in detail(&mut service, other).attachments {
        assert_eq!(read(&mut service, other, &info.name).expect("read").len(), info.size);
    }
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn adding_an_existing_name_or_an_empty_name_is_invalid() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Untouched Entry");
    let existing = detail(&mut service, id).attachments[0].name.clone();
    let original = read(&mut service, id, &existing).expect("read");
    let err = add(&mut service, id, &existing, b"other").expect_err("duplicate name");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    let err = add(&mut service, id, "  ", b"x").expect_err("empty name");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    assert_eq!(read(&mut service, id, &existing).expect("read"), original, "unchanged");
    assert!(!service.is_dirty());
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn remove_attachment_keeps_history_versions_working() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "Untouched Entry");
    let before = detail(&mut service, id);
    let name = before.attachments[0].name.clone();
    let bytes = read(&mut service, id, &name).expect("read");

    assert!(remove(&mut service, id, &name).expect("remove"));
    assert!(!remove(&mut service, id, &name).expect("second remove is a no-op"));
    let mid = detail(&mut service, id);
    assert_eq!(mid.attachments.len(), before.attachments.len() - 1);
    assert_eq!(mid.history_len, before.history_len + 1);
    assert!(read(&mut service, id, &name).is_err());
    save(&mut service);
    service.lock();

    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let after = detail(&mut service, id);
    assert!(after.attachments.iter().all(|a| a.name != name));
    // The version before the removal still has the attachment (newest history item).
    let items = match service.execute(Command::History(id)).expect("history") {
        Outcome::History(h) => h,
        other => panic!("unexpected {other:?}"),
    };
    assert_eq!(items.len(), after.history_len);
    let with_attachment = items
        .iter()
        .map(|item| {
            match service
                .execute(Command::HistoryVersion { id, index: item.index })
                .expect("version")
            {
                Outcome::Entry(d) => *d,
                other => panic!("unexpected {other:?}"),
            }
        })
        .filter(|d| d.attachments.iter().any(|a| a.name == name && a.size == bytes.len()))
        .count();
    assert_eq!(
        with_attachment, 1,
        "exactly the pre-removal version keeps the attachment"
    );
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn restoring_a_version_brings_a_removed_attachment_back() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "Untouched Entry");
    let name = detail(&mut service, id).attachments[0].name.clone();
    let bytes = read(&mut service, id, &name).expect("read");
    remove(&mut service, id, &name).expect("remove");
    let items = match service.execute(Command::History(id)).expect("history") {
        Outcome::History(h) => h,
        other => panic!("unexpected {other:?}"),
    };
    let index = items
        .iter()
        .find(|item| {
            match service
                .execute(Command::HistoryVersion { id, index: item.index })
                .expect("v")
            {
                Outcome::Entry(d) => d.attachments.iter().any(|a| a.name == name),
                _ => false,
            }
        })
        .expect("a version with the attachment")
        .index;
    assert!(matches!(
        service.execute(Command::RestoreHistory { id, index }).expect("restore"),
        Outcome::Changed(true)
    ));
    assert_eq!(read(&mut service, id, &name).expect("read"), bytes);
    save(&mut service);
    service.lock();

    let mut service = unlock(&path);
    assert!(service.is_writable());
    assert_eq!(read(&mut service, id, &name).expect("read"), bytes);
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn attachment_bytes_do_not_show_in_errors_or_debug_output() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Untouched Entry");
    let command = Command::AddAttachment {
        id,
        name: "n".into(),
        data: b"TOPSECRETBYTES".to_vec(),
    };
    let text = format!("{command:?}");
    assert!(
        !text.contains("TOPSECRETBYTES") && !text.contains("84, 79, 80"),
        "{text}"
    );
    let name = detail(&mut service, id).attachments[0].name.clone();
    let err = add(&mut service, id, &name, b"TOPSECRETBYTES").expect_err("dup");
    assert!(!format!("{err} {err:?}").contains("TOPSECRETBYTES"));
    let out = service.execute(Command::ReadAttachment { id, name }).expect("read");
    let text = format!("{out:?}");
    assert!(text.len() < 200, "Outcome::Bytes debug should be short: {text}");
}

// @see docs/specs/120-entries/spec.md [FR-4]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn attachment_writes_need_a_writable_vault() {
    let mut service = unlock(&fixture("kdbx31-minimal.kdbx"));
    let id = find(&mut service, "Minimal");
    let err = add(&mut service, id, "x", b"x").expect_err("read-only");
    assert!(matches!(err, VaultError::ReadOnly), "{err:?}");
}
