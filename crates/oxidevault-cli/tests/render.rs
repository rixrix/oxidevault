//! Subprocess checks of what the terminal binary prints: the layout of `status`, `check`
//! and `setup` in every state, the two streams, `--json`, colour, `status --all`,
//! `projects`, client labels and the line `run` prints about its release. A scripted
//! broker stands in for the desktop. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]

#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test binary uses a part of the shared harness")]
mod harness;

use std::collections::BTreeSet;
use std::fs;
use std::io;
use std::os::unix::fs::{DirBuilderExt as _, PermissionsExt as _};
use std::process::Command;

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    Bearer, BindingState, Code, ListedAlias, ListedEnvironment, Operation, ProjectState, Release, Reply, ResultBody,
    read_request, write_reply,
};
use oxidevault_access::status::StatusError;
use oxidevault_access::transport::LocalListener;

use harness::scripted_broker::{Environment, Script, serve};
use harness::{Done, LITERAL, MARKER, Setup, WAITING, golden, ready, status_json};

/// What stands in for the desktop in one run.
enum Desktop {
    /// Nothing listens.
    Offline,
    Script(Script),
    /// Every request after authentication is refused with this code.
    Refuse(Code),
    /// Every request after authentication gets an answer that does not fit it.
    WrongBody,
    /// The desktop speaks another protocol version.
    Unsupported,
}

fn finished(out: std::process::Output) -> Done {
    Done {
        code: out.status.code(),
        signal: None,
        stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
        stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
    }
}

fn exec(setup: &mut Setup, args: &[&str], desktop: &Desktop) -> io::Result<Done> {
    match desktop {
        Desktop::Offline => {
            setup.listener = None;
            Ok(finished(setup.cli(args).output()?))
        }
        Desktop::Script(script) => Ok(setup.scripted(args, script)?.0),
        Desktop::Refuse(code) => setup.answered(&mut setup.cli(args), b"", |_| Some(Err(*code))),
        Desktop::WrongBody => setup.answered(&mut setup.cli(args), b"", |_| Some(Ok(ResultBody::Shown))),
        Desktop::Unsupported => setup.drive(&mut setup.cli(args), b"", |stream| {
            let request = read_request(stream)?;
            write_reply(stream, &Reply::failure(request.id(), Code::UnsupportedVersion)?)
        }),
    }
}

/// One state a `status` can end in: its name, the exit status and how to cause it.
const STATES: [(&str, i32); 12] = [
    ("ready", 0),
    ("no_template", 2),
    ("invalid_template", 2),
    ("desktop_unavailable", 3),
    ("unsupported_version", 5),
    ("unpaired", 3),
    ("disabled", 3),
    ("suspended", 3),
    ("locked", 3),
    ("busy", 3),
    ("missing_binding", 3),
    ("transport_error", 5),
];

fn cause(setup: &Setup, state: &str) -> io::Result<Desktop> {
    let all_ready = || setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    Ok(match state {
        "ready" => Desktop::Script(all_ready()),
        "no_template" => {
            fs::remove_file(setup.project.join(".env.oxidevault"))?;
            Desktop::Offline
        }
        "invalid_template" => {
            fs::write(setup.project.join(".env.oxidevault"), "KEY=first\nKEY=second\n")?;
            Desktop::Offline
        }
        "desktop_unavailable" => Desktop::Offline,
        "unsupported_version" => Desktop::Unsupported,
        "unpaired" => Desktop::Script(Script {
            bearer: "a0".repeat(32),
            ..all_ready()
        }),
        "disabled" => Desktop::Refuse(Code::Disabled),
        "suspended" => Desktop::Refuse(Code::Suspended),
        "locked" => Desktop::Refuse(Code::Locked),
        "busy" => Desktop::Refuse(Code::Busy),
        "missing_binding" => Desktop::Script(setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()))),
        "transport_error" => Desktop::WrongBody,
        other => panic!("unknown state {other}"),
    })
}

/// Every stream rule at once: a result never carries guidance, and guidance never carries
/// a result row. No stream holds a field value.
fn assert_streams(done: &Done, what: &str) {
    for marker in ["Next:", "Hint:", "Waiting", "oxidevault-cli:"] {
        assert!(!done.stdout.contains(marker), "{what}: {marker} on stdout");
    }
    for line in done.stderr.lines() {
        let indented = line.starts_with("  ") && !line.starts_with("      ");
        assert!(!indented, "{what}: a result row on stderr");
    }
    done.assert_no_value();
}

