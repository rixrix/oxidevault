//! Subprocess checks of the guidance the terminal binary gives: help, `status`, `setup`,
//! environments, the waiting line and the next step for each state. A scripted broker
//! stands in for the desktop over the OS-verified transport. Every value is synthetic.
// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]

#![cfg(target_os = "macos")]

#[path = "fixtures/harness.rs"]
#[allow(dead_code, reason = "each test binary uses a part of the shared harness")]
mod harness;

use std::collections::BTreeMap;
use std::fs;
use std::io::{self, ErrorKind};
use std::os::unix::fs::PermissionsExt as _;
use std::os::unix::net::UnixStream;
use std::process::{Command, Stdio};
use std::thread::sleep;
use std::time::{Duration, Instant};

use oxidevault_access::credential;
use oxidevault_access::protocol::{
    Bearer, BindingState, Code, Operation, Reply, ResultBody, read_request, write_reply,
};
use oxidevault_access::transport::LocalListener;

use harness::scripted_broker::{Script, serve};
use harness::{Done, LITERAL, MARKER, Setup, WAITING, ready, session, status_json};

/// The alias table of a result, one row for each declaration, as the CLI aligns it.
fn rows(rows: &[(&str, &str, &str)]) -> String {
    let mut text = String::from("  Alias          Key            State\n");
    for (alias, key, state) in rows {
        text.push_str(&format!("  {alias:<15}{key:<15}{state}\n"));
    }
    text
}

/// The sections `check` prints above the aliases.
fn template(environment: Option<&str>) -> String {
    let file = environment.map_or_else(
        || ".env.oxidevault".to_owned(),
        |name| format!(".env.oxidevault.{name}"),
    );
    format!(
        "\n  Template       valid\n  Environment    {}  ({file})\n\n",
        environment.unwrap_or("default")
    )
}

/// What `setup` prints on stdout once every alias is ready.
fn setup_result(setup: &Setup, environment: Option<&str>, listed: &[(&str, &str, &str)], command: &str) -> String {
    let file = environment.map_or_else(
        || ".env.oxidevault".to_owned(),
        |name| format!(".env.oxidevault.{name}"),
    );
    format!(
        "\n  This terminal  paired\n\n  Project        {}\n  Environment    {}  ({file})\n\n{}\n  {n} of {n} ready.\n\n  \
         Try            {command}\n",
        setup.project.display(),
        environment.unwrap_or("default"),
        rows(listed),
        n = listed.len()
    )
}

/// The four connection rows of `status`.
fn status_head(desktop: &str, access: &str, vault: &str, pair: &str) -> String {
    format!(
        "\n  Desktop        {desktop}\n  Local access   {access}\n  Vault          {vault}\n  This terminal  {pair}\n"
    )
}

#[test]
fn every_command_has_help_with_one_example() -> io::Result<()> {
    let setup = Setup::new()?;
    for command in [
        &[][..],
        &["check"],
        &["scan"],
        &["status"],
        &["projects"],
        &["setup"],
        &["pair"],
        &["run"],
        &["git-credential"],
        &["agent"],
        &["agent", "workflow-status"],
    ] {
        let mut texts = Vec::new();
        for flag in ["--help", "-h"] {
            let out = setup.cli(command).arg(flag).output()?;
            assert_eq!(out.status.code(), Some(0), "{command:?}");
            assert!(out.stderr.is_empty());
            texts.push(String::from_utf8(out.stdout).expect("UTF-8 help"));
        }
        assert_eq!(texts[0], texts[1]);
        assert_eq!(texts[0].matches("Example").count(), 1, "{command:?}");
        assert!(texts[0].contains("Usage:"));
        assert_eq!(texts[0].contains("First time:"), command.is_empty());
    }
    let top = String::from_utf8(setup.cli(&["--help"]).output()?.stdout).expect("UTF-8 help");
    for step in [
        "enable it for the vault",
        "oxidevault-cli setup",
        "oxidevault-cli run -- /bin/pwd",
    ] {
        assert!(top.contains(step));
    }
    // Help contacts nothing and reads no template.
    assert!(
        matches!(setup.listener.as_ref().map(LocalListener::accept), Some(Err(e)) if e.kind() == ErrorKind::WouldBlock)
    );
    Ok(())
}

/// The one example line of a help text.
fn example(help: &str) -> String {
    let (_, after) = help.split_once("Example:\n").expect("an example");
    after.lines().next().expect("an example line").trim().to_owned()
}

#[test]
fn every_help_names_its_usage_flags_and_an_example_that_runs_under_the_minimal_environment() -> io::Result<()> {
    let setup = Setup::new()?;
    // The flags each command documents are the flags it accepts, and no others.
    for (command, flags) in [
        (&["check"][..], &["--offline", "--env", "-h, --help"][..]),
        (
            &["scan"],
            &["--command", "--home", "--exact", "--env", "--json", "-h, --help"],
        ),
        (&["status"], &["--json", "--all", "--env", "-h, --help"]),
        (&["projects"], &["--json", "-h, --help"]),
        (&["setup"], &["--env", "-h, --help"]),
        (&["run"], &["--env", "-h, --help"]),
        (&["pair"], &["-h, --help"]),
    ] {
        let help = String::from_utf8(setup.cli(command).arg("--help").output()?.stdout).expect("UTF-8 help");
        assert!(
            help.starts_with(&format!("Usage:\n  oxidevault-cli {}", command[0])),
            "{command:?}"
        );
        for flag in flags {
            assert!(help.contains(&format!("\n  {flag}")), "{command:?} lists {flag}");
        }
        assert!(example(&help).contains("oxidevault-cli"), "{command:?}");
    }

    // The examples of `run` execute for real, from a shell with the minimal environment, with
    // both templates in place. The child prints a word and no value.
    fs::write(setup.project.join(".env.oxidevault"), "API_TOKEN={{synthetic}}\n")?;
    fs::write(
        setup.project.join(".env.oxidevault.staging"),
        "API_TOKEN={{synthetic}}\n",
    )?;
    let mut script = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    for environment in [None, Some("staging".to_owned())] {
        let mut known = harness::scripted_broker::Environment {
            bindings: [("synthetic".to_owned(), BindingState::Ready)].into(),
            release: Ok([("API_TOKEN".to_owned(), MARKER.to_owned())].into()),
        };
        std::mem::swap(
            script
                .environments
                .entry(environment)
                .or_insert_with(|| harness::scripted_broker::Environment {
                    bindings: BTreeMap::new(),
                    release: Err(Code::MissingBinding),
                }),
            &mut known,
        );
    }
    let mut tried = 0;
    for command in [&[][..], &["run"]] {
        let help = String::from_utf8(setup.cli(command).arg("--help").output()?.stdout).expect("UTF-8 help");
        let line = example(&help);
        let line = line.replacen(
            "oxidevault-cli",
            &format!("'{}'", env!("CARGO_BIN_EXE_oxidevault-cli")),
            1,
        );
        let mut cmd = Command::new("/usr/bin/env");
        cmd.args(["-i", "PATH=/usr/bin:/bin:/usr/sbin:/sbin", "HOME=/synthetic-home"])
            .arg(format!("OXIDEVAULT_ACCESS_DIR={}", setup.root.display()))
            .args(["/bin/sh", "-c", &line])
            .current_dir(&setup.project);
        let done = setup.drive(&mut cmd, b"", |stream| serve(stream, &script).map(drop))?;
        assert_eq!(done.code, Some(0), "{line}: {}", done.stderr);
        assert_eq!(done.stdout, "API_TOKEN is set\n", "{line}");
        done.assert_no_value();
        tried += 1;
    }
    assert_eq!(tried, 2);
    Ok(())
}

