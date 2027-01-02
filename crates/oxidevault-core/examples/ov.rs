//! Headless driver for interop testing (`crates/oxidevault-core/tests/support/interop-roundtrip.sh`). Not a product CLI.
//!
//!   ov list <vault>
//!   ov edit <vault> <entry title> [--username U] [--url U] [--append-notes TEXT] [--new-password]
//!   ov create <vault> <group path or /> <title> [--username U]      (entry password: line 2)
//!   ov duplicate <vault> <title>
//!   ov move <vault> <title> <group path or />
//!   ov delete <vault> <title>
//!   ov restore <vault> <title>                                      (entry in the recycle bin)
//!   ov mkgroup <vault> <parent group path or /> <name>
//!   ov rename-group <vault> <group path> <new name>
//!   ov delete-group <vault> <group path>
//!   ov set-field <vault> <title> <name> [--protected]               (value: line 2)
//!   ov remove-field <vault> <title> <name>
//!   ov set-tags <vault> <title> <comma-separated tags>
//!   ov health-exclusion <vault> <title> <on|off>
//!   ov attach <vault> <title> <attachment name> <file>
//!   ov detach <vault> <title> <attachment name>
//!   ov totp <vault> <title> <unix time>                             (prints the code only)
//!   ov new <vault> <name>                                           (new KDBX 4 vault, must not exist)
//!   ov upgrade <vault>                                              (KDBX 3.x to 4, then save)
//!   ov rekey <vault> [--new-key-file K]                             (new credentials, then save; new password: line 2)
//!   ov import <vault> <export file>                                 (detects the format; warnings, then `imported N`)
//!   ov export-csv <vault> <out.csv>                                 (plaintext KeePassXC-style CSV; `exported N`)
//!   ov set <vault> [--name N] [--recycle-bin on|off] [--kdf K]      (vault settings, then save)
//!       K is `aes:<rounds>`, `argon2d:<iterations>:<memory KiB>:<threads>` or `argon2id:...`
//!
//! The master password is read from the first line of stdin. `--key-file <path>` may be given to
//! any command. Writes print `saved` after a successful save (`new` prints it after creating the
//! file). Secrets are never taken from argv or printed (the TOTP code of `totp` is the only exception).
//! @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
//! @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
#![allow(
    clippy::print_stdout,
    clippy::print_stderr,
    reason = "The interoperability CLI communicates through standard streams"
)]

use std::io::BufRead;
use std::path::{Path, PathBuf};
use std::process::ExitCode;

use oxidevault_core::{
    Command, Credentials, CustomField, EntryEdit, EntryId, GroupId, KdfSettings, LoginEdit, Outcome, Preservation,
    SearchScope, SecretString, Vault, VaultService, detect_format, read_export,
};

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

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
fn run(raw: &[String], lines: &mut impl Iterator<Item = std::io::Result<String>>) -> Result<(), String> {
    let mut args = raw.to_vec();
    let key_file = take_opt(&mut args, "--key-file")?.map(PathBuf::from);
    let (cmd, path) = match args.as_slice() {
        [cmd, path, ..] => (cmd.clone(), path.clone()),
        _ => return Err("usage: ov <command> <vault> ...".into()),
    };
    let master = read_line(lines);
    let creds = Credentials {
        password: (!master.is_empty()).then_some(master),
        key_file,
    };
    match cmd.as_str() {
        "new" => create_vault(&path, &args, creds),
        "list" | "edit" => legacy(&cmd, &path, &args, creds, lines),
        _ => service_command(&cmd, &path, args, creds, lines),
    }
}

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
/// `ov new <vault> <name>`: the vault file must not exist yet; the credentials come from stdin
/// line 1 and `--key-file`.
fn create_vault(path: &str, args: &[String], creds: Credentials) -> Result<(), String> {
    need(args, 3, "new <vault> <name> [--key-file K]")?;
    VaultService::create(Path::new(path), creds, &args[2]).map_err(|e| e.to_string())?;
    println!("saved");
    Ok(())
}

/// Removes `flag value` from `args` and returns the value.
fn take_opt(args: &mut Vec<String>, flag: &str) -> Result<Option<String>, String> {
    let Some(i) = args.iter().position(|a| a == flag) else {
        return Ok(None);
    };
    if i + 1 >= args.len() {
        return Err(format!("{flag} needs a value"));
    }
    let value = args.remove(i + 1);
    args.remove(i);
    Ok(Some(value))
}

