//! Group tree, create, rename, move, delete and the recycle bin through the command interface.
//! @see docs/specs/120-entries/spec.md [FR-2]
//! @see docs/specs/120-entries/design.md [DES-TREE]

mod common;

use std::fs;
use std::path::Path;

use keepass::{Database, DatabaseKey};
use oxidevault_core::{
    Command, Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, Outcome, SearchScope,
    VaultError, VaultService,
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

fn child<'a>(node: &'a GroupNode, name: &str) -> &'a GroupNode {
    node.children
        .iter()
        .find(|c| c.name == name)
        .unwrap_or_else(|| panic!("no child {name}"))
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn tree_shows_groups_entry_counts_and_marks_no_bin_when_absent() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let t = tree(&mut service);
    assert!(!t.is_recycle_bin);
    assert_eq!(t.entry_count, 3);
    let email = child(&t, "Email");
    assert_eq!(email.entry_count, 2);
    assert!(t.children.iter().all(|c| !c.is_recycle_bin));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn create_rename_and_move_group_round_trip() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    let email = group(&mut service, "Email");
    let a = new_group(&mut service, root, "Alpha");
    let b = new_group(&mut service, a, "Beta");
    assert!(service.is_dirty());
    assert!(changed(
        &mut service,
        Command::RenameGroup {
            id: a,
            name: "Alpha 2".into()
        }
    ));
    assert!(
        !changed(
            &mut service,
            Command::RenameGroup {
                id: a,
                name: "Alpha 2".into()
            }
        ),
        "same name"
    );
    assert!(changed(&mut service, Command::MoveGroup { id: a, to: email }));
    assert!(
        !changed(&mut service, Command::MoveGroup { id: a, to: email }),
        "already there"
    );
    let id = new_entry(&mut service, b, "Deep");
    save(&mut service);
    let mut service = reopen(service);

    let t = tree(&mut service);
    let moved = child(child(&t, "Email"), "Alpha 2");
    assert_eq!(moved.id, a);
    assert_eq!(child(moved, "Beta").entry_count, 1);
    assert_eq!(
        detail(&mut service, id).summary.group_path,
        ["Email", "Alpha 2", "Beta"]
    );

    let raw = raw_db(&path);
    let g = raw.group(a).expect("raw group");
    assert!(close_to_now(g.times.location_changed));
    assert!(close_to_now(g.times.creation));
    assert_eq!(g.previous_parent().map(|p| p.id()), Some(root));
}