#[test]
fn unknown_input_fails_and_points_to_help() -> io::Result<()> {
    let setup = Setup::new()?;
    for (args, help) in [
        (&[][..], "oxidevault-cli --help"),
        (&["bogus"], "oxidevault-cli --help"),
        (&["--bogus"], "oxidevault-cli --help"),
        (&["check", "--other"], "oxidevault-cli check --help"),
        (&["check", "--offline", "--offline"], "oxidevault-cli check --help"),
        (&["check", "--json"], "oxidevault-cli check --help"),
        (&["status", "--offline"], "oxidevault-cli status --help"),
        (&["status", "--env"], "oxidevault-cli status --help"),
        (&["setup", "extra"], "oxidevault-cli setup --help"),
        (&["pair", "extra"], "oxidevault-cli pair --help"),
        (&["run"], "oxidevault-cli run --help"),
        (&["run", "--"], "oxidevault-cli run --help"),
        (&["run", "--json", "--", "/usr/bin/true"], "oxidevault-cli run --help"),
        (&["agent"], "oxidevault-cli agent --help"),
        (&["agent", "other"], "oxidevault-cli agent --help"),
        (&["agent", "show"], "oxidevault-cli agent --help"),
        (&["agent", "show", "unknown"], "oxidevault-cli agent --help"),
        (&["agent", "show", "skill", "extra"], "oxidevault-cli agent --help"),
        (
            &["agent", "workflow-status", "--binding", "ci-status", "--ref", "0"],
            "oxidevault-cli agent workflow-status --help",
        ),
    ] {
        let out = setup.cli(args).output()?;
        assert_eq!(out.status.code(), Some(2), "{args:?}");
        assert!(out.stdout.is_empty());
        assert!(String::from_utf8_lossy(&out.stderr).contains(help), "{args:?}");
    }
    Ok(())
}

