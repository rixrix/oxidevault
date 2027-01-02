//! The command interface: what every client (UI, future CLI and bridge) goes through.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

mod common;

use oxidevault_core::{
    Command, Credentials, CustomField, EntryEdit, Outcome, SearchScope, UnlockError, VaultError, VaultService,
};

use common::{FIXTURE_PASSWORD, fixture, password, scratch_copy};

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
fn unlock(path: &std::path::Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock")
}

fn list(service: &mut VaultService, query: &str) -> Vec<oxidevault_core::EntrySummary> {
    match service
        .execute(Command::List {
            scope: SearchScope::All,
            query: query.into(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e,
        other => panic!("unexpected {other:?}"),
    }
}

fn detail(service: &mut VaultService, id: oxidevault_core::EntryId) -> oxidevault_core::EntryDetail {
    match service.execute(Command::Entry(id)).expect("entry") {
        Outcome::Entry(d) => *d,
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-2]
// @see docs/specs/100-vault-lifecycle/design.md [DES-KEYS]
#[test]
fn no_credentials_is_rejected_before_reading_the_vault() {
    let err = VaultService::unlock(&fixture("interop-sample.kdbx"), Credentials::default()).expect_err("must fail");
    assert!(matches!(err, UnlockError::NoCredentials), "{err:?}");
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn update_entry_with_custom_fields_tags_and_expiry_round_trips() {
    let (_dir, path) = scratch_copy("interop-sample.kdbx");
    let mut service = unlock(&path);
    let id = list(&mut service, "Mail Account")[0].id;
    let before = detail(&mut service, id);

    let mut edit = EntryEdit::from(&before);
    assert!(matches!(
        service
            .execute(Command::UpdateEntry { id, edit: edit.clone() })
            .expect("no-op"),
        Outcome::Changed(false)
    ));
    assert!(!service.is_dirty());

    edit.custom_fields.push(CustomField {
        name: "PIN".into(),
        value: password("4321"),
        protected: true,
    });
    edit.tags = vec!["mail".into(), "personal".into()];
    edit.expires = Some(1_900_000_000);
    assert!(matches!(
        service.execute(Command::UpdateEntry { id, edit }).expect("update"),
        Outcome::Changed(true)
    ));
    assert!(service.is_dirty());
    assert!(matches!(service.execute(Command::Save).expect("save"), Outcome::Saved));
    service.lock();

    let mut service = unlock(&path);
    let after = detail(&mut service, id);
    let pin = after.custom_fields.iter().find(|f| f.name == "PIN").expect("PIN kept");
    assert!(pin.protected);
    assert_eq!(pin.value.as_str(), "4321");
    assert_eq!(after.summary.tags, ["mail", "personal"]);
    assert_eq!(after.expires, Some(1_900_000_000));
    assert_eq!(after.history_len, before.history_len + 1);
    assert_eq!(after.password.as_str(), before.password.as_str());
    assert!(service.is_writable(), "{:?}", service.preservation());

    match service.execute(Command::Tags).expect("tags") {
        Outcome::Tags(tags) => assert!(tags.contains(&"personal".to_string())),
        other => panic!("unexpected {other:?}"),
    }
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn duplicate_or_reserved_custom_field_names_are_rejected() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = list(&mut service, "Mail Account")[0].id;
    let mut edit = EntryEdit::from(&detail(&mut service, id));
    edit.custom_fields.push(CustomField {
        name: "Password".into(),
        value: password("x"),
        protected: false,
    });
    let err = service
        .execute(Command::UpdateEntry { id, edit })
        .expect_err("must fail");
    assert!(matches!(err, VaultError::InvalidOperation(_)), "{err:?}");
    assert!(!service.is_dirty());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn write_commands_are_refused_on_a_read_only_vault() {
    let mut service = unlock(&fixture("kdbx31-minimal.kdbx"));
    let id = list(&mut service, "")[0].id;
    let edit = EntryEdit {
        title: "changed".into(),
        ..EntryEdit::from(&detail(&mut service, id))
    };
    let err = service
        .execute(Command::UpdateEntry { id, edit })
        .expect_err("must refuse");
    assert!(matches!(err, VaultError::ReadOnly), "{err:?}");
    assert!(matches!(service.execute(Command::Save), Err(VaultError::ReadOnly)));
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#[test]
fn debug_output_never_contains_secrets() {
    let mut service = unlock(&fixture("interop-sample.kdbx"));
    let id = list(&mut service, "Untouched")[0].id;
    let d = detail(&mut service, id);
    let command = Command::SetTotp {
        id,
        otpauth_or_secret: password("SECRETSECRET"),
    };
    let text = format!(
        "{command:?} {d:?} {:?} {:?}",
        EntryEdit::from(&d),
        Credentials::password(password("hunter2"))
    );
    for secret in [
        "SECRETSECRET",
        "untouched-fixture-secret",
        "hunter2",
        "JBSWY3DPEHPK3PXP",
    ] {
        assert!(!text.contains(secret), "leaked {secret}");
    }
}
