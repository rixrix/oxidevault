#!/usr/bin/env rust-script
//! Build an unsigned macOS application. Run from the repository root.
//! ```cargo
//! [dependencies]
//! serde_json = "1"
//! ```
//! @see docs/specs/500-desktop-distribution/spec.md [FR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Print the resulting bundle path")]

use std::collections::BTreeMap;
use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

const PROGRAMS: [(&str, &str); 4] = [
    ("oxidevault", "OxideVault"),
    ("oxidevault-cli", "oxidevault-cli"),
    ("oxidevault-tui", "oxidevault-tui"),
    ("oxidevault-native-host", "oxidevault-native-host"),
];
const EXTENSION: &str = "extensions/browser";
// Built extension output and where each target is staged below the bundle's resources.
const EXTENSION_TARGETS: [(&str, &str); 2] = [("chrome-mv3", "browser"), ("firefox-mv3", "browser-firefox")];

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn run(command: &mut Command) -> Result<()> {
    if !command.status()?.success() {
        return Err(format!("failed to run {:?}", command.get_program()).into());
    }
    Ok(())
}

fn output(command: &mut Command) -> Result<String> {
    let result = command.output()?;
    if !result.status.success() {
        return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
    }
    Ok(String::from_utf8(result.stdout)?.trim_end().to_owned())
}

/// The rule of `oxidevault_access::build_id`, which reports anything else as `dev`.
fn valid_build_id(id: &str) -> bool {
    id != "dev"
        && (1..=64).contains(&id.len())
        && id
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".-_".contains(&byte))
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn build(work: &Path, dev: bool) -> Result<()> {
    let build_id = match env::var("OV_BUILD_ID") {
        Ok(id) if !dev => id,
        _ => output(Command::new("date").args(["-u", "+%Y%m%d.%H%M%S"]))?,
    };
    if !valid_build_id(&build_id) {
        return Err("OV_BUILD_ID must be 1 to 64 letters, digits, dots, hyphens or underscores, and not dev".into());
    }
    let id = output(Command::new("cargo").args(["pkgid", "--locked", "-p", "oxidevault-app"]))?;
    let version = id.rsplit(['#', '@']).next().ok_or("missing app version")?;
    let target = env::var_os("CARGO_TARGET_DIR").map_or_else(|| PathBuf::from("target"), PathBuf::from);
    let mut cargo = Command::new("cargo");
    cargo
        .args(["build", "--locked", "--target-dir"])
        .arg(&target)
        .args([
            "-p",
            "oxidevault-app",
            "-p",
            "oxidevault-cli",
            "-p",
            "oxidevault-tui",
            "-p",
            "oxidevault-native-host",
        ])
        .env("OV_BUILD_ID", &build_id);
    if !dev {
        cargo.arg("--release");
    }
    run(&mut cargo)?;

    let contents = work.join("OxideVault.app/Contents");
    let mac = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&mac)?;
    fs::create_dir_all(&resources)?;
    let compiled = target.join(if dev { "debug" } else { "release" });
    for (binary, installed) in PROGRAMS {
        fs::copy(compiled.join(binary), mac.join(installed))?;
    }
    build_extension(Path::new("."))?;
    stage_extension(Path::new("."), &resources, version)?;
    if dev {
        let demo = env::current_dir()?.join("tmp-vaults/studio-demo.kdbx");
        fs::create_dir_all("tmp-vaults")?;
        if !demo.try_exists()? {
            fs::copy("fixtures/kdbx/studio.kdbx", &demo)?;
        }
        // The bundled executable reads this path when Finder launches it without arguments.
        fs::write(resources.join("demo-path"), demo.as_os_str().as_encoded_bytes())?;
    } else {
        for name in ["LICENSE", "THIRD_PARTY_NOTICES.txt"] {
            fs::copy(name, resources.join(name))?;
        }
    }
    fs::copy(
        "crates/oxidevault-app/packaging/macos/AppIcon.icns",
        resources.join("AppIcon.icns"),
    )?;
    let plist = contents.join("Info.plist");
    run(Command::new("plutil").args(["-create", "xml1"]).arg(&plist))?;
    let identifier = if dev {
        "dev.oxidevault.app.local"
    } else {
        "dev.oxidevault.app"
    };
    for (key, value) in [
        ("CFBundleName", "OxideVault"),
        ("CFBundleDisplayName", "OxideVault"),
        ("CFBundleIdentifier", identifier),
        ("CFBundleExecutable", "OxideVault"),
        ("CFBundleIconFile", "AppIcon"),
        ("CFBundlePackageType", "APPL"),
        ("CFBundleShortVersionString", version),
        ("CFBundleVersion", &build_id),
        ("LSMinimumSystemVersion", "13.0"),
    ] {
        run(Command::new("plutil")
            .args(["-insert", key, "-string", value])
            .arg(&plist))?;
    }
    run(Command::new("plutil")
        .args(["-insert", "NSHighResolutionCapable", "-bool", "YES"])
        .arg(&plist))?;
    run(Command::new("plutil").arg("-lint").arg(&plist))?;
    if dev {
        // Bind the development bundle identifier and resources for macOS notification testing.
        sign_adhoc(&work.join("OxideVault.app"))?;
    }
    Ok(())
}

