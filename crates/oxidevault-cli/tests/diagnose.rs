//! `diagnose` in each state it can report, against a scripted desktop on the real
//! transport. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

#![cfg(target_os = "macos")]

use std::fs::{self, Permissions};
use std::io;
use std::os::unix::fs::PermissionsExt as _;

use oxidevault_access::build_id;
use oxidevault_access::protocol::{
    BindingState, ClientPause, Code, Operation, PairingUse, ProjectState, ResultBody, VERSION, VaultState,
};

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test file uses part of the shared harness")]
mod harness;

use harness::scripted_broker::Script;
use harness::{Done, Setup, golden, ready, refusal};

fn probe(build: &str, vault: Option<VaultState>, project: Option<ProjectState>) -> ResultBody {
    ResultBody::Probe {
        pairing_use: None,
        protocol: VERSION,
        build: build.into(),
        paired: vault.is_some(),
        vault,
        project,
    }
}

/// The one document of `--json`, which never holds a value.
fn document(done: &Done) -> serde_json::Value {
    done.assert_no_value();
    serde_json::from_str(done.stdout.trim_end()).expect("stdout is one JSON document")
}

/// Run against a desktop of this build that reports `vault` and `project`.
fn states(setup: &Setup, args: &[&str], vault: VaultState, project: Option<ProjectState>) -> io::Result<Done> {
    setup.answered(&mut setup.cli(args), b"", |op| {
        Some(Ok(match op {
            Operation::DoctorProbe { project: None, .. } => probe(&build_id::current(), None, None),
            Operation::DoctorProbe { .. } => probe(&build_id::current(), Some(vault), project),
            Operation::ClientOverview {} => ResultBody::overview(vault, None, None, vec![], vec![], vec![]),
            Operation::CheckBindings { .. } => ready(&["synthetic"]),
            _ => return None,
        }))
    })
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// A paused client can still ask for its state, and learns why it has to wait.
#[test]
fn a_paused_client_learns_that_it_is_paused_and_for_how_long() -> io::Result<()> {
    let setup = Setup::new()?;
    let ask = |args: &[&str]| {
        let mut busy = true;
        setup.answered(&mut setup.cli(args), b"", move |op| {
            Some(Ok(match op {
                Operation::DoctorProbe { project: None, .. } => probe(&build_id::current(), None, None),
                Operation::DoctorProbe { .. } => probe(
                    &build_id::current(),
                    Some(VaultState::Unlocked),
                    Some(ProjectState::Active),
                ),
                Operation::CheckBindings { .. } => ready(&["synthetic"]),
                // Once `busy`, as when `watch` asked a moment ago.
                Operation::ClientOverview {} if std::mem::take(&mut busy) => return Some(Err(Code::Busy)),
                Operation::ClientOverview {} => ResultBody::overview(
                    VaultState::Unlocked,
                    Some(ClientPause {
                        seconds_left: Some(241),
                    }),
                    None,
                    vec![],
                    vec![],
                    vec![],
                ),
                _ => return None,
            }))
        })
    };
    let done = ask(&["diagnose", "--json"])?;
    assert_eq!(error(&done), (Some(7), "client_paused".into()));
    assert_eq!(
        document(&done)["requests"],
        serde_json::json!({"state": "paused", "seconds_left": 241})
    );
    let text = ask(&["diagnose"])?;
    assert!(text.stdout.contains("paused · 5 min left"), "{}", text.stdout);
    assert!(text.stderr.contains("try again in 5 min"), "{}", text.stderr);
    Ok(())
}

/// A check that could not be made is not a pass: with the state of its requests unknown, a
/// client is not reported as ready.
#[test]
fn an_overview_that_stays_busy_is_not_reported_as_ready() -> io::Result<()> {
    let setup = Setup::new()?;
    let done = setup.answered(&mut setup.cli(&["diagnose", "--json"]), b"", |op| {
        Some(Ok(match op {
            Operation::DoctorProbe { project: None, .. } => probe(&build_id::current(), None, None),
            Operation::DoctorProbe { .. } => probe(
                &build_id::current(),
                Some(VaultState::Unlocked),
                Some(ProjectState::Active),
            ),
            Operation::CheckBindings { .. } => ready(&["synthetic"]),
            Operation::ClientOverview {} => return Some(Err(Code::Busy)),
            _ => return None,
        }))
    })?;
    assert_eq!(error(&done), (Some(7), "requests_unknown".into()));
    assert_eq!(document(&done)["requests"], serde_json::json!({"state": "unknown"}));
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
/// The pairing was accepted, and then the desktop's answer calls this client unpaired and
/// names no vault state. No check of the vault, the project or the aliases was made.
#[test]
fn an_answer_without_a_vault_state_is_not_reported_as_ready() -> io::Result<()> {
    let setup = Setup::new()?;
    for args in [&["diagnose", "--json"][..], &["diagnose"]] {
        let done = setup.answered(&mut setup.cli(args), b"", |op| {
            Some(Ok(match op {
                Operation::DoctorProbe { .. } => probe(&build_id::current(), None, None),
                Operation::ClientOverview {} => {
                    ResultBody::overview(VaultState::Unlocked, None, None, vec![], vec![], vec![])
                }
                Operation::CheckBindings { .. } => ready(&["synthetic"]),
                _ => return None,
            }))
        })?;
        assert_eq!(done.code, Some(7), "{}", done.stdout);
        if args.len() == 2 {
            let document = document(&done);
            assert_eq!(
                (&document["ready"], &document["error"], &document["vault"]),
                (&false.into(), &"vault_unknown".into(), &serde_json::Value::Null)
            );
            assert_eq!(document["project"]["state"], "unknown");
            // The desktop's last word on the pairing is the one reported.
            assert_eq!(document["pairing"]["state"], "unpaired");
            assert_eq!(document["masking"]["rule"], "unknown");
        } else {
            assert!(!done.stdout.contains("All checks passed"), "{}", done.stdout);
            assert!(
                done.stdout.contains("the desktop no longer accepts it"),
                "{}",
                done.stdout
            );
            assert!(!done.stdout.contains("· paired"), "{}", done.stdout);
        }
    }
    Ok(())
}

/// What this build is to itself: `scripts/mac-bundle.rs` gives an identifier, plain Cargo none.
fn own_build_compared() -> &'static str {
    if build_id::current().ends_with("+dev") {
        "unknown"
    } else {
        "same"
    }
}

fn error(done: &Done) -> (Option<i32>, String) {
    let value = document(done);
    assert_eq!(value["ready"], false);
    assert!(value["next_step"].is_string(), "one next step");
    assert_eq!(done.stderr.matches("Next: ").count(), 1);
    (done.code, value["error"].as_str().expect("error").to_owned())
}

#[test]
fn everything_ready_passes_and_doctor_prints_the_same() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let (done, seen) = setup.scripted(&["diagnose"], &script)?;
    done.assert_no_value();
    assert_eq!((done.code, done.stderr.as_str()), (Some(0), ""));
    golden("diagnose-ready.stdout", &setup.normalized(&done.stdout));
    assert!(!seen.iter().any(|op| op.contains("Launch")), "nothing was asked for");
    let (alias, _) = setup.scripted(&["doctor"], &script)?;
    assert_eq!(
        (alias.code, &alias.stdout, &alias.stderr),
        (done.code, &done.stdout, &done.stderr)
    );

    let (json, _) = setup.scripted(&["diagnose", "--json"], &script)?;
    let value = document(&json);
    assert_eq!(value["ready"], true);
    assert_eq!(value["error"], serde_json::Value::Null);
    assert_eq!(value["template"]["ready"], 1);
    assert_eq!(value["build"]["comparison"], "unknown");

    // The desktop of the same build. Two development builds are never called the same.
    let same = states(
        &setup,
        &["diagnose", "--json"],
        VaultState::Unlocked,
        Some(ProjectState::Active),
    )?;
    assert_eq!(same.code, Some(0));
    assert_eq!(document(&same)["build"]["comparison"], own_build_compared());
    Ok(())
}