#[test]
fn status_check_and_setup_print_the_layout_in_every_state_at_80_columns() -> io::Result<()> {
    // The twelve states are exactly the frozen list plus ready.
    let named: BTreeSet<_> = STATES.iter().skip(1).map(|(name, _)| *name).collect();
    let frozen: BTreeSet<_> = StatusError::ALL.iter().map(|state| state.as_str()).collect();
    assert_eq!(named, frozen);

    for (state, status) in STATES {
        let mut setup = Setup::new()?;
        let how = cause(&setup, state)?;
        let text = exec(&mut setup, &["status"], &how)?;
        assert_eq!(text.code, Some(status), "{state}");
        assert_streams(&text, state);
        golden(&format!("status-{state}.stdout"), &setup.normalized(&text.stdout));
        golden(&format!("status-{state}.stderr"), &setup.normalized(&text.stderr));

        // The same state with `--json`: one document that names it.
        let json = exec(&mut setup, &["status", "--json"], &how)?;
        assert_eq!(json.code, Some(status), "{state}");
        let value = status_json(&json);
        assert_eq!(json.stdout.lines().count(), 1, "{state}: one line when piped");
        let error = if state == "ready" {
            serde_json::Value::Null
        } else {
            state.into()
        };
        assert_eq!(value["error"], error, "{state}");
        assert_eq!(value["ready"], state == "ready", "{state}");
        // The same facts reach both forms, and the next step reaches stderr as `Next:`.
        let sentence = value["next_step"].as_str();
        assert_eq!(sentence.is_some(), json.stderr.contains("Next: "), "{state}");
        assert_eq!(json.stderr, text.stderr);
    }
    Ok(())
}

#[test]
fn check_prints_the_layout_in_each_state() -> io::Result<()> {
    for (name, how_args) in [
        ("ready", (&["check"][..], "ready")),
        ("missing", (&["check"], "missing_binding")),
        ("unpaired", (&["check"], "unpaired")),
        ("unavailable", (&["check"], "desktop_unavailable")),
        ("offline", (&["check", "--offline"], "ready")),
    ] {
        let (args, state) = how_args;
        let mut setup = Setup::new()?;
        let how = cause(&setup, state)?;
        let done = exec(&mut setup, args, &how)?;
        assert_streams(&done, name);
        // `check` keeps its statuses: 0 unless an alias is not bound.
        assert_eq!(done.code, Some(if name == "missing" { 3 } else { 0 }), "{name}");
        golden(&format!("check-{name}.stdout"), &setup.normalized(&done.stdout));
        golden(&format!("check-{name}.stderr"), &setup.normalized(&done.stderr));
    }
    Ok(())
}

#[test]
fn setup_prints_the_layout_when_every_alias_is_ready() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!(
            "PORT={LITERAL}\nDB_USER={{{{db_user}}}}\nDB_PASSWORD={{{{db_password}}}}\nMAIL_TOKEN={{{{mail_token}}}}\n"
        ),
    )?;
    let script = setup.script(
        None,
        &[
            ("db_user", BindingState::Ready),
            ("db_password", BindingState::Ready),
            ("mail_token", BindingState::Ready),
        ],
        Ok(()),
    );
    let (done, _) = setup.scripted(&["setup"], &script)?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert_streams(&done, "setup");
    golden("setup-ready.stdout", &setup.normalized(&done.stdout));
    golden("setup-ready.stderr", &setup.normalized(&done.stderr));
    Ok(())
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-4] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-READ]
#[test]
fn every_command_keeps_its_streams_apart() -> io::Result<()> {
    // Once with a desktop that answers, once with none: results on stdout, and the waiting
    // line, errors, `Next:` and `Hint:` on stderr, each captured on its own.
    let commands: [&[&str]; 10] = [
        &["check"],
        &["check", "--offline"],
        &["status"],
        &["status", "--all"],
        &["projects"],
        &["setup"],
        &["run", "--", "/usr/bin/true"],
        &[
            "agent",
            "workflow-status",
            "--binding",
            "ci_status",
            "--ref",
            &"a".repeat(40),
        ],
        &["--version"],
        &["status", "--json"],
    ];
    for answering in [true, false] {
        for args in commands {
            let mut setup = Setup::new()?;
            let how = if answering {
                let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
                script.projects = Ok(vec![listed("/synthetic/shop-api", None, &[("api", "API_TOKEN", true)])]);
                Desktop::Script(script)
            } else {
                Desktop::Offline
            };
            let done = exec(&mut setup, args, &how)?;
            assert_streams(&done, &format!("{args:?} answering={answering}"));
            // A command that ends well has no error line, and one that fails has no result
            // on stdout besides what it could establish.
            if done.code == Some(0) && !args.contains(&"--offline") && !args.contains(&"check") {
                assert!(!done.stderr.contains("oxidevault-cli:"), "{args:?}");
            }
            if !answering && args == ["run", "--", "/usr/bin/true"] {
                assert!(done.stdout.is_empty());
                assert!(done.stderr.contains("Next: "));
            }
            if answering && args == ["status"] {
                assert!(done.stderr.is_empty() && done.stdout.contains("1 of 1 ready."));
            }
        }
    }
    Ok(())
}

