//! Exercise the CLI with a disposable project and a scripted desktop.
// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]

#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test binary uses a part of the shared harness")]
mod harness;

use std::fs;
use std::io;
use std::os::unix::fs::symlink;
use std::os::unix::net::UnixListener;
use std::process::Command;

use oxidevault_access::protocol::{Code, Operation, ResultBody, SkipReason, SkippedFile};
use serde_json::{Value, json};

use harness::{MARKER, Setup, refusal};

fn exact(setup: &Setup) -> Command {
    let mut cmd = setup.cli(&["scan", "--exact"]);
    cmd.env_remove("OXIDEVAULT_CLIENT").env("HOME", &setup.root);
    cmd
}

#[test]
fn scan_exact_sends_only_working_paths_and_returns_the_same_receipt() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::create_dir(setup.project.join(".git"))?;
    fs::write(setup.project.join(".git/index"), b"invalid index")?;
    fs::create_dir(setup.project.join(".codex"))?;
    fs::write(setup.root.join(".mcp.json"), MARKER)?;
    symlink(&setup.root, setup.project.join("linked"))?;
    let _socket = UnixListener::bind(setup.project.join("socket"))?;
    let relative = format!(".codex/{MARKER}");
    let file = setup.project.join(&relative);
    let absent = "x".repeat(MARKER.len());
    for json in [false, true] {
        let mut baseline = None;
        for halves in [
            [absent.as_str(), absent.as_str()],
            [MARKER, &absent],
            [&absent, MARKER],
            [MARKER, MARKER],
        ] {
            fs::write(&file, halves.concat())?;
            let mut cmd = exact(&setup);
            cmd.args(["--env", "test"]);
            if json {
                cmd.arg("--json");
            }
            let mut calls = 0;
            let done = setup.answered(&mut cmd, b"", |operation| {
                calls += 1;
                let Operation::ScanExact {
                    project,
                    environment,
                    paths,
                } = operation
                else {
                    panic!("unexpected operation")
                };
                assert_eq!(project, setup.project.to_str().unwrap());
                assert_eq!(environment.as_deref(), Some("test"));
                assert_eq!(paths, &[relative.as_str(), ".env.oxidevault"]);
                Some(Ok(ResultBody::Scanned {
                    examined: 2,
                    skipped: vec![],
                    not_compared: false,
                }))
            })?;
            assert_eq!(calls, 1);
            assert_eq!(done.code, Some(0));
            done.assert_no_value();
            if json {
                assert_eq!(
                    serde_json::from_str::<Value>(&done.stdout)?,
                    json!({
                        "examined":2, "skipped":0, "not_compared":false, "excluded":2
                    })
                );
            } else {
                assert!(done.stdout.contains("desktop") && done.stdout.contains("2 excluded"));
            }
            let output = (done.code, done.stdout, done.stderr);
            assert_eq!(baseline.get_or_insert_with(|| output.clone()), &output);
        }
    }
    Ok(())
}

fn rejected_before_connect(setup: &Setup, args: &[&str]) -> io::Result<()> {
    let mut connected = false;
    let done = setup.drive(exact(setup).args(args), b"", |_| {
        connected = true;
        Ok(())
    })?;
    assert!(!connected);
    assert!(done.stdout.is_empty());
    assert_eq!(done.code, Some(2));
    done.assert_no_value();
    Ok(())
}

#[test]
fn scan_exact_rejects_empty_invalid_and_incompatible_selections_before_connecting() -> io::Result<()> {
    let setup = Setup::new()?;
    for args in [&["--command"][..], &["--home"], &["--env", MARKER], &["--exact"]] {
        rejected_before_connect(&setup, args)?;
    }
    for mode in [&[][..], &["--home"], &["--command"]] {
        let result = setup
            .cli(&["scan", "--env", "test"])
            .env("HOME", &setup.root)
            .env_remove("OXIDEVAULT_CLIENT")
            .args(mode)
            .output()?;
        assert_eq!(result.status.code(), Some(2));
        assert!(result.stdout.is_empty());
    }
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    rejected_before_connect(&setup, &[])?;
    fs::write(setup.project.join(format!("{MARKER}\n")), "")?;
    rejected_before_connect(&setup, &[])
}

