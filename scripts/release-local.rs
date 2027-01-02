#!/usr/bin/env rust-script
//! Build and publish a desktop release from maintainer-operated machines.
//! ```cargo
//! [dependencies]
//! serde_json = "1"
//! sha2 = "0.10"
//! tempfile = "3"
//! ```
//! @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Report the release plan and output paths")]

use std::env;
use std::error::Error;
use std::fs::{self, File};
use std::io;
use std::path::{Path, PathBuf};
use std::process::Command;

use serde_json::Value;
use sha2::{Digest, Sha256};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const REPOSITORY: &str = "rixrix/oxidevault";
const RELEASE_MODE: &str = "OXIDEVAULT_RELEASE_MODE";
const PACKAGES: [&str; 7] = [
    "windows-x64-setup.exe",
    "windows-x64-portable.zip",
    "linux-amd64.deb",
    "linux-arm64.deb",
    "linux-x86_64-portable.tar.gz",
    "linux-aarch64-portable.tar.gz",
    "macos-universal.dmg",
];

fn run(command: &mut Command) -> Result<()> {
    let status = command.status()?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", command.get_program()).into());
    }
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(format!(
            "{:?} failed ({}): {}",
            command.get_program(),
            result.status,
            String::from_utf8_lossy(&result.stderr).trim()
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?.trim_end().to_owned())
}

