//! Exercise project checks through the public binary with disposable templates.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]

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
    // Aliases are listed with their keys, once for each declaration, in key order.
    assert_eq!(
        String::from_utf8(output.stdout).expect("UTF-8 result"),
        "\n  Template       valid\n  Environment    default  (.env.oxidevault)\n\n  Alias          Key            State\n  \
         ci_read        A              not checked\n  CI_READ        B              not checked\n  ci_read        C              \
         not checked\n\n  3 declared, not checked (offline).\n"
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
            format!(
                "oxidevault-cli: {message}\nNext: correct that line in .env.oxidevault. Each line is KEY=value or\n      KEY={{{{alias}}}}.\n"
            )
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

// @see docs/specs/400-cli-and-terminal/spec.md [FR-1] [FR-2] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-OVR]
#[cfg(unix)]
#[test]
fn template_must_be_a_regular_file_inside_the_project() {
    use std::os::unix::fs::symlink;
    use std::process::Stdio;
    use std::time::{Duration, Instant};

    let project = tempfile::tempdir().expect("temporary project");
    let outside = tempfile::NamedTempFile::new().expect("synthetic external file");
    fs::write(outside.path(), "SYNTHETIC_ALIAS={{outside}}").expect("valid external template");
    symlink(outside.path(), project.path().join(".env.oxidevault")).expect("linked template");
    assert!(
        Command::new("mkfifo")
            .arg(project.path().join(".env.oxidevault.test"))
            .status()
            .expect("create a named pipe")
            .success()
    );
    for args in [&["check", "--offline"][..], &["check", "--offline", "--env", "test"]] {
        let mut child = Command::new(env!("CARGO_BIN_EXE_oxidevault-cli"))
            .current_dir(project.path())
            .args(args)
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .expect("start check");
        let deadline = Instant::now() + Duration::from_secs(5);
        while child.try_wait().expect("poll check").is_none() {
            if Instant::now() > deadline {
                child.kill().expect("stop blocked reader");
                child.wait().expect("reap blocked reader");
                panic!("template reader blocked on a special file");
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let output = child.wait_with_output().expect("collect check");
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
        assert!(String::from_utf8_lossy(&output.stderr).contains("must be a regular project file"));
    }
}