/// Removes a bare `flag` from `args`; true if it was there.
fn take_flag(args: &mut Vec<String>, flag: &str) -> bool {
    match args.iter().position(|a| a == flag) {
        Some(i) => {
            args.remove(i);
            true
        }
        None => false,
    }
}

fn need(args: &[String], n: usize, usage: &str) -> Result<(), String> {
    if args.len() == n {
        Ok(())
    } else {
        Err(format!("usage: ov {usage}"))
    }
}

// ---- list and edit: direct Vault use, the original driver commands ----

fn legacy(
    cmd: &str,
    path: &str,
    args: &[String],
    creds: Credentials,
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
) -> Result<(), String> {
    let mut vault = Vault::unlock_with(path, creds).map_err(|e| e.to_string())?;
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
        _ => edit_login(&mut vault, args, lines),
    }
}

// @see docs/specs/120-entries/spec.md [FR-1]
// @see docs/specs/120-entries/design.md [DES-OVR]
fn edit_login(
    vault: &mut Vault,
    args: &[String],
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
) -> Result<(), String> {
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
                edit.notes = if edit.notes.is_empty() {
                    more.clone()
                } else {
                    format!("{}\n{more}", edit.notes)
                };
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

// ---- write and read commands through the command interface (VaultService::execute) ----

// @see docs/specs/100-vault-lifecycle/spec.md [FR-1]
// @see docs/specs/100-vault-lifecycle/design.md [DES-OVR]
fn service_command(
    cmd: &str,
    path: &str,
    mut args: Vec<String>,
    creds: Credentials,
    lines: &mut impl Iterator<Item = std::io::Result<String>>,
) -> Result<(), String> {
    let mut svc = VaultService::unlock(Path::new(path), creds).map_err(|e| e.to_string())?;
    match cmd {
        "health-exclusion" => {
            need(&args, 4, "health-exclusion <vault> <title> <on|off>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let excluded = match args[3].as_str() {
                "on" => true,
                "off" => false,
                _ => return Err("choose on or off".into()),
            };
            let changed = edit_entry(&mut svc, id, |edit| {
                edit.exclude_from_health = excluded;
                Ok(())
            })?;
            finish(&mut svc, changed)
        }
        "create" => {
            let username = take_opt(&mut args, "--username")?.unwrap_or_default();
            need(&args, 4, "create <vault> <group path or /> <title> [--username U]")?;
            let group = group_id(&mut svc, &args[2])?;
            let password = read_line(lines);
            let edit = EntryEdit {
                title: args[3].clone(),
                username,
                password,
                ..EntryEdit::default()
            };
            let ch = write(&mut svc, Command::CreateEntry { group, edit })?;
            finish(&mut svc, ch)
        }
        "duplicate" => {
            need(&args, 3, "duplicate <vault> <title>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let ch = write(&mut svc, Command::DuplicateEntry(id))?;
            finish(&mut svc, ch)
        }
        "move" => {
            need(&args, 4, "move <vault> <title> <group path or />")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let to = group_id(&mut svc, &args[3])?;
            let ch = write(&mut svc, Command::MoveEntry { id, to })?;
            finish(&mut svc, ch)
        }
        "delete" => {
            need(&args, 3, "delete <vault> <title>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let ch = write(&mut svc, Command::DeleteEntry(id))?;
            finish(&mut svc, ch)
        }
        "restore" => {
            need(&args, 3, "restore <vault> <title>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::RecycleBin)?;
            let ch = write(&mut svc, Command::RestoreEntry(id))?;
            finish(&mut svc, ch)
        }
        "mkgroup" => {
            need(&args, 4, "mkgroup <vault> <parent group path or /> <name>")?;
            let parent = group_id(&mut svc, &args[2])?;
            let name = args[3].clone();
            let ch = write(&mut svc, Command::CreateGroup { parent, name })?;
            finish(&mut svc, ch)
        }
        "rename-group" => {
            need(&args, 4, "rename-group <vault> <group path> <new name>")?;
            let id = group_id(&mut svc, &args[2])?;
            let name = args[3].clone();
            let ch = write(&mut svc, Command::RenameGroup { id, name })?;
            finish(&mut svc, ch)
        }
        "delete-group" => {
            need(&args, 3, "delete-group <vault> <group path>")?;
            let id = group_id(&mut svc, &args[2])?;
            let ch = write(&mut svc, Command::DeleteGroup(id))?;
            finish(&mut svc, ch)
        }
        "set-field" => {
            let protected = take_flag(&mut args, "--protected");
            need(&args, 4, "set-field <vault> <title> <name> [--protected]")?;
            let value = read_line(lines);
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let name = args[3].clone();
            let ch = edit_entry(&mut svc, id, |e| {
                let field = CustomField {
                    name: name.clone(),
                    value: value.clone(),
                    protected,
                };
                match e.custom_fields.iter_mut().find(|f| f.name == name) {
                    Some(existing) => *existing = field,
                    None => e.custom_fields.push(field),
                }
                Ok(())
            })?;
            finish(&mut svc, ch)
        }
        "remove-field" => {
            need(&args, 4, "remove-field <vault> <title> <name>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let name = args[3].clone();
            let ch = edit_entry(&mut svc, id, |e| {
                let before = e.custom_fields.len();
                e.custom_fields.retain(|f| f.name != name);
                if e.custom_fields.len() == before {
                    return Err(format!("no custom field named {name}"));
                }
                Ok(())
            })?;
            finish(&mut svc, ch)
        }
        "set-tags" => {
            need(&args, 4, "set-tags <vault> <title> <comma-separated tags>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let tags: Vec<String> = args[3]
                .split(',')
                .map(str::trim)
                .filter(|t| !t.is_empty())
                .map(String::from)
                .collect();
            let ch = edit_entry(&mut svc, id, |e| {
                e.tags = tags;
                Ok(())
            })?;
            finish(&mut svc, ch)
        }
        "attach" => {
            need(&args, 5, "attach <vault> <title> <attachment name> <file>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let data = std::fs::read(&args[4]).map_err(|e| format!("cannot read {}: {e}", args[4]))?;
            let name = args[3].clone();
            let ch = write(&mut svc, Command::AddAttachment { id, name, data })?;
            finish(&mut svc, ch)
        }
        "detach" => {
            need(&args, 4, "detach <vault> <title> <attachment name>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let name = args[3].clone();
            let ch = write(&mut svc, Command::RemoveAttachment { id, name })?;
            finish(&mut svc, ch)
        }
        "upgrade" => {
            need(&args, 2, "upgrade <vault>")?;
            svc.upgrade_format().map_err(|e| e.to_string())?;
            finish(&mut svc, true)
        }
        "rekey" => {
            let new_key_file = take_opt(&mut args, "--new-key-file")?.map(PathBuf::from);
            need(
                &args,
                2,
                "rekey <vault> [--key-file K] [--new-key-file K] (new password: line 2)",
            )?;
            let new_password = read_line(lines);
            let new = Credentials {
                password: (!new_password.is_empty()).then_some(new_password),
                key_file: new_key_file,
            };
            svc.change_credentials(new).map_err(|e| e.to_string())?;
            finish(&mut svc, true)
        }
        "totp" => {
            need(&args, 4, "totp <vault> <title> <unix time>")?;
            let id = entry_id(&mut svc, &args[2], SearchScope::All)?;
            let at_unix: u64 = args[3].parse().map_err(|_| "unix time must be a number".to_string())?;
            match exec(&mut svc, Command::Totp { id, at_unix })? {
                Outcome::Totp(code) => {
                    println!("{}", code.code);
                    Ok(())
                }
                _ => Err(unexpected()),
            }
        }
        "import" => {
            need(&args, 3, "import <vault> <export file>")?;
            import(&mut svc, &args[2])
        }
        "export-csv" => {
            need(&args, 3, "export-csv <vault> <out.csv>")?;
            let written = svc.export_csv(Path::new(&args[2])).map_err(|e| e.to_string())?;
            println!("exported {written}");
            Ok(())
        }
        "set" => {
            let name = take_opt(&mut args, "--name")?;
            let recycle = take_opt(&mut args, "--recycle-bin")?;
            let kdf = take_opt(&mut args, "--kdf")?;
            need(&args, 2, "set <vault> [--name N] [--recycle-bin on|off] [--kdf K]")?;
            if name.is_none() && recycle.is_none() && kdf.is_none() {
                return Err("set needs --name, --recycle-bin or --kdf".into());
            }
            let mut settings = svc.settings();
            if let Some(name) = name {
                settings.name = name;
            }
            if let Some(on_off) = recycle {
                settings.recycle_bin_enabled = match on_off.as_str() {
                    "on" => true,
                    "off" => false,
                    _ => return Err("--recycle-bin takes on or off".into()),
                };
            }
            if let Some(kdf) = kdf {
                settings.kdf = parse_kdf(&kdf)?;
            }
            let changed = svc.set_settings(&settings).map_err(|e| e.to_string())?;
            finish(&mut svc, changed)
        }
        other => Err(format!("unknown command {other}")),
    }
}

/// Parses `aes:<rounds>` or `argon2d|argon2id:<iterations>:<memory KiB>:<threads>`.
fn parse_kdf(text: &str) -> Result<KdfSettings, String> {
    let bad = || "--kdf takes aes:<rounds> or argon2d|argon2id:<iterations>:<memory KiB>:<threads>".to_string();
    let parts: Vec<&str> = text.split(':').collect();
    let num = |s: &str| s.parse::<u64>().map_err(|_| bad());
    match parts.as_slice() {
        ["aes", rounds] => Ok(KdfSettings::AesKdf { rounds: num(rounds)? }),
        [kind @ ("argon2d" | "argon2id"), iterations, memory, threads] => {
            let iterations = num(iterations)?;
            let memory_kib = num(memory)?;
            let parallelism = u32::try_from(num(threads)?).map_err(|_| bad())?;
            Ok(if *kind == "argon2d" {
                KdfSettings::Argon2d {
                    iterations,
                    memory_kib,
                    parallelism,
                }
            } else {
                KdfSettings::Argon2id {
                    iterations,
                    memory_kib,
                    parallelism,
                }
            })
        }
        _ => Err(bad()),
    }
}

/// Imports an export file into the root group, saves, then prints each warning and the count.
fn import(svc: &mut VaultService, file: &str) -> Result<(), String> {
    let format = detect_format(Path::new(file)).map_err(|e| e.to_string())?;
    let plan = read_export(Path::new(file), format, None).map_err(|e| e.to_string())?;
    let root = group_id(svc, "/")?;
    let imported = svc.import(&plan, root).map_err(|e| e.to_string())?;
    exec(svc, Command::Save)?;
    for warning in &plan.warnings {
        println!("warning: {warning}");
    }
    println!("imported {imported}");
    Ok(())
}

fn unexpected() -> String {
    "unexpected outcome".into()
}

fn exec(svc: &mut VaultService, command: Command) -> Result<Outcome, String> {
    svc.execute(command).map_err(|e| e.to_string())
}

/// Runs a write command. `true` if something changed (or was created).
fn write(svc: &mut VaultService, command: Command) -> Result<bool, String> {
    match exec(svc, command)? {
        Outcome::Changed(changed) => Ok(changed),
        Outcome::Created(_) | Outcome::GroupCreated(_) => Ok(true),
        _ => Err(unexpected()),
    }
}

/// Saves after a change, or reports that nothing changed.
fn finish(svc: &mut VaultService, changed: bool) -> Result<(), String> {
    if !changed {
        println!("no changes");
        return Ok(());
    }
    exec(svc, Command::Save)?;
    println!("saved");
    Ok(())
}

/// Applies `change` to the entry's full editable data and saves it through `UpdateEntry`.
fn edit_entry(
    svc: &mut VaultService,
    id: EntryId,
    change: impl FnOnce(&mut EntryEdit) -> Result<(), String>,
) -> Result<bool, String> {
    let Outcome::Entry(detail) = exec(svc, Command::Entry(id))? else {
        return Err(unexpected());
    };
    let mut edit = EntryEdit::from(&*detail);
    change(&mut edit)?;
    write(svc, Command::UpdateEntry { id, edit })
}

fn entry_id(svc: &mut VaultService, title: &str, scope: SearchScope) -> Result<EntryId, String> {
    let Outcome::Entries(list) = exec(
        svc,
        Command::List {
            scope,
            query: String::new(),
        },
    )?
    else {
        return Err(unexpected());
    };
    let mut hits = list.iter().filter(|e| e.title == title);
    let Some(hit) = hits.next() else {
        return Err(format!("entry not found: {title}"));
    };
    if hits.next().is_some() {
        return Err(format!("more than one entry titled {title}"));
    }
    Ok(hit.id)
}

/// Finds a group by its path below the root (`/` or empty is the root).
fn group_id(svc: &mut VaultService, path: &str) -> Result<GroupId, String> {
    let Outcome::Tree(root) = exec(svc, Command::Tree)? else {
        return Err(unexpected());
    };
    let mut node = &root;
    for name in path.split('/').filter(|s| !s.is_empty()) {
        node = node
            .children
            .iter()
            .find(|c| c.name == name)
            .ok_or_else(|| format!("group not found: {path}"))?;
    }
    Ok(node.id)
}