#[test]
fn scan_exact_checks_escaped_bytes_and_count_before_sending_one_request() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    // Each path encodes to 63 bytes including quotes. Change only the first.
    let name = |i, length| format!("{i:03}\"{}", "x".repeat(length));
    for i in 1..512 {
        fs::write(setup.project.join(name(i, 56)), "")?;
    }
    for (length, encoded) in [(54, 32767), (55, 32768), (56, 32769)] {
        let first = setup.project.join(name(0, length));
        fs::write(&first, "")?;
        if encoded > 32768 {
            rejected_before_connect(&setup, &[])?;
        } else {
            let mut calls = 0;
            let done = setup.answered(exact(&setup).arg("--json"), b"", |op| {
                calls += 1;
                let Operation::ScanExact {
                    paths,
                    environment: None,
                    ..
                } = op
                else {
                    panic!("unexpected operation")
                };
                assert_eq!(paths.len(), 512);
                assert_eq!(serde_json::to_vec(paths).unwrap().len(), encoded);
                let skipped = paths
                    .iter()
                    .map(|path| SkippedFile {
                        path: path.clone(),
                        reason: SkipReason::Unreadable,
                    })
                    .collect();
                Some(Ok(ResultBody::Scanned {
                    examined: 0,
                    skipped,
                    not_compared: true,
                }))
            })?;
            assert_eq!(calls, 1);
            assert_eq!(done.code, Some(0));
            assert_eq!(
                serde_json::from_str::<Value>(&done.stdout)?,
                json!({
                    "examined":0, "skipped":512, "not_compared":true, "excluded":0
                })
            );
        }
        fs::remove_file(first)?;
    }
    // Two short names bring the count to 513 while staying below 32 KiB.
    fs::write(setup.project.join("a"), "")?;
    fs::write(setup.project.join("b"), "")?;
    rejected_before_connect(&setup, &[])
}

#[test]
fn scan_exact_warns_of_incomplete_coverage_without_printing_a_skipped_name() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(setup.project.join(MARKER), [0])?;
    let done = setup.answered(&mut exact(&setup), b"", |_| {
        Some(Ok(ResultBody::Scanned {
            examined: 1,
            skipped: vec![SkippedFile {
                path: MARKER.into(),
                reason: SkipReason::Binary,
            }],
            not_compared: true,
        }))
    })?;
    assert_eq!(done.code, Some(0));
    done.assert_no_value();
    assert!(done.stdout.contains("1 skipped"));
    assert!(done.stdout.contains("incomplete"));
    assert!(done.stdout.contains("shorter than 20 bytes"));
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
#[test]
fn scan_exact_rejects_unrelated_incomplete_and_disclosing_receipts() -> io::Result<()> {
    let setup = Setup::new()?;
    for result in [
        json!({"examined":0,"skipped":[{"path":MARKER,"reason":"binary"}],"not_compared":false}),
        json!({"examined":0,"skipped":[],"not_compared":false}),
        json!({"examined":2,"skipped":[],"not_compared":false}),
        json!({"examined":1,"skipped":[]}),
        json!({"examined":1,"skipped":[],"not_compared":false,"matches":[MARKER]}),
        json!({}),
    ] {
        let done = setup.refused(
            &mut exact(&setup),
            |id| json!({"v":4,"id":id,"ok":true,"result":result}),
        )?;
        assert_eq!(done.code, Some(5));
        assert!(done.stderr.contains("protocol or transport error"));
        assert!(done.stdout.is_empty());
        done.assert_no_value();
    }
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-5] [NFR-1] [NFR-2]
// @see docs/specs/410-agent-tools/design.md [DES-EXACT]
#[test]
fn scan_exact_never_retries_or_falls_back_after_refusal() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(setup.project.join("sample"), format!("PASSWORD={MARKER}"))?;
    for (code, status) in [
        (Code::Denied, 4),
        (Code::Locked, 3),
        (Code::Cancelled, 4),
        (Code::ResultTooLarge, 5),
    ] {
        let mut calls = 0;
        let done = setup.answered(&mut exact(&setup), b"", |op| {
            calls += 1;
            assert!(matches!(op, Operation::ScanExact { .. }));
            Some(Err(code))
        })?;
        assert_eq!(calls, 1);
        assert_eq!(done.code, Some(status));
        assert!(done.stdout.is_empty());
        done.assert_no_value();
        if code == Code::Cancelled {
            assert!(done.stderr.contains("The request was cancelled."));
        }
        if code == Code::ResultTooLarge {
            assert!(done.stderr.contains("16 MiB"));
        }
    }
    let done = setup.refused(&mut exact(&setup), |id| {
        refusal(id, "unsupported_version", &json!({"supported":5}))
    })?;
    assert_eq!(done.code, Some(5));
    assert!(done.stdout.is_empty() && done.stderr.contains("version 5"));
    done.assert_no_value();
    Ok(())
}