fn listed(project: &str, environment: Option<&str>, aliases: &[(&str, &str, bool)]) -> ListedEnvironment {
    ListedEnvironment {
        project: project.to_owned(),
        environment: environment.map(str::to_owned),
        state: ProjectState::Active,
        aliases: aliases
            .iter()
            .map(|(name, key, bound)| ListedAlias {
                name: (*name).to_owned(),
                key: (*key).to_owned(),
                state: if *bound {
                    BindingState::Ready
                } else {
                    BindingState::Missing
                },
            })
            .collect(),
    }
}

/// The cause of one state, run under a pseudo-terminal that copies what the terminal shows
/// to stdout. Standard error goes to the file `stderr` in the project folder.
fn on_terminal(setup: &Setup, args: &[&str]) -> Command {
    let mut cmd = Command::new("/usr/bin/script");
    cmd.args([
        "-q",
        "/dev/null",
        "/bin/sh",
        "-c",
        r#"exec "$@" 2>stderr"#,
        "terminal-test",
        env!("CARGO_BIN_EXE_oxidevault-cli"),
    ])
    .args(args)
    .current_dir(&setup.project)
    .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
    .env("TERM", "xterm")
    .env("TZ", "UTC")
    .env_remove("NO_COLOR");
    cmd
}

fn terminal_done(setup: &Setup, done: Done) -> io::Result<Done> {
    Ok(Done {
        code: done.code,
        signal: None,
        stdout: done.stdout,
        stderr: fs::read_to_string(setup.project.join("stderr"))?,
    })
}

#[test]
fn json_is_indented_on_a_terminal_and_one_line_when_piped() -> io::Result<()> {
    let mut setup = Setup::new()?;
    let missing = setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()));
    for (args, how) in [
        (&["status", "--json"][..], Desktop::Script(missing)),
        (&["status", "--json"], Desktop::Offline),
    ] {
        let piped = exec(&mut setup, args, &how)?;
        let piped_value = status_json(&piped);
        assert_eq!(piped.stdout.lines().count(), 1, "one line when piped");
        assert!(piped.stdout.ends_with('\n'));
        if matches!(how, Desktop::Offline) {
            // The terminal run needs the endpoint down as well, and it stays down.
            assert!(setup.listener.is_none());
        }
        let on_tty = setup.drive(&mut on_terminal(&setup, args), b"", |stream| match &how {
            Desktop::Script(script) => serve(stream, script).map(drop),
            _ => Ok(()),
        })?;
        let on_tty = terminal_done(&setup, on_tty)?;
        assert_eq!(on_tty.code, piped.code);
        // The pseudo-terminal turns each line feed into CR LF, which JSON reads as space.
        assert!(
            on_tty.stdout.lines().count() > 5,
            "indented on a terminal: {:?}",
            on_tty.stdout
        );
        assert!(on_tty.stdout.contains("\n  \"desktop\""));
        // Both forms are the same document.
        assert_eq!(status_json(&on_tty), piped_value);
        // The message and next step still go to stderr.
        assert!(on_tty.stderr.starts_with("oxidevault-cli: "));
        assert!(!on_tty.stdout.contains("Next:"));
    }
    Ok(())
}

