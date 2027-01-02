//! Subprocess checks of the three refusals that state a wait and of the version refusal that
//! names the desktop's version: the message, the status, the streams and the `--json`
//! members. A scripted desktop answers on the OS-verified transport. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test binary uses a part of the shared harness")]
mod harness;

use std::io;

use serde_json::json;

use harness::{Done, Setup, golden, refusal, status_json};

/// The three codes that state a wait, with the status each ends in.
const WAITS: [(&str, i32); 3] = [("declined", 4), ("client_limited", 7), ("cooling_down", 7)];

const RUN: [&str; 3] = ["run", "--", "/usr/bin/true"];

fn waiting(setup: &Setup, args: &[&str], code: &str, seconds: u32) -> io::Result<Done> {
    setup.refused(&mut setup.cli(args), |id| {
        refusal(id, code, &json!({"retry_after_s": seconds}))
    })
}

/// What every refusal here shares: nothing on stdout, one `Next:` line, no value and no
/// line wider than 80 columns.
fn assert_refusal(done: &Done, status: i32, first_line: &str) {
    assert_eq!(done.code, Some(status), "{}", done.stderr);
    assert!(done.stdout.is_empty(), "{}", done.stdout);
    assert_eq!(done.stderr.lines().next(), Some(first_line), "{}", done.stderr);
    assert_eq!(
        done.stderr.lines().filter(|line| line.starts_with("Next: ")).count(),
        1,
        "{}",
        done.stderr
    );
    assert!(done.stderr.lines().all(|line| line.chars().count() <= 80));
    for word in ["expired", "denied"] {
        assert!(!done.stderr.contains(word), "{}", done.stderr);
    }
    done.assert_no_value();
}

#[test]
fn run_and_setup_state_each_wait_and_exit_with_the_status_of_the_code() -> io::Result<()> {
    let setup = Setup::new()?;
    let texts = [
        (1, "1 s"),
        (59, "59 s"),
        (60, "1 min"),
        (61, "2 min"),
        (3_600, "60 min"),
        (86_400, "1440 min"),
    ];
    for (code, status) in WAITS {
        for (seconds, text) in texts {
            let first = match code {
                "declined" => format!("oxidevault-cli: declined on the desktop; this folder can ask again in {text}"),
                "client_limited" => format!("oxidevault-cli: too many requests from this client; try again in {text}"),
                _ => format!("oxidevault-cli: client paused after denials or no answer; try again in {text}"),
            };
            for args in [&RUN[..], &["setup"][..]] {
                let done = waiting(&setup, args, code, seconds)?;
                assert_refusal(&done, status, &first);
            }
        }
    }
    Ok(())
}