#[test]
fn a_connection_that_fails_says_what_was_observed() -> io::Result<()> {
    let mut setup = Setup::new()?;
    let json = |setup: &Setup| setup.drive(&mut setup.cli(&["diagnose", "--json"]), b"", |_| Ok(()));
    let text = |setup: &Setup| setup.drive(&mut setup.cli(&["diagnose"]), b"", |_| Ok(()));

    let socket = setup.root.join("ipc/broker.sock");
    fs::set_permissions(&socket, Permissions::from_mode(0o644))?;
    assert_eq!(error(&json(&setup)?), (Some(3), "not_private".into()));
    assert!(
        setup
            .normalized(&text(&setup)?.stderr)
            .contains("/synthetic/profile/ipc/broker.sock")
    );

    setup.listener = None;
    assert_eq!(error(&json(&setup)?), (Some(3), "no_socket".into()));
    golden("diagnose-no-socket.stdout", &setup.normalized(&text(&setup)?.stdout));

    drop(std::os::unix::net::UnixListener::bind(&socket)?);
    fs::set_permissions(&socket, Permissions::from_mode(0o600))?;
    let left = json(&setup)?;
    assert_eq!(error(&left), (Some(3), "no_listener".into()));
    // The app can be open with local access off, so the step names all three.
    assert_eq!(
        document(&left)["next_step"],
        "Open OxideVault, unlock the vault and turn local access on."
    );

    // The folder above the socket's cannot be searched, so the system refuses.
    fs::set_permissions(&setup.root, Permissions::from_mode(0o000))?;
    let (refused, shown) = (json(&setup)?, text(&setup)?);
    fs::set_permissions(&setup.root, Permissions::from_mode(0o700))?;
    assert_eq!(error(&refused), (Some(3), "access_refused".into()));
    assert_eq!(document(&refused)["desktop"]["errno"], 13);
    golden("diagnose-refused.stdout", &setup.normalized(&shown.stdout));
    golden("diagnose-refused.stderr", &setup.normalized(&shown.stderr));
    // A sandbox is one possible cause. Nothing suggests to turn one off or to widen it.
    for wide in [
        "disable",
        "turn off",
        "all sockets",
        "every socket",
        "without a sandbox",
    ] {
        assert!(!shown.stderr.contains(wide), "{wide}");
    }
    Ok(())
}

