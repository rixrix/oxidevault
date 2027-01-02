#!/usr/bin/env rust-script
//! Run from the repository root. Checks never rewrite or stage source files.
//! @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Show contributors which check is running")]

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;
const INTEROP_SCRIPT: &str = "crates/oxidevault-core/tests/support/interop-roundtrip.sh";
const EXTENSION: &str = "extensions/browser";
// The extension is all local. Any address scheme in its output is a remote load or a
// development server, so none is excused.
const REMOTE: [&str; 5] = ["http://", "https://", "ws://", "wss://", "ftp://"];
// Marks left by the build tool's development client, hot reload and dynamic code.
const DEVELOPMENT: [&str; 11] = [
    "WebSocket",
    "vite-hmr",
    "dev server",
    "[wxt]",
    "wxt:",
    "__vite",
    "import.meta.hot",
    "localhost",
    "127.0.0.1",
    "eval(",
    "new Function",
];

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

/// Every file below `root`, by relative path.
fn files(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
    let mut found = BTreeMap::new();
    let mut pending = vec![root.to_path_buf()];
    while let Some(directory) = pending.pop() {
        if !fs::symlink_metadata(&directory)?.is_dir() {
            return Err(format!("extension output must be a directory: {}", directory.display()).into());
        }
        for entry in fs::read_dir(&directory)? {
            let path = entry?.path();
            let kind = fs::symlink_metadata(&path)?.file_type();
            if kind.is_dir() {
                pending.push(path);
            } else if kind.is_file() {
                found.insert(path.strip_prefix(root)?.to_path_buf(), fs::read(&path)?);
            } else {
                return Err(format!("unexpected file type in extension output: {}", path.display()).into());
            }
        }
    }
    Ok(found)
}

fn contains(bytes: &[u8], needle: &str) -> bool {
    bytes.windows(needle.len()).any(|window| window == needle.as_bytes())
}

// @see docs/specs/430-browser-fill/spec.md [FR-1]
// @see docs/specs/430-browser-fill/design.md [DES-OVR]
/// Install from the lockfile without lifecycle scripts, build each target twice and compare,
/// then inspect and test the built output. Writes only ignored and target directories.
fn extension() -> Result<()> {
    for tool in ["node", "npm"] {
        let found = Command::new(tool)
            .arg("--version")
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        if !found.is_ok_and(|status| status.success()) {
            return Err(format!(
                "{tool} is required to check the browser extension. Install Node.js 22.12 or later, or run with --quick"
            )
            .into());
        }
    }
    let project = Path::new(EXTENSION);
    if !project.join("package-lock.json").is_file() {
        return Err(format!("{EXTENSION}/package-lock.json is missing").into());
    }
    run(Command::new("npm")
        .current_dir(project)
        .args(["ci", "--ignore-scripts", "--no-audit", "--no-fund"]))?;
    // Lifecycle scripts are off, so run the build tool's preparation step by name.
    let wxt = env::current_dir()?.join(project).join("node_modules/.bin/wxt");
    let tsc = wxt.with_file_name("tsc");
    run(Command::new(&wxt).current_dir(project).arg("prepare"))?;
    run(Command::new(&tsc).current_dir(project).arg("--noEmit"))?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let work = env::current_dir()?.join(target).join("extension-check");
    if work.try_exists()? {
        fs::remove_dir_all(&work)?;
    }
    let builds = [work.join("first"), work.join("second")];
    for out in &builds {
        for arguments in [&["build", "-b", "chrome"][..], &["build", "-b", "firefox", "--mv3"]] {
            run(Command::new(&wxt)
                .current_dir(project)
                .env("OXIDEVAULT_EXTENSION_OUT", out)
                .env("CI", "1")
                .args(arguments))?;
        }
    }
    let first = files(&builds[0])?;
    let second = files(&builds[1])?;
    for name in ["chrome-mv3/manifest.json", "firefox-mv3/manifest.json"] {
        if !first.contains_key(Path::new(name)) {
            return Err(format!("the extension build produced no {name}").into());
        }
    }
    if first.keys().ne(second.keys()) {
        return Err("two builds of the extension produced different file names".into());
    }
    for (name, bytes) in &first {
        if second.get(name) != Some(bytes) {
            return Err(format!("two builds of the extension differ at {}", name.display()).into());
        }
        for needle in REMOTE.iter().chain(&DEVELOPMENT) {
            if contains(bytes, needle) {
                return Err(format!("built extension file {} contains {needle:?}", name.display()).into());
            }
        }
    }
    println!("== {} extension files are identical across two builds", first.len());
    run(Command::new("node")
        .current_dir(project)
        .env("OXIDEVAULT_EXTENSION_OUT", &builds[0])
        .args(["--test", "tests/extension.test.mjs"]))
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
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

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    if args.next().is_some()
        || !matches!(
            mode.as_deref(),
            None | Some("--quick" | "--interop" | "--interop-only" | "--extension-only")
        )
    {
        return Err("usage: scripts/check.rs [--quick | --interop | --interop-only | --extension-only]".into());
    }
    if mode.as_deref() == Some("--interop-only") {
        return interop();
    }
    if mode.as_deref() == Some("--extension-only") {
        return extension();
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
    extension()?;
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
            .args([
                "build",
                "--locked",
                "-p",
                "oxidevault-cli",
                "-p",
                "oxidevault-tui",
                "--target-dir",
            ])
            .arg(&target))?;
        tests.env("OV_TEST_CLI", target.join("debug/oxidevault-cli").canonicalize()?);
    }
    run(tests.args(["test", "--locked", "--workspace", "--quiet"]))?;
    if mode.as_deref() == Some("--interop") {
        interop()?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[cfg(unix)]
    #[test]
    fn refuses_links_and_special_files_in_extension_output() -> Result<()> {
        use std::os::unix::{fs::symlink, net::UnixListener};
        let temp = tempfile::tempdir()?;
        let build = temp.path().join("build");
        fs::create_dir(&build)?;
        fs::write(temp.path().join("outside"), b"synthetic")?;
        symlink(temp.path().join("outside"), build.join("asset"))?;
        assert!(files(&build).is_err());
        fs::remove_file(build.join("asset"))?;
        let _socket = UnixListener::bind(build.join("socket"))?;
        assert!(files(&build).is_err());
        Ok(())
    }
}
