//! The salted, content-derived entry revision that ends a timed approval when its entry changes.
//! @see docs/specs/320-approvals/spec.md [FR-3]
//! @see docs/specs/320-approvals/design.md [DES-GRANT]

mod common;

use std::fs;
use std::path::Path;

use oxidevault_core::{
    AccessFieldError, AccessRevision, AccessRevisionError, Command, Credentials, CustomField, EntryEdit, EntryId,
    GroupId, Outcome, VaultService,
};

use common::{FIXTURE_PASSWORD, password, vault_with_recycle_bin};

const SALT: &[u8] = b"synthetic-approval-salt-0001";
const OTHER_SALT: &[u8] = b"synthetic-approval-salt-0002";
/// Before every expiry used here.
const AT: i64 = 100;
const MARKER: &str = "synthetic-marker-5c1e";

fn unlock(path: &Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock fixture")
}

fn root(service: &mut VaultService) -> GroupId {
    let Outcome::Tree(tree) = service.execute(Command::Tree).expect("tree") else {
        panic!("expected tree");
    };
    tree.id
}

fn group(service: &mut VaultService, parent: GroupId, name: &str) -> GroupId {
    let Outcome::GroupCreated(id) = service
        .execute(Command::CreateGroup {
            parent,
            name: name.into(),
        })
        .expect("create group")
    else {
        panic!("expected group ID");
    };
    id
}

fn create(service: &mut VaultService, group: GroupId, title: &str) -> EntryId {
    let edit = EntryEdit {
        title: title.into(),
        username: "sample-user".into(),
        password: password("sample-password"),
        url: "https://signin.example.invalid/".into(),
        notes: "synthetic note".into(),
        custom_fields: vec![
            CustomField {
                name: "service token".into(),
                value: password("sample-token"),
                protected: true,
            },
            CustomField {
                name: "region".into(),
                value: password("sample-region"),
                protected: false,
            },
        ],
        tags: vec!["sample".into(), "work".into()],
        expires: Some(1_000_000),
        ..Default::default()
    };
    let Outcome::Created(id) = service
        .execute(Command::CreateEntry { group, edit })
        .expect("create entry")
    else {
        panic!("expected entry ID");
    };
    id
}

fn edit(service: &mut VaultService, id: EntryId, change: impl FnOnce(&mut EntryEdit)) {
    let Outcome::Entry(detail) = service.execute(Command::Entry(id)).expect("entry detail") else {
        panic!("expected entry");
    };
    let mut edit = EntryEdit::from(&*detail);
    change(&mut edit);
    let Outcome::Changed(true) = service.execute(Command::UpdateEntry { id, edit }).expect("update") else {
        panic!("expected a change");
    };
}

fn field<'a>(edit: &'a mut EntryEdit, name: &str) -> &'a mut CustomField {
    edit.custom_fields
        .iter_mut()
        .find(|f| f.name == name)
        .expect("custom field")
}

fn run(service: &mut VaultService, command: Command) {
    let Outcome::Changed(true) = service.execute(command).expect("command") else {
        panic!("expected a change");
    };
}

fn revision(service: &VaultService, id: EntryId) -> AccessRevision {
    service.access_entry_revision(id, SALT, AT).expect("revision")
}

/// The test vault: `Work/Team/entry`, a sibling entry, and an unrelated `Archive` group.
struct Setup {
    _dir: tempfile::TempDir,
    path: std::path::PathBuf,
    service: VaultService,
    root: GroupId,
    work: GroupId,
    team: GroupId,
    archive: GroupId,
    entry: EntryId,
    sibling: EntryId,
}