#[test]
fn an_invalid_environment_name_fails_before_any_file_or_socket() -> io::Result<()> {
    let setup = Setup::new()?;
    // No template exists, so a command that got as far as the file would report that instead.
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    // The file a path-escaping name would select exists and must never be read.
    fs::write(setup.project.join("../x"), "KEY=1\n")?;
    let long = "a".repeat(33);
    for name in [
        "../x",
        "..",
        "a/b",
        "",
        "Prod",
        "-lead",
        "_lead",
        "a.b",
        "é",
        long.as_str(),
    ] {
        for command in [
            &["check", "--env", name][..],
            &["check", "--offline", "--env", name],
            &["status", "--env", name],
            &["status", "--json", "--env", name],
            &["setup", "--env", name],
            &["run", "--env", name, "--", "/usr/bin/true"],
        ] {
            let out = setup.cli(command).output()?;
            assert_eq!(out.status.code(), Some(2), "{command:?}");
            assert!(out.stdout.is_empty());
            assert_eq!(
                String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
                "oxidevault-cli: invalid environment name\nNext: choose a name of 1 to 32 characters: lowercase letters, \
                 digits, '-' and\n      '_', starting with a letter or digit.\n",
                "{command:?}"
            );
        }
    }
    assert!(
        matches!(setup.listener.as_ref().map(LocalListener::accept), Some(Err(e)) if e.kind() == ErrorKind::WouldBlock)
    );
    // A valid name is looked for, and only then is the missing file reported.
    let out = setup.cli(&["check", "--offline", "--env", "staging"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(
        String::from_utf8_lossy(&out.stderr).contains("cannot open .env.oxidevault.staging in the working directory")
    );
    Ok(())
}

#[test]
fn an_environment_selects_its_template_and_scopes_every_request() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault.staging"),
        "TEST_VALUE={{stage_token}}\n",
    )?;
    let offline = setup.cli(&["check", "--offline", "--env", "staging"]).output()?;
    assert_eq!(
        String::from_utf8(offline.stdout).expect("UTF-8 result"),
        format!(
            "{}{}\n  1 declared, not checked (offline).\n",
            template(Some("staging")),
            rows(&[("stage_token", "TEST_VALUE", "not checked")])
        )
    );

    // The broker knows only the staging environment. The default one must not answer for it.
    let staging = setup.script(Some("staging"), &[("stage_token", BindingState::Ready)], Ok(()));
    let (done, seen) = setup.scripted(&["check", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        format!(
            "{}{}\n  1 of 1 ready.\n",
            template(Some("staging")),
            rows(&[("stage_token", "TEST_VALUE", "ready")])
        )
    );
    assert_eq!(seen, ["Authenticate", "CheckBindings staging"]);

    let (done, seen) = setup.scripted(&["check"], &staging)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(
        done.stdout,
        format!(
            "{}{}\n  0 of 1 ready.\n",
            template(None),
            rows(&[("synthetic", "TEST_VALUE", "not bound")])
        )
    );
    assert_eq!(seen, ["Authenticate", "CheckBindings"]);

    let (done, seen) = setup.scripted(&["status", "--json", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(status_json(&done)["environment"], "staging");
    assert_eq!(seen, ["Authenticate", "CheckBindings staging"]);

    let (done, seen) = setup.scripted(&["setup", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        setup_result(
            &setup,
            Some("staging"),
            &[("stage_token", "TEST_VALUE", "ready")],
            "oxidevault-cli run --env staging -- /bin/pwd"
        )
    );
    assert_eq!(seen, ["Authenticate", "ShowProject staging", "CheckBindings staging"]);

    let (done, seen) = setup.scripted(
        &[
            "run",
            "--env",
            "staging",
            "--",
            "/bin/sh",
            "-c",
            "test -n \"$TEST_VALUE\"",
        ],
        &staging,
    )?;
    assert_eq!(done.code, Some(0));
    assert_eq!(seen, ["Authenticate", "Launch staging", "LaunchAck"]);
    done.assert_no_value();

    // After the separator the flag belongs to the child, and the default environment is used.
    let (done, seen) = setup.scripted(&["run", "--", "/usr/bin/true", "--env", "staging"], &staging)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(seen, ["Authenticate", "Launch", "CheckBindings"]);
    Ok(())
}

#[test]
fn status_reports_every_fact_in_order_and_matches_the_schema() -> io::Result<()> {
    let setup = Setup::new()?;
    let all_ready = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    let (done, seen) = setup.scripted(&["status"], &all_ready)?;
    assert_eq!(done.code, Some(0));
    let project_block = format!(
        "\n  Project        {}\n  Environment    default  (.env.oxidevault)\n\n",
        setup.project.display()
    );
    assert_eq!(
        done.stdout,
        format!(
            "{}{project_block}{}\n  1 of 1 ready.\n",
            status_head("reachable", "on", "unlocked", "paired"),
            rows(&[("synthetic", "TEST_VALUE", "ready")])
        )
    );
    assert!(done.stderr.is_empty());
    assert_eq!(seen, ["Authenticate", "CheckBindings"]);

    let (done, _) = setup.scripted(&["status", "--json"], &all_ready)?;
    assert_eq!(done.code, Some(0));
    // The document is compared parsed: key order is not part of the contract.
    assert_eq!(
        status_json(&done),
        serde_json::json!({
            "desktop": "reachable", "access": "enabled", "vault": "unlocked", "pair": "paired",
            "project": setup.project.to_str().expect("UTF-8 path"), "environment": null,
            "aliases": [{"name": "synthetic", "key": "TEST_VALUE", "state": "ready"}],
            "ready": true, "error": null, "next_step": null
        })
    );
    assert_eq!(done.stdout.lines().count(), 1, "one line when piped");

    let one_missing = setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()));
    let (done, _) = setup.scripted(&["status", "--json"], &one_missing)?;
    assert_eq!(done.code, Some(3));
    let value = status_json(&done);
    assert_eq!(value["aliases"][0]["state"], "missing");
    assert_eq!(value["ready"], false);
    assert_eq!(value["error"], "missing_binding");
    assert!(done.stderr.contains("Not bound: synthetic."));

    let mut other_pair = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    other_pair.bearer = "a0".repeat(32);
    let (done, _) = setup.scripted(&["status", "--json"], &other_pair)?;
    assert_eq!(done.code, Some(3));
    let value = status_json(&done);
    assert_eq!(
        (&value["desktop"], &value["pair"], &value["vault"]),
        (&"reachable".into(), &"unpaired".into(), &"unknown".into())
    );
    assert_eq!(value["aliases"][0]["state"], "unchecked");

    for (code, access, vault, message) in [
        (Code::Locked, "enabled", "locked", "locked"),
        (Code::Disabled, "disabled", "unknown", "disabled"),
        (Code::Suspended, "suspended", "unknown", "suspended"),
    ] {
        let words = |access: &'static str| -> &'static str {
            match access {
                "enabled" => "on",
                "disabled" => "off",
                other => other,
            }
        };
        let done = setup.answered(&mut setup.cli(&["status", "--json"]), b"", |_| Some(Err(code)))?;
        assert_eq!(done.code, Some(3));
        let value = status_json(&done);
        assert_eq!(
            (&value["access"], &value["vault"], &value["pair"]),
            (&access.into(), &vault.into(), &"paired".into())
        );
        assert_eq!(value["aliases"][0]["state"], "unchecked");
        assert!(done.stderr.starts_with(&format!("oxidevault-cli: {message}\nNext: ")));
        let text = setup.answered(&mut setup.cli(&["status"]), b"", |_| Some(Err(code)))?;
        assert_eq!(text.code, Some(3));
        assert_eq!(
            text.stdout,
            format!(
                "{}\n  Project        {}\n  Environment    default  (.env.oxidevault)\n\n  Aliases        1 declared, not \
                 checked\n",
                status_head("reachable", words(access), vault, "paired"),
                setup.project.display()
            )
        );
    }

    // An invalid template is reported as input, with status 2. In text nothing is printed
    // on stdout. With `--json` stdout holds the document of that state, and stderr the message.
    fs::write(
        setup.project.join(".env.oxidevault.bad"),
        format!("KEY=prefix{{{{{MARKER}}}}}\n"),
    )?;
    let out = setup.cli(&["status", "--env", "bad"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert!(out.stdout.is_empty());
    assert!(!String::from_utf8_lossy(&out.stderr).contains(MARKER));
    let out = setup.cli(&["status", "--json", "--env", "bad"]).output()?;
    assert_eq!(out.status.code(), Some(2));
    let done = Done {
        signal: None,
        code: out.status.code(),
        stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
        stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
    };
    let value = status_json(&done);
    assert_eq!(
        (&value["error"], &value["environment"]),
        (&"invalid_template".into(), &"bad".into())
    );
    assert!(done.stderr.starts_with("oxidevault-cli: line 1, key KEY: "));
    Ok(())
}

#[test]
fn an_unreachable_desktop_prints_the_socket_path_and_the_sandbox_hint() -> io::Result<()> {
    let mut setup = Setup::new()?;
    let folder = setup.root.join("ipc");
    let socket = folder.join("broker.sock");
    let next = format!(
        "Next: open OxideVault, unlock the vault and check that local access is on.\nHint: inside a coding tool's sandbox, allow \
         this socket path in the tool's\n      settings:\n      {}\n",
        socket.display()
    );
    // First with the socket folder closed to this user, as a sandbox leaves it. Then with no desktop listening.
    fs::set_permissions(&folder, fs::Permissions::from_mode(0o000))?;
    for listening in [true, false] {
        if !listening {
            fs::set_permissions(&folder, fs::Permissions::from_mode(0o700))?;
            setup.listener = None;
            assert!(!socket.exists());
        }
        for command in [
            &["run", "--", "/usr/bin/true"][..],
            &[
                "agent",
                "workflow-status",
                "--binding",
                "ci_status",
                "--ref",
                &"0".repeat(40),
            ],
            &["setup"],
        ] {
            let out = setup.cli(command).output()?;
            assert_eq!(out.status.code(), Some(3), "{command:?}");
            assert!(out.stdout.is_empty());
            assert_eq!(
                String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
                format!("oxidevault-cli: OxideVault is not accepting requests\n{next}")
            );
        }
        // `check` keeps its syntax result and status, and explains on stderr.
        let out = setup.cli(&["check"]).output()?;
        assert_eq!(out.status.code(), Some(0));
        assert_eq!(
            String::from_utf8(out.stdout).expect("UTF-8 result"),
            format!(
                "{}{}\n  1 declared, not checked (OxideVault is not accepting requests).\n",
                template(None),
                rows(&[("synthetic", "TEST_VALUE", "not checked")])
            )
        );
        assert_eq!(String::from_utf8(out.stderr).expect("UTF-8 diagnostics"), next);

        let out = setup.cli(&["status", "--json"]).output()?;
        assert_eq!(out.status.code(), Some(3));
        let done = Done {
            signal: None,
            code: out.status.code(),
            stdout: String::from_utf8(out.stdout).expect("UTF-8 output"),
            stderr: String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        };
        let value = status_json(&done);
        assert_eq!(
            (&value["desktop"], &value["access"], &value["vault"]),
            (&"unreachable".into(), &"unknown".into(), &"unknown".into())
        );
        assert_eq!(value["aliases"][0]["state"], "unchecked");
        assert!(done.stderr.ends_with(&next));
    }
    Ok(())
}

#[test]
fn every_terminal_state_names_its_next_step_and_keeps_its_status() -> io::Result<()> {
    let setup = Setup::new()?;
    let run = ["run", "--", "/usr/bin/true"];
    for (code, status, message, next) in [
        (Code::Locked, 3, "locked", "Next: unlock the vault in OxideVault"),
        (
            Code::Suspended,
            3,
            "suspended",
            "Next: resume local access in the Local access screen",
        ),
        (
            Code::Disabled,
            3,
            "disabled",
            "Next: enable local access in the Local access screen",
        ),
        (
            Code::Busy,
            3,
            "busy",
            "Next: answer a waiting request in OxideVault, then run this again. It holds one\n      request per client and eight in total.\n",
        ),
        (
            Code::Unavailable,
            3,
            "OxideVault is not accepting requests",
            "allow this socket path in the tool's",
        ),
        (
            Code::Denied,
            4,
            "denied",
            "The request was denied in OxideVault.\nNext: stop here. Do not retry the denied request.\n",
        ),
        (
            Code::Expired,
            4,
            "expired",
            "The request was not answered in time. OxideVault may have been busy with another\nrequest.\nNext: run this again and answer in OxideVault.",
        ),
        (Code::Cancelled, 4, "cancelled", "Next: run this again."),
        (
            Code::PlanChanged,
            4,
            "plan changed",
            "The project or a binding changed since the request, so a new approval is needed.",
        ),
        (
            Code::BindingChanged,
            4,
            "binding changed",
            "The project or a binding changed since the request, so a new approval is needed.",
        ),
        (
            Code::InvalidTemplate,
            2,
            "invalid request",
            "Next: correct the project template.",
        ),
        (
            Code::UnsupportedVersion,
            5,
            "this CLI speaks version 4 and the desktop is older",
            "Next: use the CLI and the desktop from the same release.",
        ),
    ] {
        let script = setup.script(None, &[("synthetic", BindingState::Ready)], Err(code));
        let (done, seen) = setup.scripted(&run, &script)?;
        assert_eq!(done.code, Some(status), "{message}");
        assert!(done.stdout.is_empty());
        assert!(
            done.stderr.starts_with(&format!("oxidevault-cli: {message}\n")),
            "{}",
            done.stderr
        );
        assert!(done.stderr.contains(next), "{}", done.stderr);
        // Every state that is not ready names one next step on its own line.
        assert_eq!(
            done.stderr.lines().filter(|line| line.starts_with("Next: ")).count(),
            1,
            "{}",
            done.stderr
        );
        assert_eq!(seen, ["Authenticate", "Launch"]);

        // The lookup reports the same state with the same status.
        let lookup = [
            "agent",
            "workflow-status",
            "--binding",
            "ci_status",
            "--ref",
            &"a".repeat(40),
        ];
        let done = setup.answered(&mut setup.cli(&lookup), b"", |_| Some(Err(code)))?;
        assert_eq!(done.code, Some(status), "{message}");
        assert!(done.stderr.contains(next));
    }

    // A refused launch names the aliases that are not bound, and where to bind them.
    let unbound = setup.script(None, &[("synthetic", BindingState::Missing)], Err(Code::MissingBinding));
    let (done, seen) = setup.scripted(&run, &unbound)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(
        done.stderr,
        "oxidevault-cli: missing binding\nNot bound: synthetic.\nNext: bind them under this \
             project in the Local access screen of OxideVault, or\n      run `oxidevault-cli setup`.\n"
    );
    assert_eq!(seen, ["Authenticate", "Launch", "CheckBindings"]);
    let (done, _) = setup.scripted(&["check"], &unbound)?;
    assert_eq!(done.code, Some(3));
    assert!(
        done.stderr
            .contains("Not bound: synthetic.\nNext: bind them under this project")
    );

    // A credential the desktop does not know.
    let mut other_pair = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    other_pair.bearer = "a0".repeat(32);
    let (done, _) = setup.scripted(&run, &other_pair)?;
    assert_eq!(done.code, Some(3));
    assert_eq!(
        done.stderr,
        "oxidevault-cli: unpaired\nNext: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
    );
    let (done, _) = setup.scripted(&["check"], &other_pair)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        format!(
            "{}{}\n  1 declared, not checked (unpaired).\n",
            template(None),
            rows(&[("synthetic", "TEST_VALUE", "not checked")])
        )
    );
    assert!(done.stderr.contains("oxidevault-cli setup"));

    // An invalid template never reaches the desktop.
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!("KEY=first\nKEY={MARKER}\n"),
    )?;
    let out = setup.cli(&run).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        "oxidevault-cli: line 2, key KEY: duplicate key\nNext: correct that line in .env.oxidevault. Each line \
         is KEY=value or\n      KEY={{alias}}.\n"
    );
    fs::remove_file(setup.project.join(".env.oxidevault"))?;
    let out = setup.cli(&run).output()?;
    assert_eq!(out.status.code(), Some(2));
    assert_eq!(
        String::from_utf8(out.stderr).expect("UTF-8 diagnostics"),
        "oxidevault-cli: cannot open .env.oxidevault in the working directory\nNext: run this in the project \
         folder, or create .env.oxidevault there with one\n      line per value, such as API_TOKEN={{api_token}}.\n"
    );
    Ok(())
}

// @see docs/specs/410-agent-tools/spec.md [FR-6] [NFR-1]
// @see docs/specs/410-agent-tools/design.md [DES-LOOKUP]
#[test]
fn the_waiting_line_is_printed_once_without_control_characters() -> io::Result<()> {
    let setup = Setup::new()?;
    let approve = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    // The child compares the value itself and reports only success.
    // The expected value is an argument: the child receives none of the caller's variables.
    let mut cmd = setup.cli(&[
        "run",
        "--",
        "/bin/sh",
        "-c",
        "test \"$TEST_VALUE\" = \"$1\"",
        "sh",
        MARKER,
    ]);
    let mut seen = Vec::new();
    let approved = setup.drive(&mut cmd, b"", |stream| {
        seen.extend(serve(stream, &approve)?);
        Ok(())
    })?;
    assert_eq!(approved.code, Some(0), "the child received the released value");
    // The waiting line once, then whether the request was approved. No argument is named.
    assert_eq!(approved.stderr, format!("{WAITING}\nApproved. Running /bin/sh\n"));
    assert!(approved.stdout.is_empty());
    approved.assert_no_value();
    assert_eq!(seen, ["Authenticate", "Launch", "LaunchAck"]);

    let lookup = [
        "agent",
        "workflow-status",
        "--binding",
        "ci_status",
        "--ref",
        &"B".repeat(40),
    ];
    let done = setup.answered(&mut setup.cli(&lookup), b"", |operation| {
        assert!(matches!(operation, Operation::WorkflowStatus { binding, revision, .. }
            if binding == "ci_status" && *revision == "b".repeat(40)));
        // A person answers in the desktop, which takes a moment.
        sleep(Duration::from_millis(900));
        Some(Ok(ResultBody::Workflow {
            status: "completed".into(),
            conclusion: Some("failure".into()),
            failed_job: Some("synthetic-job".into()),
        }))
    })?;
    assert_eq!(done.code, Some(0));
    assert_eq!(done.stderr, format!("{WAITING}\n"));
    // Key order depends on how the workspace builds the JSON library, so compare the parsed object.
    assert_eq!(
        serde_json::from_str::<serde_json::Value>(&done.stdout).expect("one JSON object"),
        serde_json::json!({"conclusion": "failure", "failed_job": "synthetic-job", "status": "completed"})
    );
    assert!(done.stdout.ends_with('\n'));

    // Commands that ask for no decision never print it.
    for command in [&["check"][..], &["status"], &["setup"]] {
        let (done, _) = setup.scripted(command, &approve)?;
        assert_eq!(done.code, Some(0));
        assert!(!done.stderr.contains("Waiting"));
    }
    Ok(())
}

#[test]
fn the_waiting_line_is_printed_once_on_a_real_terminal() -> io::Result<()> {
    let setup = Setup::new()?;
    let approve = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    // macOS script(1) gives the client a terminal for stdin, stdout and stderr, and
    // copies what the terminal shows to its own stdout.
    let mut cmd = Command::new("/usr/bin/script");
    cmd.args(["-q", "/dev/null", env!("CARGO_BIN_EXE_oxidevault-cli")])
        .args(["run", "--", "/bin/sh", "-c", "test -t 2 && test -n \"$TEST_VALUE\""])
        .current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root);
    let done = setup.drive(&mut cmd, b"", |stream| serve(stream, &approve).map(drop))?;
    assert_eq!(done.code, Some(0), "the child saw a terminal on stderr and its value");
    assert_eq!(done.stdout.matches(WAITING).count(), 1, "{:?}", done.stdout);
    // The terminal turns the line feed into CR LF. Nothing else is a control character.
    assert!(
        done.stdout.chars().all(|c| !c.is_control() || c == '\r' || c == '\n'),
        "{:?}",
        done.stdout
    );
    done.assert_no_value();
    Ok(())
}

