//! End-to-end acceptance flow through the command interface, exactly as a client drives it:
//! unlock → create → edit → attach → TOTP → move → delete → restore → history → save → lock →
//! reopen → verify. KeePassXC's view of the same operations is checked by
//! `crates/oxidevault-core/tests/support/interop-roundtrip.sh`.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

mod common;

use oxidevault_core::{
    Command, Credentials, CustomField, EntryDetail, EntryEdit, EntryId, EntrySummary, GroupNode, Outcome, SearchScope,
    VaultService,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

fn unlock(path: &std::path::Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

fn list(s: &mut VaultService, scope: SearchScope, query: &str) -> Vec<EntrySummary> {
    match s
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

fn detail(s: &mut VaultService, id: EntryId) -> EntryDetail {
    match s.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

fn tree(s: &mut VaultService) -> GroupNode {
    match s.execute(Command::Tree).expect("tree") {
        Outcome::Tree(t) => t,
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn full_acceptance_flow() {
    // Recycle bin enabled, written by KeePassXC.
    let (_dir, path) = scratch_copy("recycle-bin-sample.kdbx");
    let mut s = unlock(&path);
    assert!(s.is_writable(), "{:?}", s.preservation());
    assert!(s.recycle_bin_enabled());
    let untouched: Vec<EntryDetail> = list(&mut s, SearchScope::All, "")
        .iter()
        .map(|e| detail(&mut s, e.id))
        .collect();
    assert!(untouched.len() >= 3);
    let root = tree(&mut s).id;

    // Create a group and an entry in it.
    let Outcome::GroupCreated(group) = s
        .execute(Command::CreateGroup {
            parent: root,
            name: "Projects".into(),
        })
        .expect("group")
    else {
        panic!()
    };
    let edit = EntryEdit {
        title: "E2E Login".into(),
        username: "e2e@example.com".into(),
        password: password("e2e-first-password"),
        url: "https://e2e.example.com".into(),
        ..EntryEdit::default()
    };
    let Outcome::Created(id) = s.execute(Command::CreateEntry { group: root, edit }).expect("create") else {
        panic!()
    };

    // Edit: custom fields, tags, expiry, new password.
    let mut edit = EntryEdit::from(&detail(&mut s, id));
    edit.password = password("e2e-second-password");
    edit.custom_fields.push(CustomField {
        name: "PIN".into(),
        value: password("9876"),
        protected: true,
    });
    edit.custom_fields.push(CustomField {
        name: "Account".into(),
        value: password("ACCT-E2E"),
        protected: false,
    });
    edit.tags = vec!["e2e".into(), "work".into()];
    edit.expires = Some(1_900_000_000);
    assert!(matches!(
        s.execute(Command::UpdateEntry { id, edit }).expect("update"),
        Outcome::Changed(true)
    ));

    // Attachment and TOTP.
    let blob: Vec<u8> = (0..=255u8).cycle().take(10_000).collect();
    s.execute(Command::AddAttachment {
        id,
        name: "blob.bin".into(),
        data: blob.clone(),
    })
    .expect("attach");
    s.execute(Command::SetTotp {
        id,
        otpauth_or_secret: password("JBSWY3DPEHPK3PXP"),
    })
    .expect("set totp");
    let Outcome::Totp(code) = s.execute(Command::Totp { id, at_unix: 59 }).expect("totp") else {
        panic!()
    };
    assert_eq!(code.code.len(), 6);
    assert_eq!(code.seconds_left, 1);

    // Move (the entry has history by now), then delete to the bin and restore.
    s.execute(Command::MoveEntry { id, to: group }).expect("move");
    assert_eq!(detail(&mut s, id).summary.group_path, ["Projects"]);
    s.execute(Command::DeleteEntry(id)).expect("delete");
    assert!(list(&mut s, SearchScope::All, "E2E Login").is_empty());
    assert_eq!(list(&mut s, SearchScope::RecycleBin, "").len(), 1);
    s.execute(Command::RestoreEntry(id)).expect("restore");
    assert_eq!(detail(&mut s, id).summary.group_path, ["Projects"]);

    // History holds the earlier versions, oldest first.
    let Outcome::History(history) = s.execute(Command::History(id)).expect("history") else {
        panic!()
    };
    assert!(history.len() >= 3, "{history:?}");
    let Outcome::Entry(first) = s.execute(Command::HistoryVersion { id, index: 0 }).expect("version") else {
        panic!()
    };
    assert_eq!(first.password.as_str(), "e2e-first-password");

    // Search finds it by tag, custom field name and group; never by a protected value.
    assert_eq!(list(&mut s, SearchScope::Tag("work".into()), "").len(), 1);
    assert_eq!(list(&mut s, SearchScope::Group(group), "").len(), 1);
    assert_eq!(list(&mut s, SearchScope::All, "PIN").len(), 1);
    assert!(list(&mut s, SearchScope::All, "9876").is_empty());
    assert!(list(&mut s, SearchScope::All, "e2e-second-password").is_empty());

    assert!(s.is_dirty());
    assert!(matches!(s.execute(Command::Save).expect("save"), Outcome::Saved));
    assert!(!s.is_dirty());
    s.lock();

    // Reopen: everything is there, the vault is still writable, nothing else changed.
    let mut s = unlock(&path);
    assert!(s.is_writable(), "{:?}", s.preservation());
    let d = detail(&mut s, id);
    assert_eq!(d.summary.title, "E2E Login");
    assert_eq!(d.summary.group_path, ["Projects"]);
    assert_eq!(d.password.as_str(), "e2e-second-password");
    assert_eq!(d.summary.tags, ["e2e", "work"]);
    assert_eq!(d.expires, Some(1_900_000_000));
    assert!(
        d.custom_fields
            .iter()
            .any(|f| f.name == "PIN" && f.protected && f.value.as_str() == "9876")
    );
    assert!(d.custom_fields.iter().any(|f| f.name == "Account" && !f.protected));
    assert!(d.totp.is_some());
    let Outcome::Bytes(read) = s
        .execute(Command::ReadAttachment {
            id,
            name: "blob.bin".into(),
        })
        .expect("read")
    else {
        panic!()
    };
    assert_eq!(read, blob);
    for before in &untouched {
        let after = detail(&mut s, before.summary.id);
        assert_eq!(after.summary, before.summary);
        assert_eq!(after.password, before.password);
        assert_eq!(after.notes, before.notes);
        assert_eq!(after.custom_fields, before.custom_fields);
        assert_eq!(after.attachments, before.attachments);
        assert_eq!(after.history_len, before.history_len);
        assert_eq!(after.modified, before.modified);
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
/// A 5,000-entry vault stays quick to list and search. Needs
/// `scripts/make-fixtures.rs --large` first (the vault is not committed).
#[test]
#[ignore = "needs tmp-vaults/large.kdbx from scripts/make-fixtures.rs --large"]
fn large_vault_lists_and_searches_quickly() {
    let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tmp-vaults/large.kdbx");
    let started = std::time::Instant::now();
    let mut s = unlock(&path);
    let unlock_time = started.elapsed();
    // keepassxc-cli writes this plain vault as KDBX 3.1, so it opens read-only; that doesn't
    // matter for listing and searching.

    let started = std::time::Instant::now();
    assert_eq!(list(&mut s, SearchScope::All, "").len(), 5000);
    let list_time = started.elapsed();
    let started = std::time::Instant::now();
    assert_eq!(list(&mut s, SearchScope::All, "synthetic entry 04321").len(), 1);
    let search_time = started.elapsed();
    eprintln!("unlock {unlock_time:?}, list {list_time:?}, search {search_time:?}");
    assert!(list_time.as_millis() < 200, "list took {list_time:?}");
    assert!(search_time.as_millis() < 200, "search took {search_time:?}");
}