fn strip_colour(text: &str) -> String {
    let mut plain = String::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '\u{1b}' {
            for skipped in chars.by_ref() {
                if skipped == 'm' {
                    break;
                }
            }
        } else if c != '\r' {
            plain.push(c);
        }
    }
    plain
}

#[test]
fn colour_is_used_only_on_a_terminal_and_never_with_no_color_and_every_state_has_a_word() -> io::Result<()> {
    let setup = Setup::new()?;
    let missing = setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()));
    let serve_it = |stream: &mut std::os::unix::net::UnixStream| serve(stream, &missing).map(drop);

    let piped = setup.scripted(&["status"], &missing)?.0;
    assert!(!piped.stdout.contains('\u{1b}'), "no colour when piped");

    let coloured = setup.drive(&mut on_terminal(&setup, &["status"]), b"", serve_it)?;
    assert!(coloured.stdout.contains("\u{1b}["), "colour on a terminal");
    // Colour repeats the words and changes nothing else: without it the text is the piped text.
    assert_eq!(strip_colour(&coloured.stdout), piped.stdout);
    for word in ["reachable", "unlocked", "not bound"] {
        assert!(piped.stdout.contains(word), "{word} is written, not only coloured");
    }

    let mut quiet = on_terminal(&setup, &["status"]);
    quiet.env("NO_COLOR", "1");
    let quiet = setup.drive(&mut quiet, b"", serve_it)?;
    assert!(!quiet.stdout.contains('\u{1b}'), "NO_COLOR turns colour off");
    assert_eq!(quiet.stdout.replace('\r', ""), piped.stdout);
    Ok(())
}