#[test]
fn a_version_or_build_that_differs_is_named() -> io::Result<()> {
    let setup = Setup::new()?;
    let done = setup.refused(&mut setup.cli(&["diagnose", "--json"]), |id| {
        refusal(id, "unsupported_version", &serde_json::json!({"supported": 5}))
    })?;
    assert_eq!(error(&done), (Some(5), "unsupported_version".into()));
    assert_eq!(document(&done)["protocol"]["desktop"], 5);

    let differing = |args: &[&str]| {
        setup.answered(&mut setup.cli(args), b"", |op| {
            Some(Ok(match op {
                Operation::DoctorProbe { project: None, .. } => probe("9.9.9+synthetic", None, None),
                Operation::DoctorProbe { .. } => probe(
                    "9.9.9+synthetic",
                    Some(VaultState::Unlocked),
                    Some(ProjectState::Active),
                ),
                _ => ready(&["synthetic"]),
            }))
        })
    };
    assert_eq!(
        error(&differing(&["diagnose", "--json"])?),
        (Some(5), "build_differs".into())
    );
    let text = differing(&["diagnose"])?.stdout;
    assert!(text.contains(&build_id::current()) && text.contains("9.9.9+synthetic"));
    Ok(())
}

#[test]
fn the_pairing_is_absent_unknown_to_the_desktop_or_unreadable() -> io::Result<()> {
    let setup = Setup::new()?;
    let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let args = ["diagnose", "--json"];
    script.bearer = "7c".repeat(32);
    let (revoked, _) = setup.scripted(&args, &script)?;
    assert_eq!(error(&revoked), (Some(3), "unpaired".into()));
    assert_eq!(
        document(&revoked)["build"]["desktop"],
        harness::scripted_broker::SYNTHETIC_BUILD
    );
    assert_eq!(document(&revoked)["vault"], serde_json::Value::Null);

    let file = setup.root.join("terminal.pair");
    fs::set_permissions(&file, Permissions::from_mode(0o000))?;
    assert_eq!(
        error(&setup.scripted(&args, &script)?.0),
        (Some(3), "pairing_unreadable".into())
    );
    let shown = setup.scripted(&["diagnose"], &script)?.0;
    assert!(setup.normalized(&shown.stderr).contains("/synthetic/profile"));
    fs::remove_file(&file)?;
    assert_eq!(error(&setup.scripted(&args, &script)?.0), (Some(3), "unpaired".into()));

    let named = setup.drive(
        setup.cli(&["diagnose"]).env("OXIDEVAULT_CLIENT", "build-agent"),
        b"",
        |stream| harness::scripted_broker::serve(stream, &script).map(drop),
    )?;
    assert!(named.stdout.contains("not paired as “build-agent”"));
    let invalid = setup.drive(setup.cli(&args).env("OXIDEVAULT_CLIENT", "Not valid"), b"", |_| Ok(()))?;
    assert_eq!(error(&invalid), (Some(2), "invalid_client_label".into()));
    Ok(())
}

