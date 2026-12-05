//! Shared helpers for integration tests. Fixtures are synthetic; see fixtures/README.md.

use std::path::{Path, PathBuf};

use oxidevault_core::SecretString;

pub const FIXTURE_PASSWORD: &str = "ov-fixture-password";

pub fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../fixtures/kdbx")
        .join(name)
}

pub fn password(p: &str) -> SecretString {
    SecretString::new(p.to_string())
}

#[allow(dead_code)] // not every test binary uses it
/// Copy a fixture into a fresh temp dir so tests never modify the committed file.
pub fn scratch_copy(name: &str) -> (tempfile::TempDir, PathBuf) {
    let dir = tempfile::tempdir().expect("tempdir");
    let path = dir.path().join(name);
    std::fs::copy(fixture(name), &path).expect("copy fixture");
    (dir, path)
}