fn setup() -> Setup {
    let (dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = root(&mut service);
    let work = group(&mut service, root, "Work");
    let team = group(&mut service, work, "Team");
    let archive = group(&mut service, root, "Archive");
    let entry = create(&mut service, team, "synthetic entry");
    let sibling = create(&mut service, team, "synthetic sibling");
    run(
        &mut service,
        Command::AddAttachment {
            id: entry,
            name: "sample.txt".into(),
            data: b"sample attachment".to_vec(),
        },
    );
    Setup {
        _dir: dir,
        path,
        service,
        root,
        work,
        team,
        archive,
        entry,
        sibling,
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn an_unchanged_entry_keeps_its_revision_across_calls_and_a_reopen() {
    let Setup {
        _dir,
        path,
        mut service,
        archive,
        team,
        entry,
        ..
    } = setup();
    // A moved entry and group, so the previous-parent links are also carried through the file.
    run(&mut service, Command::MoveEntry { id: entry, to: archive });
    run(&mut service, Command::MoveEntry { id: entry, to: team });
    let before = revision(&service, entry);
    assert!(before == revision(&service, entry));
    assert!(before != service.access_entry_revision(entry, OTHER_SALT, AT).expect("revision"));

    service.execute(Command::Save).expect("save");
    assert!(before == revision(&service, entry), "saving changed the revision");
    let bytes = fs::read(&path).expect("read saved vault");
    service.lock();

    let service = unlock(&path);
    assert!(before == revision(&service, entry), "reopening changed the revision");
    assert!(before != service.access_entry_revision(entry, OTHER_SALT, AT).expect("revision"));
    // Computing a revision is a read: nothing in memory or on disk changes.
    assert!(!service.is_dirty());
    assert_eq!(fs::read(&path).expect("read vault again"), bytes);
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn moves_recycling_and_restoring_change_the_revision() {
    let Setup {
        mut service,
        root,
        work,
        team,
        archive,
        entry,
        ..
    } = setup();
    let original = revision(&service, entry);

    run(&mut service, Command::MoveEntry { id: entry, to: archive });
    let moved = revision(&service, entry);
    assert!(moved != original, "moving the entry");
    run(&mut service, Command::MoveEntry { id: entry, to: team });
    let back = revision(&service, entry);
    assert!(back != moved && back != original, "moving the entry back");

    run(&mut service, Command::MoveGroup { id: team, to: archive });
    let group_moved = revision(&service, entry);
    assert!(group_moved != back, "moving the containing group");
    run(&mut service, Command::MoveGroup { id: team, to: work });
    let group_back = revision(&service, entry);
    assert!(group_back != group_moved && group_back != back, "moving the group back");

    run(&mut service, Command::MoveGroup { id: work, to: archive });
    let grandparent_moved = revision(&service, entry);
    assert!(grandparent_moved != group_back, "moving a higher containing group");
    run(&mut service, Command::MoveGroup { id: work, to: root });
    let before_recycle = revision(&service, entry);

    run(&mut service, Command::DeleteEntry(entry));
    assert_eq!(
        service.access_entry_revision(entry, SALT, AT),
        Err(AccessRevisionError::Entry(AccessFieldError::Recycled))
    );
    run(&mut service, Command::RestoreEntry(entry));
    let restored = revision(&service, entry);
    assert!(restored != before_recycle, "recycling and restoring");
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn edits_to_fields_tags_attachments_and_expiry_change_the_revision() {
    let Setup { mut service, entry, .. } = setup();
    let mut seen = vec![revision(&service, entry)];
    let mut step = |service: &mut VaultService, what: &str, change: &mut dyn FnMut(&mut VaultService)| {
        change(service);
        let now = revision(service, entry);
        // Against every earlier state, so an edit that only restores an older revision fails.
        assert!(seen.iter().all(|earlier| *earlier != now), "{what}");
        seen.push(now);
    };

    step(&mut service, "password", &mut |s| {
        edit(s, entry, |e| e.password = password("sample-password-2"));
    });
    step(&mut service, "user name", &mut |s| {
        edit(s, entry, |e| e.username = "sample-user-2".into());
    });
    step(&mut service, "notes", &mut |s| {
        edit(s, entry, |e| e.notes = "synthetic note 2".into());
    });
    step(&mut service, "protected custom value", &mut |s| {
        edit(s, entry, |e| {
            field(e, "service token").value = password("sample-token-2");
        });
    });
    step(&mut service, "custom field protection", &mut |s| {
        edit(s, entry, |e| field(e, "region").protected = true);
    });
    step(&mut service, "custom field added", &mut |s| {
        edit(s, entry, |e| {
            e.custom_fields.push(CustomField {
                name: "pin".into(),
                value: password("0000"),
                protected: true,
            });
        });
    });
    step(&mut service, "custom field removed", &mut |s| {
        edit(s, entry, |e| e.custom_fields.retain(|f| f.name != "service token"));
    });
    step(&mut service, "tag", &mut |s| {
        edit(s, entry, |e| e.tags.push("added".into()));
    });
    step(&mut service, "expiry", &mut |s| {
        edit(s, entry, |e| e.expires = Some(2_000_000));
    });
    step(&mut service, "expiry cleared", &mut |s| {
        edit(s, entry, |e| e.expires = None);
    });
    step(&mut service, "attachment added", &mut |s| {
        run(
            s,
            Command::AddAttachment {
                id: entry,
                name: "second.bin".into(),
                data: vec![1, 2, 3],
            },
        );
    });
    step(&mut service, "attachment removed", &mut |s| {
        run(
            s,
            Command::RemoveAttachment {
                id: entry,
                name: "sample.txt".into(),
            },
        );
    });
    step(&mut service, "attachment content", &mut |s| {
        run(
            s,
            Command::RemoveAttachment {
                id: entry,
                name: "second.bin".into(),
            },
        );
        run(
            s,
            Command::AddAttachment {
                id: entry,
                name: "second.bin".into(),
                data: vec![1, 2, 4],
            },
        );
    });
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn other_entries_and_group_names_leave_the_revision_alone() {
    let Setup {
        mut service,
        archive,
        team,
        entry,
        sibling,
        ..
    } = setup();
    let before = revision(&service, entry);
    edit(&mut service, sibling, |e| e.password = password("sample-sibling-2"));
    run(
        &mut service,
        Command::AddAttachment {
            id: sibling,
            name: "other.txt".into(),
            data: vec![9],
        },
    );
    run(
        &mut service,
        Command::RenameGroup {
            id: archive,
            name: "Archive 2".into(),
        },
    );
    // Group names are left out by design: a containing group's rename is not an entry change.
    run(
        &mut service,
        Command::RenameGroup {
            id: team,
            name: "Team 2".into(),
        },
    );
    assert!(before == revision(&service, entry));
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn short_salts_and_refused_entries_return_errors() {
    let Setup {
        mut service,
        team,
        entry,
        sibling,
        ..
    } = setup();
    let short = &SALT[..AccessRevision::MIN_SALT_LEN - 1];
    for salt in [&[][..], short] {
        assert_eq!(
            service.access_entry_revision(entry, salt, AT),
            Err(AccessRevisionError::SaltTooShort)
        );
    }
    assert!(
        service
            .access_entry_revision(entry, &SALT[..AccessRevision::MIN_SALT_LEN], AT)
            .is_ok()
    );

    // Each refusal matches the one the field check gives for the same entry.
    let refused = |s: &VaultService, id, at| {
        let revision = s.access_entry_revision(id, SALT, at);
        let field = s.check_access_field(id, "Password", at);
        assert_eq!(
            revision.as_ref().err().copied(),
            field.err().map(AccessRevisionError::Entry)
        );
        revision
    };
    assert_eq!(
        refused(&service, EntryId::new(), AT),
        Err(AccessRevisionError::Entry(AccessFieldError::EntryMissing))
    );
    assert_eq!(
        refused(&service, entry, 1_000_000),
        Err(AccessRevisionError::Entry(AccessFieldError::Expired))
    );
    run(&mut service, Command::DeleteGroup(team));
    assert_eq!(
        refused(&service, sibling, AT),
        Err(AccessRevisionError::Entry(AccessFieldError::Recycled))
    );
    run(&mut service, Command::EmptyRecycleBin);
    assert_eq!(
        refused(&service, sibling, AT),
        Err(AccessRevisionError::Entry(AccessFieldError::EntryMissing))
    );
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn no_value_reaches_debug_or_error_text() {
    let Setup { mut service, entry, .. } = setup();
    edit(&mut service, entry, |e| {
        e.title = format!("{MARKER} title");
        e.password = password(&format!("{MARKER} password"));
        field(e, "service token").value = password(&format!("{MARKER} token"));
    });
    let revision = revision(&service, entry);
    assert_eq!(format!("{revision:?}"), "AccessRevision([redacted])");

    let mut texts = Vec::new();
    for error in [
        service
            .access_entry_revision(entry, b"short", AT)
            .expect_err("short salt"),
        service
            .access_entry_revision(entry, SALT, 1_000_000)
            .expect_err("expired"),
    ] {
        texts.push(format!("{error:?}"));
        texts.push(error.to_string());
    }
    for text in texts {
        assert!(!text.contains(MARKER) && !text.contains("synthetic"), "{text}");
    }
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn custom_field_names_and_values_that_concatenate_alike_give_different_revisions() {
    let Setup { mut service, entry, .. } = setup();
    let set = |service: &mut VaultService, name: &str, value: &str| {
        edit(service, entry, |e| {
            e.custom_fields = vec![CustomField {
                name: name.into(),
                value: password(value),
                protected: false,
            }];
        });
        revision(service, entry)
    };
    let split_early = set(&mut service, "ab", "c");
    let split_late = set(&mut service, "a", "bc");
    assert!(split_early != split_late);
}

// @see docs/specs/320-approvals/spec.md [FR-3]
// @see docs/specs/320-approvals/design.md [DES-GRANT]
#[test]
fn moving_a_custom_field_between_protected_and_unprotected_changes_the_revision() {
    let Setup { mut service, entry, .. } = setup();
    let before = revision(&service, entry);
    // The value stays as it is; only the protection flag flips.
    edit(&mut service, entry, |e| field(e, "region").protected = true);
    let protected = revision(&service, entry);
    assert!(protected != before);
    edit(&mut service, entry, |e| field(e, "region").protected = false);
    assert!(revision(&service, entry) != protected);
}
