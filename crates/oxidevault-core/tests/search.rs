//! Scoped listing and search: group, tag, recycle bin, notes and custom field names.
//!
//! @see docs/specs/900-sprint/02-daily-driver/02-daily-driver.md [FR-10]

#![allow(dead_code)]

mod common;

use common::*;
use oxidevault_core::CustomField;
use std::fs;
use std::path::{Path, PathBuf};

use keepass::{Database, DatabaseKey};
use oxidevault_core::{
    Command, Credentials, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupId, GroupNode, Outcome, SearchScope,
    VaultError, VaultService,
};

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

/// The interop fixture with the recycle bin switched on (the fixture itself has it off), in a
/// scratch directory. Rewritten with the `keepass` crate, so it is a valid KDBX 4.x vault.
fn fresh_vault() -> Option<(tempfile::TempDir, PathBuf)> {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let key = || DatabaseKey::new().with_password(FIXTURE_PASSWORD);
    let mut db = Database::open(&mut fs::File::open(&path).ok()?, key()).ok()?;
    db.meta.recyclebin_enabled = Some(true);
    db.save(&mut fs::File::create(&path).ok()?, key()).ok()?;
    Some((dir, path))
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

fn add(service: &mut VaultService, group: GroupId, edit: EntryEdit) -> EntryId {
    match service.execute(Command::CreateEntry { group, edit }).expect("create") {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    }
}

fn entry(title: &str) -> EntryEdit {
    EntryEdit {
        title: title.into(),
        password: password("pw-for-search-SECRETWORD"),
        ..EntryEdit::default()
    }
}

/// Fixture with extra entries: Email/Work/{Deep}, tags, notes and custom fields.
fn populated() -> (tempfile::TempDir, VaultService) {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let email = group(&mut service, "Email");
    let work = new_group(&mut service, email, "Work");
    let root = tree(&mut service).id;
    add(&mut service, work, EntryDetailBuilder::deep());
    add(
        &mut service,
        root,
        EntryEdit {
            notes: "remember the zebra crossing".into(),
            tags: vec!["travel".into(), "Fun".into()],
            custom_fields: vec![
                CustomField {
                    name: "Loyalty Number".into(),
                    value: password("plainvalue123"),
                    protected: false,
                },
                CustomField {
                    name: "Vault Code".into(),
                    value: password("protectedvalue456"),
                    protected: true,
                },
            ],
            ..entry("Trip")
        },
    );
    (dir, service)
}

struct EntryDetailBuilder;
impl EntryDetailBuilder {
    fn deep() -> EntryEdit {
        EntryEdit {
            tags: vec!["travel".into()],
            ..entry("Deep")
        }
    }
}

#[test]
fn group_scope_covers_the_group_and_its_subgroups() {
    let (_dir, mut service) = populated();
    let email = group(&mut service, "Email");
    let work = group(&mut service, "Work");
    let mut in_email = titles(&list_in(&mut service, SearchScope::Group(email), ""));
    in_email.sort();
    assert_eq!(in_email, ["Deep", "Mail Account", "Passkey Storage Sample"]);
    assert_eq!(titles(&list_in(&mut service, SearchScope::Group(work), "")), ["Deep"]);
    assert_eq!(
        titles(&list_in(&mut service, SearchScope::Group(email), "deep")),
        ["Deep"]
    );
    assert!(list_in(&mut service, SearchScope::Group(work), "Passkey").is_empty());
    let root = tree(&mut service).id;
    assert_eq!(
        list_in(&mut service, SearchScope::Group(root), "").len(),
        list_in(&mut service, SearchScope::All, "").len()
    );
    assert!(matches!(
        service.execute(Command::List {
            scope: SearchScope::Group(GroupId::new()),
            query: String::new()
        }),
        Err(VaultError::GroupNotFound)
    ));
}

#[test]
fn tag_scope_filters_by_tag_and_combines_with_the_query() {
    let (_dir, mut service) = populated();
    let mut travel = titles(&list_in(&mut service, SearchScope::Tag("travel".into()), ""));
    travel.sort();
    assert_eq!(travel, ["Deep", "Trip"]);
    assert_eq!(
        titles(&list_in(&mut service, SearchScope::Tag("travel".into()), "trip")),
        ["Trip"]
    );
    assert_eq!(
        titles(&list_in(&mut service, SearchScope::Tag("fun".into()), "")),
        ["Trip"],
        "tags match ignoring case"
    );
    assert!(list_in(&mut service, SearchScope::Tag("nothing".into()), "").is_empty());
}

#[test]
fn notes_and_custom_field_names_are_searched_but_values_and_passwords_are_not() {
    let (_dir, mut service) = populated();
    assert_eq!(titles(&list_in(&mut service, SearchScope::All, "zebra")), ["Trip"]);
    assert_eq!(titles(&list_in(&mut service, SearchScope::All, "loyalty")), ["Trip"]);
    assert_eq!(titles(&list_in(&mut service, SearchScope::All, "vault code")), ["Trip"]);
    assert!(
        list_in(&mut service, SearchScope::All, "plainvalue123").is_empty(),
        "custom field values are not searched"
    );
    assert!(list_in(&mut service, SearchScope::All, "protectedvalue456").is_empty());
    assert!(
        list_in(&mut service, SearchScope::All, "SECRETWORD").is_empty(),
        "passwords are never searched"
    );
}

#[test]
fn recycle_bin_scope_lists_only_binned_entries_and_the_other_scopes_skip_them() {
    let Some((_dir, path)) = fresh_vault() else {
        return eprintln!("fixture setup failed");
    };
    let mut service = unlock(&path);
    let root = tree(&mut service).id;
    let work = new_group(&mut service, root, "Work");
    let a = add(
        &mut service,
        work,
        EntryEdit {
            tags: vec!["t".into()],
            ..entry("Binned One")
        },
    );
    let _b = add(&mut service, root, entry("Binned Two"));
    let _c = add(&mut service, root, entry("Alive"));
    assert!(
        list_in(&mut service, SearchScope::RecycleBin, "").is_empty(),
        "no bin yet"
    );
    let _ = a;
    assert!(changed(&mut service, Command::DeleteGroup(work)));
    let bin_entry = entry_id(&mut service, "Binned Two");
    assert!(changed(&mut service, Command::DeleteEntry(bin_entry)));
    save(&mut service);
    let mut service = reopen(service);

    let mut binned = titles(&list_in(&mut service, SearchScope::RecycleBin, ""));
    binned.sort();
    assert_eq!(binned, ["Binned One", "Binned Two"]);
    assert_eq!(
        titles(&list_in(&mut service, SearchScope::RecycleBin, "two")),
        ["Binned Two"]
    );
    assert!(list_in(&mut service, SearchScope::All, "Binned").is_empty());
    assert!(list_in(&mut service, SearchScope::Tag("t".into()), "").is_empty());
    assert!(
        !titles(&list_in(&mut service, SearchScope::Group(root), ""))
            .iter()
            .any(|t| t.starts_with("Binned"))
    );
    match service.execute(Command::Tags).expect("tags") {
        Outcome::Tags(tags) => assert!(!tags.contains(&"t".to_string()), "binned tags are not offered"),
        other => panic!("unexpected {other:?}"),
    }
    // A group inside the bin shows its entries when selected.
    let in_bin = group(&mut service, "Work");
    assert_eq!(
        titles(&list_in(&mut service, SearchScope::Group(in_bin), "")),
        ["Binned One"]
    );
}
