//! Exercise both offline hook entry points with synthetic input and isolated settings.
// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
use std::fs;
use std::io::{self, Write as _};
use std::process::{Command, Stdio};

use serde_json::json;

const HOSTS: [&str; 2] = ["claude-code", "codex"];
const REFUSAL: &[u8] = b"OxideVault refused this command. Use oxidevault-cli run with bound values. The original input may be in session history. Rotate any exposed credential.\n";
const EVENT_LIMIT: usize = 1024 * 1024;

fn check(args: &[&str], input: &[u8], clean: bool) -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("USERPROFILE", dir.path())
        .env("OXIDEVAULT_ACCESS_DIR", dir.path().join("profile"))
        .env("OXIDEVAULT_CLIENT", "invalid label")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().expect("piped stdin").write_all(input);
    let output = child.wait_with_output()?;
    assert_eq!(output.status.code(), Some(if clean { 0 } else { 2 }));
    assert!(output.stdout.is_empty(), "unexpected hook stdout");
    let expected = if clean { &[][..] } else { REFUSAL };
    assert!(output.stderr == expected, "unexpected hook diagnostic");
    assert!(fs::read_dir(dir.path())?.next().is_none(), "hook wrote a file");
    // Invalid flags may be rejected before the parent finishes writing.
    if clean || !matches!(&sent, Err(e) if e.kind() == io::ErrorKind::BrokenPipe) {
        sent?;
    }
    Ok(())
}

fn event(command: &str) -> Vec<u8> {
    serde_json::to_vec(&json!({
        "hook_event_name": "PreToolUse",
        "tool_name": "Bash",
        "tool_input": {"command":command}
    }))
    .expect("synthetic event")
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
#[test]
fn both_hosts_use_the_same_offline_guard_without_echo_or_execution() -> io::Result<()> {
    for host in HOSTS {
        let args = ["scan", "--hook", host];
        check(&args, &event("git status"), true)?;
        check(&args, &event("/usr/bin/true"), true)?;
        check(&args, &event("API_TOKEN=example /usr/bin/true"), false)?;
        check(&args, &event("demo --password $PASSWORD"), true)?;
        check(&args, &event("touch SyntheticCanary"), true)?;
        check(&args, &event("demo --password=FlagCanary"), false)?;
        check(&args, &event("demo --password 'QuoteCanary"), false)?;
        check(&args, &event("git status\necho SyntheticCanary"), false)?;
        check(&args, &event(""), false)?;
    }
    let extra = br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","session_id":"IdCanary",
        "tool_input":{"description":"DescriptionCanary","command":"printf \u004fK"}} "#;
    check(&["scan", "--hook", "claude-code"], extra, true)?;
    check(&["scan", "--hook=codex"], extra, true)
}

#[test]
fn malformed_or_ambiguous_input_is_always_refused() -> io::Result<()> {
    let clean = event("git status");
    let repeated = [clean.as_slice(), clean.as_slice()].concat();
    let inputs: &[&[u8]] = &[
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"pwd"},"meta":"\q"}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"pwd\u0000"}}"#,
        br#"{"hook_event_name":"PreToolUse","hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"pwd"}}"#,
        b"", b"{}", b"null", b"\xff", &clean[..clean.len() - 1], &repeated,
        br#"{"hook_event_name":"PostToolUse","tool_name":"Bash","tool_input":{"command":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_input":{"command":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_input":{"command":"pwd"}}"#,
        br#"{"tool_name":"Bash","tool_input":{"command":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":["pwd"]}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":null}}"#,
        br#"["PreToolUse","Bash",{"command":"pwd"}]"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":["pwd"]}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Read","tool_name":"Bash","tool_input":{"command":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"pwd","\u0063ommand":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{},"tool_input":{"command":"pwd"}}"#,
        br#"{"hook_event_name":"PreToolUse","tool_name":"Bash","tool_input":{"command":"demo --password\u003dCanary"}}"#,
    ];
    for host in HOSTS {
        for input in inputs {
            check(&["scan", "--hook", host], input, false)?;
        }
    }
    Ok(())
}

#[test]
fn invalid_hook_options_never_print_usage_or_input() -> io::Result<()> {
    for args in [
        &["scan", "--hook"][..],
        &["scan", "--hook", "UnknownCanary"],
        &["scan", "--hook=UnknownCanary"],
        &["scan", "--hook", "codex", "--json"],
        &["scan", "--command", "--hook", "claude-code"],
        &["scan", "--help", "--hook", "codex"],
        &["scan", "--hook", "codex", "--hook", "codex"],
    ] {
        check(args, &event("pwd"), false)?;
    }
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
#[test]
fn command_and_envelope_have_independent_byte_limits() -> io::Result<()> {
    let mut input = event("pwd");
    input.resize(EVENT_LIMIT, b' ');
    let command = "a".repeat(64 * 1024);
    for host in HOSTS {
        let args = ["scan", "--hook", host];
        check(&args, &input, true)?;
        input.push(b' ');
        check(&args, &input, false)?;
        input.pop();
        check(&args, &event(&command), true)?;
        check(&args, &event(&format!("{command}a")), false)?;
    }
    Ok(())
}
