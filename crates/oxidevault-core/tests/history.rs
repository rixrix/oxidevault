//! Entry history through the command interface.
//! @see docs/specs/120-entries/spec.md [FR-3]
//! @see docs/specs/120-entries/design.md [DES-HISTORY]

mod common;

use oxidevault_core::{
    Command, Credentials, EntryDetail, EntryEdit, EntryId, HistoryItem, Outcome, SearchScope, VaultError, VaultService,
};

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

fn history(service: &mut VaultService, id: EntryId) -> Vec<HistoryItem> {
    match service.execute(Command::History(id)).expect("history") {
        Outcome::History(h) => h,
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
fn version(service: &mut VaultService, id: EntryId, index: usize) -> Result<EntryDetail, VaultError> {
    match service.execute(Command::HistoryVersion { id, index })? {
        Outcome::Entry(d) => Ok(*d),
        other => panic!("unexpected {other:?}"),
    }
}

fn set_password(service: &mut VaultService, id: EntryId, new: &str) {
    let mut edit = EntryEdit::from(&detail(service, id));
    edit.password = password(new);
    assert!(matches!(
        service.execute(Command::UpdateEntry { id, edit }).expect("update"),
        Outcome::Changed(true)
    ));
}

fn save(service: &mut VaultService) {
    assert!(matches!(service.execute(Command::Save).expect("save"), Outcome::Saved));
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn lists_the_versions_stored_in_the_vault() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Example Login");
    let items = history(&mut service, id);
    assert_eq!(items.len(), detail(&mut service, id).history_len);
    assert!(!items.is_empty());
    assert!(items.iter().enumerate().all(|(i, item)| item.index == i));
    assert_eq!(items[0].title, "Example Login");
    assert!(items[0].modified.is_some());

    let old = version(&mut service, id, 0).expect("version");
    assert_eq!(old.password.as_str(), "fixture-password-v1");
    assert_eq!(old.summary.title, "Example Login");
    assert_eq!(old.summary.id, id);
    assert_eq!(old.history_len, 0);
    // The current version is not the old one.
    assert_ne!(detail(&mut service, id).password.as_str(), "fixture-password-v1");
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn an_entry_without_history_lists_nothing_and_a_bad_index_is_invalid() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Example Login");
    let len = history(&mut service, id).len();
    let err = version(&mut service, id, len).expect_err("out of range");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    let err = service
        .execute(Command::RestoreHistory { id, index: len })
        .expect_err("out of range");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    let other = find(&mut service, "CLI Added");
    assert!(history(&mut service, other).is_empty());
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn each_edit_adds_one_version_and_indexes_match_between_list_and_version() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "CLI Added");
    set_password(&mut service, id, "second-pw");
    std::thread::sleep(std::time::Duration::from_millis(1100));
    set_password(&mut service, id, "third-pw");
    save(&mut service);
    service.lock();

    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let items = history(&mut service, id);
    assert_eq!(items.len(), 2);
    assert!(items.iter().enumerate().all(|(i, item)| item.index == i));
    // Whatever order the vault stores them in, the timestamps say which is older.
    let mut by_time: Vec<(Option<i64>, String)> = (0..2)
        .map(|i| {
            (
                items[i].modified,
                version(&mut service, id, i).expect("v").password.as_str().to_string(),
            )
        })
        .collect();
    by_time.sort();
    let pws: Vec<&str> = by_time.iter().map(|(_, p)| p.as_str()).collect();
    assert_eq!(pws, ["cli-added-secret", "second-pw"]);
    assert_eq!(detail(&mut service, id).password.as_str(), "third-pw");
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn restore_makes_the_version_current_and_files_the_replaced_one() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "Example Login");
    let before = detail(&mut service, id);
    let old = version(&mut service, id, 0).expect("version");
    let len = before.history_len;

    assert!(matches!(
        service
            .execute(Command::RestoreHistory { id, index: 0 })
            .expect("restore"),
        Outcome::Changed(true)
    ));
    assert!(service.is_dirty());
    let after = detail(&mut service, id);
    assert_eq!(after.password.as_str(), "fixture-password-v1");
    assert_eq!(after.summary.title, old.summary.title);
    assert_eq!(after.summary.username, old.summary.username);
    assert_eq!(after.summary.url, old.summary.url);
    assert_eq!(after.notes, old.notes);
    assert_eq!(after.summary.tags, old.summary.tags);
    assert_eq!(after.custom_fields.len(), old.custom_fields.len());
    assert_eq!(after.history_len, len + 1);
    assert!(after.modified >= before.modified);
    // The replaced current version is in history now, with its own password.
    let pws: Vec<String> = (0..after.history_len)
        .map(|i| version(&mut service, id, i).expect("v").password.as_str().to_string())
        .collect();
    assert!(
        pws.contains(&before.password.as_str().to_string()),
        "replaced version kept in history"
    );
    assert!(
        pws.contains(&"fixture-password-v1".to_string()),
        "restored version stays in history"
    );

    // Restoring data the entry already has changes nothing.
    let again = (0..after.history_len)
        .find(|&i| {
            let v = version(&mut service, id, i).expect("v");
            v.password.as_str() == "fixture-password-v1" && v.modified == old.modified
        })
        .expect("the restored version is still in history");
    assert!(matches!(
        service
            .execute(Command::RestoreHistory { id, index: again })
            .expect("again"),
        Outcome::Changed(false)
    ));
    assert_eq!(detail(&mut service, id).history_len, len + 1);

    save(&mut service);
    service.lock();
    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let reopened = detail(&mut service, id);
    assert_eq!(reopened.password.as_str(), "fixture-password-v1");
    assert_eq!(reopened.history_len, len + 1);
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn restore_covers_fields_tags_expiry_and_attachments() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = find(&mut service, "Mail Account");
    let original = detail(&mut service, id);

    // Change several things in later versions, then restore the first history version.
    let mut edit = EntryEdit::from(&original);
    edit.title = "Mail Account renamed".into();
    edit.tags = vec!["changed".into()];
    edit.expires = Some(1_900_000_000);
    edit.notes = "new notes".into();
    service.execute(Command::UpdateEntry { id, edit }).expect("update");
    service
        .execute(Command::AddAttachment {
            id,
            name: "extra.bin".into(),
            data: vec![1, 2, 3],
        })
        .expect("attach");
    let changed = detail(&mut service, id);
    assert_eq!(changed.history_len, original.history_len + 2);

    // The version right before the first edit is the newest one with the original title.
    let last = (0..changed.history_len)
        .filter(|&i| {
            let v = version(&mut service, id, i).expect("v");
            v.summary.title == original.summary.title && v.notes == original.notes
        })
        .last()
        .expect("original version in history");
    service
        .execute(Command::RestoreHistory { id, index: last })
        .expect("restore");

    let restored = detail(&mut service, id);
    assert_eq!(restored.summary.title, original.summary.title);
    assert_eq!(restored.summary.tags, original.summary.tags);
    assert_eq!(restored.expires, original.expires);
    assert_eq!(restored.notes, original.notes);
    assert_eq!(restored.password.as_str(), original.password.as_str());
    assert_eq!(restored.custom_fields, original.custom_fields);
    assert!(
        restored.attachments.iter().all(|a| a.name != "extra.bin"),
        "attachment added later is gone"
    );
    assert_eq!(restored.attachments, original.attachments);
    assert_eq!(restored.history_len, changed.history_len + 1);
    save(&mut service);
    service.lock();

    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let reopened = detail(&mut service, id);
    assert_eq!(reopened.summary.title, original.summary.title);
    assert_eq!(reopened.attachments, original.attachments);
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn history_commands_on_unknown_entries_fail_cleanly() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = EntryId::new();
    assert!(matches!(
        service.execute(Command::History(id)),
        Err(VaultError::EntryNotFound)
    ));
    assert!(matches!(
        service.execute(Command::HistoryVersion { id, index: 0 }),
        Err(VaultError::EntryNotFound)
    ));
    assert!(matches!(
        service.execute(Command::RestoreHistory { id, index: 0 }),
        Err(VaultError::EntryNotFound)
    ));
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn history_versions_never_expose_secrets_in_debug_output() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = find(&mut service, "Example Login");
    let old = version(&mut service, id, 0).expect("version");
    assert!(!format!("{old:?}").contains("fixture-password-v1"));
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
#[test]
fn restore_needs_a_writable_vault() {
    let mut service = unlock(&fixture("kdbx31-minimal.kdbx"));
    let id = find(&mut service, "Minimal");
    let err = service
        .execute(Command::RestoreHistory { id, index: 0 })
        .expect_err("read-only");
    assert!(matches!(err, VaultError::ReadOnly), "{err:?}");
}

// @see docs/specs/120-entries/spec.md [FR-3]
// @see docs/specs/120-entries/design.md [DES-HISTORY]
/// KDBX stores history oldest first and KeePassXC trims from the front, so the version an
/// edit replaces must be filed at the END of the stored history.
#[test]
fn edits_file_the_replaced_version_last_and_respect_the_item_limit() {
    use keepass::{Database, DatabaseKey};
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    let id = match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: "Example Login".into(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e[0].id,
        other => panic!("unexpected {other:?}"),
    };
    // The fixture has 1 stored version (password v1) and HistoryMaxItems = 10. Make 12 edits.
    for n in 0..12 {
        let Outcome::Entry(d) = service.execute(Command::Entry(id)).expect("entry") else {
            panic!()
        };
        let mut edit = EntryEdit::from(&*d);
        edit.password = password(&format!("edit-{n}"));
        service.execute(Command::UpdateEntry { id, edit }).expect("update");
    }
    service.execute(Command::Save).expect("save");
    service.lock();

    let db = Database::open(
        &mut std::fs::File::open(&path).expect("open"),
        DatabaseKey::new().with_password(FIXTURE_PASSWORD),
    )
    .expect("parse");
    let entry = db.entry(id).expect("entry");
    let stored: Vec<String> = entry
        .history
        .as_ref()
        .expect("history")
        .get_entries()
        .iter()
        .map(|v| v.get_password().unwrap_or_default().to_string())
        .collect();
    let expected: Vec<String> = (1..=10).map(|n| format!("edit-{n}")).collect();
    assert_eq!(
        stored, expected,
        "oldest first, newest replaced version last, trimmed to 10"
    );
    assert_eq!(entry.get_password(), Some("edit-11"));
}
