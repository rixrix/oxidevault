//! `Command::Batch`: several commands applied as one change, or not at all.
//!
//! @see docs/specs/900-sprint/03-vault-lifecycle/03-vault-lifecycle.md [FR-4] [DES-API]

mod common;

use std::path::Path;

use common::*;
use oxidevault_core::{
    Command, Credentials, EntryEdit, EntryId, GroupId, GroupNode, Outcome, SearchScope, VaultError, VaultService,
};

fn edit(title: &str, secret: &str) -> EntryEdit {
    EntryEdit {
        title: title.into(),
        username: "bob".into(),
        password: password(secret),
        ..EntryEdit::default()
    }
}

fn tree(service: &mut VaultService) -> GroupNode {
    match service.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t,
        other => panic!("unexpected {other:?}"),
    }
}

/// A new vault (recycle bin on) with two entries and one subgroup, saved so it starts clean.
fn vault_with_content(dir: &Path) -> (VaultService, GroupId, GroupId, EntryId, EntryId) {
    let mut service = VaultService::create(
        &dir.join("b.kdbx"),
        Credentials::password(password("ov-batch-pw")),
        "Batch",
    )
    .expect("create");
    let root = tree(&mut service).id;
    let sub = match service
        .execute(Command::CreateGroup {
            parent: root,
            name: "Work".into(),
        })
        .expect("group")
    {
        Outcome::GroupCreated(g) => g,
        other => panic!("unexpected {other:?}"),
    };
    let mut create = |title: &str, secret: &str| match service
        .execute(Command::CreateEntry {
            group: root,
            edit: edit(title, secret),
        })
        .expect("entry")
    {
        Outcome::Created(id) => id,
        other => panic!("unexpected {other:?}"),
    };
    let (a, b) = (create("Alpha", "pw-a"), create("Beta", "pw-b"));
    service.execute(Command::Save).expect("save");
    (service, root, sub, a, b)
}

/// Everything a user can see of the vault, including secrets, history and the recycle bin.
fn fingerprint(service: &mut VaultService) -> String {
    let mut out = format!("{:?}|dirty={}\n", tree(service), service.is_dirty());
    for scope in [SearchScope::All, SearchScope::RecycleBin] {
        let Outcome::Entries(rows) = service
            .execute(Command::List {
                scope,
                query: String::new(),
            })
            .expect("list")
        else {
            panic!("list")
        };
        for row in rows {
            let Outcome::Entry(d) = service.execute(Command::Entry(row.id)).expect("entry") else {
                panic!("entry")
            };
            out += &format!(
                "{:?}|{}|{}|{:?}|{:?}|{}|{:?}\n",
                d.summary,
                d.password.as_str(),
                d.notes,
                d.custom_fields,
                d.attachments,
                d.history_len,
                d.modified
            );
        }
    }
    out
}

#[test]
fn a_successful_batch_applies_every_command_and_returns_one_outcome_each() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, root, sub, a, b) = vault_with_content(dir.path());

    let outcome = service
        .execute(Command::Batch(vec![
            Command::UpdateEntry {
                id: a,
                edit: edit("Alpha renamed", "pw-a2"),
            },
            Command::MoveEntry { id: b, to: sub },
            Command::CreateEntry {
                group: root,
                edit: edit("Gamma", "pw-c"),
            },
            Command::Tags,
        ]))
        .expect("batch");
    let Outcome::Batch(outcomes) = outcome else {
        panic!("not a batch outcome")
    };
    assert_eq!(outcomes.len(), 4);
    assert!(matches!(outcomes[0], Outcome::Changed(true)));
    assert!(matches!(outcomes[1], Outcome::Changed(true)));
    assert!(matches!(outcomes[2], Outcome::Created(_)));
    assert!(matches!(outcomes[3], Outcome::Tags(_)));
    assert!(service.is_dirty());

    service.execute(Command::Save).expect("save");
    let path = service.path().to_path_buf();
    service.lock();
    let mut reopened = VaultService::unlock(&path, Credentials::password(password("ov-batch-pw"))).expect("unlock");
    let Outcome::Entries(rows) = reopened
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    else {
        panic!("list")
    };
    let mut titles: Vec<_> = rows.iter().map(|r| (r.title.clone(), r.group_path.clone())).collect();
    titles.sort();
    assert_eq!(
        titles,
        vec![
            ("Alpha renamed".to_string(), vec![]),
            ("Beta".to_string(), vec!["Work".to_string()]),
            ("Gamma".to_string(), vec![]),
        ]
    );
}

#[test]
fn a_batch_whose_last_command_fails_leaves_the_vault_exactly_as_before() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, root, sub, a, b) = vault_with_content(dir.path());
    let before = fingerprint(&mut service);
    assert!(!service.is_dirty());

    let err = service
        .execute(Command::Batch(vec![
            Command::UpdateEntry {
                id: a,
                edit: edit("changed", "changed"),
            },
            Command::CreateEntry {
                group: root,
                edit: edit("extra", "x"),
            },
            Command::MoveEntry { id: b, to: sub },
            Command::DeleteEntry(a), // goes to the recycle bin
            Command::CreateGroup {
                parent: root,
                name: "New".into(),
            },
            Command::MoveEntry {
                id: b,
                to: GroupId::new(), // no such group: fails last
            },
        ]))
        .expect_err("batch must fail");
    assert!(matches!(err, VaultError::GroupNotFound), "{err:?}");
    assert!(!service.is_dirty(), "still clean");
    assert_eq!(fingerprint(&mut service), before);

    // The vault is still fully usable and saves what is done next.
    service
        .execute(Command::UpdateEntry {
            id: a,
            edit: edit("after", "pw"),
        })
        .expect("update");
    service.execute(Command::Save).expect("save");
}

#[test]
fn a_failed_batch_keeps_earlier_unsaved_edits_and_the_dirty_flag() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, _root, _sub, a, b) = vault_with_content(dir.path());
    service
        .execute(Command::UpdateEntry {
            id: a,
            edit: edit("pending edit", "pw"),
        })
        .expect("update");
    assert!(service.is_dirty());
    let before = fingerprint(&mut service);

    service
        .execute(Command::Batch(vec![
            Command::DeleteEntry(b),
            Command::UpdateEntry {
                id: EntryId::new(),
                edit: edit("ghost", "x"),
            },
        ]))
        .expect_err("fails");
    assert!(service.is_dirty());
    assert_eq!(fingerprint(&mut service), before);
}

#[test]
fn save_and_nested_batches_are_rejected_before_anything_runs() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, _root, _sub, a, _b) = vault_with_content(dir.path());
    let before = fingerprint(&mut service);
    let change = || Command::UpdateEntry {
        id: a,
        edit: edit("changed", "x"),
    };

    for bad in [Command::Save, Command::Batch(vec![change()])] {
        let err = service
            .execute(Command::Batch(vec![change(), bad]))
            .expect_err("rejected");
        assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
        assert_eq!(fingerprint(&mut service), before, "nothing applied");
    }
}

#[test]
fn an_empty_batch_changes_nothing_and_a_read_only_vault_refuses_batches() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, ..) = vault_with_content(dir.path());
    assert!(matches!(
        service.execute(Command::Batch(vec![])).expect("empty"),
        Outcome::Batch(v) if v.is_empty()
    ));
    assert!(!service.is_dirty());

    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut read_only = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    let err = read_only.execute(Command::Batch(vec![])).expect_err("read-only");
    assert!(matches!(err, VaultError::ReadOnly), "{err:?}");
}