#[test]
fn the_vault_the_project_and_the_aliases_are_reported() -> io::Result<()> {
    let setup = Setup::new()?;
    let args = ["diagnose", "--json"];
    let open = VaultState::Unlocked;
    for (vault, project, expected) in [
        (VaultState::Locked, None, "locked"),
        (open, None, "project_not_added"),
        (open, Some(ProjectState::Paused), "project_paused"),
    ] {
        assert_eq!(
            error(&states(&setup, &args, vault, project)?),
            (Some(3), expected.into())
        );
    }
    let script = setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()));
    let (done, _) = setup.scripted(&args, &script)?;
    assert_eq!(error(&done), (Some(3), "missing_binding".into()));
    assert_eq!(
        document(&done)["template"]["not_bound"],
        serde_json::json!(["synthetic"])
    );

    let suspended = setup.answered(&mut setup.cli(&args), b"", |op| {
        Some(match op {
            Operation::DoctorProbe { project: None, .. } => Ok(probe(&build_id::current(), None, None)),
            _ => Err(Code::Suspended),
        })
    })?;
    assert_eq!(error(&suspended), (Some(3), "suspended".into()));

    fs::write(setup.project.join(".env.oxidevault"), "not a template line\n")?;
    let done = states(&setup, &args, open, Some(ProjectState::Unreadable))?;
    assert_eq!(error(&done), (Some(2), "invalid_template".into()));
    Ok(())
}

#[test]
fn a_nested_folder_names_the_one_that_holds_the_template() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::create_dir(setup.project.join(".git"))?;
    let nested = setup.project.join("src/deep");
    fs::create_dir_all(&nested)?;
    let script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let run = |args: &[&str]| {
        setup.drive(setup.cli(args).current_dir(&nested), b"", |stream| {
            harness::scripted_broker::serve(stream, &script).map(drop)
        })
    };
    let done = run(&["diagnose", "--json"])?;
    assert_eq!(error(&done), (Some(2), "nested_folder".into()));
    assert_eq!(
        document(&done)["project"]["template_in"],
        setup.project.to_str().unwrap()
    );
    assert!(
        setup
            .normalized(&run(&["diagnose"])?.stderr)
            .contains("/synthetic/project\n")
    );
    // A template that is here and cannot be read is this project's, not the parent's.
    let own = nested.join(".env.oxidevault");
    fs::write(&own, "OTHER={{other}}\n")?;
    fs::set_permissions(&own, Permissions::from_mode(0o000))?;
    let done = run(&["diagnose", "--json"])?;
    assert_eq!(error(&done), (Some(2), "template_unreadable".into()));
    assert_eq!(document(&done)["template"]["state"], "unreadable");
    assert_eq!(document(&done)["project"]["template_in"], serde_json::Value::Null);
    let text = run(&["diagnose"])?;
    assert!(!text.stdout.contains("the template is in") && !text.stderr.contains("/synthetic/project\n"));
    fs::remove_file(&own)?;
    fs::remove_dir(setup.project.join(".git"))?;
    assert_eq!(error(&run(&["diagnose", "--json"])?), (Some(2), "no_template".into()));
    Ok(())
}