#[test]
fn status_all_reports_every_environment_the_folder_declares_and_no_value() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault.staging"),
        format!("TEST_VALUE={{{{stage_token}}}}\nOTHER={{{{second}}}}\nPORT={LITERAL}\n"),
    )?;
    // Files that are not environments of this folder are not listed.
    fs::write(setup.project.join(".env.oxidevault.Bad"), "A={{ignored}}\n")?;
    fs::write(setup.project.join(".env.oxidevault.a.b"), "A={{ignored}}\n")?;
    fs::write(setup.project.join(".env.other"), "A={{ignored}}\n")?;
    let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    script.environments.insert(
        Some("staging".to_owned()),
        Environment {
            bindings: [
                ("stage_token".to_owned(), BindingState::Ready),
                ("second".to_owned(), BindingState::Missing),
            ]
            .into(),
            release: Ok([("TEST_VALUE".to_owned(), MARKER.to_owned())].into()),
        },
    );
    let (done, seen) = setup.scripted(&["status", "--all"], &script)?;
    assert_eq!(done.code, Some(3), "{}", done.stderr);
    assert_streams(&done, "status --all");
    assert_eq!(
        seen,
        ["Authenticate", "CheckBindings", "Authenticate", "CheckBindings staging"]
    );
    golden("status-all.stdout", &setup.normalized(&done.stdout));
    golden("status-all.stderr", &setup.normalized(&done.stderr));

    let (json, _) = setup.scripted(&["status", "--all", "--json"], &script)?;
    let value = status_json(&json);
    let names: Vec<_> = value["environments"]
        .as_array()
        .expect("environments")
        .iter()
        .map(|each| each["environment"].clone())
        .collect();
    assert_eq!(names, [serde_json::Value::Null, "staging".into()]);
    assert_eq!(
        (&value["environment"], &value["aliases"]),
        (&serde_json::Value::Null, &serde_json::json!([]))
    );
    assert_eq!(value["environments"][0]["ready"], true);
    assert_eq!(value["environments"][1]["ready"], false);
    assert_eq!(
        (&value["ready"], &value["error"]),
        (&false.into(), &"missing_binding".into())
    );
    assert!(!json.stdout.contains("ignored"));

    // Everything bound: status 0 and the sum of both environments.
    script
        .environments
        .get_mut(&Some("staging".to_owned()))
        .expect("staging")
        .bindings = [
        ("stage_token".to_owned(), BindingState::Ready),
        ("second".to_owned(), BindingState::Ready),
    ]
    .into();
    let (done, _) = setup.scripted(&["status", "--all"], &script)?;
    assert_eq!(done.code, Some(0));
    assert!(done.stdout.ends_with("  3 of 3 ready.\n"));
    assert!(done.stderr.is_empty());

    // No desktop: every environment is listed and none is checked.
    let mut offline = Setup::new()?;
    fs::write(
        offline.project.join(".env.oxidevault.staging"),
        "TEST_VALUE={{stage_token}}\n",
    )?;
    let done = exec(&mut offline, &["status", "--all"], &Desktop::Offline)?;
    assert_eq!(done.code, Some(3));
    assert_streams(&done, "status --all offline");
    golden("status-all-unavailable.stdout", &offline.normalized(&done.stdout));
    golden("status-all-unavailable.stderr", &offline.normalized(&done.stderr));
    let done = exec(&mut offline, &["status", "--all", "--json"], &Desktop::Offline)?;
    let value = status_json(&done);
    assert_eq!(value["error"], "desktop_unavailable");
    assert_eq!(value["environments"].as_array().map(Vec::len), Some(2));

    // `--all` reads every environment, so it takes no `--env`.
    let out = setup.cli(&["status", "--all", "--env", "staging"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());

    // No template at all: the document of that state, and status 2.
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    fs::remove_file(setup.project.join(".env.oxidevault.staging"))?;
    let out = setup.cli(&["status", "--all", "--json"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(status_json(&finished(out))["error"], "no_template");
    Ok(())
}

#[test]
fn projects_lists_the_open_vault_through_list_projects_and_no_value() -> io::Result<()> {
    let setup = Setup::new()?;
    let rows = vec![
        listed(
            "/synthetic/billing-jobs",
            None,
            &[("a", "A_KEY", true), ("b", "B_KEY", true)],
        ),
        listed(
            "/synthetic/shop-api",
            None,
            &[("db_user", "DB_USER", true), ("mail_token", "MAIL_TOKEN", false)],
        ),
        listed("/synthetic/shop-api", Some("staging"), &[("db_user", "DB_USER", true)]),
        ListedEnvironment {
            state: ProjectState::Paused,
            ..listed("/synthetic/tools", None, &[("t", "T_KEY", true)])
        },
        ListedEnvironment {
            state: ProjectState::Unreadable,
            ..listed("/synthetic/unreadable", None, &[])
        },
    ];
    let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    script.projects = Ok(rows.clone());
    let (done, seen) = setup.scripted(&["projects"], &script)?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert_eq!(seen, ["Authenticate", "ListProjects"]);
    assert_streams(&done, "projects");
    golden("projects.stdout", &done.stdout);
    assert!(done.stderr.is_empty());

    let (json, _) = setup.scripted(&["projects", "--json"], &script)?;
    assert_eq!(json.stdout.lines().count(), 1);
    let value: serde_json::Value = serde_json::from_str(&json.stdout).expect("one JSON document");
    // Rows come back in the shape of the `list_projects` answer, sorted as the protocol sorts.
    assert_eq!(value["truncated"], false);
    assert_eq!(value["projects"].as_array().map(Vec::len), Some(5));
    assert_eq!(value["projects"][1]["project"], "/synthetic/shop-api");
    assert_eq!(value["projects"][1]["aliases"][1]["state"], "missing");
    assert_eq!(value["projects"][3]["state"], "paused");
    assert!(value["projects"][0].get("environment").is_none());
    json.assert_no_value();

    // An empty vault, a refusal and a locked vault.
    script.projects = Ok(Vec::new());
    let (done, _) = setup.scripted(&["projects"], &script)?;
    assert_eq!(done.code, Some(0));
    assert!(done.stdout.contains("No project is bound in the open vault."));
    assert!(done.stderr.contains("Next: run `oxidevault-cli setup`"));
    script.projects = Err(Code::Locked);
    let (done, _) = setup.scripted(&["projects", "--json"], &script)?;
    assert_eq!(done.code, Some(3));
    let value: serde_json::Value = serde_json::from_str(&done.stdout).expect("one JSON document in an error state");
    assert_eq!(value["error"], "locked");
    assert_eq!(value["projects"], serde_json::json!([]));
    assert!(
        value["next_step"]
            .as_str()
            .is_some_and(|text| text.starts_with("Unlock the vault"))
    );
    assert!(
        done.stderr
            .starts_with("oxidevault-cli: locked\nNext: unlock the vault")
    );
    let (done, _) = setup.scripted(&["projects"], &script)?;
    assert_eq!((done.code, done.stdout.as_str()), (Some(3), ""));

    // A browser pair is refused, and the terminal is told how to pair again.
    script.projects = Ok(rows);
    let mut other_pair = script;
    other_pair.bearer = "a0".repeat(32);
    let (done, _) = setup.scripted(&["projects", "--json"], &other_pair)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&done.stdout).expect("document")["error"],
        "unpaired"
    );
    // The command takes no `--env` and no `--all`.
    for args in [&["projects", "--env", "staging"][..], &["projects", "--all"]] {
        assert_eq!(setup.cli(args).output()?.status.code(), Some(2));
    }
    Ok(())
}