fn version(tag: &str) -> Result<&str> {
    let version = tag.strip_prefix('v').ok_or("expected a version tag such as v0.2.5")?;
    let parts: Vec<_> = version.split('.').collect();
    if parts.len() != 3
        || !parts.iter().all(|part| {
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
    {
        return Err("expected a version tag such as v0.2.5".into());
    }
    Ok(version)
}

fn clean_checkout() -> Result<()> {
    if !output(Command::new("git").args(["status", "--porcelain"]))?.is_empty() {
        return Err("use a clean checkout and put release artifacts outside it or under target/".into());
    }
    Ok(())
}

fn verify_tag_checkout(tag: &str) -> Result<()> {
    let expected = version(tag)?;
    clean_checkout()?;
    let commit = output(Command::new("git").args(["rev-parse", "--verify", &format!("refs/tags/{tag}^{{commit}}")]))?;
    let head = output(Command::new("git").args(["rev-parse", "HEAD"]))?;
    let app = output(Command::new("cargo").args(["pkgid", "--locked", "-p", "oxidevault-app"]))?;
    if commit != head || app.rsplit(['#', '@']).next() != Some(expected) {
        return Err(format!("check out {tag} with a matching Cargo workspace version").into());
    }
    Ok(())
}

struct ReleaseBase {
    tag: String,
    commit: String,
}

struct ReleasePlan {
    tag: String,
    previous: Option<ReleaseBase>,
}

fn on_checkout_history(tree: &Path, commit: &str) -> Result<bool> {
    let status = Command::new("git")
        .args(["merge-base", "--is-ancestor", commit, "HEAD"])
        .current_dir(tree)
        .status()?;
    match status.code() {
        Some(0) => Ok(true),
        Some(1) => Ok(false),
        _ => Err(format!("could not check whether {commit} is in the release history").into()),
    }
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn previous_release(tree: &Path) -> Result<Option<ReleaseBase>> {
    let tags = output(
        Command::new("git")
            .args(["tag", "--list", "--sort=-version:refname"])
            .current_dir(tree),
    )?;
    for tag in tags.lines().filter(|tag| version(tag).is_ok()) {
        let reference = format!("refs/tags/{tag}");
        let commit = output(
            Command::new("git")
                .args(["rev-parse", &format!("{reference}^{{commit}}")])
                .current_dir(tree),
        )?;
        if on_checkout_history(tree, &commit)? {
            return Ok(Some(ReleaseBase {
                tag: tag.into(),
                commit,
            }));
        }
        // A tag-only release adds one metadata commit above the tested source commit.
        let subject = output(
            Command::new("git")
                .args(["show", "-s", "--format=%s", &commit])
                .current_dir(tree),
        )?;
        if subject == format!("chore(release): {tag}") {
            let parent = output(
                Command::new("git")
                    .args(["rev-parse", &format!("{commit}^1")])
                    .current_dir(tree),
            )?;
            if on_checkout_history(tree, &parent)? {
                return Ok(Some(ReleaseBase {
                    tag: tag.into(),
                    commit: parent,
                }));
            }
        }
    }
    Ok(None)
}

fn cliff(tree: &Path, previous: Option<&ReleaseBase>) -> Command {
    let mut command = Command::new("git-cliff");
    command.current_dir(tree).args(["--tag-pattern", "^$"]);
    if let Some(base) = previous {
        command.arg(format!("{}..HEAD", base.commit));
    }
    command
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn plan_release(tree: &Path) -> Result<Option<ReleasePlan>> {
    let previous = previous_release(tree)?;
    let context = output(cliff(tree, previous.as_ref()).arg("--context"))?;
    let releases: Vec<Value> = serde_json::from_str(&context)?;
    let bump = releases
        .iter()
        .flat_map(|release| release["commits"].as_array().into_iter().flatten())
        .filter_map(|commit| {
            if commit["breaking"] == true {
                return Some(0);
            }
            match commit["group"].as_str()?.split_once(" --> ")?.1 {
                "Added" => Some(1),
                "Fixed" | "Performance" => Some(2),
                _ => None,
            }
        })
        .min();
    let Some(index) = bump else {
        return Ok(None);
    };
    let tag = if let Some(base) = &previous {
        let mut parts = [0u64; 3];
        for (part, value) in parts.iter_mut().zip(version(&base.tag)?.split('.')) {
            *part = value.parse()?;
        }
        parts[index] = parts[index].checked_add(1).ok_or("release version overflow")?;
        parts[index + 1..].fill(0);
        format!("v{}.{}.{}", parts[0], parts[1], parts[2])
    } else {
        output(cliff(tree, None).arg("--bumped-version"))?
    };
    version(&tag)?;
    Ok(Some(ReleasePlan { tag, previous }))
}

fn require_local_mode() -> Result<()> {
    let mode = output(Command::new("gh").args([
        "variable",
        "get",
        RELEASE_MODE,
        "--repo",
        REPOSITORY,
        "--json",
        "value",
        "--jq",
        ".value",
    ]))?;
    if mode != "local" {
        return Err(
            format!("set the GitHub Actions variable {RELEASE_MODE} to local before publishing locally").into(),
        );
    }
    Ok(())
}

fn prepare() -> Result<()> {
    clean_checkout()?;
    if output(Command::new("git").args(["branch", "--show-current"]))? != "main" {
        return Err("prepare a release on main".into());
    }
    require_local_mode()?;
    check_origin()?;
    run(Command::new("git").args(["fetch", "--tags", "origin", "main"]))?;
    let remote_main = output(Command::new("git").args(["rev-parse", "FETCH_HEAD"]))?;
    let head = output(Command::new("git").args(["rev-parse", "HEAD"]))?;
    if head != remote_main {
        return Err("sync local main with origin/main before preparing the release".into());
    }
    let Some(plan) = plan_release(Path::new("."))? else {
        println!("No release-worthy commits since the last tag.");
        return Ok(());
    };
    // Keep an unsuccessful version bump out of the maintainer's checkout.
    let scratch = tempfile::tempdir()?;
    let tree = scratch.path().join("release");
    run(Command::new("git")
        .args(["worktree", "add", "--detach"])
        .arg(&tree)
        .arg(&head))?;
    let result = prepare_tag(&tree, &plan);
    let cleanup = run(Command::new("git").args(["worktree", "remove", "--force"]).arg(&tree));
    result?;
    cleanup?;
    println!("{}", plan.tag);
    Ok(())
}

fn check_origin() -> Result<()> {
    let origin = output(Command::new("git").args(["remote", "get-url", "--push", "origin"]))?;
    if !matches!(
        origin.as_str(),
        "git@github.com:rixrix/oxidevault.git"
            | "https://github.com/rixrix/oxidevault.git"
            | "https://github.com/rixrix/oxidevault"
    ) {
        return Err("origin must push to github.com/rixrix/oxidevault".into());
    }
    Ok(())
}

// @see docs/specs/500-desktop-distribution/spec.md [NFR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-OVR]
fn prepare_tag(tree: &Path, plan: &ReleasePlan) -> Result<()> {
    let tag = plan.tag.as_str();
    let version = version(tag)?;
    let notes = output(cliff(tree, plan.previous.as_ref()).args(["--tag", tag, "--strip", "all"]))?;
    if !notes.starts_with(&format!("## [{version}] - ")) {
        return Err("git-cliff did not render the expected release heading".into());
    }
    let changelog = tree.join("CHANGELOG.md");
    let old = if let Some(base) = &plan.previous {
        output(
            Command::new("git")
                .args(["show", &format!("refs/tags/{}:CHANGELOG.md", base.tag)])
                .current_dir(tree),
        )?
    } else {
        fs::read_to_string(&changelog)?
    };
    let old = old
        .strip_prefix("# Changelog\n\n")
        .or_else(|| old.strip_prefix("# Changelog\r\n\r\n"))
        .ok_or("expected a Changelog heading")?;
    fs::write(
        changelog,
        format!(
            "# Changelog\n\n{notes}\n\n{}\n[{version}]: https://github.com/{REPOSITORY}/releases/tag/{tag}\n",
            old.trim_end()
        ),
    )?;
    run(Command::new("cargo")
        .args(["set-version", "--workspace", version])
        .current_dir(tree))?;
    let metadata = output(
        Command::new("cargo")
            .args(["metadata", "--locked", "--no-deps", "--format-version", "1"])
            .current_dir(tree),
    )?;
    let metadata: Value = serde_json::from_str(&metadata)?;
    let members = metadata["packages"]
        .as_array()
        .filter(|members| !members.is_empty())
        .ok_or("no workspace packages")?;
    if !members.iter().all(|package| package["version"] == version) {
        return Err("Cargo workspace versions disagree".into());
    }
    run(Command::new("git")
        .args(["add", "--", "Cargo.toml", "Cargo.lock", "CHANGELOG.md"])
        .current_dir(tree))?;
    run(Command::new("git").args(["diff", "--exit-code"]).current_dir(tree))?;
    run(Command::new("git")
        .args(["diff", "--cached", "--check"])
        .current_dir(tree))?;
    run(Command::new("git")
        .args(["commit", "-m", &format!("chore(release): {tag}")])
        .current_dir(tree))?;
    run(Command::new("git")
        .args(["tag", "-a", tag, "-m", &format!("OxideVault {tag}")])
        .current_dir(tree))
}

fn tool(name: &str) -> Command {
    let mut command = Command::new("cargo");
    command.args(["run", "--locked", "-p", "oxidevault-tools", "--bin", name, "--"]);
    command
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn build(tag: &str, dir: &Path) -> Result<()> {
    verify_tag_checkout(tag)?;
    fs::create_dir_all(dir)?;
    match (env::consts::OS, env::consts::ARCH) {
        ("macos", arch @ ("x86_64" | "aarch64")) => {
            run(&mut tool("check"))?;
            let arch = if arch == "aarch64" { "arm64" } else { arch };
            let work = tempfile::tempdir()?;
            run(tool("mac-bundle")
                .arg("release")
                .arg(work.path())
                .env("OV_BUILD_ID", version(tag)?))?;
            let app = work.path().join("OxideVault.app");
            run(Command::new("lipo")
                .arg(app.join("Contents/MacOS/OxideVault"))
                .args(["-verify_arch", arch]))?;
            run(Command::new("ditto")
                .args(["-c", "-k", "--keepParent"])
                .arg(app)
                .arg(dir.join(format!("native-{arch}.zip"))))
        }
        ("windows", "x86_64") | ("linux", "x86_64" | "aarch64") => {
            run(Command::new("cargo").args(["test", "--locked", "-p", "oxidevault-core"]))?;
            run(Command::new("cargo").args([
                "build",
                "--locked",
                "--release",
                "--target-dir",
                "target",
                "-p",
                "oxidevault-app",
            ]))?;
            run(tool("package-desktop").arg("bundle").arg(dir).arg(tag))
        }
        _ => Err("use macOS arm64 or x86_64, Windows x86_64, or Linux arm64 or x86_64".into()),
    }
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn assemble(tag: &str, dir: &Path) -> Result<()> {
    verify_tag_checkout(tag)?;
    if env::consts::OS != "macos" {
        return Err("assemble the universal image on macOS".into());
    }
    let work = tempfile::tempdir()?;
    let expected = version(tag)?;
    for arch in ["arm64", "x86_64"] {
        run(Command::new("ditto")
            .args(["-x", "-k"])
            .arg(dir.join(format!("native-{arch}.zip")))
            .arg(work.path().join(arch)))?;
        let plist = work.path().join(arch).join("OxideVault.app/Contents/Info.plist");
        let actual = output(
            Command::new("plutil")
                .args(["-extract", "CFBundleShortVersionString", "raw", "-o", "-"])
                .arg(plist),
        )?;
        if actual != expected {
            return Err(format!("native-{arch}.zip contains version {actual}, expected {expected}").into());
        }
    }
    run(tool("mac-bundle")
        .arg("universal")
        .arg(work.path().join("arm64/OxideVault.app"))
        .arg(work.path().join("x86_64/OxideVault.app"))
        .arg(dir))
}

fn digest(path: &Path) -> Result<String> {
    let mut file = File::open(path)?;
    if !file.metadata()?.is_file() || file.metadata()?.len() == 0 {
        return Err(format!("expected a nonempty file at {}", path.display()).into());
    }
    let mut hash = Sha256::new();
    io::copy(&mut file, &mut hash)?;
    Ok(format!("{:x}", hash.finalize()))
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-2]
// @see docs/specs/500-desktop-distribution/design.md [DES-VERIFY]
fn verify(tag: &str, dir: &Path) -> Result<(Vec<String>, String)> {
    let version = version(tag)?;
    let mut files = Vec::new();
    let mut manifest = String::new();
    for suffix in PACKAGES {
        let name = format!("oxidevault-{version}-{suffix}");
        let checksum_name = format!("{name}.sha256");
        let actual = digest(&dir.join(&name))?;
        let checksum = fs::read_to_string(dir.join(&checksum_name))?;
        let mut parts = checksum.split_whitespace();
        if !parts
            .next()
            .is_some_and(|claimed| claimed.eq_ignore_ascii_case(&actual))
            || parts.next() != Some(name.as_str())
            || parts.next().is_some()
        {
            return Err(format!("invalid checksum for {name}").into());
        }
        manifest.push_str(&format!("{actual}  {name}\n"));
        files.extend([name, checksum_name]);
    }
    Ok((files, manifest))
}

fn hosted_release(command: &str, tag: &str) -> Command {
    let mut gh = Command::new("gh");
    gh.args(["release", command, tag, "--repo", REPOSITORY]);
    gh
}

fn release_notes(tag: &str) -> Result<String> {
    let changelog = fs::read_to_string("CHANGELOG.md")?;
    let heading = format!("## [{}] - ", version(tag)?);
    let lines: Vec<_> = changelog
        .lines()
        .skip_while(|line| !line.starts_with(&heading))
        .skip(1)
        .take_while(|line| !line.starts_with("## "))
        .collect();
    let notes = lines.join("\n");
    if notes.trim().is_empty() {
        return Err("no changelog section for this tag".into());
    }
    Ok(format!(
        "{}\n\n### First launch\n\n[Copy-ready instructions for macOS, Windows, and Linux](https://github.com/{REPOSITORY}/blob/{tag}/README.md#first-launch)\n",
        notes.trim()
    ))
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-2]
// @see docs/specs/500-desktop-distribution/design.md [DES-VERIFY]
fn publish(tag: &str, dir: &Path) -> Result<()> {
    verify_tag_checkout(tag)?;
    require_local_mode()?;
    let (mut assets, manifest) = verify(tag, dir)?;
    let scratch = tempfile::tempdir()?;
    let notes = scratch.path().join("notes.md");
    fs::write(&notes, release_notes(tag)?)?;
    let mut paths: Vec<PathBuf> = assets.iter().map(|name| dir.join(name)).collect();
    let sums = scratch.path().join("SHA256SUMS.txt");
    fs::write(&sums, manifest)?;
    assets.push("SHA256SUMS.txt".into());
    paths.push(sums);
    if let Ok(fingerprint) = env::var("OXIDEVAULT_RELEASE_GPG_FINGERPRINT") {
        sign_manifest(scratch.path(), &fingerprint)?;
        for name in ["SHA256SUMS.txt.asc", "release-signing-key.asc"] {
            assets.push(name.into());
            paths.push(scratch.path().join(name));
        }
    }

    ensure_remote_tag(tag)?;
    match output(hosted_release("view", tag).args(["--json", "isDraft", "--jq", ".isDraft"])) {
        Ok(state) if state == "true" => {}
        Ok(_) => return Err(format!("{tag} has already been published").into()),
        Err(_) => run(hosted_release("create", tag)
            .args([
                "--draft",
                "--verify-tag",
                "--title",
                &format!("OxideVault {tag}"),
                "--notes-file",
            ])
            .arg(notes))?,
    }
    run(hosted_release("upload", tag).arg("--clobber").args(&paths))?;
    let uploaded = output(hosted_release("view", tag).args(["--json", "assets", "--jq", ".assets[].name"]))?;
    let uploaded: std::collections::BTreeSet<_> = uploaded.lines().collect();
    if uploaded != assets.iter().map(String::as_str).collect() {
        return Err(
            "the draft's assets differ from this release; check for stale files or a missing signing key".into(),
        );
    }
    let downloaded = scratch.path().join("download");
    let mut download = hosted_release("download", tag);
    download.arg("--dir").arg(&downloaded);
    for asset in &assets {
        download.args(["--pattern", asset]);
    }
    run(&mut download)?;
    for (asset, local) in assets.iter().zip(&paths) {
        if digest(local)? != digest(&downloaded.join(asset))? {
            return Err(format!("GitHub's copy of {asset} differs from the verified local file").into());
        }
    }
    run(hosted_release("edit", tag).arg("--draft=false"))
}

fn ensure_remote_tag(tag: &str) -> Result<()> {
    check_origin()?;
    let reference = format!("refs/tags/{tag}");
    if output(Command::new("git").args(["ls-remote", "--refs", "origin", &reference]))?.is_empty() {
        run(Command::new("git").args(["push", "origin", &reference]))?;
    }
    let head = output(Command::new("git").args(["rev-parse", "HEAD"]))?;
    let github =
        output(Command::new("gh").args(["api", &format!("repos/{REPOSITORY}/commits/{tag}"), "--jq", ".sha"]))?;
    if head != github {
        return Err(format!("GitHub's {tag} points to a different commit").into());
    }
    Ok(())
}

fn sign_manifest(dir: &Path, fingerprint: &str) -> Result<()> {
    if !matches!(fingerprint.len(), 40 | 64) || !fingerprint.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return Err("provide the full GPG fingerprint for the release key".into());
    }
    run(Command::new("gpg")
        .args([
            "--batch",
            "--local-user",
            fingerprint,
            "--armor",
            "--output",
            "SHA256SUMS.txt.asc",
            "--detach-sign",
            "SHA256SUMS.txt",
        ])
        .current_dir(dir))?;
    run(Command::new("gpg")
        .args(["--batch", "--verify", "SHA256SUMS.txt.asc", "SHA256SUMS.txt"])
        .current_dir(dir))?;
    run(Command::new("gpg")
        .args([
            "--batch",
            "--armor",
            "--output",
            "release-signing-key.asc",
            "--export",
            fingerprint,
        ])
        .current_dir(dir))
}

fn main() -> Result<()> {
    let args: Vec<_> = env::args().skip(1).collect();
    match args.as_slice() {
        [mode] if mode == "plan" => {
            if let Some(plan) = plan_release(Path::new("."))? {
                println!("{}", plan.tag);
            }
            Ok(())
        }
        [mode] if mode == "prepare" => prepare(),
        [mode, tag] if mode == "candidate" => {
            clean_checkout()?;
            if !output(Command::new("git").args(["branch", "--show-current"]))?.is_empty() {
                return Err("create the release candidate from a detached checkout".into());
            }
            let tree = Path::new(".");
            let plan = plan_release(tree)?.ok_or("no release-worthy commits since the last tag")?;
            if &plan.tag != tag {
                return Err(format!("expected {} for this candidate", plan.tag).into());
            }
            prepare_tag(tree, &plan)
        }
        [mode, tag, dir] if mode == "build" => build(tag, Path::new(dir)),
        [mode, tag, dir] if mode == "assemble" => assemble(tag, Path::new(dir)),
        [mode, tag, dir] if mode == "verify" => {
            let (_, manifest) = verify(tag, Path::new(dir))?;
            print!("{manifest}");
            Ok(())
        }
        [mode, tag, dir] if mode == "publish" => publish(tag, Path::new(dir)),
        [mode] if mode == "--help" => {
            println!("Usage: release-local.rs plan | prepare | <build|assemble|verify|publish> <tag> <directory>");
            Ok(())
        }
        _ => Err("usage: release-local.rs plan | prepare | <build|assemble|verify|publish> <tag> <directory>".into()),
    }
}