#[test]
fn a_program_and_a_skill_are_checked_only_when_named() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let tool = setup.root.join("tool");
    let run = |line: &str, extra: &[&str]| {
        fs::write(&tool, format!("{line}\n"))?;
        fs::set_permissions(&tool, Permissions::from_mode(0o700))?;
        let mut args = vec!["diagnose", "--json"];
        args.extend(extra);
        args.extend(["--", tool.to_str().unwrap(), "--json"]);
        setup.scripted(&args, &script).map(|(done, _)| done)
    };
    let done = run("#!/usr/bin/env ov-absent-tool", &[])?;
    assert_eq!(error(&done), (Some(5), "interpreter_missing".into()));
    assert_eq!(document(&done)["program"]["interpreter"], "ov-absent-tool");
    for line in ["#!/usr/bin/env -u NAME ov-absent-tool", "not a script", "#!/bin/sh"] {
        let done = run(line, &[])?;
        assert_eq!(
            (done.code, &document(&done)["program"]["state"]),
            (Some(0), &"no_fault".into())
        );
    }
    let (absent, _) = setup.scripted(&["diagnose", "--json", "--", "ov-absent-tool"], &script)?;
    assert_eq!(error(&absent), (Some(2), "program_not_found".into()));
    let (usage, _) = setup.scripted(&["diagnose", "--"], &script)?;
    assert_eq!((usage.code, usage.stdout.as_str()), (Some(2), ""));

    let done = run("#!/bin/sh", &["--skill-build", "9.9.9+other"])?;
    assert_eq!(error(&done), (Some(5), "skill_differs".into()));
    for (text, expected) in [
        (build_id::current().as_str(), own_build_compared()),
        ("not-a-version", "unknown"),
        ("0.2.6-+test", "unknown"),
    ] {
        let done = run("#!/bin/sh", &["--skill-build", text])?;
        assert_eq!(
            (done.code, &document(&done)["skill_build"]),
            (Some(0), &expected.into())
        );
    }
    Ok(())
}

#[test]
fn an_agent_pairing_is_named_with_its_masking_rule() -> io::Result<()> {
    let setup = Setup::new()?;
    let script = Script {
        pairing_use: PairingUse::Agent,
        ..setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()))
    };
    let (done, _) = setup.scripted(&["diagnose"], &script)?;
    golden("diagnose-agent.stdout", &setup.normalized(&done.stdout));
    let (done, _) = setup.scripted(&["diagnose", "--json"], &script)?;
    assert_eq!(
        document(&done)["masking"],
        serde_json::json!({"rule": "always", "pairing_use": "agent"})
    );
    // A pairing made before the use existed counts as a person's and is not called one.
    let (done, _) = setup.scripted(
        &["diagnose", "--json"],
        &setup.script(None, &[("synthetic", BindingState::Ready)], Ok(())),
    )?;
    assert_eq!(
        document(&done)["masking"],
        serde_json::json!({"rule": "captured", "pairing_use": null})
    );
    // Without a pairing there is no rule to state.
    let done = setup.answered(&mut setup.cli(&["diagnose", "--json"]), b"", |_| None)?;
    assert_eq!(document(&done)["masking"]["rule"], "unknown");
    Ok(())
}
