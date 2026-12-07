#!/usr/bin/env rust-script
//! Run from the repository root. Checks never rewrite or stage source files.
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Show contributors which check is running")]

use std::env;
use std::error::Error;
use std::fs;
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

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
    let mut lint = Command::new("shellcheck");
    for entry in fs::read_dir("scripts")? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "sh") {
            run(Command::new("bash").arg("-n").arg(&path))?;
            lint.arg(path);
        }
    }
    for hook in [".githooks/pre-commit", ".githooks/commit-msg", ".githooks/pre-push"] {
        run(Command::new("sh").arg("-n").arg(hook))?;
        lint.arg(hook);
    }
    run(&mut lint)
}

fn interop() -> Result<()> {
    // Keep detailed fixture output out of shared logs.
    let report = Command::new("bash")
        .arg("scripts/interop-roundtrip.sh")
        .stderr(Stdio::inherit())
        .output()?;
    for line in std::str::from_utf8(&report.stdout)?.lines() {
        if line.starts_with("  FAIL ") || line.starts_with("Result: ") {
            println!("{line}");
        }
    }
    if !report.status.success() {
        return Err("KeePassXC checks failed. Run scripts/interop-roundtrip.sh for details".into());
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
    run(Command::new("cargo").args(["test", "--locked", "--workspace", "--quiet"]))?;
    if mode.as_deref() == Some("--interop") {
        interop()?;
    }
    Ok(())
}
