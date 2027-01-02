//! Entry create, duplicate, move, delete and restore through the command interface.
//! @see docs/specs/120-entries/spec.md [FR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]

mod common;

use std::fs;
use std::path::Path;

use keepass::{Database, DatabaseKey};
use oxidevault_core::{
    Command, Credentials, CustomField, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, Outcome,
    SearchScope, VaultError, VaultService,
};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy, vault_with_recycle_bin};

fn unlock(path: &Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

/// Reopen from disk and check the preservation guard still accepts the vault.
fn reopen(service: VaultService) -> VaultService {
    let path = service.path().to_path_buf();
    service.lock();
    let service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    service
}

fn save(service: &mut VaultService) {
    assert!(matches!(service.execute(Command::Save).expect("save"), Outcome::Saved));
}

fn raw_db(path: &Path) -> Database {
    Database::open(
        &mut fs::File::open(path).expect("open"),
        DatabaseKey::new().with_password(FIXTURE_PASSWORD),
    )
    .expect("parse")
}

fn tree(service: &mut VaultService) -> GroupNode {
    match service.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t,
        other => panic!("unexpected {other:?}"),
    }
}

fn find_group(node: &GroupNode, name: &str) -> Option<GroupId> {
    if node.name == name {
        return Some(node.id);
    }
    node.children.iter().find_map(|c| find_group(c, name))
}

fn group(service: &mut VaultService, name: &str) -> GroupId {
    find_group(&tree(service), name).unwrap_or_else(|| panic!("no group {name}"))
}

