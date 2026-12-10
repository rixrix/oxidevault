#!/usr/bin/env rust-script
//! Run from the repository root. Checks never rewrite or stage source files.
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Show contributors which check is running")]

use std::env;
use std::error::Error;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const INTEROP_SCRIPT: &str = "crates/oxidevault-core/tests/support/interop-roundtrip.sh";

fn run(command: &mut Command) -> Result<()> {
    println!("== {command:?}");
    let status = command
        .status()
        .map_err(|e| format!("cannot run {:?}: {e}", command.get_program()))?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", command.get_program()).into());
    }
    Ok(())
}

fn lint_scripts() -> Result<()> {
    run(Command::new("bash").args(["-n", INTEROP_SCRIPT]))?;
    let mut lint = Command::new("shellcheck");
    lint.arg(INTEROP_SCRIPT);
    for hook in [".githooks/pre-commit", ".githooks/commit-msg", ".githooks/pre-push"] {
        run(Command::new("sh").arg("-n").arg(hook))?;
        lint.arg(hook);
    }
    run(&mut lint)
}

fn interop() -> Result<()> {
    // Keep detailed fixture output out of shared logs.
    let report = Command::new("bash")
        .arg(INTEROP_SCRIPT)
        .stderr(Stdio::inherit())
        .output()?;
    for line in std::str::from_utf8(&report.stdout)?.lines() {
        if line.starts_with("  FAIL ") || line.starts_with("Result: ") {
            println!("{line}");
        }
    }
    if !report.status.success() {
        return Err(format!("KeePassXC checks failed. Run {INTEROP_SCRIPT} for details").into());
    }
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    if args.next().is_some() || !matches!(mode.as_deref(), None | Some("--quick" | "--interop" | "--interop-only")) {
        return Err("usage: scripts/check.rs [--quick | --interop | --interop-only]".into());
    }
    if mode.as_deref() == Some("--interop-only") {
        return interop();
    }
    run(Command::new("cargo").args(["fmt", "--all", "--", "--check"]))?;
    lint_scripts()?;
    run(Command::new("rumdl").args(["check", "."]))?;
    run(Command::new("rumdl").args(["fmt", "--check", "."]))?;
    run(Command::new("cargo").args([
        "clippy",
        "--locked",
        "--workspace",
        "--all-targets",
        "--",
        "-D",
        "warnings",
    ]))?;
    if mode.as_deref() == Some("--quick") {
        return Ok(());
    }
    let mut flags = env::var_os("RUSTDOCFLAGS").unwrap_or_default();
    flags.push(" -D warnings");
    run(Command::new("cargo").env("RUSTDOCFLAGS", flags).args([
        "doc",
        "--locked",
        "--workspace",
        "--no-deps",
        "--quiet",
    ]))?;
    let mut tests = Command::new("cargo");
    if cfg!(all(target_os = "macos", target_arch = "aarch64")) {
        // Build once for the GUI subprocess tests. An explicit target also respects a CI override.
        let target = env::var_os("CARGO_TARGET_DIR")
            .map(std::path::PathBuf::from)
            .unwrap_or_else(|| std::path::PathBuf::from("target"));
        run(Command::new("cargo")
            .args(["build", "--locked", "-p", "oxidevault-cli", "--target-dir"])
            .arg(&target))?;
        tests.env("OV_TEST_CLI", target.join("debug/oxidevault-cli").canonicalize()?);
    }
    run(tests.args(["test", "--locked", "--workspace", "--quiet"]))?;
    if mode.as_deref() == Some("--interop") {
        interop()?;
    }
    Ok(())
}