#[test]
fn setup_reports_each_alias_once_as_it_becomes_ready() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!("PORT={LITERAL}\nA={{{{first}}}}\nB={{{{second}}}}\nC={{{{first}}}}\n"),
    )?;
    let (mut polls, mut shown) = (0, 0);
    let done = setup.answered(&mut setup.cli(&["setup"]), b"", |operation| {
        Some(match operation {
            Operation::ShowProject { project, environment } => {
                assert_eq!(std::path::Path::new(project), setup.project);
                assert!(environment.is_none());
                shown += 1;
                Ok(ResultBody::Shown)
            }
            Operation::CheckBindings { .. } => {
                polls += 1;
                let state = |ready| {
                    if ready {
                        BindingState::Ready
                    } else {
                        BindingState::Missing
                    }
                };
                match polls {
                    // The project is not added yet, then an earlier request is open.
                    1 => Err(Code::MissingBinding),
                    2 => Err(Code::Busy),
                    _ => Ok(ResultBody::Bindings {
                        bindings: BTreeMap::from([
                            ("first".to_owned(), state(polls >= 6)),
                            ("second".to_owned(), state(polls >= 3)),
                        ]),
                    }),
                }
            }
            _ => Err(Code::WrongCapability),
        })
    })?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert_eq!(
        done.stdout,
        setup_result(
            &setup,
            None,
            &[
                ("second", "B", "ready"),
                ("first", "A", "ready"),
                ("first", "C", "ready"),
            ],
            "oxidevault-cli run -- /bin/pwd",
        )
    );
    assert_eq!(
        done.stderr,
        "The project is shown in the Local access screen of OxideVault.\nBind each alias there. Each one is listed \
         here when it is ready.\nPress Ctrl-C to stop.\nEvery alias is ready.\n"
    );
    assert_eq!((polls, shown), (6, 1));
    done.assert_no_value();
    Ok(())
}

