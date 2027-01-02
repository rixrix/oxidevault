//! Shared helpers for integration tests. Fixtures are synthetic; see fixtures/README.md.
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]

use std::path::{Path, PathBuf};

use keepass::{Database, DatabaseKey};
use oxidevault_core::SecretString;

pub(crate) const FIXTURE_PASSWORD: &str = "ov-fixture-password";

pub(crate) fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name)
}

pub(crate) fn password(p: &str) -> SecretString {
    SecretString::new(p.to_string())
}

#[allow(dead_code, reason = "Only tests that edit a fixture need a scratch copy")]
/// Copy a fixture into a fresh temp dir so tests never modify the committed file.
pub(crate) fn scratch_copy(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    std::fs::copy(fixture(name), &path).expect("copy fixture");
    (dir, path)
}

/// Enable recycling in a disposable copy so deletion tests exercise the recycle bin.
#[allow(dead_code, reason = "Only entry, group and search tests use this fixture")]
pub(crate) fn vault_with_recycle_bin() -> (tempfile::TempDir, PathBuf) {
    let (dir, path) = scratch_copy("interop-sample.kdbx");
    let key = || DatabaseKey::new().with_password(FIXTURE_PASSWORD);
    let mut db = Database::open(&mut std::fs::File::open(&path).expect("open scratch vault"), key())
        .expect("decode scratch vault");
    db.meta.recyclebin_enabled = Some(true);
    db.save(&mut std::fs::File::create(&path).expect("rewrite scratch vault"), key())
        .expect("save scratch vault with recycle bin");
    (dir, path)
}