#[test]
fn an_invalid_client_label_fails_before_any_file_or_socket_is_opened() -> io::Result<()> {
    let setup = Setup::new()?;
    // Neither a template nor a pair file is needed: the label is refused first, so the
    // error is the label's and not the template's.
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    let fixture: serde_json::Value = serde_json::from_str(include_str!(
        "../../oxidevault-access/tests/fixtures/client-labels.json"
    ))
    .expect("label fixture");
    let invalid: Vec<(String, String)> = fixture["invalid"]
        .as_array()
        .expect("invalid labels")
        .iter()
        .map(|case| {
            (
                case["label"].as_str().expect("label").to_owned(),
                case["kind"].as_str().expect("kind").to_owned(),
            )
        })
        // An environment variable cannot hold a NUL byte.
        .filter(|(label, _)| !label.contains('\0'))
        .collect();
    let commands: [&[&str]; 8] = [
        &["check"],
        &["status"],
        &["status", "--json"],
        &["projects"],
        &["setup"],
        &["pair"],
        &["run", "--", "/usr/bin/true"],
        &[
            "agent",
            "workflow-status",
            "--binding",
            "ci_status",
            "--ref",
            &"a".repeat(40),
        ],
    ];
    let mut refused = 0;
    for (label, kind) in &invalid {
        for args in commands {
            let out = setup.cli(args).env("OXIDEVAULT_CLIENT", label).output()?;
            assert_eq!(out.status.code(), Some(2), "{kind}: {args:?}");
            // Only `status --json` has a document to print.
            let document = args == ["status", "--json"];
            assert_eq!(out.stdout.is_empty(), !document, "{kind}: {args:?}");
            let stderr = String::from_utf8(out.stderr).expect("UTF-8 diagnostics");
            assert!(
                stderr.starts_with("oxidevault-cli: invalid client label\nNext: set OXIDEVAULT_CLIENT to 1 to 32"),
                "{kind}: {stderr}"
            );
            refused += 1;
        }
    }
    assert!(refused >= 8 * 5);
    // Nothing was created and nothing connected.
    assert!(!setup.root.join("clients").exists());
    assert!(matches!(
        setup.listener.as_ref().map(LocalListener::accept),
        Some(Err(err)) if err.kind() == io::ErrorKind::WouldBlock
    ));
    // The offline check contacts nothing, so it does not need a label.
    fs::write(setup.project.join(".env.oxidevault"), "A={{a}}\n")?;
    let out = setup
        .cli(&["check", "--offline"])
        .env("OXIDEVAULT_CLIENT", "Not Valid")
        .output()?;
    assert_eq!(out.status.code(), Some(0));
    Ok(())
}

/// A per-session token file the way the client keeps it, with the owner and mode the
/// shared credential module requires.
fn session_token(setup: &Setup, label: &str, bearer: &str) -> io::Result<()> {
    match fs::DirBuilder::new().mode(0o700).create(setup.root.join("clients")) {
        Err(err) if err.kind() != io::ErrorKind::AlreadyExists => return Err(err),
        _ => {}
    }
    credential::save(
        &setup.root.join("clients").join(label),
        &Bearer::new(bearer.to_owned())?,
    )
}