#[test]
fn setup_completes_at_once_without_aliases_and_keeps_polling_when_busy() -> io::Result<()> {
    let setup = Setup::new()?;
    let mut busy = setup.script(None, &[("synthetic", BindingState::Ready)], Ok(()));
    busy.show = Err(Code::Busy);
    let (done, seen) = setup.scripted(&["setup"], &busy)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        setup_result(
            &setup,
            None,
            &[("synthetic", "TEST_VALUE", "ready")],
            "oxidevault-cli run -- /bin/pwd"
        )
    );
    assert_eq!(
        done.stderr,
        "OxideVault is busy with an earlier request.\nNext: answer it in the desktop. This command keeps \
         checking.\nEvery alias is ready.\n"
    );
    assert_eq!(seen, ["Authenticate", "ShowProject", "CheckBindings"]);

    // While the earlier request stays open, the project is not offered again on each poll:
    // the desktop would otherwise show a request again just after the person dismissed it.
    let waiting = Script {
        show: Err(Code::Busy),
        ..setup.script(None, &[("synthetic", BindingState::Missing)], Ok(()))
    };
    let mut cmd = setup.cli(&["setup"]);
    cmd.env("OV_CLI_POLL_LIMIT", "3");
    let mut seen = Vec::new();
    let done = setup.drive(&mut cmd, b"", |stream| {
        seen.extend(serve(stream, &waiting)?);
        Ok(())
    })?;
    assert_eq!(done.code, Some(3));
    assert!(done.stdout.is_empty());
    assert_eq!(done.stderr.matches("busy with an earlier request").count(), 1);
    assert!(done.stderr.ends_with(
        "oxidevault-cli: missing binding\nNot bound: synthetic.\nNext: bind them under this project in the \
         Local access screen of OxideVault, or\n      run `oxidevault-cli setup`.\n"
    ));
    assert_eq!(seen.iter().filter(|op| *op == "ShowProject").count(), 1);
    assert_eq!(seen.iter().filter(|op| *op == "CheckBindings").count(), 3);

    // It is offered again once every 30 polls: on polls 0, 30 and 60 of 61.
    let mut cmd = setup.cli(&["setup"]);
    cmd.env("OV_CLI_POLL_LIMIT", "61");
    let mut seen = Vec::new();
    let done = setup.drive(&mut cmd, b"", |stream| {
        seen.extend(serve(stream, &waiting)?);
        Ok(())
    })?;
    assert_eq!(done.code, Some(3));
    assert_eq!(done.stderr.matches("busy with an earlier request").count(), 1);
    assert_eq!(seen.iter().filter(|op| *op == "ShowProject").count(), 3);
    assert_eq!(seen.iter().filter(|op| *op == "CheckBindings").count(), 61);

    fs::write(setup.project.join(".env.oxidevault"), format!("PORT={LITERAL}\n"))?;
    let none = setup.script(None, &[], Ok(()));
    let (done, seen) = setup.scripted(&["setup"], &none)?;
    assert_eq!(done.code, Some(0));
    assert_eq!(
        done.stdout,
        format!(
            "\n  This terminal  paired\n\n  Project        {}\n  Environment    default  (.env.oxidevault)\n\n  Aliases        \
             none declared\n\n  Try            oxidevault-cli run -- /bin/pwd\n",
            setup.project.display()
        )
    );
    assert_eq!(seen, ["Authenticate", "ShowProject", "CheckBindings"]);
    done.assert_no_value();
    Ok(())
}

