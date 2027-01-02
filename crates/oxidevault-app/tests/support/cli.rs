//! Locate the CLI built for this checkout, or compile it for a standalone test run.
//!
//! @see docs/specs/400-cli-and-terminal/spec.md [FR-3]
//! @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]

use std::path::{Path, PathBuf};
use std::process::Command;

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
pub(crate) fn cli_binary(temp: &Path) -> PathBuf {
    if let Some(executable) = std::env::var_os("OV_TEST_CLI") {
        return executable.into();
    }
    let target = temp.join("cli-target");
    let status = Command::new(env!("CARGO"))
        .args([
            "build",
            "--locked",
            "--offline",
            "-p",
            "oxidevault-cli",
            "-p",
            "oxidevault-tui",
            "--target-dir",
        ])
        .arg(&target)
        .current_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("../.."))
        .status()
        .expect("build actual CLI");
    assert!(status.success());
    target.join("debug/oxidevault-cli")
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-3]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
/// Give the pairing subprocess a disposable controlling terminal. The terminal
/// transcript is available on the parent pipe and is never saved to a file.
pub(crate) fn pairing_cli(binary: &Path, profile: &Path) -> Command {
    let mut command = Command::new("/usr/bin/script");
    command
        .args(["-q", "/dev/null"])
        .arg(binary)
        .arg("pair")
        .env_clear()
        .env("PATH", "/usr/bin:/bin")
        .env("OXIDEVAULT_ACCESS_DIR", profile);
    command
}
