//! Headless driver for interop testing (`scripts/interop-roundtrip.sh`). Not a product CLI.
//!
//!   ov list <vault>
//!   ov edit <vault> <entry title> [--username U] [--url U] [--append-notes TEXT] [--new-password]
//!
//! The master password is read from the first line of stdin; with `--new-password` the new
//! entry password is read from the second line. Secrets are never taken from argv or printed.
#![allow(clippy::print_stdout)]

use std::io::BufRead;
use std::process::ExitCode;

use oxidevault_core::{LoginEdit, Preservation, SecretString, Vault};

fn read_line(lines: &mut impl Iterator<Item = std::io::Result<String>>) -> SecretString {
    SecretString::new(lines.next().and_then(Result::ok).unwrap_or_default())
}

fn main() -> ExitCode {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let stdin = std::io::stdin();
    let mut lines = stdin.lock().lines();
    match run(&args, &mut lines) {
        Ok(()) => ExitCode::SUCCESS,
        Err(msg) => {
            eprintln!("error: {msg}");
            ExitCode::FAILURE
        }
    }
}

fn run(args: &[String], lines: &mut impl Iterator<Item = std::io::Result<String>>) -> Result<(), String> {
    let (cmd, path) = match args {
        [cmd, path, ..] => (cmd.as_str(), path),
        _ => return Err("usage: ov list|edit <vault> ...".into()),
    };
    let master = read_line(lines);
    let mut vault = Vault::unlock(path, master).map_err(|e| e.to_string())?;
    match vault.preservation() {
        Preservation::Writable { added } => println!("writable (writer adds {} default elements)", added.len()),
        Preservation::ReadOnly { issues } => {
            println!("read-only:");
            for i in issues {
                println!("  {i}");
            }
        }
    }

    match cmd {
        "list" => {
            for e in vault.entries() {
                println!("{}\t{}\t{}", e.group_path.join("/"), e.title, e.username);
            }
            Ok(())
        }
        "edit" => {
            let title = args.get(2).ok_or("missing entry title")?;
            let id = vault
                .entries()
                .into_iter()
                .find(|e| &e.title == title)
                .ok_or("entry not found")?
                .id;
            let d = vault.entry(id).ok_or("entry not found")?;
            let mut edit = LoginEdit {
                title: d.summary.title.clone(),
                username: d.summary.username.clone(),
                password: d.password.clone(),
                url: d.summary.url.clone(),
                notes: d.notes.clone(),
            };
            let mut rest = args[3..].iter();
            while let Some(flag) = rest.next() {
                match flag.as_str() {
                    "--username" => edit.username = rest.next().ok_or("--username needs a value")?.clone(),
                    "--url" => edit.url = rest.next().ok_or("--url needs a value")?.clone(),
                    "--append-notes" => {
                        let more = rest.next().ok_or("--append-notes needs a value")?;
                        edit.notes = if edit.notes.is_empty() { more.clone() } else { format!("{}\n{more}", edit.notes) };
                    }
                    "--new-password" => edit.password = read_line(lines),
                    other => return Err(format!("unknown flag {other}")),
                }
            }
            let changed = vault.update_login(id, &edit).map_err(|e| e.to_string())?;
            if !changed {
                println!("no changes");
                return Ok(());
            }
            vault.save().map_err(|e| e.to_string())?;
            println!("saved");
            Ok(())
        }
        other => Err(format!("unknown command {other}")),
    }
}