#[test]
fn setup_ends_when_the_shown_project_is_never_added() -> io::Result<()> {
    // The desktop said `shown`, then answers every poll with the code it uses for a project
    // it does not know: the request was dismissed, or it expired unanswered.
    let setup = Setup::new()?;
    let (mut polls, mut shows) = (0, 0);
    let mut cmd = setup.cli(&["setup"]);
    cmd.env("OV_CLI_PROJECT_WAIT_MS", "300");
    let done = setup.answered(&mut cmd, b"", |operation| match operation {
        Operation::ShowProject { .. } => {
            shows += 1;
            Some(Ok(ResultBody::Shown))
        }
        _ => {
            polls += 1;
            Some(Err(Code::MissingBinding))
        }
    })?;
    assert_eq!(done.code, Some(3));
    assert!(done.stdout.is_empty());
    assert!(
        done.stderr.ends_with(
            "oxidevault-cli: missing binding\nThis project is not added in OxideVault yet.\nNext: run \
             `oxidevault-cli setup` again and choose Add in OxideVault, or add the\n      folder in the Local access \
             screen of OxideVault.\n"
        ),
        "{}",
        done.stderr
    );
    assert!(polls > 0);
    assert_eq!(shows, 1);

    // When the desktop has already reported bindings, its next missing-project response
    // means the folder was removed. A fresh explicit setup is needed to offer it again.
    let mut polls = 0;
    let done = setup.answered(&mut setup.cli(&["setup"]), b"", |operation| match operation {
        Operation::ShowProject { .. } => Some(Ok(ResultBody::Shown)),
        _ => {
            polls += 1;
            Some(if polls == 1 {
                Ok(ResultBody::Bindings {
                    bindings: BTreeMap::from([("synthetic".into(), BindingState::Missing)]),
                })
            } else {
                Err(Code::MissingBinding)
            })
        }
    })?;
    assert_eq!((done.code, polls), (Some(3), 2));
    assert!(done.stderr.contains("This project is not added"));
    Ok(())
}

#[test]
fn setup_stops_with_the_state_that_ended_polling() -> io::Result<()> {
    let setup = Setup::new()?;
    for (end, status, message) in [
        (Code::Locked, 3, "locked"),
        (Code::Disabled, 3, "disabled"),
        (Code::Suspended, 3, "suspended"),
        (Code::Unpaired, 3, "unpaired"),
        (Code::Unavailable, 3, "OxideVault is not accepting requests"),
    ] {
        let mut polls = 0;
        let done = setup.answered(&mut setup.cli(&["setup"]), b"", |operation| match operation {
            Operation::ShowProject { .. } => Some(Ok(ResultBody::Shown)),
            _ => {
                polls += 1;
                Some(Err(if polls < 3 { Code::MissingBinding } else { end }))
            }
        })?;
        assert_eq!(done.code, Some(status), "{message}");
        assert!(done.stdout.is_empty());
        assert!(
            done.stderr.contains(&format!("\noxidevault-cli: {message}\nNext: ")),
            "{}",
            done.stderr
        );
        assert_eq!(polls, 3);
    }
    // A refusal to show the project stops before any poll.
    let done = setup.answered(&mut setup.cli(&["setup"]), b"", |operation| {
        assert!(matches!(operation, Operation::ShowProject { .. }));
        Some(Err(Code::Locked))
    })?;
    assert_eq!(done.code, Some(3));
    assert!(
        done.stderr
            .starts_with("oxidevault-cli: locked\nNext: unlock the vault")
    );
    Ok(())
}