fn sign_adhoc(bundle: &Path) -> Result<()> {
    for (_, name) in PROGRAMS {
        if name != "OxideVault" {
            run(Command::new("codesign")
                .args(["--force", "--sign", "-"])
                .arg(bundle.join("Contents/MacOS").join(name)))?;
        }
    }
    run(Command::new("codesign").args(["--force", "--sign", "-"]).arg(bundle))?;
    run(Command::new("codesign")
        .args(["--verify", "--deep", "--strict"])
        .arg(bundle))
}

/// Build both extension targets from the lockfile, with lifecycle scripts disabled.
fn build_extension(root: &Path) -> Result<()> {
    let project = root.join(EXTENSION);
    run(Command::new("npm")
        .current_dir(&project)
        .args(["ci", "--ignore-scripts", "--no-audit", "--no-fund"]))?;
    let wxt = project.canonicalize()?.join("node_modules/.bin/wxt");
    for arguments in [
        &["prepare"][..],
        &["build", "-b", "chrome"],
        &["build", "-b", "firefox", "--mv3"],
    ] {
        run(Command::new(&wxt)
            .current_dir(&project)
            .env_remove("OXIDEVAULT_EXTENSION_OUT")
            .env("CI", "1")
            .args(arguments))?;
    }
    Ok(())
}

