#!/usr/bin/env rust-script
//! Build an unsigned macOS application. Run from the repository root.
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Print the resulting bundle path")]

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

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

fn build(work: &Path, dev: bool) -> Result<()> {
    let build_id = match env::var("OV_BUILD_ID") {
        Ok(id) if !dev => id,
        _ => output(Command::new("date").args(["-u", "+%Y%m%d.%H%M%S"]))?,
    };
    let id = output(Command::new("cargo").args(["pkgid", "--locked", "-p", "oxidevault-app"]))?;
    let version = id.rsplit(['#', '@']).next().ok_or("missing app version")?;
    run(Command::new("cargo")
        .args([
            "build",
            "--locked",
            "--release",
            "--target-dir",
            "target",
            "-p",
            "oxidevault-app",
        ])
        .env("OV_BUILD_ID", &build_id))?;

    let contents = work.join("OxideVault.app/Contents");
    let mac = contents.join("MacOS");
    let resources = contents.join("Resources");
    fs::create_dir_all(&mac)?;
    fs::create_dir_all(&resources)?;
    let binary = Path::new("target/release/oxidevault");
    if dev {
        let demo = env::current_dir()?.join("tmp-vaults/studio-demo.kdbx");
        fs::create_dir_all("tmp-vaults")?;
        if !demo.try_exists()? {
            fs::copy("fixtures/kdbx/studio.kdbx", &demo)?;
        }
        fs::copy(binary, mac.join("oxidevault-bin"))?;
        // Store the path as data so a checkout name cannot inject shell commands.
        fs::write(resources.join("demo-path"), demo.as_os_str().as_encoded_bytes())?;
        let launcher = mac.join("OxideVault");
        fs::copy("scripts/dev-launcher.sh", &launcher)?;
    } else {
        fs::copy(binary, mac.join("OxideVault"))?;
        for name in ["LICENSE", "THIRD_PARTY_NOTICES.txt"] {
            fs::copy(name, resources.join(name))?;
        }
    }
    run(Command::new("swift")
        .args(["scripts/render-icon.swift", "docs/assets/oxidevault-icon.svg"])
        .arg(resources.join("AppIcon.icns")))?;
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
    run(Command::new("plutil").arg("-lint").arg(&plist))
}

fn install(work: &Path, destination: &Path, dev: bool) -> Result<()> {
    let previous = work.join("previous.app");
    if destination.try_exists()? {
        if !dev || !destination.join("Contents/MacOS/oxidevault-bin").is_file() {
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

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let usage = "usage: mac-bundle.rs dev [directory] | release <directory>";
    let dev = match args.next().as_deref().and_then(|s| s.to_str()) {
        Some("dev") => true,
        Some("release") => false,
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
