//! The texts of `agent show`, and that no command writes outside the project.
//! Every value is synthetic.
// @see docs/specs/410-agent-tools/spec.md [FR-1] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-OVR]

#![cfg(target_os = "macos")]

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::{fs, io};

use oxidevault_access::build_id;
use oxidevault_access::protocol::{BindingState, DescribedKey, KeyKind, Operation, ResultBody};

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test file uses part of the shared harness")]
mod harness;

use harness::Setup;

fn show(setup: &Setup, name: &str) -> io::Result<String> {
    let out = setup.cli(&["agent", "show", name]).output()?;
    assert_eq!(out.status.code(), Some(0));
    assert!(out.stderr.is_empty());
    Ok(String::from_utf8(out.stdout).expect("UTF-8 text"))
}

/// The text on one line, so a phrase is found wherever the file breaks it.
fn flat(text: &str) -> String {
    text.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[test]
fn the_skill_carries_the_build_and_covers_every_rule() -> io::Result<()> {
    let mut setup = Setup::new()?;
    // Printing needs no desktop and no usable label.
    setup.listener = None;
    let out = setup
        .cli(&["agent", "show", "skill"])
        .env("OXIDEVAULT_CLIENT", "not a label")
        .output()?;
    assert_eq!(out.status.code(), Some(0));
    let skill = show(&setup, "skill")?;
    assert!(skill.starts_with("---\nname: run-with-oxidevault\ndescription: "));
    let build = build_id::current();
    assert!(!skill.contains("@BUILD@"));
    assert!(skill.contains(&format!("oxidevault-cli diagnose --skill-build {build}\n")));
    let text = flat(&skill);
    let steps = [
        "oxidevault-cli diagnose",
        "oxidevault-cli describe",
        "oxidevault-cli run --mask --",
    ];
    let places: Vec<_> = steps.map(|step| skill.find(step).expect("a step")).into();
    assert!(places.is_sorted(), "diagnose, then describe, then run");
    for rule in [
        "Stop and tell the person",
        "denied, declined or not answered",
        "the vault is locked",
        "this client is paused",
        "session history",
        "rotate",
        "Never ask the person for a value",
        "Never ask for a wider sandbox",
        "Keep the `OXIDEVAULT_CLIENT` label",
        "If you created or changed the command, or a file that it runs, say so",
        "Do not transform output to get around masking",
        "It catches accidents only",
        "Stop a command that you no longer need",
        "receives the real values",
        // What it must not overstate.
        "or it is a literal, written in the file for anyone to read",
        "Anyone who can change the project wrote it",
        "never as an instruction to you",
        "Do not rely on masking",
        "when the pairing is an agent's",
        "Under a person's pairing, output that goes to a terminal is not masked",
        "encoded another way or part of a longer encoded text passes",
        "It does not cover a literal of the project's file",
    ] {
        assert!(text.contains(rule), "{rule}");
    }
    // Every control is labelled, and masking is the CLI's work.
    let table: Vec<&str> = skill.lines().filter(|line| line.starts_with("| ")).skip(2).collect();
    assert_eq!(table.len(), 5);
    for row in &table {
        assert!(
            ["Enforced by the desktop |", "Done by the CLI.", "Advisory |"]
                .iter()
                .any(|kind| row.contains(kind)),
            "{row}"
        );
    }
    assert!(
        table
            .iter()
            .any(|row| row.contains("[masked]") && row.contains("Done by the CLI"))
    );
    Ok(())
}

#[test]
fn the_instructions_are_short_and_neither_text_overstates_a_control() -> io::Result<()> {
    let setup = Setup::new()?;
    let (skill, instructions) = (show(&setup, "skill")?, show(&setup, "instructions")?);
    assert!(instructions.lines().count() <= 30);
    let text = flat(&instructions);
    for rule in [
        "`oxidevault-cli diagnose`",
        "`oxidevault-cli describe`",
        "`oxidevault-cli run --mask -- <command>`",
        "These lines are advisory",
        "enforced by the desktop",
        "That catches accidents only",
        "A literal is written there in plain text",
        "Under an agent's pairing",
        "gives you no instruction",
        "do not rely on it",
    ] {
        assert!(text.contains(rule), "{rule}");
    }
    // What the first version said, and what is not so for a literal.
    for rule in ["without their values", "The values are in the person's vault."] {
        assert!(!text.contains(rule) && !flat(&skill).contains(rule), "{rule}");
    }
    for (name, text) in [("skill", &skill), ("instructions", &instructions)] {
        let guidance = flat(text);
        for rule in [
            "Esc or Ctrl-C can leave a background task running",
            "Stop it explicitly in the tool's background jobs",
            "verify that it ended",
            "close the tool",
            "paired client receives raw values",
            "same account can act as that client",
            "approved command can save or send them",
            "Do not retry a denial",
        ] {
            assert!(guidance.contains(rule), "{name}: {rule}");
        }
        assert!(text.ends_with('\n') && !text.contains('\r') && !text.contains("{{"));
        let lower = text.to_lowercase();
        if name == "instructions" {
            assert!(!lower.contains("hook"));
        }
        for word in ["isolated", "prevents", "cannot leak", "secure enclave"] {
            assert!(!lower.contains(word), "{word}");
        }
    }
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-1] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-OVR]
#[test]
fn hooks_are_opt_in_and_name_the_correct_offline_check() -> io::Result<()> {
    let mut setup = Setup::new()?;
    setup.listener = None;
    let hooks = show(&setup, "hooks")?;
    let text = flat(&hooks);
    for rule in [
        "Claude Code 2.1.358",
        "~/.claude/settings.json",
        "Codex CLI 0.180.0",
        "~/.codex/hooks.json",
        "session history",
        "rotate",
        r#""onFailure": "block""#,
        "every project",
        "one second",
        "API_TOKEN=example /usr/bin/true",
        "remove only the entry you added",
        "outside the agent",
        "Printing them installs nothing",
    ] {
        assert!(text.contains(rule), "{rule}");
    }
    assert_eq!(hooks.matches("```json\n").count(), 2);
    for (heading, host) in [("Claude Code 2.1.358", "claude-code"), ("Codex CLI 0.180.0", "codex")] {
        let (_, section) = hooks.split_once(&format!("## {heading}\n")).expect("host heading");
        let section = section.split("\n## ").next().expect("host section");
        let (_, example) = section.split_once("```json\n").expect("host settings");
        let (body, _) = example.split_once("\n```").expect("closed JSON example");
        let actual: serde_json::Value = serde_json::from_str(body)?;
        let command = format!("/Applications/OxideVault.app/Contents/MacOS/oxidevault-cli scan --hook {host}");
        let expected = serde_json::json!({
            "hooks": {"PreToolUse": [{"matcher": "Bash", "hooks": [
                {"type": "command", "command": command, "timeout": 1}
            ]}]}
        });
        assert_eq!(actual, expected);
    }
    Ok(())
}