/// Every file below `root`, by relative path.
fn tree(root: &Path) -> Result<BTreeMap<PathBuf, Vec<u8>>> {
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

// @see docs/specs/500-desktop-distribution/spec.md [FR-3]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn stage_extension(root: &Path, resources: &Path, version: &str) -> Result<()> {
    let output = root.join(EXTENSION).join(".output");
    if !fs::symlink_metadata(&output)?.is_dir() {
        return Err("expected an extension output directory".into());
    }
    for (built, staged) in EXTENSION_TARGETS {
        let source = output.join(built);
        let browser = resources.join(staged);
        fs::create_dir(&browser)?;
        let files = tree(&source).map_err(|e| format!("missing built extension {}: {e}", source.display()))?;
        for (name, bytes) in &files {
            let destination = browser.join(name);
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::write(destination, bytes)?;
        }
        // Set the installed extension version without changing its fixed identifier.
        let manifest = browser.join("manifest.json");
        let mut metadata: serde_json::Value = serde_json::from_slice(&fs::read(&manifest)?)?;
        if metadata.get("version").and_then(serde_json::Value::as_str).is_none() {
            return Err("extension manifest lacks version".into());
        }
        metadata["version"] = version.into();
        fs::write(manifest, serde_json::to_vec_pretty(&metadata)?)?;
    }
    fs::copy(
        root.join("crates/oxidevault-app/packaging/macos/Local-access.md"),
        resources.join("Local-access.md"),
    )?;
    Ok(())
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn install(work: &Path, destination: &Path, dev: bool) -> Result<()> {
    let previous = work.join("previous.app");
    if destination.try_exists()? {
        if !dev || !destination.join("Contents/Resources/demo-path").is_file() {
            return Err("refusing to replace an existing non-development bundle".into());
        }
        fs::rename(destination, &previous)?;
    }
    if let Err(error) = fs::rename(work.join("OxideVault.app"), destination) {
        if previous.try_exists()? {
            fs::rename(&previous, destination).map_err(|restore| {
                format!(
                    "install failed ({error}), restore {} manually ({restore})",
                    previous.display()
                )
            })?;
        }
        return Err(error.into());
    }
    if previous.try_exists()? {
        fs::remove_dir_all(previous)?;
    }
    Ok(())
}

fn universal(arm: &Path, intel: &Path, destination: &Path) -> Result<()> {
    for relative in [
        "Contents/Info.plist",
        "Contents/Resources/AppIcon.icns",
        "Contents/Resources/LICENSE",
        "Contents/Resources/THIRD_PARTY_NOTICES.txt",
        "Contents/Resources/Local-access.md",
    ] {
        if fs::read(arm.join(relative))? != fs::read(intel.join(relative))? {
            return Err(format!("native bundles differ at {relative}").into());
        }
    }
    for (_, staged) in EXTENSION_TARGETS {
        let relative = Path::new("Contents/Resources").join(staged);
        if tree(&arm.join(&relative))? != tree(&intel.join(&relative))? {
            return Err(format!("native bundles differ at {}", relative.display()).into());
        }
    }
    let plist = arm.join("Contents/Info.plist");
    let identifier = output(
        Command::new("plutil")
            .args(["-extract", "CFBundleIdentifier", "raw"])
            .arg(&plist),
    )?;
    if identifier != "dev.oxidevault.app" {
        return Err("expected a release bundle".into());
    }
    let version = output(
        Command::new("plutil")
            .args(["-extract", "CFBundleShortVersionString", "raw"])
            .arg(&plist),
    )?;
    if version.split('.').count() != 3 || !version.split('.').all(|part| part.parse::<u16>().is_ok()) {
        return Err("invalid macOS bundle version".into());
    }
    for (_, name) in PROGRAMS {
        for (bundle, expected) in [(arm, "arm64"), (intel, "x86_64")] {
            let binary = bundle.join("Contents/MacOS").join(name);
            if output(Command::new("lipo").arg("-archs").arg(&binary))? != expected {
                return Err(format!("expected {expected} in {}", binary.display()).into());
            }
        }
    }

    fs::create_dir_all(destination)?;
    let destination = destination.canonicalize()?;
    let filename = format!("oxidevault-{version}-macos-universal.dmg");
    let checksum = format!("{filename}.sha256");
    if destination.join(&filename).try_exists()? || destination.join(&checksum).try_exists()? {
        return Err("destination already contains the universal disk image or its checksum".into());
    }
    let work = PathBuf::from(output(
        Command::new("mktemp")
            .arg("-d")
            .arg(destination.join(".oxidevault-dmg.XXXXXX")),
    )?);
    let result = (|| -> Result<()> {
        let image = work.join("image");
        fs::create_dir(&image)?;
        let bundle = image.join("OxideVault.app");
        run(Command::new("ditto").arg(arm).arg(&bundle))?;
        for (_, name) in PROGRAMS {
            let relative = Path::new("Contents/MacOS").join(name);
            let executable = bundle.join(&relative);
            run(Command::new("lipo")
                .arg("-create")
                .arg(arm.join(&relative))
                .arg(intel.join(&relative))
                .arg("-output")
                .arg(&executable))?;
            run(Command::new("lipo")
                .arg(&executable)
                .args(["-verify_arch", "arm64", "x86_64"]))?;
        }
        sign_adhoc(&bundle)?;
        run(Command::new("ln")
            .args(["-s", "/Applications"])
            .arg(image.join("Applications")))?;
        // Size the image from the staged payload's logical size. APFS compression can make the
        // source occupy fewer blocks than the copy, and the target filesystem also needs room.
        let usage = output(Command::new("du").args(["-A", "-s", "-k"]).arg(&image))?;
        let kib = usage
            .split_whitespace()
            .next()
            .ok_or("missing disk image payload size")?
            .parse::<u64>()?;
        let mib = kib.div_ceil(1024);
        let capacity = mib.checked_add((mib / 4).max(128)).ok_or("disk image size overflow")?;
        let dmg = work.join(&filename);
        run(Command::new("hdiutil")
            .args([
                "create",
                "-volname",
                "OxideVault",
                "-format",
                "UDZO",
                "-megabytes",
                &capacity.to_string(),
                "-srcfolder",
            ])
            .arg(&image)
            .arg(&dmg))?;
        run(Command::new("hdiutil").arg("verify").arg(&dmg))?;
        let digest = output(Command::new("shasum").current_dir(&work).args(["-a", "256", &filename]))?;
        fs::write(work.join(&checksum), format!("{digest}\n"))?;
        fs::rename(dmg, destination.join(filename))?;
        fs::rename(work.join(&checksum), destination.join(checksum))?;
        Ok(())
    })();
    let cleanup = fs::remove_dir_all(work);
    result?;
    cleanup?;
    Ok(())
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let usage =
        "usage: mac-bundle.rs dev [directory] | release <directory> | universal <arm64.app> <intel.app> <directory>";
    let dev = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("dev") => true,
        Some("release") => false,
        Some("universal") => {
            let arm = args.next().ok_or(usage)?;
            let intel = args.next().ok_or(usage)?;
            let dir = args.next().ok_or(usage)?;
            if args.next().is_some() {
                return Err(usage.into());
            }
            return universal(Path::new(&arm), Path::new(&intel), Path::new(&dir));
        }
        _ => return Err(usage.into()),
    };
    let dir = match args.next() {
        Some(path) => PathBuf::from(path),
        None if dev => PathBuf::from(env::var_os("HOME").ok_or("missing HOME")?).join("Desktop"),
        None => return Err(usage.into()),
    };
    if args.next().is_some() {
        return Err(usage.into());
    }
    fs::create_dir_all(&dir)?;
    let dir = dir.canonicalize()?;
    let destination = dir.join("OxideVault.app");
    if !dev && destination.try_exists()? {
        return Err("destination already contains OxideVault.app".into());
    }
    // Stage beside the destination so the final rename stays on one filesystem.
    let work = PathBuf::from(output(
        Command::new("mktemp")
            .arg("-d")
            .arg(dir.join(".oxidevault-build.XXXXXX")),
    )?);
    let result = build(&work, dev).and_then(|()| install(&work, &destination, dev));
    if !work.join("previous.app").try_exists()? {
        fs::remove_dir_all(&work)?;
    }
    result?;
    println!("Built {}", destination.display());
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
        assert!(tree(&build).is_err());
        fs::remove_file(build.join("asset"))?;
        let _socket = UnixListener::bind(build.join("socket"))?;
        assert!(tree(&build).is_err());
        Ok(())
    }

    #[test]
    fn a_build_identifier_outside_the_limits_is_refused() {
        // From the bundle script, the release workflow and the local release script.
        for good in ["20261222.101500", "50046494995", "0.7.0"] {
            assert!(valid_build_id(good), "{good}");
        }
        for bad in ["", "dev", "0.7.0+a", "a b", "a/b", &"a".repeat(65)] {
            assert!(!valid_build_id(bad), "{bad:?}");
        }
    }

    // @see docs/specs/500-desktop-distribution/spec.md [FR-1]
    // @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
    #[test]
    fn packages_built_extension_targets_with_matching_version() -> Result<()> {
        let repository = Path::new(env!("CARGO_MANIFEST_DIR"))
            .parent()
            .ok_or("missing repository")?;
        // Stage from a synthetic build tree, so the test needs no extension toolchain.
        let root = tempfile::tempdir()?;
        let notes = "crates/oxidevault-app/packaging/macos/Local-access.md";
        fs::create_dir_all(root.path().join(notes).parent().ok_or("missing parent")?)?;
        fs::copy(repository.join(notes), root.path().join(notes))?;
        for (built, _) in EXTENSION_TARGETS {
            let output = root.path().join(EXTENSION).join(".output").join(built);
            fs::create_dir_all(output.join("chunks"))?;
            fs::write(
                output.join("manifest.json"),
                format!(r#"{{"version":"0.1.0","key":"synthetic-{built}"}}"#),
            )?;
            fs::write(output.join("background.js"), b"synthetic")?;
            fs::write(output.join("chunks/popup-synthetic.js"), b"synthetic")?;
        }
        let target = tempfile::tempdir()?;
        stage_extension(root.path(), target.path(), "0.9.99")?;
        for (built, staged) in EXTENSION_TARGETS {
            let installed = target.path().join(staged);
            let manifest: serde_json::Value = serde_json::from_slice(&fs::read(installed.join("manifest.json"))?)?;
            assert_eq!(manifest["version"], "0.9.99");
            assert_eq!(manifest["key"], format!("synthetic-{built}"));
            let names: Vec<PathBuf> = tree(&installed)?.into_keys().collect();
            assert_eq!(
                names,
                ["background.js", "chunks/popup-synthetic.js", "manifest.json"].map(PathBuf::from)
            );
        }
        assert!(target.path().join("Local-access.md").is_file());
        // A missing build is an error, not an empty package.
        let empty = tempfile::tempdir()?;
        assert!(stage_extension(empty.path(), tempfile::tempdir()?.path(), "0.9.99").is_err());
        Ok(())
    }
}
