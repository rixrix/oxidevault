//! Narrow reads of current, eligible synthetic vault fields.
//! @see docs/specs/310-project-bindings/spec.md [FR-3]
//! @see docs/specs/310-project-bindings/design.md [DES-BIND]

mod common;

use std::fs;
use std::path::Path;

use oxidevault_core::{
    AccessFieldError, Command, Credentials, CustomField, EntryEdit, EntryId, GroupId, Outcome, VaultService,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy, vault_with_recycle_bin};

fn unlock(path: &Path) -> VaultService {
    VaultService::unlock(path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock fixture")
}

fn root(service: &mut VaultService) -> GroupId {
    let Outcome::Tree(tree) = service.execute(Command::Tree).expect("tree") else {
        panic!("expected tree");
    };
    tree.id
}

fn create(service: &mut VaultService, group: GroupId, edit: EntryEdit) -> EntryId {
    let Outcome::Created(id) = service
        .execute(Command::CreateEntry { group, edit })
        .expect("create entry")
    else {
        panic!("expected entry ID");
    };
    id
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
#[test]
fn current_fields_and_candidate_metadata_are_projected_independently() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = root(&mut service);
    let reserved = [
        "otp",
        "TOTP Seed",
        "TOTP Settings",
        "TimeOtp-Secret",
        "TimeOtp-Secret-Hex",
        "TimeOtp-Secret-Base32",
        "TimeOtp-Secret-Base64",
        "TimeOtp-Length",
        "hmacotp-secret",
        "KPEX_PASSKEY_PRIVATE_KEY_PEM",
    ];
    let mut edit = EntryEdit {
        title: "synthetic candidate label".into(),
        username: "sample-user".into(),
        password: password("sample-old-value"),
        url: "https://signin.example.invalid/path?test=sample-query".into(),
        notes: "private synthetic note".into(),
        custom_fields: reserved
            .into_iter()
            .chain(["service token"])
            .map(|name| CustomField {
                name: name.into(),
                value: password("sample-custom-value"),
                protected: true,
            })
            .collect(),
        ..Default::default()
    };
    let id = create(&mut service, root, edit.clone());
    edit.password = password("sample-current-value");
    service
        .execute(Command::UpdateEntry { id, edit })
        .expect("create history");
    service
        .execute(Command::AddAttachment {
            id,
            name: "sample.txt".into(),
            data: vec![1, 2, 3],
        })
        .expect("add attachment");
    service.execute(Command::Save).expect("save synthetic setup");
    let before = fs::read(&path).expect("read baseline");
    let names = service.access_field_names(id, 100).expect("names");
    assert_eq!(names, ["Password", "URL", "UserName", "service token"]);
    for (field, expected) in [
        ("UserName", "sample-user"),
        ("Password", "sample-current-value"),
        ("service token", "sample-custom-value"),
        ("URL", "https://signin.example.invalid/path?test=sample-query"),
    ] {
        assert_eq!(service.check_access_field(id, field, 100), Ok(()));
        assert_eq!(service.access_field_len(id, field, 100), Ok(expected.len()));
        let value = service.read_access_field(id, field, 100).expect("field");
        assert!(value.as_str() == expected);
        assert!(!format!("{value:?}").contains(expected));
    }
    for name in reserved.into_iter().chain(["Title", "Notes"]) {
        assert_eq!(
            service.check_access_field(id, name, 100),
            Err(AccessFieldError::IneligibleField)
        );
        assert!(matches!(
            service.read_access_field(id, name, 100),
            Err(AccessFieldError::IneligibleField)
        ));
    }
    for name in ["sample.txt", "missing"] {
        assert_eq!(
            service.check_access_field(id, name, 100),
            Err(AccessFieldError::FieldMissing)
        );
        assert!(matches!(
            service.read_access_field(id, name, 100),
            Err(AccessFieldError::FieldMissing)
        ));
    }
    let candidate = service
        .access_candidates(100)
        .into_iter()
        .find(|c| c.id == id)
        .expect("candidate");
    assert_eq!(candidate.title, "synthetic candidate label");
    assert!(candidate.url.ends_with("?test=sample-query"));
    let debug = format!("{candidate:?}");
    assert!(!debug.contains(&candidate.title) && !debug.contains("sample-query"));
    assert!(!service.is_dirty());
    assert_eq!(fs::read(path).expect("read after projections"), before);
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
#[test]
fn expiry_and_recycling_are_rechecked_on_every_projection() {
    let (_dir, path) = vault_with_recycle_bin();
    let mut service = unlock(&path);
    let root = root(&mut service);
    let Outcome::GroupCreated(group) = service
        .execute(Command::CreateGroup {
            parent: root,
            name: "example".into(),
        })
        .expect("group")
    else {
        panic!("expected group");
    };
    let id = create(
        &mut service,
        group,
        EntryEdit {
            title: "fixture".into(),
            password: password("sample"),
            expires: Some(200),
            ..Default::default()
        },
    );
    let available = |s: &VaultService, at| s.access_candidates(at).iter().any(|c| c.id == id);
    assert!(available(&service, 199));
    assert_eq!(service.check_access_field(id, "Password", 199), Ok(()));
    assert!(!available(&service, 200));
    assert_eq!(
        service.access_field_len(id, "Password", 200),
        Err(AccessFieldError::Expired)
    );
    assert_eq!(service.access_field_names(id, 200), Err(AccessFieldError::Expired));
    assert!(matches!(
        service.read_access_field(id, "Password", 200),
        Err(AccessFieldError::Expired)
    ));
    service
        .execute(Command::DeleteGroup(group))
        .expect("recycle containing group");
    assert!(!available(&service, 199));
    assert_eq!(service.access_field_names(id, 199), Err(AccessFieldError::Recycled));
    assert!(matches!(
        service.read_access_field(id, "Password", 199),
        Err(AccessFieldError::Recycled)
    ));
    service.execute(Command::EmptyRecycleBin).expect("empty recycle bin");
    assert_eq!(
        service.check_access_field(id, "Password", 199),
        Err(AccessFieldError::EntryMissing)
    );
}

// @see docs/specs/310-project-bindings/spec.md [FR-3]
// @see docs/specs/310-project-bindings/design.md [DES-BIND]
#[test]
fn read_only_vault_keeps_its_original_bytes() {
    let (_dir, path) = scratch_copy("kdbx31-attachment.kdbx");
    let before = fs::read(&path).expect("read baseline");
    let service = unlock(&path);
    assert!(!service.is_writable());
    let candidates = service.access_candidates(100);
    let id = candidates.first().expect("synthetic legacy entry").id;
    let fields = service.access_field_names(id, 100).expect("field names");
    let field = fields.first().expect("eligible field");
    assert_eq!(service.check_access_field(id, field, 100), Ok(()));
    assert!(service.read_access_field(id, field, 100).is_ok());
    assert!(!service.is_dirty());
    assert_eq!(fs::read(path).expect("read legacy vault"), before);
}