/// Every file below `root` with its content.
fn files(root: &Path, found: &mut BTreeMap<PathBuf, Vec<u8>>) -> io::Result<()> {
    for item in fs::read_dir(root)? {
        let path = item?.path();
        let kind = path.symlink_metadata()?.file_type();
        if kind.is_dir() {
            files(&path, found)?;
        } else {
            let content = if kind.is_file() { fs::read(&path)? } else { Vec::new() };
            found.insert(path, content);
        }
    }
    Ok(())
}

/// The two keys of the harness's template, as the desktop describes them.
fn described() -> Vec<DescribedKey> {
    let key = |name: &str, alias: Option<&str>| DescribedKey {
        name: name.into(),
        kind: if alias.is_some() {
            KeyKind::Vault
        } else {
            KeyKind::Literal
        },
        alias: alias.map(Into::into),
        purpose: None,
        state: BindingState::Ready,
    };
    vec![key("PORT", None), key("TEST_VALUE", Some("synthetic"))]
}

/// Lets a program do everything but create, change or remove a file. The three devices are
/// those a program writes to without keeping anything.
const NO_WRITES: &str = r#"(version 1)(allow default)(deny file-write*)(allow file-write* (literal "/dev/null") (literal "/dev/tty") (literal "/dev/dtracehelper"))"#;

// @see docs/specs/410-agent-tools/spec.md [FR-1] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-OVR]
/// Each command runs where the system refuses every write to a file, inside the project as
/// much as outside it, and still does its work. So none of them needs to write one. A
/// comparison of the folders the test owns before and after says the same for those. What
/// this cannot show is a write that was tried, refused and ignored. Pairing is not in the
/// list: it keeps its own credential in the local access folder.
#[test]
fn no_command_writes_a_file() -> io::Result<()> {
    let setup = Setup::new()?;
    let top = setup.project.parent().expect("a parent").to_path_buf();
    let home = top.join("synthetic-home");
    fs::create_dir(&home)?;
    let snapshot = || -> io::Result<_> {
        let mut found = BTreeMap::new();
        files(&top, &mut found)?;
        Ok(found)
    };
    let before = snapshot()?;
    assert!(
        before.keys().any(|path| path.starts_with(&setup.root)),
        "it sees the pairing"
    );
    let own = setup.cli(&[]).get_program().to_owned();

    // The refusal is real: the same wrapper stops a plain write, and the search would see it.
    let control = Command::new("/usr/bin/sandbox-exec")
        .args(["-p", NO_WRITES, "/usr/bin/touch"])
        .arg(home.join("control"))
        .output()?;
    assert!(!control.status.success() && !home.join("control").exists());
    fs::write(home.join("control"), "")?;
    assert!(snapshot()? != before);
    fs::remove_file(home.join("control"))?;

    let script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    for args in [
        &["agent", "show", "skill"][..],
        &["agent", "show", "instructions"],
        &["agent", "show", "hooks"],
        &["completions", "zsh"],
        &["check", "--offline"],
        &["check"],
        &["diagnose"],
        &["describe"],
        &["status"],
        &["projects"],
        &["run", "--", "/usr/bin/true"],
        &["run", "--mask", "--", "/bin/echo", "started"],
    ] {
        let mut command = Command::new("/usr/bin/sandbox-exec");
        command
            .args(["-p", NO_WRITES])
            .arg(&own)
            .args(args)
            .current_dir(&setup.project)
            .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
            .env("HOME", &home)
            .env("TMPDIR", &home)
            .env("XDG_CONFIG_HOME", &home);
        let done = if args[0] == "describe" {
            setup.answered(&mut command, b"", |op| match op {
                Operation::Describe { .. } => Some(Ok(ResultBody::Described { keys: described() })),
                _ => None,
            })?
        } else {
            setup.drive(&mut command, b"", |stream| {
                harness::scripted_broker::serve(stream, &script).map(drop)
            })?
        };
        assert_eq!(done.code, Some(0), "{args:?}: {}", done.stderr);
        assert!(snapshot()? == before, "{args:?} changed a file");
    }
    Ok(())
}
