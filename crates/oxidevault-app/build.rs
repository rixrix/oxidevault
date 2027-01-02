//! Embed the Windows icon and file properties in the executable.
//! @see docs/specs/500-desktop-distribution/spec.md [FR-1]
//! @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]

use std::env;
use std::error::Error;
use std::fs;
use std::path::PathBuf;
use std::process::Command;

// @see docs/specs/500-desktop-distribution/spec.md [FR-1]
// @see docs/specs/500-desktop-distribution/design.md [DES-PACKAGE]
fn main() -> Result<(), Box<dyn Error>> {
    if env::var("CARGO_CFG_TARGET_OS")?.as_str() != "windows" || env::var("CARGO_CFG_TARGET_ENV")?.as_str() != "msvc" {
        return Ok(());
    }

    let source =
        PathBuf::from(env::var_os("CARGO_MANIFEST_DIR").ok_or("missing manifest directory")?).join("packaging/windows");
    let out = PathBuf::from(env::var_os("OUT_DIR").ok_or("missing build output directory")?);
    let resource = out.join("oxidevault.res");
    let version = env::var("CARGO_PKG_VERSION")?;
    let (major, minor, patch) = (
        env::var("CARGO_PKG_VERSION_MAJOR")?.parse::<u16>()?,
        env::var("CARGO_PKG_VERSION_MINOR")?.parse::<u16>()?,
        env::var("CARGO_PKG_VERSION_PATCH")?.parse::<u16>()?,
    );
    fs::write(
        out.join("oxidevault-version.h"),
        format!("#define OV_VERSION_NUM {major},{minor},{patch},0\n#define OV_VERSION_TEXT \"{version}\"\n"),
    )?;

    println!("cargo:rerun-if-changed=packaging/windows/oxidevault.rc");
    println!("cargo:rerun-if-changed=packaging/windows/oxidevault.ico");
    println!("cargo:rerun-if-env-changed=RC");
    println!("cargo:rerun-if-env-changed=WindowsSdkVerBinPath");
    let compiler = resource_compiler();
    let status = Command::new(&compiler)
        .current_dir(source)
        .arg("/nologo")
        .arg("/I")
        .arg(&out)
        .arg("/fo")
        .arg(&resource)
        .arg("oxidevault.rc")
        .status()
        .map_err(|err| {
            format!(
                "could not run {} ({err}); install the Windows SDK or set RC",
                compiler.display()
            )
        })?;
    if !status.success() {
        return Err(format!("Windows resource compiler failed ({status})").into());
    }
    println!("cargo:rustc-link-arg-bin=oxidevault={}", resource.display());
    Ok(())
}

fn resource_compiler() -> PathBuf {
    if let Some(compiler) = env::var_os("RC") {
        return compiler.into();
    }
    let arch = match env::consts::ARCH {
        "aarch64" => "arm64",
        "x86" => "x86",
        _ => "x64",
    };
    if let Some(bin) = env::var_os("WindowsSdkVerBinPath") {
        let compiler = PathBuf::from(bin).join(arch).join("rc.exe");
        if compiler.is_file() {
            return compiler;
        }
    }
    // A normal Cargo invocation may run outside the Visual Studio developer shell.
    if let Some(program_files) = env::var_os("ProgramFiles(x86)") {
        let bin = PathBuf::from(program_files).join("Windows Kits/10/bin");
        if let Ok(versions) = fs::read_dir(bin) {
            let compiler = versions
                .filter_map(Result::ok)
                .filter_map(|entry| {
                    let name = entry.file_name();
                    let version: Vec<u32> = name
                        .to_str()?
                        .split('.')
                        .map(str::parse)
                        .collect::<Result<_, _>>()
                        .ok()?;
                    let compiler = entry.path().join(arch).join("rc.exe");
                    compiler.is_file().then_some((version, compiler))
                })
                .max();
            if let Some((_, compiler)) = compiler {
                return compiler;
            }
        }
    }
    PathBuf::from("rc.exe")
}