#[test]
fn a_client_label_selects_its_own_token_file_with_the_same_checks() -> io::Result<()> {
    let setup = Setup::new()?;
    let session = "b7".repeat(32);
    session_token(&setup, "editor-2", &session)?;
    // The desktop knows only the session's credential, so the default file is not enough.
    let script = Script {
        bearer: session.clone(),
        ..setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()))
    };
    let (done, _) = setup.scripted(&["status"], &script)?;
    assert_eq!(done.code, Some(3), "the default token file is a different client");
    let mut cmd = setup.cli(&["status"]);
    cmd.env("OXIDEVAULT_CLIENT", "editor-2");
    let mut seen = Vec::new();
    let done = setup.drive(&mut cmd, b"", |stream| {
        seen.extend(serve(stream, &script)?);
        Ok(())
    })?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(
        done.stdout.contains("  This terminal  paired as \"editor-2\"\n"),
        "{}",
        done.stdout
    );
    assert_eq!(seen, ["Authenticate", "CheckBindings"]);

    // The same checks as the default file: mode, link count and the private folder.
    let file = setup.root.join("clients/editor-2/terminal.pair");
    let unpaired = |setup: &Setup| -> io::Result<()> {
        let mut cmd = setup.cli(&["status", "--json"]);
        cmd.env("OXIDEVAULT_CLIENT", "editor-2");
        let done = setup.drive(&mut cmd, b"", |stream| serve(stream, &script).map(drop))?;
        assert_eq!(done.code, Some(3));
        assert_eq!(status_json(&done)["pair"], "unpaired");
        Ok(())
    };
    fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?;
    unpaired(&setup)?;
    fs::set_permissions(&file, fs::Permissions::from_mode(0o600))?;
    fs::hard_link(&file, setup.root.join("clients/editor-2/second-link"))?;
    unpaired(&setup)?;
    fs::remove_file(setup.root.join("clients/editor-2/second-link"))?;
    fs::set_permissions(setup.root.join("clients/editor-2"), fs::Permissions::from_mode(0o755))?;
    unpaired(&setup)?;
    fs::set_permissions(setup.root.join("clients/editor-2"), fs::Permissions::from_mode(0o700))?;
    let mut cmd = setup.cli(&["status"]);
    cmd.env("OXIDEVAULT_CLIENT", "editor-2");
    assert_eq!(
        setup
            .drive(&mut cmd, b"", |stream| serve(stream, &script).map(drop))?
            .code,
        Some(0)
    );
    // Another label has no file, so it is not paired.
    let mut cmd = setup.cli(&["status"]);
    cmd.env("OXIDEVAULT_CLIENT", "other");
    assert_eq!(
        setup
            .drive(&mut cmd, b"", |stream| serve(stream, &script).map(drop))?
            .code,
        Some(3)
    );
    Ok(())
}

#[test]
fn pair_and_setup_print_the_label_and_send_it_in_pair_begin() -> io::Result<()> {
    let setup = Setup::new()?;
    credential::remove(&setup.root)?;
    let token = "ae".repeat(32);
    for label in [Some("editor-2"), None] {
        let mut sent = Vec::new();
        let mut cmd = on_terminal(&setup, &["setup"]);
        match label {
            Some(label) => cmd.env("OXIDEVAULT_CLIENT", label),
            None => cmd.env_remove("OXIDEVAULT_CLIENT"),
        };
        let terminal = setup.answered(&mut cmd, b"135790\n", |operation| {
            Some(match operation {
                Operation::PairBegin { label, .. } => {
                    sent.push(label.clone());
                    Ok(ResultBody::PairCode { code: "135790".into() })
                }
                Operation::PairConfirm { .. } => Ok(ResultBody::Paired {
                    bearer: Bearer::new(token.clone()).expect("synthetic credential"),
                }),
                Operation::ShowProject { .. } => Ok(ResultBody::Shown),
                Operation::CheckBindings { .. } => Ok(ready(&["synthetic"])),
                _ => Err(Code::Denied),
            })
        })?;
        assert_eq!(sent.len(), 1);
        assert_eq!(
            sent[0].as_deref(),
            label,
            "the label is sent in pair_begin, and only then"
        );
        let done = terminal_done(&setup, terminal)?;
        assert_eq!(done.code, Some(0), "{}", done.stderr);
        match label {
            Some(label) => {
                // The terminal shows the label beside the code, and both streams name it.
                assert!(done.stdout.contains(&format!("Client label: {label}")));
                assert!(done.stderr.contains(&format!("Terminal paired as \"{label}\".")));
                assert!(done.stderr.starts_with("This terminal is not paired."));
                assert!(strip_colour(&done.stdout).contains(&format!("This terminal  paired as \"{label}\"")));
                assert_eq!(
                    credential::load(&setup.root.join("clients").join(label))?.expose(),
                    token
                );
                // The default token file was not touched.
                assert!(credential::load(&setup.root).is_err());
            }
            None => {
                assert!(!done.stdout.contains("Client label"));
                assert!(done.stderr.contains("Terminal paired.\n"));
                assert!(credential::load(&setup.root).is_ok());
            }
        }
        assert!(!done.stdout.contains(&token) && !done.stderr.contains(&token));
        credential::remove(&setup.root).ok();
    }
    Ok(())
}