fn list_in(service: &mut VaultService, scope: SearchScope, query: &str) -> Vec<EntrySummary> {
    match service
        .execute(Command::List {
            scope,
            query: query.into(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e,
        other => panic!("unexpected {other:?}"),
    }
}

fn titles(entries: &[EntrySummary]) -> Vec<String> {
    entries.iter().map(|e| e.title.clone()).collect()
}

fn entry_id(service: &mut VaultService, title: &str) -> EntryId {
    list_in(service, SearchScope::All, title)
        .into_iter()
        .find(|e| e.title == title)
        .expect(title)
        .id
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
fn detail(service: &mut VaultService, id: EntryId) -> EntryDetail {
    match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

fn new_entry(service: &mut VaultService, group: GroupId, title: &str) -> EntryId {
    let edit = EntryEdit {
        title: title.into(),
        password: password("pw-secret"),
        ..EntryEdit::default()
    };
    match service.execute(Command::CreateEntry { group, edit }).expect("create") {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    }
}

fn new_group(service: &mut VaultService, parent: GroupId, name: &str) -> GroupId {
    match service
        .execute(Command::CreateGroup {
            parent,
            name: name.into(),
        })
        .expect("create group")
    {
        Outcome::GroupCreated(id) => id,
        other => panic!("unexpected {other:?}"),
    }
}

fn changed(service: &mut VaultService, command: Command) -> bool {
    match service.execute(command).expect("command") {
        Outcome::Changed(c) => c,
        other => panic!("unexpected {other:?}"),
    }
}

fn err(service: &mut VaultService, command: Command) -> VaultError {
    service.execute(command).expect_err("must fail")
}

fn now() -> chrono::NaiveDateTime {
    chrono::Utc::now().naive_utc()
}

fn close_to_now(t: Option<chrono::NaiveDateTime>) -> bool {
    t.is_some_and(|t| (now() - t).num_seconds().abs() < 120)
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn create_entry_round_trips_with_fresh_id_and_times() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let email = group(&mut service, "Email");
    let edit = EntryEdit {
        title: "Brand New".into(),
        username: "newuser".into(),
        password: password("new-pass-1"),
        url: "https://new.example".into(),
        notes: "some notes".into(),
        custom_fields: vec![
            CustomField {
                name: "PIN".into(),
                value: password("9876"),
                protected: true,
            },
            CustomField {
                name: "Plain".into(),
                value: password("visible"),
                protected: false,
            },
        ],
        tags: vec!["fresh".into()],
        expires: Some(1_900_000_000),
        exclude_from_health: false,
    };
    let before: Vec<_> = list_in(&mut service, SearchScope::All, "")
        .into_iter()
        .map(|e| e.id)
        .collect();
    let id = match service
        .execute(Command::CreateEntry { group: email, edit })
        .expect("create")
    {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    };
    assert!(!before.contains(&id));
    assert!(service.is_dirty());
    save(&mut service);
    let mut service = reopen(service);

    let d = detail(&mut service, id);
    assert_eq!(d.summary.title, "Brand New");
    assert_eq!(d.summary.group_path, ["Email"]);
    assert_eq!(d.password.as_str(), "new-pass-1");
    assert_eq!(d.notes, "some notes");
    assert_eq!(d.summary.tags, ["fresh"]);
    assert_eq!(d.expires, Some(1_900_000_000));
    assert_eq!(d.history_len, 0);
    let pin = d.custom_fields.iter().find(|f| f.name == "PIN").expect("PIN");
    assert!(pin.protected && pin.value.as_str() == "9876");
    assert!(
        !d.custom_fields
            .iter()
            .find(|f| f.name == "Plain")
            .expect("Plain")
            .protected
    );

    let raw = raw_db(&path);
    let times = &raw.entry(id).expect("raw entry").times;
    assert!(
        close_to_now(times.creation) && close_to_now(times.last_modification) && close_to_now(times.location_changed)
    );
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn create_entry_refuses_unknown_group_and_bad_fields() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let missing = oxidevault_core::GroupId::new();
    let e = err(
        &mut service,
        Command::CreateEntry {
            group: missing,
            edit: EntryEdit::default(),
        },
    );
    assert!(matches!(e, VaultError::GroupNotFound), "{e:?}");
    let root = tree(&mut service).id;
    let edit = EntryEdit {
        custom_fields: vec![CustomField {
            name: "Title".into(),
            value: password("x"),
            protected: false,
        }],
        ..EntryEdit::default()
    };
    let e = err(&mut service, Command::CreateEntry { group: root, edit });
    assert!(matches!(e, VaultError::InvalidOperation(_)), "{e:?}");
    assert!(!service.is_dirty());
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn duplicate_copies_data_with_new_id_clone_title_and_no_history() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let original = entry_id(&mut service, "Mail Account");
    let before = detail(&mut service, original);
    let id = match service.execute(Command::DuplicateEntry(original)).expect("duplicate") {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    };
    assert_ne!(id, original);
    save(&mut service);
    let mut service = reopen(service);

    let copy = detail(&mut service, id);
    assert_eq!(copy.summary.title, "Mail Account - Clone");
    assert_eq!(copy.summary.group_path, before.summary.group_path);
    assert_eq!(copy.summary.username, before.summary.username);
    assert_eq!(copy.password.as_str(), before.password.as_str());
    assert_eq!(copy.notes, before.notes);
    assert_eq!(copy.summary.tags, before.summary.tags);
    assert_eq!(copy.custom_fields, before.custom_fields);
    assert_eq!(copy.attachments, before.attachments);
    assert_eq!(copy.history_len, 0);
    let again = detail(&mut service, original);
    assert_eq!(again.summary.title, "Mail Account");
    assert_eq!(again.history_len, before.history_len);

    let raw = raw_db(&path);
    let times = &raw.entry(id).expect("raw").times;
    assert!(close_to_now(times.creation) && close_to_now(times.last_modification));
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn move_entry_updates_location_and_previous_parent() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let email = group(&mut service, "Email");
    let root = tree(&mut service).id;
    let id = new_entry(&mut service, email, "Mover");
    save(&mut service);
    let mut service = reopen(service);
    let modified_before = detail(&mut service, id).modified;

    assert!(
        !changed(&mut service, Command::MoveEntry { id, to: email }),
        "already there"
    );
    assert!(!service.is_dirty());
    assert!(changed(&mut service, Command::MoveEntry { id, to: root }));
    assert!(service.is_dirty());
    save(&mut service);
    let mut service = reopen(service);

    assert!(detail(&mut service, id).summary.group_path.is_empty());
    assert_eq!(
        detail(&mut service, id).modified,
        modified_before,
        "a move is not an edit"
    );
    let raw = raw_db(&path);
    let entry = raw.entry(id).expect("raw");
    assert!(close_to_now(entry.times.location_changed));
    assert_eq!(entry.previous_parent().map(|g| g.id()), Some(email));
    assert_eq!(
        entry.history.as_ref().map_or(0, |h| h.get_entries().len()),
        0,
        "no history entry added by a move"
    );
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
/// Known limitation (see the phase report): `keepass` 0.18.5 leaves the history versions of a
/// moved entry pointing at its old group, while a re-read puts them under the new one, so the
/// save-time read-back comparison fails and the save is refused (the file stays untouched).
#[test]
fn move_and_recycle_entry_with_history_can_be_saved() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let email = group(&mut service, "Email");
    let root = tree(&mut service).id;
    let id = new_entry(&mut service, email, "Edited");
    let mut edit = EntryEdit::from(&detail(&mut service, id));
    edit.notes = "changed".into();
    assert!(changed(&mut service, Command::UpdateEntry { id, edit }));
    assert_eq!(detail(&mut service, id).history_len, 1);
    save(&mut service);
    let mut service = reopen(service);

    assert!(changed(&mut service, Command::MoveEntry { id, to: root }));
    assert!(changed(&mut service, Command::DeleteEntry(id)));
    save(&mut service);
    let mut service = reopen(service);
    assert_eq!(detail(&mut service, id).history_len, 1, "a move adds no history");
    assert_eq!(titles(&list_in(&mut service, SearchScope::RecycleBin, "")), ["Edited"]);
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn move_entry_refuses_unknown_ids() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = entry_id(&mut service, "Mail Account");
    let e = err(
        &mut service,
        Command::MoveEntry {
            id,
            to: oxidevault_core::GroupId::new(),
        },
    );
    assert!(matches!(e, VaultError::GroupNotFound), "{e:?}");
    let root = tree(&mut service).id;
    let e = err(
        &mut service,
        Command::MoveEntry {
            id: EntryId::new(),
            to: root,
        },
    );
    assert!(matches!(e, VaultError::EntryNotFound), "{e:?}");
    assert!(matches!(
        err(&mut service, Command::DeleteEntry(EntryId::new())),
        VaultError::EntryNotFound
    ));
    assert!(matches!(
        err(&mut service, Command::RestoreEntry(EntryId::new())),
        VaultError::EntryNotFound
    ));
    assert!(!service.is_dirty());
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn delete_with_recycle_bin_disabled_is_permanent_and_recorded() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    assert_eq!(raw_db(&path).meta.recyclebin_enabled, Some(false), "fixture assumption");
    let mut service = unlock(&path);
    let id = entry_id(&mut service, "Untouched Entry");
    assert!(changed(&mut service, Command::DeleteEntry(id)));
    save(&mut service);
    let mut service = reopen(service);

    assert!(list_in(&mut service, SearchScope::All, "Untouched").is_empty());
    assert!(matches!(
        service.execute(Command::Entry(id)),
        Err(VaultError::EntryNotFound)
    ));
    let raw = raw_db(&path);
    assert!(raw.deleted_objects.contains_key(&id.uuid()));
    assert!(raw.entry(id).is_none());
    assert!(raw.recycle_bin().is_none(), "no bin is created when disabled");
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn delete_with_recycle_bin_enabled_recycles_then_deletes_permanently() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    assert!(service.is_writable(), "{:?}", service.preservation());
    let root = tree(&mut service).id;
    let work = new_group(&mut service, root, "Work");
    let id = new_entry(&mut service, work, "Doomed");
    save(&mut service);

    assert!(changed(&mut service, Command::DeleteEntry(id)));
    save(&mut service);
    let mut service = reopen(service);

    let t = tree(&mut service);
    let bin = t.children.iter().find(|c| c.is_recycle_bin).expect("bin in tree");
    assert_eq!(bin.name, "Recycle Bin");
    assert_eq!(bin.entry_count, 1);
    assert!(list_in(&mut service, SearchScope::All, "Doomed").is_empty());
    assert_eq!(titles(&list_in(&mut service, SearchScope::RecycleBin, "")), ["Doomed"]);
    {
        let raw = raw_db(&path);
        let bin_group = raw.recycle_bin().expect("bin recorded in meta");
        assert_eq!(bin_group.parent().map(|p| p.id()), Some(root));
        assert_eq!(bin_group.icon(), Some(&keepass::db::Icon::BuiltIn(43)));
        assert_eq!(bin_group.enable_searching, Some(false));
        assert_eq!(bin_group.enable_autotype, Some(false));
        let entry = raw.entry(id).expect("still exists");
        assert_eq!(entry.parent().id(), bin_group.id());
        assert_eq!(entry.previous_parent().map(|g| g.id()), Some(work));
        assert!(close_to_now(entry.times.location_changed));
        assert!(
            !raw.deleted_objects.contains_key(&id.uuid()),
            "recycling is not deletion"
        );
    }

    // Deleting from the bin is permanent.
    assert!(changed(&mut service, Command::DeleteEntry(id)));
    save(&mut service);
    let service = reopen(service);
    let raw = raw_db(service.path());
    assert!(raw.entry(id).is_none());
    assert!(raw.deleted_objects.contains_key(&id.uuid()));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn restore_falls_back_to_root_when_the_previous_group_is_gone() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    let work = new_group(&mut service, root, "Work");
    let id = new_entry(&mut service, work, "Alpha");
    let outside = new_entry(&mut service, root, "Outside");
    assert!(!changed(&mut service, Command::RestoreEntry(outside)), "not in the bin");

    assert!(changed(&mut service, Command::DeleteEntry(id)));
    assert!(
        changed(&mut service, Command::DeleteGroup(work)),
        "empty group is recycled"
    );
    assert!(
        changed(&mut service, Command::DeleteGroup(work)),
        "then deleted permanently from the bin"
    );
    assert!(matches!(
        err(&mut service, Command::DeleteGroup(work)),
        VaultError::GroupNotFound
    ));
    assert!(changed(&mut service, Command::RestoreEntry(id)));
    save(&mut service);
    let mut service = reopen(service);
    assert!(detail(&mut service, id).summary.group_path.is_empty());
    assert!(raw_db(&path).deleted_objects.contains_key(&work.uuid()));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn restore_goes_back_to_the_previous_group_when_it_still_exists() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    let work = new_group(&mut service, root, "Work");
    let id = new_entry(&mut service, work, "Alpha");
    assert!(changed(&mut service, Command::DeleteEntry(id)));
    assert!(changed(&mut service, Command::RestoreEntry(id)));
    save(&mut service);
    let mut service = reopen(service);
    assert_eq!(detail(&mut service, id).summary.group_path, ["Work"]);
    assert!(list_in(&mut service, SearchScope::RecycleBin, "").is_empty());
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn debug_output_of_entry_commands_has_no_secrets() {
    let edit = EntryEdit {
        title: "t".into(),
        password: password("hunter2-secret"),
        ..EntryEdit::default()
    };
    let text = format!(
        "{edit:?} {:?}",
        Command::CreateEntry {
            group: oxidevault_core::GroupId::new(),
            edit: edit.clone()
        }
    );
    assert!(!text.contains("hunter2-secret"));
}
