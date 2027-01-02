//! Vault settings: name, description, recycle bin, history limits and key derivation.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]

mod common;

use std::fs;
use std::path::Path;

use keepass::{Database, DatabaseKey, config::KdfConfig};
use oxidevault_core::{
    Command, Credentials, EntryEdit, EntryId, KdfSettings, Outcome, SearchScope, VaultError, VaultService,
    VaultSettings,
};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

const PW: &str = "ov-settings-pw";

fn new_vault(dir: &Path) -> VaultService {
    VaultService::create(&dir.join("s.kdbx"), Credentials::password(password(PW)), "Settings").expect("create")
}

fn reopen(service: VaultService) -> VaultService {
    let path = service.path().to_path_buf();
    service.lock();
    VaultService::unlock(&path, Credentials::password(password(PW))).expect("unlock")
}

fn save(service: &mut VaultService) {
    service.execute(Command::Save).expect("save");
}

fn major_version(path: &Path) -> u16 {
    let bytes = fs::read(path).expect("read");
    u16::from_le_bytes([bytes[10], bytes[11]])
}

fn add_entry(service: &mut VaultService, title: &str) -> EntryId {
    let Outcome::Tree(tree) = service.execute(Command::Tree).expect("tree") else {
        panic!("tree")
    };
    let Outcome::Created(id) = service
        .execute(Command::CreateEntry {
            group: tree.id,
            edit: EntryEdit {
                title: title.into(),
                password: password("p0"),
                ..EntryEdit::default()
            },
        })
        .expect("create")
    else {
        panic!("created")
    };
    id
}

fn edit_password(service: &mut VaultService, id: EntryId, secret: &str) {
    let Outcome::Entry(d) = service.execute(Command::Entry(id)).expect("entry") else {
        panic!("entry")
    };
    let mut edit = EntryEdit::from(&*d);
    edit.password = password(secret);
    service.execute(Command::UpdateEntry { id, edit }).expect("update");
}

fn history_len(service: &mut VaultService, id: EntryId) -> usize {
    let Outcome::Entry(d) = service.execute(Command::Entry(id)).expect("entry") else {
        panic!("entry")
    };
    d.history_len
}