#[test]
fn setup_pairs_an_unpaired_terminal_and_explains_a_closed_pairing_window() -> io::Result<()> {
    let setup = Setup::new()?;
    credential::remove(&setup.root)?;
    let token = "ae".repeat(32);
    // A real controlling terminal carries only the comparison. Capture the CLI's
    // ordinary streams separately, as an editor running setup would.
    let in_terminal = |command: &str| {
        let mut cmd = Command::new("/usr/bin/script");
        cmd.args([
            "-q",
            "/dev/null",
            "/bin/sh",
            "-c",
            r#"exec "$@" </dev/null >stdout 2>stderr"#,
            "pair-test",
            env!("CARGO_BIN_EXE_oxidevault-cli"),
            command,
        ])
        .current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root);
        cmd
    };
    let terminal = setup.answered(&mut in_terminal("setup"), b"135790\n", |operation| {
        Some(match operation {
            Operation::PairBegin { .. } => Ok(ResultBody::PairCode { code: "135790".into() }),
            Operation::PairConfirm { code } if code == "135790" => Ok(ResultBody::Paired {
                bearer: Bearer::new(token.clone()).expect("synthetic credential"),
            }),
            Operation::ShowProject { .. } => Ok(ResultBody::Shown),
            Operation::CheckBindings { .. } => Ok(ready(&["synthetic"])),
            _ => Err(Code::Denied),
        })
    })?;
    assert!(terminal.stdout.contains("Pairing code: 135790"));
    let cli_output = |terminal: Done| -> io::Result<Done> {
        Ok(Done {
            signal: None,
            code: terminal.code,
            stdout: fs::read_to_string(setup.project.join("stdout"))?,
            stderr: fs::read_to_string(setup.project.join("stderr"))?,
        })
    };
    let done = cli_output(terminal)?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert!(!done.stdout.contains("135790") && !done.stderr.contains("135790"));
    // Stdout carries only the alias results and the command to try.
    assert_eq!(
        done.stdout,
        setup_result(
            &setup,
            None,
            &[("synthetic", "TEST_VALUE", "ready")],
            "oxidevault-cli run -- /bin/pwd"
        )
    );
    assert!(done.stderr.starts_with(
        "This terminal is not paired.\nIn OxideVault, open Local access and click \"Pair terminal\" if no pairing\n\
         window is open.\nTerminal paired.\nThe project is shown"
    ));
    assert!(!done.stderr.contains(&token) && !done.stdout.contains(&token));
    assert_eq!(credential::load(&setup.root)?.expose(), token);

    credential::remove(&setup.root)?;
    for command in ["setup", "pair"] {
        let done = cli_output(setup.answered(&mut in_terminal(command), b"", |operation| {
            assert!(matches!(operation, Operation::PairBegin { .. }));
            Some(Err(Code::Denied))
        })?)?;
        assert_eq!(done.code, Some(4));
        assert!(done.stdout.is_empty());
        assert!(done.stderr.ends_with(
            "oxidevault-cli: denied\nNo pairing window is open for a terminal.\nNext: in OxideVault, open Local \
             access and click \"Pair terminal\", then run this\n      again.\n"
        ));
    }
    let done = cli_output(setup.answered(&mut in_terminal("pair"), b"000000\n", |operation| {
        assert!(matches!(operation, Operation::PairBegin { .. }));
        Some(Ok(ResultBody::PairCode { code: "135790".into() }))
    })?)?;
    assert!(!done.stdout.contains("135790") && !done.stderr.contains("135790"));
    assert_eq!(done.code, Some(4));
    assert!(done.stderr.ends_with(
        "oxidevault-cli: cancelled\nThe code did not match.\nNext: run this again and type the code shown in \
         OxideVault.\n"
    ));
    assert!(credential::load(&setup.root).is_err());
    Ok(())
}

#[test]
fn pairing_without_a_controlling_terminal_requests_no_code() -> io::Result<()> {
    let setup = Setup::new()?;
    credential::remove(&setup.root)?;
    for command in ["setup", "pair"] {
        // Detach even when cargo test itself was started in a person's terminal.
        let mut cmd = Command::new("/usr/bin/python3");
        cmd.args([
            "-c",
            "import os,sys; os.setsid(); os.execv(sys.argv[1], sys.argv[1:])",
            env!("CARGO_BIN_EXE_oxidevault-cli"),
            command,
        ])
        .current_dir(&setup.project)
        .env("OXIDEVAULT_ACCESS_DIR", &setup.root);
        let done = setup.answered(&mut cmd, b"135790\n", |_| panic!("unexpected enrollment request"))?;
        assert_eq!(done.code, Some(3));
        assert!(done.stderr.contains("pairing requires an interactive terminal"));
        assert!(done.stdout.is_empty() && !done.stderr.contains("135790"));
        assert!(credential::load(&setup.root).is_err());
    }
    Ok(())
}

/// Answer one connection of `setup`: accept the credential, then let `reply` answer each
/// later request. `None` closes the connection without an answer, and `Some((answer, true))`
/// closes it after the answer, as the desktop does when a binding changes.
fn connection(
    stream: &mut UnixStream,
    mut reply: impl FnMut(&Operation) -> Option<(Result<ResultBody, Code>, bool)>,
) -> io::Result<()> {
    loop {
        let request = match read_request(stream) {
            Ok(request) => request,
            Err(err) if matches!(err.kind(), ErrorKind::UnexpectedEof | ErrorKind::ConnectionReset) => {
                return Ok(());
            }
            Err(err) => return Err(err),
        };
        let (answer, close) = match request.operation() {
            Operation::Authenticate { .. } => (Ok(session()), false),
            operation => match reply(operation) {
                Some(answer) => answer,
                None => return Ok(()),
            },
        };
        let frame = match answer {
            Ok(body) => Reply::success(request.id(), body)?,
            Err(code) => Reply::failure(request.id(), code)?,
        };
        write_reply(stream, &frame)?;
        if close {
            return Ok(());
        }
    }
}

