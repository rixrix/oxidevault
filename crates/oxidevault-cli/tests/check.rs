//! Exercise project checks through the public binary with disposable templates.

use std::fs;
use std::process::{Command, Output};

fn check(contents: Option<&[u8]>, flags: &[&str]) -> Output {
    let project = tempfile::tempdir().expect("temporary project directory");
    if let Some(contents) = contents {
        fs::write(project.path().join(".env.oxidevault"), contents).expect("write template fixture");
    }
    Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
        .current_dir(project.path())
        .args(flags)
        .output()
        .expect("run the built CLI")
}

#[test]
fn offline_lists_case_sensitive_aliases_without_values() {
    let fixture = b"# local project\r\nPORT=8080\r\nA={{ci_read}}\r\nB={{CI_READ}}\r\nC={{ci_read}}\r\nEMPTY=\r\nHASH= #one=two \r\n";
    let output = check(Some(fixture), &["check", "--offline"]);
    assert!(output.status.success());
    assert_eq!(
        output.stdout,
        b"syntax: valid\nbindings: unchecked (offline)\nrequired: CI_READ, ci_read\n"
    );
    assert!(output.stderr.is_empty());
}

#[test]
fn invalid_input_is_bounded_and_redacted() {
    for (input, message) in [
        ("KEY=first\nKEY=SYNTHETIC_SECRET", "line 2, key KEY: duplicate key"),
        ("bad-name=SYNTHETIC_SECRET", "line 1: invalid environment key"),
        (
            "KEY=prefix{{SYNTHETIC_SECRET}}",
            "line 1, key KEY: expected a whole-value alias",
        ),
        (
            "KEY={{SYNTHETIC_SECRET}",
            "line 1, key KEY: expected a whole-value alias",
        ),
        ("KEY=\0SYNTHETIC_SECRET", "line 1: unexpected control character"),
    ] {
        let output = check(Some(input.as_bytes()), &["check", "--offline"]);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert_eq!(
            String::from_utf8(output.stderr).expect("UTF-8 diagnostics"),
            format!("oxidevault-cli: {message}\n")
        );
    }
    for contents in [
        vec![b'x'; 65_537],
        vec![255],
        (0..129)
            .map(|i| format!("KEY_{i}=v\n"))
            .collect::<String>()
            .into_bytes(),
    ] {
        assert_eq!(check(Some(&contents), &["check", "--offline"]).status.code(), Some(2));
    }
    let mut limit = vec![b'#'; 65_536];
    assert!(check(Some(&limit), &["check", "--offline"]).status.success());
    limit.push(b'#');
    assert!(!check(Some(&limit), &["check", "--offline"]).status.success());
}

#[test]
fn missing_template_and_unknown_options_are_errors() {
    assert_eq!(check(None, &["check", "--offline"]).status.code(), Some(2));
    assert_eq!(check(Some(b"X=1"), &["check", "--other"]).status.code(), Some(2));
}