fn quick_argon2(iterations: u64) -> KdfSettings {
    KdfSettings::Argon2id {
        iterations,
        memory_kib: 8 * 1024,
        parallelism: 2,
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn a_new_vault_reports_keepassxc_style_defaults() {
    let dir = tempfile::tempdir().expect("tempdir");
    let service = new_vault(dir.path());
    assert_eq!(
        service.settings(),
        VaultSettings {
            name: "Settings".into(),
            description: String::new(),
            recycle_bin_enabled: true,
            history_max_items: Some(10),
            history_max_size: Some(6 * 1024 * 1024),
            kdf: KdfSettings::Argon2d {
                iterations: 10,
                memory_kib: 64 * 1024,
                parallelism: 4
            },
        }
    );
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn changed_settings_apply_at_save_and_survive_reopen() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    save(&mut service);
    let mut wanted = service.settings();
    wanted.name = "  Renamed vault  ".into();
    wanted.description = "Family passwords".into();
    wanted.recycle_bin_enabled = false;
    wanted.history_max_items = Some(3);
    wanted.history_max_size = None;
    wanted.kdf = quick_argon2(3);

    let on_disk_before = fs::read(service.path()).expect("read");
    assert!(service.set_settings(&wanted).expect("set"));
    assert!(service.is_dirty());
    assert_eq!(service.name(), "Renamed vault");
    assert_eq!(
        on_disk_before,
        fs::read(service.path()).expect("read"),
        "nothing is written before Save"
    );
    save(&mut service);

    let reopened = reopen(service);
    let got = reopened.settings();
    assert_eq!(got.name, "Renamed vault");
    assert_eq!(got.description, "Family passwords");
    assert!(!got.recycle_bin_enabled);
    assert_eq!(got.history_max_items, Some(3));
    assert_eq!(got.history_max_size, None);
    assert_eq!(got.kdf, quick_argon2(3));
    assert!(reopened.is_writable(), "{:?}", reopened.preservation());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn every_key_derivation_kind_round_trips() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let kinds = [
        KdfSettings::AesKdf { rounds: 50_000 },
        KdfSettings::Argon2d {
            iterations: 2,
            memory_kib: 8 * 1024,
            parallelism: 1,
        },
        quick_argon2(2),
    ];
    for kdf in kinds {
        let mut settings = service.settings();
        settings.kdf = kdf;
        assert!(service.set_settings(&settings).expect("set"), "{kdf:?}");
        save(&mut service);
        service = reopen(service);
        assert_eq!(service.settings().kdf, kdf);
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn setting_the_same_values_is_a_no_op() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    save(&mut service);
    let same = service.settings();
    assert!(!service.set_settings(&same).expect("set"));
    assert!(!service.is_dirty());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn out_of_bounds_settings_are_refused_and_change_nothing() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    save(&mut service);
    let original = service.settings();
    let argon = |iterations, memory_kib, parallelism| KdfSettings::Argon2d {
        iterations,
        memory_kib,
        parallelism,
    };
    let bad = [
        argon(0, 64 * 1024, 4),
        argon(10_001, 64 * 1024, 4),
        argon(2, 8 * 1024 - 1, 4),
        argon(2, 1024 * 1024 + 1, 4),
        argon(2, u64::MAX, 4),
        argon(2, 64 * 1024, 0),
        argon(2, 64 * 1024, 256),
        KdfSettings::Argon2id {
            iterations: 2,
            memory_kib: 0,
            parallelism: 1,
        },
        KdfSettings::AesKdf { rounds: 0 },
        KdfSettings::AesKdf { rounds: u64::MAX },
    ];
    for kdf in bad {
        let mut s = original.clone();
        s.name = "Would be renamed".into();
        s.kdf = kdf;
        let result = service.set_settings(&s);
        assert!(
            matches!(result, Err(VaultError::InvalidOperation(_))),
            "{kdf:?}: {result:?}"
        );
    }
    for edit in [
        |s: &mut VaultSettings| s.name = "   ".into(),
        |s: &mut VaultSettings| s.history_max_items = Some(u32::MAX),
        |s: &mut VaultSettings| s.history_max_size = Some(u64::MAX),
    ] {
        let mut s = original.clone();
        edit(&mut s);
        assert!(matches!(service.set_settings(&s), Err(VaultError::InvalidOperation(_))));
    }
    assert_eq!(
        service.settings(),
        original,
        "a refused change leaves every setting as it was"
    );
    assert!(!service.is_dirty());

    // The limits themselves are allowed.
    for kdf in [
        argon(1, 8 * 1024, 1),
        argon(2, 1024 * 1024, 255),
        KdfSettings::AesKdf { rounds: 1 },
    ] {
        let mut s = original.clone();
        s.kdf = kdf;
        service.set_settings(&s).expect("edge of the bounds");
        assert_eq!(service.settings().kdf, kdf);
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn a_read_only_vault_refuses_settings() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(!service.is_writable());
    let mut s = service.settings();
    s.description = "x".into();
    assert!(matches!(service.set_settings(&s), Err(VaultError::ReadOnly)));
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#[test]
fn upgrading_kdbx3_with_argon2_chosen_saves_kdbx4_with_argon2() {
    let (_dir, path) = scratch_copy("kdbx31-minimal.kdbx");
    assert_eq!(major_version(&path), 3);
    let mut service = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(matches!(service.settings().kdf, KdfSettings::AesKdf { rounds } if rounds > 0));
    let titles = |s: &mut VaultService| match s
        .execute(Command::List {
            scope: SearchScope::All,
            query: String::new(),
        })
        .expect("list")
    {
        Outcome::Entries(e) => e.into_iter().map(|e| (e.title, e.username, e.url)).collect::<Vec<_>>(),
        other => panic!("unexpected {other:?}"),
    };
    let before = titles(&mut service);

    service.upgrade_format().expect("upgrade");
    let mut s = service.settings();
    s.kdf = KdfSettings::Argon2d {
        iterations: 4,
        memory_kib: 16 * 1024,
        parallelism: 2,
    };
    assert!(service.set_settings(&s).expect("set"));
    save(&mut service);
    assert_eq!(major_version(&path), 4);

    let mut reopened = VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("unlock");
    assert!(reopened.is_writable());
    assert_eq!(reopened.settings().kdf, s.kdf);
    assert_eq!(titles(&mut reopened), before);
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn the_history_item_limit_is_applied_to_later_edits() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let id = add_entry(&mut service, "Limited");
    let mut s = service.settings();
    s.history_max_items = Some(2);
    service.set_settings(&s).expect("set");
    for n in 0..5 {
        edit_password(&mut service, id, &format!("p{n}-x"));
    }
    assert_eq!(history_len(&mut service, id), 2);

    s.history_max_items = Some(0);
    service.set_settings(&s).expect("set");
    edit_password(&mut service, id, "last");
    assert_eq!(history_len(&mut service, id), 0);

    s.history_max_items = None;
    service.set_settings(&s).expect("set");
    for n in 0..13 {
        edit_password(&mut service, id, &format!("q{n}-x"));
    }
    assert_eq!(history_len(&mut service, id), 13, "no limit keeps every version");
    save(&mut service);
    let mut reopened = reopen(service);
    assert_eq!(reopened.settings().history_max_items, None);
    assert_eq!(history_len(&mut reopened, id), 13);
}

// @see docs/specs/120-entries/spec.md [FR-2]
// @see docs/specs/120-entries/design.md [DES-TREE]
#[test]
fn turning_the_recycle_bin_off_makes_deletes_permanent() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let id = add_entry(&mut service, "Doomed");
    let mut s = service.settings();
    s.recycle_bin_enabled = false;
    service.set_settings(&s).expect("set");
    assert!(!service.recycle_bin_enabled());
    service.execute(Command::DeleteEntry(id)).expect("delete");
    let Outcome::Entries(bin) = service
        .execute(Command::List {
            scope: SearchScope::RecycleBin,
            query: String::new(),
        })
        .expect("list")
    else {
        panic!("list")
    };
    assert!(bin.is_empty());
    assert!(matches!(
        service.execute(Command::Entry(id)),
        Err(VaultError::EntryNotFound)
    ));
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn rejects_a_combined_cost_over_the_unlock_limit_before_dirtying() {
    let dir = tempfile::tempdir().expect("tempdir");
    let mut service = new_vault(dir.path());
    let original = service.settings();
    let mut proposed = original.clone();
    proposed.kdf = KdfSettings::Argon2id {
        iterations: 257,
        memory_kib: 1024 * 1024,
        parallelism: 2,
    };
    assert!(service.set_settings(&proposed).is_err());
    assert_eq!(service.settings(), original);
    assert!(!service.is_dirty());
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-3]
// @see docs/specs/100-vault-lifecycle/design.md [DES-SETTINGS]
#[test]
fn rename_preserves_an_existing_kdf_outside_the_editable_range() {
    let (_dir, path) = scratch_copy("kdbx4-argon2id.kdbx");
    let key = || DatabaseKey::new().with_password(FIXTURE_PASSWORD);
    let mut db = Database::open(&mut fs::File::open(&path).expect("open"), key()).expect("fixture");
    db.upgrade().expect("prepare writable fixture");
    let KdfConfig::Argon2id { memory, .. } = &mut db.config.kdf_config else {
        panic!("expected Argon2id")
    };
    *memory = 4097 * 1024;
    db.save(&mut fs::File::create(&path).expect("rewrite fixture"), key())
        .expect("save");
    let mut service =
        VaultService::unlock(&path, Credentials::password(password(FIXTURE_PASSWORD))).expect("open custom vault");
    let mut settings = service.settings();
    settings.name = "Renamed".into();
    assert!(service.set_settings(&settings).expect("rename"));
    save(&mut service);
    drop(service);
    let reopened = Database::open(&mut fs::File::open(path).expect("reopen"), key()).expect("parse");
    assert_eq!(reopened.config.kdf_config, db.config.kdf_config);
}