// @see docs/specs/400-cli-and-terminal/spec.md [FR-2] [FR-3] [NFR-1]
// @see docs/specs/400-cli-and-terminal/design.md [DES-PAIR]
#[test]
fn setup_reconnects_when_the_desktop_closes_the_connection_and_reports_each_alias_once() -> io::Result<()> {
    let setup = Setup::new()?;
    fs::write(
        setup.project.join(".env.oxidevault"),
        format!("PORT={LITERAL}\nA={{{{first}}}}\nB={{{{second}}}}\n"),
    )?;
    let (mut connections, mut shown, mut polls) = (0, 0, 0);
    let done = setup.drive(&mut setup.cli(&["setup"]), b"", |stream| {
        connections += 1;
        connection(stream, |operation| match operation {
            Operation::ShowProject { .. } => {
                shown += 1;
                Some((Ok(ResultBody::Shown), false))
            }
            Operation::CheckBindings { .. } => {
                polls += 1;
                let bindings = |second| ResultBody::Bindings {
                    bindings: BTreeMap::from([
                        ("first".to_owned(), BindingState::Ready),
                        ("second".to_owned(), second),
                    ]),
                };
                match polls {
                    // A binding was saved: the desktop answers, then closes every connection.
                    1 | 3 => Some((Ok(bindings(BindingState::Missing)), true)),
                    // The second connection ends in the middle of a poll.
                    2 => None,
                    _ => Some((Ok(bindings(BindingState::Ready)), false)),
                }
            }
            _ => Some((Err(Code::WrongCapability), false)),
        })
    })?;
    assert_eq!(done.code, Some(0), "{}", done.stderr);
    assert_eq!(
        done.stdout,
        setup_result(
            &setup,
            None,
            &[("first", "A", "ready"), ("second", "B", "ready")],
            "oxidevault-cli run -- /bin/pwd",
        )
    );
    // The project is shown once, on the first connection, and its note is printed once.
    assert_eq!(
        done.stderr,
        "The project is shown in the Local access screen of OxideVault.\nBind each alias there. Each one is listed \
         here when it is ready.\nPress Ctrl-C to stop.\nEvery alias is ready.\n"
    );
    assert_eq!((connections, shown, polls), (4, 1, 4));
    done.assert_no_value();

    // A folder confirmation belongs to its connection. On reconnect, a single new
    // offer is allowed. A terminal refusal ends setup without another prompt.
    for end in [Code::Denied, Code::Expired] {
        let (mut shows, mut connections) = (0, 0);
        let done = setup.drive(&mut setup.cli(&["setup"]), b"", |stream| {
            connections += 1;
            connection(stream, |operation| match operation {
                Operation::ShowProject { .. } => {
                    shows += 1;
                    Some((Ok(ResultBody::Shown), shows == 1))
                }
                Operation::CheckBindings { .. } => Some((Err(end), false)),
                _ => panic!("unexpected setup operation"),
            })
        })?;
        assert_eq!((done.code, connections, shows), (Some(4), 2, 2));
        assert_eq!(done.stderr.matches("The project is shown").count(), 1);
        assert!(done.stderr.contains("This project is not added"));
    }

    // A pair revoked while `setup` waits ends it: the new connection is refused.
    let mut connections = 0;
    let done = setup.drive(&mut setup.cli(&["setup"]), b"", |stream| {
        connections += 1;
        if connections == 1 {
            return connection(stream, |operation| match operation {
                Operation::ShowProject { .. } => Some((Ok(ResultBody::Shown), false)),
                _ => Some((Err(Code::MissingBinding), true)),
            });
        }
        let request = read_request(stream)?;
        assert!(matches!(request.operation(), Operation::Authenticate { .. }));
        write_reply(stream, &Reply::failure(request.id(), Code::Unpaired)?)
    })?;
    assert_eq!((done.code, connections), (Some(3), 2));
    assert!(done.stdout.is_empty());
    assert!(done.stderr.ends_with(
        "oxidevault-cli: unpaired\nNext: run `oxidevault-cli setup` in this folder, or `oxidevault-cli pair`.\n"
    ));
    Ok(())
}

#[test]
fn setup_gives_up_after_five_polls_without_an_answer() -> io::Result<()> {
    // A desktop that accepts each connection and closes it during the poll: three answered
    // polls, then five in a row without an answer.
    let setup = Setup::new()?;
    let mut polls = 0;
    let done = setup.drive(&mut setup.cli(&["setup"]), b"", |stream| {
        connection(stream, |operation| match operation {
            Operation::ShowProject { .. } => Some((Ok(ResultBody::Shown), false)),
            _ => {
                polls += 1;
                (polls < 3).then_some((Err(Code::MissingBinding), false))
            }
        })
    })?;
    assert_eq!(done.code, Some(3));
    assert!(done.stdout.is_empty());
    assert!(
        done.stderr
            .contains("\noxidevault-cli: OxideVault is not accepting requests\nNext: "),
        "{}",
        done.stderr
    );
    assert_eq!(polls, 2 + 5);

    // The socket disappears for good after the first poll. `setup` tries again on each
    // later poll, so it ends no sooner than four pauses after the loss.
    let mut setup = Setup::new()?;
    let mut cmd = setup.cli(&["setup"]);
    cmd.env("OV_CLI_POLL_MS", "100");
    let child = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()?;
    let listener = setup.listener.take().expect("listening endpoint");
    let end = Instant::now() + Duration::from_secs(20);
    let mut stream = loop {
        match listener.accept() {
            Ok(stream) => break stream,
            Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < end => {
                sleep(Duration::from_millis(5));
            }
            Err(err) => return Err(err),
        }
    };
    stream.set_read_timeout(Some(Duration::from_secs(10)))?;
    connection(&mut stream, |operation| match operation {
        Operation::ShowProject { .. } => Some((Ok(ResultBody::Shown), false)),
        _ => Some((Err(Code::MissingBinding), true)),
    })?;
    drop(stream);
    drop(listener);
    let lost = Instant::now();
    let out = child.wait_with_output()?;
    assert!(lost.elapsed() >= Duration::from_millis(350), "one attempt per poll");
    assert_eq!(out.status.code(), Some(3));
    assert!(out.stdout.is_empty());
    let stderr = String::from_utf8(out.stderr).expect("UTF-8 diagnostics");
    assert!(
        stderr.ends_with(&format!(
            "oxidevault-cli: OxideVault is not accepting requests\nNext: open OxideVault, unlock the vault and check \
             that local access is on.\nHint: inside a coding tool's sandbox, allow this socket path in the tool's\n      settings:\n      {}\n",
            setup.root.join("ipc/broker.sock").display()
        )),
        "{stderr}"
    );
    Ok(())
}

#[test]
fn a_slow_desktop_counts_down_in_place_only_on_a_terminal() -> io::Result<()> {
    let setup = Setup::new()?;
    let mut cmd = Command::new("/usr/bin/script");
    cmd.args([
        "-q",
        "/dev/null",
        env!("CARGO_BIN_EXE_oxidevault-cli"),
        "agent",
        "workflow-status",
        "--binding",
        "ci_status",
        "--ref",
        &"a".repeat(40),
    ])
    .current_dir(&setup.project)
    .env("TERM", "xterm")
    .env("OXIDEVAULT_ACCESS_DIR", &setup.root);
    let done = setup.answered(&mut cmd, b"", |operation| {
        assert!(matches!(operation, Operation::WorkflowStatus { .. }));
        sleep(Duration::from_millis(1900));
        Some(Err(Code::Denied))
    })?;
    assert!(done.stdout.contains(&format!("\r{WAITING}")));
    assert!(done.stdout.contains(&format!("\r{}", WAITING.replace("60 s", "59 s"))));
    done.assert_no_value();
    Ok(())
}
