//! Offline checks of one proposed command. All markers and command arguments are synthetic.
// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]

use std::fs;
use std::io::{self, Write as _};
use std::process::{Command, Stdio};

use serde_json::{Value, json};

const SCAN: &[&str] = &["scan", "--command"];
const JSON: &[&str] = &["scan", "--command", "--json"];

fn cli(args: &[&str], input: &[u8], code: i32) -> io::Result<String> {
    let dir = tempfile::tempdir()?;
    let mut child = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
        .current_dir(dir.path())
        .env_clear()
        .env("HOME", dir.path())
        .env("OXIDEVAULT_ACCESS_DIR", dir.path().join("profile"))
        .env("OXIDEVAULT_CLIENT", "invalid label")
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let sent = child.stdin.take().expect("piped stdin").write_all(input);
    let result = child.wait_with_output()?;
    for stream in [&result.stdout, &result.stderr] {
        let text = String::from_utf8_lossy(stream);
        assert!(!text.contains("Canary") && !text.contains("ghp_"), "input in output");
    }
    assert!(fs::read_dir(dir.path())?.next().is_none(), "unexpected file");
    assert_eq!(result.status.code(), Some(code));
    sent?;
    if args == JSON {
        assert!(result.stderr.is_empty());
    }
    String::from_utf8(result.stdout).map_err(io::Error::other)
}

fn document(input: &[u8], code: i32) -> io::Result<Value> {
    Ok(serde_json::from_str(&cli(JSON, input, code)?)?)
}

fn clean(input: &[u8]) -> io::Result<()> {
    assert_eq!(document(input, 0)?, json!({"status": "clean"}));
    assert!(!cli(SCAN, input, 0)?.trim().is_empty());
    Ok(())
}

fn uncheckable(input: &[u8]) -> io::Result<()> {
    let result = document(input, 6)?;
    let next = result["next_step"].as_str().expect("next step");
    assert!(!next.trim().is_empty());
    assert_eq!(result, json!({"status": "uncheckable", "next_step": next}));
    assert!(!cli(SCAN, input, 6)?.trim().is_empty());
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
#[test]
fn findings_name_the_argument_without_repeating_it() -> io::Result<()> {
    for (input, kind, argument) in [
        (
            "curl -H 'Authorization: Bearer HeaderCanary'",
            "authorization_header",
            3,
        ),
        ("fetch https://demo:UrlCanary@example.invalid/", "url_password", 2),
        ("API_TOKEN=AssignmentCanary demo", "secret_assignment", 1),
        ("demo --password=FlagCanary", "password_flag", 2),
        ("demo --password '$PASSWORD'", "password_flag", 3),
        ("demo --password \\$PASSWORD", "password_flag", 3),
        ("redis-cli AUTH $USER SyntheticCanary", "password_flag", 4),
        ("redis-cli AUTH SyntheticCanary", "password_flag", 3),
        ("demo --password SplitCanary", "password_flag", 3),
        ("demo ghp_TokenCanary0123456789012345678901234", "token", 2),
        ("oxidevault-cli git-credential get", "git_helper", 1),
        ("MODE=test /bin/oxidevault-cli git-credential get", "git_helper", 2),
        ("curl -u user:BasicCanary", "password_flag", 3),
        ("demo --pass'word' SplitCanary", "password_flag", 3),
        ("demo --password='Space Canary'", "password_flag", 2),
        ("demo '' --token=CountCanary", "password_flag", 3),
    ] {
        let result = document(input.as_bytes(), 6)?;
        let next = result["next_step"].as_str().expect("next step");
        assert!(next.contains("run"), "{kind}");
        assert_eq!(
            result,
            json!({
                "status": "finding", "kind": kind, "argument": argument, "next_step": next
            })
        );
        let human = cli(SCAN, input.as_bytes(), 6)?;
        assert!(human.contains("run") && human.contains(&argument.to_string()), "{kind}");
    }
    Ok(())
}

#[test]
fn benign_lookalikes_and_commands_using_the_environment_pass() -> io::Result<()> {
    for input in [
        "curl -H 'Accept: text/plain'",
        "fetch https://demo@example.invalid/",
        "TOKEN_COUNT=3 MONKEY=NameCanary demo",
        "demo --password-policy strict",
        "demo token-count",
        "git status",
        "echo oxidevault-cli git-credential get",
        "demo --password \"$PASSWORD\"",
        "demo --token $TOKEN",
        "API_TOKEN=$TOKEN demo",
        "curl -H \"Authorization: Bearer $TOKEN\"",
        "demo --password \"${PASSWORD}\"",
        "redis-cli AUTH demo $PASSWORD",
        "redis-cli AUTH $PASSWORD",
        "printf '%s' 'non-secret; value'",
        "printf '%s' escaped\\ space",
        "oxidevault-cli run -- demo --use-environment",
        "oxidevault-cli run -- git status",
    ] {
        clean(input.as_bytes())?;
    }
    Ok(())
}

#[test]
fn one_bounded_utf8_line_including_the_optional_newline() -> io::Result<()> {
    let mut line = b"demo LimitCanary".to_vec();
    line.resize(65535, b'x');
    line.push(b'\n');
    clean(&line)?;
    line.insert(5, b'x');
    uncheckable(&line)?;
    assert_eq!(line.pop(), Some(b'\n'));
    clean(&line)?;
    for input in [
        b"".as_slice(),
        b" \t\n",
        b"demo 'QuoteCanary",
        b"demo UtfCanary\xff",
        b"demo\nExtraCanary\n",
        b"demo DanglingCanary\\",
        b"'' EmptyProgramCanary",
        b"demo ${UNFINISHED",
        b"demo ${BAD:-fallback}",
        b"demo NullCanary\0",
    ] {
        uncheckable(input)?;
    }
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-COMMAND]
#[test]
fn input_never_runs_or_expands() -> io::Result<()> {
    clean(b"/usr/bin/touch FileCanary")?;
    uncheckable(b"echo $(/usr/bin/touch ExpansionCanary)")?;
    Ok(())
}

#[test]
fn help_and_usage_do_not_need_a_pairing() -> io::Result<()> {
    let help = cli(&["scan", "--help"], b"", 0)?;
    assert!(help.contains("--command") && help.contains("--json"));
    for expected in [
        "oxidevault-cli scan --hook HOST",
        "claude-code",
        "codex",
        "exit 2",
        "session history",
    ] {
        assert!(help.contains(expected), "missing {expected}");
    }
    cli(&["scan", "--command", "--Canary"], b"", 2)?;
    cli(&["scan", "--command", "--home"], b"", 2)?;
    cli(&["scan", "--command", "ArgumentCanary"], b"", 2)?;
    Ok(())
}
