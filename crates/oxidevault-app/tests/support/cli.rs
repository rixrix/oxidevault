//! Locate the CLI built for this checkout, or compile it for a standalone test run.

use std::path::{Path, PathBuf};
use std::process::Command;

pub(crate) fn cli_binary(temp: &Path) -> PathBuf {
    if let Some(executable) = std::env::var_os("OV_TEST_CLI") {
        return executable.into();
    }
    let target = temp.join("cli-target");
    let status = Command::new(env!("CARGO"))
        .args(["build", "--locked", "--offline", "-p", "oxidevault-cli", "--target-dir"])
        .arg(&target)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .status()
        .expect("build actual CLI");
    assert!(status.success());
    target.join("debug/oxidevault-cli")
}
