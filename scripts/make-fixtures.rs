#!/usr/bin/env rust-script
//! Regenerate synthetic vaults with KeePassXC's writer. Run from the repository root.
//! @see docs/specs/110-kdbx-storage/spec.md [FR-1]
//! @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
#![forbid(unsafe_code)]
#![allow(clippy::print_stdout, reason = "Report generated fixtures to the contributor")]

use std::env;
use std::error::Error;
use std::fmt::Write as _;
use std::fs;
use std::io::{self, Read as _, Write as _};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};

type Result<T> = std::result::Result<T, Box<dyn Error>>;

const PASSWORD: &str = "ov-fixture-password";
const VAULTS: &str = "fixtures/kdbx";
const XML: &str = "fixtures/xml";

fn feed(command: &mut Command, lines: &[&str]) -> Result<()> {
    let mut child = command.stdin(Stdio::piped()).spawn()?;
    let mut input = child.stdin.take().ok_or("missing child input")?;
    let write_result = lines.iter().try_for_each(|line| writeln!(input, "{line}"));
    drop(input);
    let status = child.wait()?;
    if !status.success() {
        return Err(format!("{:?} failed ({status})", command.get_program()).into());
    }
    write_result?;
    Ok(())
}

fn import(source: &Path, vault: &Path, password: &str) -> Result<()> {
    feed(
        Command::new("keepassxc-cli")
            .args(["import", "-q", "-p", "-t", "100"])
            .arg(source)
            .arg(vault),
        &[password, password],
    )
}

fn create(vault: &Path) -> Result<()> {
    feed(
        Command::new("keepassxc-cli")
            .args(["db-create", "-q", "-p", "-t", "100"])
            .arg(vault),
        &[PASSWORD, PASSWORD],
    )
}

fn add(vault: &Path, title: &str, user: &str, url: &str, secret: &str) -> Result<()> {
    feed(
        Command::new("keepassxc-cli")
            .args(["add", "-q", "-p", "-u", user, "--url", url])
            .arg(vault)
            .arg(title),
        &[PASSWORD, secret],
    )
}

fn attach(vault: &Path, title: &str, name: &str, source: &Path) -> Result<()> {
    feed(
        Command::new("keepassxc-cli")
            .args(["attachment-import", "-q"])
            .arg(vault)
            .args([title, name])
            .arg(source),
        &[PASSWORD],
    )
}

fn ov(action: &str, vault: &Path, args: &[&str], secret: Option<&str>) -> Result<()> {
    let mut cmd = Command::new("cargo");
    cmd.args([
        "run",
        "--locked",
        "-q",
        "-p",
        "oxidevault-core",
        "--example",
        "ov",
        "--",
        action,
    ])
    .arg(vault)
    .args(args);
    if let Some(secret) = secret {
        feed(&mut cmd, &[PASSWORD, secret])
    } else {
        feed(&mut cmd, &[PASSWORD])
    }
}

fn xml(sample: &str) -> PathBuf {
    Path::new(XML).join(format!("{sample}.xml"))
}

fn install(work: &Path, destination: &Path, names: &[&str]) -> Result<()> {
    fs::create_dir_all(destination)?;
    for name in names {
        fs::rename(work.join(name), destination.join(name))?;
    }
    Ok(())
}