fn close_to_now(t: Option<chrono::NaiveDateTime>) -> bool {
    t.is_some_and(|t| (chrono::Utc::now().naive_utc() - t).num_seconds().abs() < 120)
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn group_operations_refuse_invalid_requests() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let root = tree(&mut service).id;
    let email = group(&mut service, "Email");
    let sub = new_group(&mut service, email, "Sub");
    let inv = |e: VaultError| matches!(e, VaultError::InvalidOperation(_));

    assert!(inv(err(&mut service, Command::DeleteGroup(root))));
    assert!(inv(err(&mut service, Command::MoveGroup { id: root, to: email })));
    assert!(
        inv(err(&mut service, Command::MoveGroup { id: email, to: email })),
        "into itself"
    );
    assert!(
        inv(err(&mut service, Command::MoveGroup { id: email, to: sub })),
        "into a descendant"
    );
    assert!(inv(err(
        &mut service,
        Command::CreateGroup {
            parent: root,
            name: "  ".into()
        }
    )));
    assert!(inv(err(
        &mut service,
        Command::RenameGroup {
            id: email,
            name: String::new()
        }
    )));
    let missing = GroupId::new();
    assert!(matches!(
        err(&mut service, Command::DeleteGroup(missing)),
        VaultError::GroupNotFound
    ));
    assert!(matches!(
        err(&mut service, Command::MoveGroup { id: email, to: missing }),
        VaultError::GroupNotFound
    ));
    assert!(matches!(
        err(&mut service, Command::MoveGroup { id: missing, to: root }),
        VaultError::GroupNotFound
    ));
    assert!(matches!(
        err(
            &mut service,
            Command::RenameGroup {
                id: missing,
                name: "x".into()
            }
        ),
        VaultError::GroupNotFound
    ));
    assert!(matches!(
        err(
            &mut service,
            Command::CreateGroup {
                parent: missing,
                name: "x".into()
            }
        ),
        VaultError::GroupNotFound
    ));
    // None of the refused requests changed the tree.
    let t = tree(&mut service);
    assert_eq!(t.children.len(), 1);
    assert_eq!(child(&t, "Email").children.len(), 1);
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn delete_group_with_recycle_bin_disabled_records_every_object() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let email = group(&mut service, "Email");
    let sub = new_group(&mut service, email, "Sub");
    let inner = new_entry(&mut service, sub, "Inner");
    let mail = entry_id(&mut service, "Mail Account");
    save(&mut service);
    let mut service = reopen(service);

    assert!(changed(&mut service, Command::DeleteGroup(email)));
    save(&mut service);
    let mut service = reopen(service);

    assert!(find_group(&tree(&mut service), "Email").is_none());
    assert!(list_in(&mut service, SearchScope::All, "Mail Account").is_empty());
    let raw = raw_db(&path);
    for uuid in [email.uuid(), sub.uuid(), inner.uuid(), mail.uuid()] {
        assert!(raw.deleted_objects.contains_key(&uuid), "{uuid} not recorded");
    }
    assert!(raw.recycle_bin().is_none());
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn delete_group_with_recycle_bin_enabled_moves_it_into_the_bin() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    let work = new_group(&mut service, root, "Work");
    let id = new_entry(&mut service, work, "In Work");
    save(&mut service);
    let mut service = reopen(service);

    assert!(changed(&mut service, Command::DeleteGroup(work)));
    save(&mut service);
    let mut service = reopen(service);

    let t = tree(&mut service);
    assert!(t.children.iter().all(|c| c.name != "Work"));
    let bin = t.children.iter().find(|c| c.is_recycle_bin).expect("bin created");
    assert_eq!(bin.name, "Recycle Bin");
    assert_eq!(child(bin, "Work").id, work);
    assert_eq!(titles(&list_in(&mut service, SearchScope::RecycleBin, "")), ["In Work"]);
    assert!(list_in(&mut service, SearchScope::All, "In Work").is_empty());
    {
        let raw = raw_db(&path);
        assert!(!raw.deleted_objects.contains_key(&work.uuid()));
        let g = raw.group(work).expect("group kept");
        assert_eq!(g.previous_parent().map(|p| p.id()), Some(root));
        assert!(close_to_now(g.times.location_changed));
        assert_eq!(raw.recycle_bin().map(|b| b.id()), Some(bin.id));
        assert!(raw.meta.recyclebin_changed.is_some());
    }

    // Deleting the bin is refused; deleting the recycled group is permanent and recursive.
    assert!(matches!(
        err(&mut service, Command::DeleteGroup(bin.id)),
        VaultError::InvalidOperation(_)
    ));
    assert!(changed(&mut service, Command::DeleteGroup(work)));
    save(&mut service);
    let service = reopen(service);
    let raw = raw_db(service.path());
    assert!(raw.group(work).is_none() && raw.entry(id).is_none());
    assert!(raw.deleted_objects.contains_key(&work.uuid()));
    assert!(raw.deleted_objects.contains_key(&id.uuid()));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn empty_recycle_bin_deletes_everything_in_it_but_keeps_the_bin() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    assert!(!changed(&mut service, Command::EmptyRecycleBin), "no bin yet");
    let work = new_group(&mut service, root, "Work");
    let inner = new_entry(&mut service, work, "Inner");
    let loose = new_entry(&mut service, root, "Loose");
    let keep = new_entry(&mut service, root, "Keep");
    assert!(changed(&mut service, Command::DeleteEntry(loose)));
    assert!(changed(&mut service, Command::DeleteGroup(work)));
    save(&mut service);
    let mut service = reopen(service);

    assert!(changed(&mut service, Command::EmptyRecycleBin));
    assert!(!changed(&mut service, Command::EmptyRecycleBin), "already empty");
    save(&mut service);
    let mut service = reopen(service);

    let t = tree(&mut service);
    let bin = t.children.iter().find(|c| c.is_recycle_bin).expect("bin stays");
    assert_eq!((bin.entry_count, bin.children.len()), (0, 0));
    assert!(list_in(&mut service, SearchScope::RecycleBin, "").is_empty());
    assert_eq!(titles(&list_in(&mut service, SearchScope::All, "Keep")), ["Keep"]);
    let raw = raw_db(&path);
    for uuid in [loose.uuid(), inner.uuid(), work.uuid()] {
        assert!(raw.deleted_objects.contains_key(&uuid), "{uuid} not recorded");
    }
    assert!(!raw.deleted_objects.contains_key(&keep.uuid()));
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn empty_recycle_bin_does_nothing_when_the_bin_is_disabled() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    assert!(!changed(&mut service, Command::EmptyRecycleBin));
    assert!(!service.is_dirty());
}
