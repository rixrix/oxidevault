#!/usr/bin/env rust-script
//! Package an already-built native release executable. Run from the repository root.
//! @see docs/specs/500-desktop-distribution/spec.md [FR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
#![forbid(unsafe_code)]

use std::env;
use std::error::Error;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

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
            String::from_utf8_lossy(&result.stderr)
        )
        .into());
    }
    Ok(String::from_utf8(result.stdout)?.trim_end().to_owned())
}

fn linux_installer(version: &str, destination: &Path) -> Result<PathBuf> {
    let arch = output(Command::new("dpkg").arg("--print-architecture"))?;
    if !matches!(arch.as_str(), "amd64" | "arm64") {
        return Err(format!("unsupported Debian architecture: {arch}").into());
    }
    let temporary = PathBuf::from(output(Command::new("mktemp").arg("-d"))?);
    let installer = destination.join(format!("oxidevault-{version}-linux-{arch}.deb"));
    let result = build_deb(version, &arch, &temporary, &installer);
    let cleanup = fs::remove_dir_all(temporary);
    result?;
    cleanup?;
    Ok(installer)
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn build_deb(version: &str, arch: &str, work: &Path, destination: &Path) -> Result<()> {
    let stage = work.join("package");
    let desktop_id = "dev.oxidevault.app";
    let launcher = format!("crates/oxidevault-app/packaging/linux/{desktop_id}.desktop");
    run(Command::new("desktop-file-validate").arg(&launcher))?;

    for (mode, source, path) in [
        ("755", "target/release/oxidevault", "usr/bin/oxidevault"),
        (
            "644",
            &launcher,
            &format!("usr/share/applications/{desktop_id}.desktop"),
        ),
        (
            "644",
            "docs/assets/oxidevault-icon.svg",
            &format!("usr/share/icons/hicolor/scalable/apps/{desktop_id}.svg"),
        ),
        ("644", "LICENSE", "usr/share/doc/oxidevault/copyright"),
        (
            "644",
            "THIRD_PARTY_NOTICES.txt",
            "usr/share/doc/oxidevault/THIRD_PARTY_NOTICES.txt",
        ),
    ] {
        run(Command::new("install")
            .args(["-D", "-m", mode, source])
            .arg(stage.join(path)))?;
    }

    fs::create_dir(work.join("debian"))?;
    fs::write(
        work.join("debian/control"),
        "Source: oxidevault\n\nPackage: oxidevault\nArchitecture: any\n",
    )?;
    let dependency_vars = output(
        Command::new("dpkg-shlibdeps")
            .current_dir(work)
            .args(["-O", "-epackage/usr/bin/oxidevault"]),
    )?;
    let dependencies = dependency_vars
        .lines()
        .find_map(|line| line.strip_prefix("shlibs:Depends="))
        .ok_or("dpkg-shlibdeps did not report executable dependencies")?;
    let upstream = version.split_once('+').map_or(version, |(prefix, _)| prefix);
    // Debian sorts a version suffixed with ~ before the corresponding stable version.
    let deb_version = format!("{}{}", upstream.replacen('-', "~", 1), &version[upstream.len()..]);
    let control = format!(
        "Package: oxidevault\n\
         Version: {deb_version}\n\
         Section: utils\n\
         Priority: optional\n\
         Architecture: {arch}\n\
         Maintainer: OxideVault <rixrix@users.noreply.github.com>\n\
         Depends: libvulkan1, {dependencies}\n\
         Recommends: mesa-vulkan-drivers\n\
         Homepage: https://github.com/rixrix/oxidevault\n\
         Description: Desktop password manager for KDBX vaults\n \
         OxideVault opens and manages local encrypted KDBX vaults.\n"
    );
    fs::create_dir(stage.join("DEBIAN"))?;
    fs::write(stage.join("DEBIAN/control"), control)?;
    run(Command::new("dpkg-deb")
        .args(["--root-owner-group", "--build"])
        .arg(&stage)
        .arg(destination))
}

fn windows_installer(version: &str, numeric_version: &str, destination: &Path) -> Result<PathBuf> {
    let path = env::var_os("PATH").unwrap_or_default();
    let default_directories = ["ProgramFiles(x86)", "ProgramFiles"]
        .into_iter()
        .filter_map(env::var_os)
        .map(|root| PathBuf::from(root).join("Inno Setup 6"));
    let compiler = env::split_paths(&path)
        .chain(default_directories)
        .map(|directory| directory.join("ISCC.exe"))
        .find(|path| path.is_file())
        .ok_or("Inno Setup 6.3 or newer is required to build the Windows installer")?;

    let mut output_arg = std::ffi::OsString::from("/O");
    output_arg.push(destination);
    let stem = format!("oxidevault-{version}-windows-x64-setup");
    run(Command::new(compiler)
        .arg(format!("/DAppVersion={version}"))
        .arg(format!("/DAppNumericVersion={numeric_version}"))
        .arg(output_arg)
        .arg(format!("/F{stem}"))
        .arg("crates/oxidevault-app/packaging/windows/oxidevault.iss"))?;
    Ok(destination.join(format!("{stem}.exe")))
}

fn checksum(file: &Path) -> Result<()> {
    let digest = if cfg!(windows) {
        output(Command::new("certutil").arg("-hashfile").arg(file).arg("SHA256"))?
            .lines()
            .map(|line| line.split_whitespace().collect::<String>())
            .find(|line| line.len() == 64 && line.bytes().all(|byte| byte.is_ascii_hexdigit()))
            .ok_or("certutil did not report a SHA-256 digest")?
    } else {
        output(Command::new("sha256sum").arg(file))?
            .split_whitespace()
            .next()
            .ok_or("missing SHA-256 digest")?
            .to_owned()
    };
    let name = file
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("missing asset name")?;
    fs::write(
        file.with_file_name(format!("{name}.sha256")),
        format!("{}  {name}\n", digest.to_ascii_lowercase()),
    )?;
    Ok(())
}

fn portable(version: &str, destination: &Path, stage: &Path) -> Result<PathBuf> {
    let windows = cfg!(windows);
    let executable = if windows { "oxidevault.exe" } else { "oxidevault" };
    let content = if windows {
        stage.to_path_buf()
    } else {
        stage.join("oxidevault-linux")
    };
    fs::create_dir_all(&content)?;
    fs::copy(Path::new("target/release").join(executable), content.join(executable))?;
    let notices = ["LICENSE", "THIRD_PARTY_NOTICES.txt"];
    for file in notices {
        fs::copy(file, content.join(file))?;
    }
    let archive = if windows {
        let archive = destination.join(format!("oxidevault-{version}-windows-x64-portable.zip"));
        run(Command::new("tar.exe")
            .args(["-a", "-cf"])
            .arg(&archive)
            .arg("-C")
            .arg(stage)
            .arg(executable)
            .args(notices))?;
        archive
    } else {
        let arch = env::consts::ARCH;
        let archive = destination.join(format!("oxidevault-{version}-linux-{arch}-portable.tar.gz"));
        run(Command::new("tar")
            .arg("-czf")
            .arg(&archive)
            .arg("-C")
            .arg(stage)
            .arg("oxidevault-linux"))?;
        archive
    };
    Ok(archive)
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn installer(version: &str, destination: &Path) -> Result<PathBuf> {
    let numeric_version = version.split(['-', '+']).next().ok_or("missing version")?;
    if numeric_version.split('.').count() != 3
        || !numeric_version.split('.').all(|part| part.parse::<u16>().is_ok())
        || !version
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b".+-".contains(&byte))
    {
        return Err("expected an OxideVault Cargo version".into());
    }
    match env::consts::OS {
        "linux" => linux_installer(version, destination),
        "windows" => windows_installer(version, numeric_version, destination),
        _ => Err("use a native Linux or Windows host to package the installer".into()),
    }
}

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn bundle(destination: &Path, release_tag: Option<&str>) -> Result<()> {
    let package = output(Command::new("cargo").args(["pkgid", "--locked", "-p", "oxidevault-app"]))?;
    let version = package.rsplit(['#', '@']).next().ok_or("missing app version")?;
    if let Some(tag) = release_tag
        && tag != format!("v{version}")
    {
        return Err(format!("release tag {tag} does not match Cargo version {version}").into());
    }
    let installer = installer(version, destination)?;
    let stamp = SystemTime::now().duration_since(UNIX_EPOCH)?.as_nanos();
    let stage = destination.join(format!(".stage-{}-{stamp}", std::process::id()));
    fs::create_dir(&stage)?;
    let archive = portable(version, destination, &stage);
    let cleanup = fs::remove_dir_all(stage);
    let archive = archive?;
    cleanup?;
    checksum(&installer)?;
    checksum(&archive)
}

fn main() -> Result<()> {
    let mut args = env::args_os().skip(1);
    let usage =
        "usage: package-desktop.rs <cargo-version> <output-directory> | bundle <output-directory> [release-tag]";
    let version_or_mode = args.next().and_then(|arg| arg.into_string().ok()).ok_or(usage)?;
    let destination = env::current_dir()?.join(args.next().ok_or(usage)?);
    let tag = args.next();
    if args.next().is_some() || (version_or_mode != "bundle" && tag.is_some()) {
        return Err(usage.into());
    }
    fs::create_dir_all(&destination)?;
    if version_or_mode == "bundle" {
        bundle(
            &destination,
            tag.as_deref().map(|tag| tag.to_str().ok_or(usage)).transpose()?,
        )
    } else {
        installer(&version_or_mode, &destination)?;
        Ok(())
    }
}