#[test]
fn run_says_on_stderr_whether_the_desktop_approved_or_a_grant_covered_the_request() -> io::Result<()> {
    let setup = Setup::new()?;
    // The child lists the names of its environment and nothing else.
    let list = [
        "run",
        "--",
        "/bin/sh",
        "-c",
        "test -n \"$TEST_VALUE\" && /usr/bin/env | /usr/bin/cut -d= -f1",
    ];
    let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let (approved, _) = setup.scripted(&list, &script)?;
    assert_eq!(approved.code, Some(0), "{}", approved.stderr);
    assert_eq!(approved.stderr, format!("{WAITING}\nApproved. Running /bin/sh\n"));

    // 1_800_000_000 is 08:00 UTC. The zone is the caller's, so a New York caller reads 03:00.
    script.release = Release::Granted {
        expires_at: 1_800_000_000,
        used: 8,
        use_limit: 100,
    };
    let (granted, seen) = setup.scripted(&list, &script)?;
    assert_eq!(granted.code, Some(0), "{}", granted.stderr);
    assert_eq!(seen, ["Authenticate", "Launch", "LaunchAck"]);
    assert_eq!(
        granted.stderr,
        // A grant answers at once and nobody is asked, so nothing claims to wait.
        "Covered by a grant until 08:00 (use 8 of 100). Running /bin/sh\n"
    );
    let mut cmd = setup.cli(&list);
    cmd.env("TZ", "America/New_York");
    let local = setup.drive(&mut cmd, b"", |stream| serve(stream, &script).map(drop))?;
    assert!(
        local.stderr.contains("Covered by a grant until 03:00 (use 8 of 100)."),
        "{}",
        local.stderr
    );

    // Nothing about the grant reaches the child or stdout: the child's environment is the
    // same as under an approval, and its stdout holds only names.
    assert_eq!(granted.stdout, approved.stdout);
    for line in granted.stdout.lines() {
        let lower = line.to_ascii_lowercase();
        for word in ["grant", "release", "expire", "use_limit", "1800000000"] {
            assert!(!lower.contains(word), "{line}");
        }
    }
    assert!(granted.stdout.lines().any(|line| line == "TEST_VALUE"));
    granted.assert_no_value();
    Ok(())
}

#[test]
fn json_prints_one_document_for_an_invalid_client_label_and_an_unreadable_folder() -> io::Result<()> {
    let setup = Setup::new()?;

    // An invalid client label: one document, the same status, the reason on stderr.
    let out = setup
        .cli(&["status", "--json"])
        .env("OXIDEVAULT_CLIENT", "not/a label")
        .output()?;
    assert_eq!(out.status.code(), Some(2));
    let done = finished(out);
    assert_eq!(done.stdout.lines().count(), 1);
    let value = status_json(&done);
    assert_eq!(value["ready"], false);
    assert_eq!(value["error"], "transport_error");
    assert!(done.stderr.contains("invalid client label"));

    // A working directory that was deleted under the process.
    let gone = setup.project.join("gone");
    fs::create_dir(&gone)?;
    // The shell removes its own working directory, then replaces itself with the client.
    let mut command = Command::new("/bin/sh");
    command
        .current_dir(&gone)
        .args([
            "-c",
            "/bin/rmdir \"$PWD\" && exec \"$0\" status --json",
            env!("CARGO_BIN_EXE_oxidevault-cli"),
        ])
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root)
        .env("TZ", "UTC");
    let out = command.output()?;
    assert_eq!(out.status.code(), Some(2));
    let done = finished(out);
    assert_eq!(done.stdout.lines().count(), 1);
    assert_eq!(status_json(&done)["ready"], false);
    Ok(())
}