fn original(work: &Path) -> Result<()> {
    let interop = work.join("interop-sample.kdbx");
    import(&xml("interop-sample"), &interop, PASSWORD)?;
    let attachment = work.join("added-by-cli.txt");
    fs::write(&attachment, "Second synthetic attachment, added by keepassxc-cli.\n")?;
    attach(&interop, "Untouched Entry", "added-by-cli.txt", &attachment)?;
    add(
        &interop,
        "CLI Added Entry",
        "erin",
        "https://cli.example.com",
        "cli-added-secret",
    )?;

    let minimal = work.join("kdbx31-minimal.kdbx");
    create(&minimal)?;
    add(
        &minimal,
        "Minimal Login",
        "frank",
        "https://minimal.example.com",
        "minimal-secret",
    )?;
    install(work, Path::new(VAULTS), &["interop-sample.kdbx", "kdbx31-minimal.kdbx"])?;
    match fs::remove_file(Path::new(VAULTS).join("minimal.kdbx")) {
        Err(error) if error.kind() != io::ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

fn samples(work: &Path) -> Result<()> {
    import(&xml("totp-sample"), &work.join("totp-sample.kdbx"), PASSWORD)?;
    import(
        &xml("recycle-bin-sample"),
        &work.join("recycle-bin-sample.kdbx"),
        PASSWORD,
    )?;
    let vault = work.join("kdbx31-attachment.kdbx");
    create(&vault)?;
    add(
        &vault,
        "Attachment Login",
        "gwen",
        "https://attachment.example.com",
        "attachment-secret",
    )?;
    // KeePassXC's attachment-export --stdout is not byte-exact above 0x7f.
    let attachment = work.join("attachment.txt");
    let mut row: Vec<u8> = (32..127).collect();
    row.push(b'\n');
    fs::write(&attachment, row.repeat(8))?;
    attach(&vault, "Attachment Login", "notes.txt", &attachment)?;
    install(
        work,
        Path::new(VAULTS),
        &["totp-sample.kdbx", "recycle-bin-sample.kdbx", "kdbx31-attachment.kdbx"],
    )
}

fn corpus(work: &Path) -> Result<()> {
    import(&xml("corpus-aes"), &work.join("kdbx4-aes.kdbx"), PASSWORD)?;
    import(&xml("corpus-unicode"), &work.join("kdbx4-unicode.kdbx"), PASSWORD)?;
    let argon = work.join("kdbx4-argon2id.kdbx");
    ov("new", &argon, &["OxideVault Corpus Argon2id"], None)?;
    ov("set", &argon, &["--kdf", "argon2id:2:8192:2"], None)?;
    ov("mkgroup", &argon, &["/", "Work"], None)?;
    ov(
        "create",
        &argon,
        &["/", "Argon2id Login", "--username", "harriet"],
        Some("corpus-argon2id-secret"),
    )?;
    ov("set-tags", &argon, &["Argon2id Login", "corpus,argon2id"], None)?;
    ov(
        "set-field",
        &argon,
        &["Argon2id Login", "Region"],
        Some("argon2id-field-value"),
    )?;
    ov(
        "create",
        &argon,
        &["Work", "Work Login", "--username", "ivan"],
        Some("corpus-argon2id-work"),
    )?;
    add(
        &argon,
        "KeePassXC Added",
        "judy",
        "https://argon2id.example.test",
        "kpxc-added-secret",
    )?;
    install(
        work,
        Path::new(VAULTS),
        &["kdbx4-aes.kdbx", "kdbx4-unicode.kdbx", "kdbx4-argon2id.kdbx"],
    )
}

fn uuid(text: &str) -> String {
    const BASE64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut encoded = String::with_capacity(24);
    for bytes in text.as_bytes().chunks(3) {
        let first = bytes[0];
        let second = bytes.get(1).copied().unwrap_or_default();
        let third = bytes.get(2).copied().unwrap_or_default();
        encoded.push(BASE64[usize::from(first >> 2)].into());
        encoded.push(BASE64[usize::from((first & 3) << 4 | second >> 4)].into());
        encoded.push(if bytes.len() > 1 {
            BASE64[usize::from((second & 15) << 2 | third >> 6)].into()
        } else {
            '='
        });
        encoded.push(if bytes.len() > 2 {
            BASE64[usize::from(third & 63)].into()
        } else {
            '='
        });
    }
    encoded
}

fn large_xml() -> Result<String> {
    const TIMES: &str = concat!(
        "<Times><CreationTime>2026-01-02T03:04:05Z</CreationTime>",
        "<LastModificationTime>2026-01-02T03:04:05Z</LastModificationTime>",
        "<LastAccessTime>2026-01-02T03:04:05Z</LastAccessTime>",
        "<ExpiryTime>2026-01-02T03:04:05Z</ExpiryTime><Expires>False</Expires>",
        "<UsageCount>0</UsageCount><LocationChanged>2026-01-02T03:04:05Z</LocationChanged></Times>"
    );
    let mut xml = String::from(concat!(
        "<?xml version=\"1.0\" encoding=\"utf-8\" standalone=\"yes\"?>\n",
        "<KeePassFile><Meta><Generator>OxideVault fixture</Generator>",
        "<DatabaseName>OxideVault Large Synthetic</DatabaseName><RecycleBinEnabled>False</RecycleBinEnabled>",
        "<RecycleBinUUID>AAAAAAAAAAAAAAAAAAAAAA==</RecycleBinUUID></Meta><Root>"
    ));
    write!(
        xml,
        "<Group><UUID>{}</UUID><Name>Root</Name>{TIMES}<IsExpanded>True</IsExpanded>",
        uuid("OvLgRoot00000000")
    )?;
    for group in 1..=20 {
        write!(
            xml,
            "<Group><UUID>{}</UUID><Name>Group {group:02}</Name>{TIMES}<IsExpanded>False</IsExpanded>",
            uuid(&format!("OvLargeGroup{group:04}"))
        )?;
        for offset in 1..=250 {
            let entry = (group - 1) * 250 + offset;
            write!(
                xml,
                "<Entry><UUID>{}</UUID><IconID>0</IconID>{TIMES}\
                 <String><Key>Title</Key><Value>Synthetic entry {entry:05}</Value></String>\
                 <String><Key>UserName</Key><Value>user{entry:05}</Value></String>\
                 <String><Key>Password</Key><Value ProtectInMemory=\"True\">synthetic-pw-{entry:05}</Value></String>\
                 <String><Key>URL</Key><Value>https://example.test/{entry:05}</Value></String></Entry>",
                uuid(&format!("OvLargeEnt{entry:06}"))
            )?;
        }
        xml.push_str("</Group>");
    }
    xml.push_str("</Group></Root></KeePassFile>\n");
    Ok(xml)
}

fn large(work: &Path) -> Result<()> {
    // Keep the XML in a pipe so the CLI can receive the password over a separate stdin.
    let xml = large_xml()?;
    let pipe = work.join("large.xml");
    if !Command::new("mkfifo").arg(&pipe).status()?.success() {
        return Err("could not create the large fixture pipe".into());
    }
    let mut writer = Command::new("tee")
        .arg(&pipe)
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let mut input = writer.stdin.take().ok_or("missing fixture pipe input")?;
    let feed_xml = std::thread::spawn(move || input.write_all(xml.as_bytes()));
    let imported = import(&pipe, &work.join("large.kdbx"), PASSWORD);
    if imported.is_err() {
        let _ = writer.kill();
    }
    let status = writer.wait()?;
    let written = feed_xml.join().map_err(|_| "fixture pipe writer failed")?;
    imported?;
    written?;
    if !status.success() {
        return Err(format!("fixture pipe failed ({status})").into());
    }
    install(work, Path::new("tmp-vaults"), &["large.kdbx"])?;
    println!("Large synthetic vault written (5,000 entries): tmp-vaults/large.kdbx");
    Ok(())
}

fn report_samples() -> Result<()> {
    println!("Fixtures written to {VAULTS}:");
    let mut paths = fs::read_dir(VAULTS)?
        .map(|entry| entry.map(|item| item.path()))
        .collect::<io::Result<Vec<_>>>()?;
    paths.sort();
    for path in paths
        .iter()
        .filter(|path| path.extension().is_some_and(|ext| ext == "kdbx"))
    {
        let mut header = [0; 12];
        fs::File::open(path)?.read_exact(&mut header)?;
        let minor = u16::from_le_bytes([header[8], header[9]]);
        let major = u16::from_le_bytes([header[10], header[11]]);
        println!("  {}  format v{major:04x}.{minor:04x} (hex)", path.display());
    }
    Ok(())
}

fn generate(work: &Path, mode: Option<&str>) -> Result<()> {
    match mode {
        Some("--large") => large(work),
        Some("--demo") => {
            for sample in ["studio", "field-notes"] {
                import(&xml(sample), &work.join(format!("{sample}.kdbx")), "@dminpw")?;
            }
            install(work, Path::new(VAULTS), &["studio.kdbx", "field-notes.kdbx"])
        }
        Some("--corpus") => corpus(work),
        Some("--imports") => {
            let fixture = "onepassword-rich.1pux";
            let status = Command::new("python3")
                .args(["-I", "fixtures/imports/source/generate-1pux.py"])
                .arg(work.join(fixture))
                .status()?;
            if !status.success() {
                return Err(format!("1PUX generation failed ({status})").into());
            }
            install(work, Path::new("fixtures/imports"), &[fixture])
        }
        Some("--kdbx40") => {
            let fixture = "kdbx40-sample.kdbx";
            let vault = work.join(fixture);
            // KeePassXC rewrites this Argon2 vault as 4.0 when it adds the first entry.
            ov("new", &vault, &["OxideVault KDBX 4.0 Sample"], None)?;
            add(
                &vault,
                "KDBX 4.0 Login",
                "grace",
                "https://kdbx40.example.com",
                "kdbx40-secret",
            )?;
            install(work, Path::new(VAULTS), &[fixture])
        }
        None | Some("--rebuild-original") => {
            if mode.is_some() {
                original(work)?;
            }
            samples(work)?;
            report_samples()
        }
        Some(_) => {
            Err("usage: make-fixtures.rs [--rebuild-original|--kdbx40|--large|--corpus|--demo|--imports]".into())
        }
    }
}

// @see docs/specs/110-kdbx-storage/spec.md [FR-1]
// @see docs/specs/110-kdbx-storage/design.md [DES-OVR]
fn main() -> Result<()> {
    let mut args = env::args().skip(1);
    let mode = args.next();
    if args.next().is_some() {
        return Err("expected at most one fixture mode".into());
    }
    fs::create_dir_all("tmp-vaults")?;
    let temporary = Command::new("mktemp")
        .args(["-d", "tmp-vaults/.fixtures.XXXXXXXX"])
        .output()?;
    if !temporary.status.success() {
        return Err("could not create the fixture staging directory".into());
    }
    let work = PathBuf::from(std::str::from_utf8(&temporary.stdout)?.trim_end());
    let result = generate(&work, mode.as_deref());
    let cleanup = fs::remove_dir_all(work);
    result?;
    cleanup?;
    Ok(())
}
