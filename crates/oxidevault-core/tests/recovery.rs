//! Verified recovery after a detected conflict, including the independent-reader interop gate.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-4]
//! @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]

mod common;

use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command as Process, Stdio};

use oxidevault_core::{Command, Credentials, EntryEdit, Outcome, SaveError, SearchScope, VaultError, VaultService};

use common::{FIXTURE_PASSWORD, password, scratch_copy};

fn credentials() -> Credentials {
    Credentials::password(password(FIXTURE_PASSWORD))
}

fn open(path: &Path) -> VaultService {
    VaultService::unlock(path, credentials()).expect("open the synthetic vault")
}

fn change_username(vault: &mut VaultService, value: &str) {
    let Outcome::Entries(entries) = vault
        .execute(Command::List {
            scope: SearchScope::All,
            query: "Example Login".into(),
        })
        .expect("list")
    else {
        panic!("entry list")
    };
    let id = entries[0].id;
    let Outcome::Entry(detail) = vault.execute(Command::Entry(id)).expect("read entry") else {
        panic!("entry detail")
    };
    let mut edit = EntryEdit::from(&*detail);
    edit.username = value.into();
    vault.execute(Command::UpdateEntry { id, edit }).expect("edit entry");
}

fn assert_conflict(vault: &mut VaultService) {
    assert!(matches!(
        vault.execute(Command::Save),
        Err(VaultError::Save(SaveError::ChangedOnDisk))
    ));
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
#[test]
fn recovery_keeps_source_backup_checkpoint_and_pending_credentials() {
    let (dir, source) = scratch_copy("interop-sample.kdbx");
    let backup = dir.path().join("interop-sample.old.kdbx");
    let mut local = open(&source);
    let mut external = open(&source);
    change_username(&mut local, "local-writer");
    change_username(&mut external, "external-writer");
    external.execute(Command::Save).expect("external save");
    let original = fs::read(&source).expect("source");
    let prior = fs::read(&backup).expect("backup");
    let rotated = Credentials {
        password: Some(password("synthetic recovery credential")),
        key_file: Some(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/keys/xml2.keyx")),
    };
    local.change_credentials(rotated.clone()).expect("rotate in memory");
    // A recovery copy must leave a pending undo checkpoint available.
    local.checkpoint();
    assert_conflict(&mut local);
    let copy = dir.path().join("récupération.kdbx");
    local.save_recovery_copy(&copy).expect("verified copy");
    assert_eq!(local.path(), source.canonicalize().expect("source path"));
    assert!(local.is_dirty() && local.has_checkpoint());
    assert_conflict(&mut local);
    assert_eq!(fs::read(&source).expect("source"), original);
    assert_eq!(fs::read(&backup).expect("backup"), prior);
    open(&source);
    assert!(VaultService::unlock(&source, rotated.clone()).is_err());
    assert!(VaultService::unlock(&copy, credentials()).is_err());
    assert!(VaultService::unlock(&copy, Credentials::password(password("synthetic recovery credential"))).is_err());
    let mut recovered = VaultService::unlock(&copy, rotated).expect("open with both pending factors");
    let Outcome::Entries(entries) = recovered
        .execute(Command::List {
            scope: SearchScope::All,
            query: "local-writer".into(),
        })
        .expect("list")
    else {
        panic!("entries")
    };
    assert_eq!(entries.len(), 1);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
#[test]
fn recovery_refuses_read_only_reserved_occupied_and_missing_parent_then_retries() {
    let (dir, source) = scratch_copy("interop-sample.kdbx");
    let local = open(&source);
    for target in [
        &source,
        &dir.path().join("interop-sample.old.kdbx"),
        &dir.path().join("résumé.OLD.KDBX"),
    ] {
        assert!(matches!(
            local.save_recovery_copy(target),
            Err(SaveError::ReservedDestination)
        ));
    }
    let occupied = dir.path().join("taken.kdbx");
    fs::write(&occupied, b"existing synthetic data").expect("occupy");
    assert!(matches!(
        local.save_recovery_copy(&occupied),
        Err(SaveError::DestinationExists)
    ));
    assert_eq!(fs::read(&occupied).expect("existing bytes"), b"existing synthetic data");
    assert!(local.save_recovery_copy(&dir.path().join("missing/copy.kdbx")).is_err());
    #[cfg(unix)]
    {
        let alias = dir.path().join("alias.kdbx");
        std::os::unix::fs::symlink(&source, &alias).expect("symlink");
        assert!(matches!(
            local.save_recovery_copy(&alias),
            Err(SaveError::DestinationExists)
        ));
        fs::remove_file(&alias).expect("remove test link");
        std::os::unix::fs::symlink(dir.path().join("absent"), &alias).expect("dangling link");
        assert!(matches!(
            local.save_recovery_copy(&alias),
            Err(SaveError::DestinationExists)
        ));
    }
    let (_legacy_dir, legacy) = scratch_copy("kdbx31-minimal.kdbx");
    let fresh = dir.path().join("fresh.kdbx");
    assert!(matches!(
        open(&legacy).save_recovery_copy(&fresh),
        Err(SaveError::ReadOnly(_))
    ));
    assert!(!fresh.exists());
    local.save_recovery_copy(&fresh).expect("retry a fresh destination");
    open(&fresh);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
#[test]
fn recovery_writers_racing_for_one_destination_publish_only_one_copy() {
    let (dir, source) = scratch_copy("interop-sample.kdbx");
    let first = open(&source);
    let second = open(&source);
    let target = dir.path().join("shared.kdbx");
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| first.save_recovery_copy(&target));
        let other = second.save_recovery_copy(&target);
        let result = worker.join().expect("finished");
        assert!(matches!(
            (result, other),
            (Ok(()), Err(SaveError::DestinationExists)) | (Err(SaveError::DestinationExists), Ok(()))
        ));
    });
    open(&target);
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-4]
// @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
/// The interop gate runs this case with an independently installed KDBX reader.
#[test]
#[ignore = "requires keepassxc-cli; exercised by scripts/check.rs --interop"]
fn recovery_reopens_both_writers_in_independent_reader() {
    // @see docs/specs/110-kdbx-storage/spec.md [FR-4]
    // @see docs/specs/110-kdbx-storage/design.md [DES-RECOVERY]
    fn cli(path: &Path, operation: &str, before_path: &[&str], after_path: &[&str]) -> Vec<u8> {
        let mut child = Process::new("keepassxc-cli")
            .arg(operation)
            .arg("-q")
            .args(before_path)
            .arg(path)
            .args(after_path)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .expect("installed keepassxc-cli");
        writeln!(child.stdin.take().expect("stdin"), "{FIXTURE_PASSWORD}").expect("synthetic password");
        let result = child.wait_with_output().expect("CLI result");
        assert!(result.status.success(), "independent reader operation failed");
        result.stdout
    }
    let (dir, source) = scratch_copy("interop-sample.kdbx");
    let mut local = open(&source);
    change_username(&mut local, "baseline-user");
    local.execute(Command::Save).expect("establish backup");
    change_username(&mut local, "local-writer");
    cli(&source, "edit", &["-u", "external-writer"], &["Example Login"]);
    let backup = dir.path().join("interop-sample.old.kdbx");
    let original = fs::read(&source).expect("external version");
    let previous = fs::read(&backup).expect("previous version");
    assert_conflict(&mut local);
    let copy = dir.path().join("recovery.kdbx");
    local.save_recovery_copy(&copy).expect("save copy");
    for (path, username) in [(&copy, "local-writer"), (&source, "external-writer")] {
        assert_eq!(
            String::from_utf8(cli(path, "show", &["-a", "UserName"], &["Example Login"]))
                .expect("username")
                .trim(),
            username
        );
    }
    let attachment = |path: &Path| {
        cli(
            path,
            "attachment-export",
            &["--stdout"],
            &["Untouched Entry", "readme.txt"],
        )
    };
    let contents = attachment(&source);
    assert!(!contents.is_empty());
    assert_eq!(attachment(&copy), contents);
    assert_eq!(fs::read(&source).expect("source"), original);
    assert_eq!(fs::read(&backup).expect("backup"), previous);
}
