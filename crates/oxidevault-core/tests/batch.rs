//! `Command::Batch`: several commands applied as one change, or not at all.
//! @see docs/specs/120-entries/spec.md [FR-1]
//! @see docs/specs/120-entries/design.md [DES-OVR]

mod common;

use std::path::Path;

use oxidevault_core::{
    Command, Credentials, EntryEdit, EntryId, GroupId, GroupNode, Outcome, SearchScope, VaultError, VaultService,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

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

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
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

// ---- CreateEntryFull: an entry with TOTP and attachments in one step ----

fn count_entries(service: &mut VaultService) -> usize {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    {
        Outcome::Entries(rows) => rows.len(),
        other => panic!("unexpected {other:?}"),
    }
}

fn full(root: GroupId, title: &str, totp: Option<&str>, attachments: Vec<(String, Vec<u8>)>) -> Command {
    Command::CreateEntryFull {
        group: root,
        edit: edit(title, "pw-full"),
        totp: totp.map(password),
        attachments,
    }
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn create_entry_full_makes_the_entry_with_totp_and_attachments_without_history() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, root, ..) = vault_with_content(dir.path());
    let before = fingerprint(&mut service);
    let Outcome::Created(id) = service
        .execute(full(
            root,
            "Full",
            Some("JBSWY3DPEHPK3PXP"),
            vec![("a.bin".into(), vec![0, 1, 255]), ("b.txt".into(), b"hello".to_vec())],
        ))
        .expect("create")
    else {
        panic!("created")
    };
    assert!(service.is_dirty());
    let Outcome::Entry(d) = service.execute(Command::Entry(id)).expect("entry") else {
        panic!("entry")
    };
    assert_eq!(d.history_len, 0);
    assert!(d.has_totp && d.totp.is_some());
    assert_eq!(d.attachments.len(), 2);
    let Outcome::Bytes(bytes) = service
        .execute(Command::ReadAttachment {
            id,
            name: "a.bin".into(),
        })
        .expect("read")
    else {
        panic!("bytes")
    };
    assert_eq!(bytes, [0, 1, 255]);
    assert_ne!(fingerprint(&mut service), before);

    // It also works inside a Batch, and rolls back with it.
    let result = service.execute(Command::Batch(vec![
        full(root, "In batch", Some("JBSWY3DPEHPK3PXP"), vec![]),
        Command::DeleteGroup(GroupId::new()),
    ]));
    assert!(result.is_err());
    assert_eq!(count_entries(&mut service), 3, "the batch's entry was rolled back");
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn create_entry_full_with_an_invalid_part_creates_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, root, ..) = vault_with_content(dir.path());
    let before = fingerprint(&mut service);
    let attachment = || ("ok.txt".to_string(), vec![1u8]);
    let bad = [
        full(root, "bad totp", Some("!!!"), vec![attachment()]),
        full(root, "bad totp url", Some("otpauth://totp/x?secret="), vec![]),
        full(root, "nameless", None, vec![(String::new(), vec![1])]),
        full(root, "twice", None, vec![attachment(), attachment()]),
        full(
            root,
            "too big",
            Some("JBSWY3DPEHPK3PXP"),
            vec![("big".into(), vec![0; 16 * 1024 * 1024 + 1])],
        ),
        full(GroupId::new(), "no group", Some("JBSWY3DPEHPK3PXP"), vec![attachment()]),
    ];
    for command in bad {
        assert!(service.execute(command).is_err());
        assert_eq!(
            fingerprint(&mut service),
            before,
            "nothing was created and the vault is still clean"
        );
    }
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
#[test]
fn create_entry_full_survives_save_and_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let (mut service, root, ..) = vault_with_content(dir.path());
    service
        .execute(full(
            root,
            "Saved",
            Some("JBSWY3DPEHPK3PXP"),
            vec![("f.bin".into(), vec![9; 1000])],
        ))
        .expect("create");
    service.execute(Command::Save).expect("save");
    let path = service.path().to_path_buf();
    service.lock();
    let mut reopened = VaultService::unlock(&path, Credentials::password(password("ov-batch-pw"))).expect("unlock");
    assert!(reopened.is_writable());
    let Outcome::Entries(rows) = reopened
        .execute(Command::List {
            scope: SearchScope::All,
            query: "Saved".into(),
        })
        .expect("list")
    else {
        panic!("list")
    };
    assert_eq!(rows.len(), 1);
    assert!(rows[0].has_totp);
    let Outcome::Bytes(bytes) = reopened
        .execute(Command::ReadAttachment {
            id: rows[0].id,
            name: "f.bin".into(),
        })
        .expect("read")
    else {
        panic!("bytes")
    };
    assert_eq!(bytes, vec![9; 1000]);
}