#[test]
fn each_refusal_keeps_its_golden_text() -> io::Result<()> {
    let setup = Setup::new()?;
    for (name, code, args, seconds) in [
        ("declined-run", "declined", &RUN[..], 45),
        ("declined-setup", "declined", &["setup"][..], 180),
        ("client_limited-run", "client_limited", &RUN[..], 3_600),
        ("cooling_down-run", "cooling_down", &RUN[..], 61),
    ] {
        let done = waiting(&setup, args, code, seconds)?;
        assert!(done.stdout.is_empty());
        golden(&format!("refusal-{name}.stderr"), &setup.normalized(&done.stderr));
    }
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
#[test]
fn projects_json_adds_the_code_and_the_wait_and_keeps_its_other_members() -> io::Result<()> {
    let setup = Setup::new()?;
    for (code, status) in WAITS {
        let done = waiting(&setup, &["projects", "--json"], code, 90)?;
        assert_eq!(done.code, Some(status), "{}", done.stderr);
        let value: serde_json::Value = serde_json::from_str(done.stdout.trim_end()).expect("one JSON document");
        assert_eq!(value["projects"], json!([]));
        assert_eq!(value["truncated"], json!(false));
        assert_eq!(value["error"], json!("transport_error"));
        assert!(value["next_step"].is_string());
        assert_eq!(value["code"], json!(code));
        assert_eq!(value["retry_after_s"], json!(90));
        assert!(value["retry_after_s"].is_u64());
        assert_eq!(value.as_object().map(serde_json::Map::len), Some(6));
        done.assert_no_value();
    }
    // A refusal without a wait keeps the four members it always had.
    let done = setup.refused(&mut setup.cli(&["projects", "--json"]), |id| {
        refusal(id, "busy", &json!({}))
    })?;
    assert_eq!(done.code, Some(3));
    let value: serde_json::Value = serde_json::from_str(done.stdout.trim_end()).expect("one JSON document");
    assert_eq!(value.as_object().map(serde_json::Map::len), Some(4));
    Ok(())
}

#[test]
fn status_json_reports_a_wait_as_a_fault_with_the_status_of_the_code() -> io::Result<()> {
    // The frozen status schema has no member for a wait, so the state is the fault one and
    // the exit status and stderr carry the refusal.
    let setup = Setup::new()?;
    for (code, status) in WAITS {
        let done = waiting(&setup, &["status", "--json"], code, 30)?;
        assert_eq!(done.code, Some(status), "{}", done.stderr);
        let document = status_json(&done);
        assert_eq!(document["error"], json!("transport_error"));
        assert_eq!(document["ready"], json!(false));
        assert!(done.stderr.starts_with("oxidevault-cli: "), "{}", done.stderr);
        assert!(done.stderr.contains("30 s"), "{}", done.stderr);
    }
    Ok(())
}

#[test]
fn named_setup_stops_on_an_unsupported_peer_without_trying_unnamed_setup() -> io::Result<()> {
    let setup = Setup::new()?;
    // Both templates exist, so falling back to the unnamed one would be observable.
    std::fs::write(
        setup.project.join(".env.oxidevault.staging"),
        "TEST_VALUE={{stage_token}}\n",
    )?;
    let requests = std::cell::Cell::new(0);
    let done = setup.refused(&mut setup.cli(&["setup", "--env", "staging"]), |id| {
        requests.set(requests.get() + 1);
        refusal(id, "unsupported_version", &json!({"supported": 5}))
    })?;
    assert_refusal(
        &done,
        5,
        "oxidevault-cli: this CLI speaks version 4 and the desktop speaks version 5",
    );
    assert_eq!(requests.get(), 1);
    Ok(())
}

#[test]
fn a_version_refusal_names_both_versions_when_the_desktop_states_its_own() -> io::Result<()> {
    let setup = Setup::new()?;
    for args in [&RUN[..], &["setup"][..]] {
        let done = setup.refused(&mut setup.cli(args), |id| {
            refusal(id, "unsupported_version", &json!({"supported": 5}))
        })?;
        assert_refusal(
            &done,
            5,
            "oxidevault-cli: this CLI speaks version 4 and the desktop speaks version 5",
        );
        assert!(
            done.stderr
                .contains("Next: use the CLI and the desktop from the same release.")
        );
    }
    Ok(())
}

#[test]
fn a_wait_outside_the_bounds_or_in_the_wrong_place_is_an_invalid_reply() -> io::Result<()> {
    let setup = Setup::new()?;
    for (code, extra) in [
        ("declined", json!({"retry_after_s": 0})),
        ("declined", json!({"retry_after_s": 86_401})),
        ("client_limited", json!({"retry_after_s": 4_294_967_295_u64})),
        ("cooling_down", json!({"retry_after_s": -1})),
        ("declined", json!({})),
        ("busy", json!({"retry_after_s": 30})),
        ("unsupported_version", json!({"supported": 4})),
        ("unsupported_version", json!({"supported": 3})),
    ] {
        // `run` reports the transport error. `setup` treats an unreadable reply as a lost
        // connection, as it always has, and ends as unavailable after its retry.
        let done = setup.refused(&mut setup.cli(&RUN), |id| refusal(id, code, &extra))?;
        assert_eq!(done.code, Some(5), "{}", done.stderr);
        assert!(done.stdout.is_empty());
        assert_eq!(done.stderr, "oxidevault-cli: local protocol or transport error\n");
        let done = setup.refused(&mut setup.cli(&["setup"]), |id| refusal(id, code, &extra))?;
        assert_eq!(done.code, Some(3), "{}", done.stderr);
        assert!(done.stdout.is_empty());
        assert!(
            done.stderr
                .starts_with("oxidevault-cli: OxideVault is not accepting requests\n")
        );
        for word in ["declined", "paused", "too many", "speaks version"] {
            assert!(!done.stderr.contains(word), "{}", done.stderr);
        }
    }
    Ok(())
}
